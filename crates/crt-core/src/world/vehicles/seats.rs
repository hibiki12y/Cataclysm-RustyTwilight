//! Being on board without the wheel: the rider, who walks from mount to mount,
//! and the vehicle that rolls on while nobody drives it.
//!
//! The rules are BN's `avatar_action::move`, `game::control_vehicle`,
//! `vehicle::use_controls`, and for the coasting `vehicle::gain_moves`,
//! `vehicle::slowdown` without the air drag and `vehicle::act_on_map`
//! without the skidding.

#[cfg(test)]
mod tests;

use super::{
    drive::{Push, VehicleReport},
    systems::{Case, System},
    Vehicle, VehicleCatalog, World,
};
use crate::{
    world::{gates, WorldNews},
    Direction, Outcome, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// BN `vehicles::cmps_per_tile` in 1/1000 cm/s: one square in one turn.
const PER_TILE: u32 = 178_816;
/// The speed of four squares per turn in cm/s.
const TOP_VELOCITY: u32 = 715;
/// The same for the thirty squares of an aircraft.
const AIR_VELOCITY: u32 = 5364;
/// Below this BN stops the vehicle.
const STOP_VELOCITY: u32 = 9;

/// How a vehicle rolls that nobody drives.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Coast {
    /// In cm/s, with the sign of the speed.
    velocity: i32,
    /// Distance not yet covered, in 1/1000 cm.
    #[serde(default, skip_serializing_if = "is_zero")]
    carry: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Coast {
    /// Let go at a whole number of squares per turn.
    pub(super) fn new(speed: i8) -> Self {
        let velocity = (f64::from(speed) * f64::from(PER_TILE) / 1000.0).round() as i32;
        Self { velocity, carry: 0 }
    }

    /// One turn: the squares to roll, or `None` when it stops.
    pub(super) fn roll(&mut self, wheels: f64) -> Option<u8> {
        let mps = f64::from(self.velocity.unsigned_abs()) / 100.0;
        let loss = 9.81 * 0.000225 * wheels * (33.33 + mps) * 100.0;
        self.slow_by(loss.round().max(1.0) as u32)
    }

    /// One turn that takes `loss` cm/s.
    fn slow_by(&mut self, loss: u32) -> Option<u8> {
        let now = self.velocity.unsigned_abs();
        let left = now.checked_sub(loss).filter(|&v| v >= STOP_VELOCITY)?;
        self.velocity = self.velocity.signum() * left as i32;
        self.carry = self.carry.saturating_add(left.saturating_mul(1000));
        let mut squares = 0;
        while self.carry > PER_TILE {
            self.carry -= PER_TILE;
            squares += 1;
        }
        Some(squares)
    }

    /// Rounded to whole squares per turn, and never 0.
    pub(super) fn speed(self) -> i8 {
        let squares = (self.thousandths() + u64::from(PER_TILE / 2)) / u64::from(PER_TILE);
        self.velocity.signum() as i8 * squares.clamp(1, 30) as i8
    }

    /// Whole squares per turn for a driver who takes over. The rest is cut
    /// off, so that letting go and taking over again never gains speed.
    pub(super) fn pedals(self) -> i8 {
        let squares = (self.thousandths() + 500) / u64::from(PER_TILE);
        self.velocity.signum() as i8 * squares.min(30) as i8
    }

    /// The speed in 1/1000 cm/s, also of a value of a forged save.
    fn thousandths(self) -> u64 {
        u64::from(self.velocity.unsigned_abs()) * 1000
    }

    /// Whether this can be the coasting of a vehicle that shows `speed`, on
    /// wheels that carry at most `limit` squares per turn.
    fn fits(self, speed: i8, limit: i8, flies: bool) -> bool {
        let shown = self.speed();
        speed.signum() == shown.signum()
            && (STOP_VELOCITY..=if flies { AIR_VELOCITY } else { TOP_VELOCITY })
                .contains(&self.velocity.unsigned_abs())
            && self.carry <= PER_TILE
            && (speed == shown
                || speed.unsigned_abs() < shown.unsigned_abs()
                    && speed.unsigned_abs() == limit.unsigned_abs())
    }
}

/// BN `coeff_rolling_drag` without the mass, which cancels out: the resistance
/// of the working wheels, 50 without any.
pub(super) fn rolling_factor(v: &Vehicle, data: &VehicleCatalog) -> f64 {
    let (sum, wheels) = v.working(data).filter(|(_, d)| d.has_flag("WHEEL")).fold(
        (0.0, 0_u32),
        |(sum, n), (_, d)| {
            let resistance = d.extra.get::<f64>("rolling_resistance").ok().flatten();
            (sum + resistance.unwrap_or(1.0), n + 1)
        },
    );
    if wheels == 0 {
        50.0
    } else {
        sum * 1.25 / f64::from(1 + wheels)
    }
}

/// Why a rider cannot take a step. The client turns it into text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeatRefusal {
    Moving,
    EngineOn,
    /// There is no floor beside a vehicle in the air.
    InTheAir,
    OtherVehicle,
    Unsafe,
    Wall,
    Occupied,
}

/// What a vehicle without a driver did in the turns of the last action.
/// Not saved.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rolled {
    pub vehicle: u32,
    pub moved: u16,
    /// Its own resistance brought it to a stop.
    pub stopped: bool,
    pub collision: bool,
    pub edge: Option<Direction>,
    /// A trap went off under a wheel.
    pub mine: bool,
}

/// What a step of a rider does.
pub(in crate::world) enum RiderStep {
    /// A hostile stands there: the ordinary attack.
    Attack,
    /// A closed door or curtain of the own vehicle.
    Door,
    /// The engine is off and the rider walks on as anybody else.
    Afoot,
    Refused(Option<SeatRefusal>),
    /// Onto another mount, for these base moves.
    Walk(u32),
}

impl Vehicle {
    /// A person can be carried here: working BOARDABLE, nothing in the way.
    pub(super) fn carries(&self, data: &VehicleCatalog, mount: [i16; 2]) -> bool {
        self.working(data)
            .any(|(p, d)| p.offset == mount && d.has_flag("BOARDABLE"))
            && self.barrier(data, mount).is_none()
    }

    /// Working BOARDABLE and working CONTROLS (or `CONTROL_ANIMAL` with a
    /// hitched animal under `VEH_ANIMAL_ENGINE`) on this mount.
    pub(super) fn steers_with_animal(
        &self,
        data: &VehicleCatalog,
        mount: [i16; 2],
        animal: bool,
    ) -> bool {
        let boardable = self.flagged(data, "BOARDABLE").any(|p| p.offset == mount);
        if !boardable {
            return false;
        }
        self.flagged(data, "CONTROLS").any(|p| p.offset == mount)
            || animal
                && self.has_harnessed_animal(data)
                && self
                    .flagged(data, "CONTROL_ANIMAL")
                    .any(|p| p.offset == mount)
    }

    pub(super) fn belted(&self, data: &VehicleCatalog, mount: [i16; 2]) -> bool {
        self.flagged(data, "SEATBELT").any(|p| p.offset == mount)
    }

    /// Working SEAT and BOARDABLE, so that a follower can sit there.
    fn sits(&self, data: &VehicleCatalog, mount: [i16; 2]) -> bool {
        self.working(data)
            .any(|(p, d)| p.offset == mount && d.has_flag("SEAT") && d.has_flag("BOARDABLE"))
    }
}

impl Vehicle {
    /// Whether the engine can run with the survivor on this square: at the
    /// wheel, or as a rider of a vehicle that still has a wheel. `rider` says
    /// whether it has one, for who is none it is `None`.
    pub(super) fn holds_with_animal(
        &self,
        data: &VehicleCatalog,
        at: Point,
        rider: Option<bool>,
        animal: bool,
    ) -> bool {
        self.mount_at(at).is_some_and(|mount| match rider {
            Some(wheel) => wheel && self.carries(data, mount),
            None => self.steers_with_animal(data, mount, animal),
        })
    }
}

impl World<'_> {
    /// Whether this campaign lets one walk inside a vehicle and let go of
    /// its wheel.
    pub fn walks_aboard(&self) -> bool {
        self.in_wave(gates::VEH_ACCESS_SEATS)
    }

    /// On board without the wheel, by the rules of this package. An older
    /// campaign keeps its passengers where they are.
    pub fn rider(&self) -> bool {
        self.walks_aboard() && self.passenger_only()
    }

    /// The survivor stands on working controls of the vehicle that he is in.
    pub fn at_controls(&self) -> bool {
        let Some(v) = self.boarded_vehicle() else {
            return false;
        };
        let data = &self.fleet.as_ref().expect("aboard").data;
        let animal = self.in_wave(gates::VEH_ANIMAL_ENGINE);
        v.mount_at(self.player)
            .is_some_and(|mount| v.steers_with_animal(data, mount, animal))
    }

    /// A rider can take the wheel where he stands. Locked imported controls
    /// stay locked, so `$b` exits instead of failing on them.
    pub fn can_take_wheel(&self) -> bool {
        self.at_controls()
            && self
                .boarded_vehicle()
                .is_some_and(|v| !self.controls_locked(v))
    }

    pub fn rolled(&self) -> Option<&Rolled> {
        self.fleet.as_ref()?.rolled.as_ref()
    }

    /// The mount of the crew member who counts for a drive. A drive fixes it
    /// at its start, because it moves the vehicle and the player apart.
    fn crew_mount(&self) -> Option<[i16; 2]> {
        let fleet = self.fleet.as_ref()?;
        fleet
            .crew
            .or_else(|| self.boarded_vehicle()?.mount_at(self.player))
    }

    /// Keep the crew mount for a drive, or forget it.
    pub(super) fn hold_crew(&mut self, held: bool) {
        let mount = held.then(|| self.crew_mount()).flatten();
        self.fleet.as_mut().expect("enabled").crew = mount;
    }

    /// Where the crew member sits after `v`, a copy of his vehicle, has
    /// moved, whether or not his mount still works.
    pub(super) fn crew_square(&self, v: &Vehicle, data: &VehicleCatalog) -> Option<Point> {
        if self.walks_aboard() {
            v.position(self.crew_mount()?)
        } else {
            // `VEH_ANIMAL_ENGINE` always implies `VEH_ACCESS_SEATS`.
            v.seat(data)
        }
    }

    /// The same, but only while his mount still lets him drive or ride.
    pub(super) fn berth(&self, v: &Vehicle, data: &VehicleCatalog) -> Option<Point> {
        if !self.walks_aboard() {
            // `VEH_ANIMAL_ENGINE` always implies `VEH_ACCESS_SEATS`.
            return v.seat(data);
        }
        if self.boarded_vehicle().map(|own| own.id) != Some(v.id) {
            return None;
        }
        let mount = self.crew_mount()?;
        let fits = if self.passenger_only() {
            v.carries(data, mount)
        } else {
            self.helm_steers(v, data, mount)
        };
        fits.then(|| v.position(mount)).flatten()
    }

    /// Why a rider cannot step that way. `None` if he can, or if he is none.
    pub fn seat_refusal(&self, direction: Direction) -> Option<SeatRefusal> {
        if !self.rider() {
            return None;
        }
        match self.rider_step(self.player.neighbor(direction)?) {
            RiderStep::Refused(reason) => reason,
            _ => None,
        }
    }

    pub(in crate::world) fn rider_step(&self, target: Point) -> RiderStep {
        use RiderStep::Refused;
        use SeatRefusal::*;
        let v = self.boarded_vehicle().expect("a rider");
        let data = &self.fleet.as_ref().expect("aboard").data;
        let npc = self.npc_at(target);
        let there = self.zombies.iter().find(|z| z.position == target);
        let friend = there.is_some_and(|z| self.befriended(z));
        if npc.is_some_and(|n| n.hostile) || there.is_some() && !friend {
            return RiderStep::Attack;
        }
        if self.grabbed() {
            return Refused(None);
        }
        let own = v.occupies(target).then(|| v.mount_at(target)).flatten();
        // Nobody steps out of a vehicle that hangs in the air, or onto open air.
        let airborne = self.aloft(v, data);
        let flying = airborne.is_some_and(|flight| flight.flies_at(v.speed));
        let powered = self.under_way(v) || flying;
        if own.is_none()
            && (powered
                || airborne.is_some()
                    && self.map.at(target).is_some_and(|c| !self.map.supported(c)))
        {
            return Refused(Some(if self.vehicle_at(target).is_some() {
                OtherVehicle
            } else if v.speed != 0 {
                Moving
            } else if flying || !self.under_way(v) {
                InTheAir
            } else {
                EngineOn
            }));
        }
        if self.vehicle_wall(self.player, target) {
            return Refused(Some(Wall));
        }
        let Some(mount) = own else {
            return RiderStep::Afoot;
        };
        if self.door_refusal(self.player, target, true).is_none() {
            return RiderStep::Door;
        }
        if !powered && !v.carries(data, mount) {
            return RiderStep::Afoot;
        }
        // An animal has no seat to trade. On foot it makes room.
        if friend {
            return if powered {
                Refused(Some(Occupied))
            } else {
                RiderStep::Afoot
            };
        }
        if let Some(npc) = npc {
            if !self.is_vehicle_passenger(npc.id) {
                return if powered {
                    Refused(Some(Occupied))
                } else {
                    RiderStep::Afoot
                };
            }
            if !v
                .mount_at(self.player)
                .is_some_and(|from| v.sits(data, from))
            {
                return Refused(Some(Occupied));
            }
        }
        if !v.carries(data, mount) {
            return Refused(Some(Unsafe));
        }
        let from = v
            .mount_at(self.player)
            .and_then(|from| v.tread(data, from))
            .unwrap_or(0);
        let to = v.tread(data, mount).expect("nothing in the way");
        let diagonal = self.player.x != target.x && self.player.y != target.y;
        let base = self.distance.cost(from, to, diagonal);
        RiderStep::Walk(self.movement_cost(base, diagonal, false))
    }

    /// Onto another mount of the own vehicle. A passenger there takes the
    /// seat that the survivor leaves. The ground below is not reached.
    pub(in crate::world) fn move_aboard(&mut self, target: Point) {
        let departure = self.player;
        if let Some(id) = self.npc_at(target).map(|n| n.id) {
            let mount = self
                .boarded_vehicle()
                .and_then(|v| v.mount_at(departure))
                .expect("aboard");
            let fleet = self.fleet.as_mut().expect("aboard");
            fleet.state.passengers.insert(id, mount);
            self.npc_mut(id).position = departure;
            self.clear_orders_for_seat(id, departure);
            self.enter_resident_web(id);
        }
        self.player = target;
        self.leave_scent();
    }

    /// Give up the place on board of a vehicle that stands with its engine
    /// off. The survivor stays on his square, and so do the passengers, unless
    /// something blocks theirs.
    pub(super) fn stand_up(&mut self, v: &Vehicle) -> Result<()> {
        let data = self.fleet.as_ref().expect("aboard").data.clone();
        let fleet = self.fleet.as_mut().expect("aboard");
        fleet.state.boarded = None;
        fleet.state.passenger_only = false;
        // The seats of the passengers are on the lowest deck.
        let seated = std::mem::take(&mut fleet.state.passengers);
        let base = self.lowest_deck(v.id).filter(|_| v.is_upper_deck());
        let v = &base.unwrap_or(v).clone();
        for (id, offset) in seated {
            let can_stay = self.zone_map(&v.zone).is_some_and(|map| {
                v.position(offset).is_some_and(|at| {
                    self.vehicle_foothold(map, v, at).is_some()
                        || v.left_behind_a_door(&data, offset)
                })
            });
            if !can_stay {
                self.swap_floor(&v.zone, |w| w.set_down(v, id, offset))
                    .context("no such floor")??;
            }
        }
        Ok(())
    }

    /// Unboard the survivor, clear any vehicle grab, coast, and autodrive
    /// state, set down passengers that cannot remain on an unboarded vehicle,
    /// and stop a non-autopilot vehicle when a teleport moves the survivor off
    /// its square. Returns `false` (leaving state unchanged) if a passenger
    /// on a non-treadable seat has no free exit square.
    pub(in crate::world) fn leave_vehicle_on_teleport(&mut self) -> bool {
        if let Some(v) = self.boarded_vehicle().cloned() {
            let mut trial = self.clone();
            let unattended_ok = trial.in_wave(crate::world::gates::VEH_CRUISE)
                && v.systems
                    .autopilot
                    .as_ref()
                    .is_some_and(|a| a.controls_unattended());
            let (data, passengers) = {
                let fleet = trial.fleet.as_mut().expect("aboard");
                fleet.state.boarded = None;
                fleet.state.passenger_only = false;
                (
                    fleet.data.clone(),
                    std::mem::take(&mut fleet.state.passengers),
                )
            };
            let doors = trial.in_wave(crate::world::gates::VEH_ACCESS_DOORS);
            let mut stop = !unattended_ok;
            for (id, offset) in passengers {
                let at = v.position(offset).expect("registered seat");
                let can_stay = doors
                    && (trial.vehicle_foothold(&trial.map, &v, at).is_some()
                        || v.left_behind_a_door(&data, offset));
                if (unattended_ok || !can_stay) && trial.set_down(&v, id, offset).is_err() {
                    if !can_stay {
                        return false;
                    }
                    stop = true;
                }
                if (unattended_ok || !doors)
                    && trial
                        .npc(id)
                        .is_some_and(|n| n.zone == v.zone && v.occupies(n.position))
                {
                    stop = true;
                }
            }
            if let Some(live) = trial.fleet.as_mut().and_then(|f| {
                f.state
                    .vehicles
                    .iter_mut()
                    .find(|other| other.id == v.base())
            }) {
                live.systems.coast = None;
                live.systems.autodrive = None;
                if stop {
                    live.speed = 0;
                    live.engine_on = false;
                }
            }
            *self = trial;
        }
        self.release_vehicle_grab();
        true
    }

    /// The rider of a parked vehicle does `action` on foot. A refused action
    /// leaves him on board.
    pub(in crate::world) fn leave_seat(
        &mut self,
        step: impl FnOnce(&mut Self) -> Outcome,
    ) -> Outcome {
        let v = self.boarded_vehicle().expect("a rider").clone();
        let mut next = self.clone();
        if next.stand_up(&v).is_err() {
            return Outcome::Blocked;
        }
        let result = step(&mut next);
        if !matches!(
            result,
            Outcome::MissingGear(_)
                | Outcome::Blocked
                | Outcome::NoStorage
                | Outcome::TooHeavy
                | Outcome::HandsBusy
                | Outcome::NeedsContainer
        ) {
            // If an action succeeded without moving off an unstandable mount
            // (e.g. opening an adjacent door from a seat over open air), stay
            // boarded so an unboarded player is never left without ground.
            let stranded_on_vehicle = next.boarded_vehicle().is_none()
                && next.active_zone() == v.zone
                && next.vehicle(v.id).is_some_and(|car| {
                    car.occupies(next.player)
                        && next.vehicle_foothold(&next.map, car, next.player).is_none()
                        && !car
                            .mount_at(next.player)
                            .is_some_and(|m| car.left_behind_a_door(next.parts_data(), m))
                });
            if stranded_on_vehicle {
                let boardable = next.vehicle(v.id).is_some_and(|car| {
                    car.mount_at(next.player).is_some_and(|m| {
                        car.parts.iter().any(|p| {
                            p.offset == m && next.parts_data().part_def(p).has_flag("BOARDABLE")
                        })
                    })
                });
                if !boardable {
                    return Outcome::Blocked;
                }
                let fleet = next.fleet.as_mut().expect("enabled");
                fleet.state.boarded = Some(v.id);
                fleet.state.passenger_only = true;
            }
            *self = next;
        } else {
            // Why the way was not free is still worth telling.
            next.news.retain(|(_, n)| matches!(n, WorldNews::Friend(_)));
            self.news.append(&mut next.news);
        }
        result
    }

    /// One turn of a coasting vehicle. `false` once it rolls no more.
    fn coast_turn(&mut self, id: u32) -> bool {
        if self.hp == 0 {
            return false;
        }
        let Some(mut v) = self.vehicle(id).cloned() else {
            return false;
        };
        let Some(mut coast) = v.systems.coast.filter(|_| v.speed != 0) else {
            return false;
        };
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let craft = self.aloft(&v, &data);
        let limit = if craft.is_some() {
            30
        } else if self.vehicle_hazards_enabled() {
            self.rolling_limit(&v, &data)
        } else {
            4
        };
        let squares = match craft {
            Some(craft) => coast.slow_by(craft.slowdown(coast.velocity.unsigned_abs())),
            None => coast.roll(rolling_factor(&v, &data)),
        };
        let squares = squares.filter(|_| limit > 0);
        let Some(squares) = squares else {
            v.speed = 0;
            v.systems.coast = None;
            *self.vehicle_mut(id) = v;
            self.note_rolled(id).stopped = true;
            return false;
        };
        let speed = coast.speed();
        v.speed = speed.signum() * speed.abs().min(limit);
        v.systems.coast = Some(coast);
        super::noise::coast(self, &mut v, &data);
        if squares == 0 {
            *self.vehicle_mut(id) = v;
            return true;
        }
        let mut next = self.clone();
        let mut report = VehicleReport::default();
        next.hold_blows();
        let driven = next.drive(&mut v, &data, Push::Coast { squares }, &mut report, None);
        if driven.is_err() {
            // Nothing can carry it on. It stands where it was.
            self.strand(id, &data);
            return false;
        }
        let rolling = v.speed != 0;
        if !rolling {
            v.systems.coast = None;
        }
        let departure = self.player;
        next.commit_ride(v);
        if next.player != departure {
            next.rider_scent(departure);
        }
        let mine = next.wheel_hit().is_some();
        next.clear_wheel_hit();
        let news = next.note_rolled(id);
        news.moved = news.moved.saturating_add(u16::from(report.moved));
        news.collision |= report.collision;
        news.edge = news.edge.or(report.edge);
        news.mine |= mine;
        *self = next;
        rolling
    }

    fn strand(&mut self, id: u32, data: &VehicleCatalog) {
        let player = self.player;
        let upstairs = self.boarded_vehicle().map(|b| b.id) != Some(id);
        let v = self.vehicle(id).expect("a coasting vehicle");
        let wheel = self.has_wheel(v, data);
        let v = self.vehicle_mut(id);
        v.speed = 0;
        v.systems.coast = None;
        let carried = || v.mount_at(player).is_some_and(|m| v.carries(data, m));
        if !wheel || !upstairs && !carried() {
            v.engine_on = false;
        }
        self.note_rolled(id).stopped = true;
    }

    fn note_rolled(&mut self, id: u32) -> &mut Rolled {
        let fleet = self.fleet.as_mut().expect("enabled");
        fleet.rolled.get_or_insert_with(|| Rolled {
            vehicle: id,
            ..Rolled::default()
        })
    }
}

pub(super) const COAST: System = System {
    name: "coast",
    wave: gates::VEH_ACCESS_SEATS,
    reads: &["rolling_resistance"],
    check: Some(check),
    pass,
    ..System::NONE
};

/// Time has passed: a vehicle that nobody drives rolls on.
fn pass(world: &mut World<'_>, id: u32, start: u64) {
    let Some(v) = world.vehicle(id).filter(|v| v.systems.coast.is_some()) else {
        return;
    };
    // Whatever stopped it, or gave it a driver, ends the coasting.
    if v.speed == 0 || !world.rider() || !world.is_aboard(id) {
        world.vehicle_mut(id).systems.coast = None;
        return;
    }
    let zone = v.zone.clone();
    let turn = u64::from(MOVES_PER_TURN);
    let turns = (world.elapsed_moves / turn).saturating_sub(start / turn);
    world.swap_floor(&zone, |world| {
        for _ in 0..turns {
            if !world.coast_turn(id) {
                break;
            }
        }
    });
}

fn check(case: &Case<'_, '_>) -> Result<()> {
    let v = case.vehicle;
    if v.is_upper_deck() {
        ensure!(v.systems.coast.is_none(), "invalid coasting vehicle");
        return Ok(());
    }
    let aboard = case.saved.boarded.and_then(|id| case.saved.get(id));
    let aboard = aboard.is_some_and(|own| own.base() == v.id);
    let riding = aboard && case.saved.passenger_only && v.speed != 0;
    let Some(coast) = v.systems.coast else {
        ensure!(!riding, "a vehicle that moves needs a driver");
        return Ok(());
    };
    let limit = v.rolling_limit(case.data, case.world.map.catalog());
    let flies = case.world.in_wave(gates::V_FLIGHT)
        && case.saved.decks(v.id).any(|d| {
            d.parts
                .iter()
                .any(|p| super::flight::lifts(case.data.part_def(p)))
        });
    ensure!(
        riding
            && (coast.fits(v.speed, limit, flies)
                // A high load can hold it below what the wheels bear.
                || v.has_decks()
                    && (v.speed.signum()..=limit).any(|n| coast.fits(v.speed, n, flies))),
        "invalid coasting vehicle"
    );
    Ok(())
}
