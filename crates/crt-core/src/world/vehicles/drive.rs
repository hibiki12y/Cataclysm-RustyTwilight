//! Rotations sweep each mount in 45 degree steps before travelling.
//! Every traversed square is checked, even at top speed or in reverse.
use super::{
    afloat,
    flight::ROTOR_BLOW,
    hazards::Sweep,
    systems::{Ride, Step},
    travel::Route,
    BrokenPart, Vehicle, VehicleCatalog, World, FACINGS,
};
use crate::{BodyPart, Direction, InjuryKind, Outcome, Point, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveRefusal {
    PassengerOnly,
    Grabbed,
    BrakeFirst,
    OutOfRange,
    BoatOnDeepWater,
    NoDriversSeat,
    SeatOccupied,
    EngineRunning,
    EngineUnavailable,
    EngineStopped,
    RotorsAloft,
    Stationary,
    EngineOff,
    InsufficientWheels,
    NoMovement,
    CannotRoll,
    NoSteering,
    AlignCardinalBorder,
    OutOfFuel,
}

impl std::fmt::Display for DriveRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::PassengerOnly => "passenger seat has no driving controls",
            Self::Grabbed => "break the grab first",
            Self::BrakeFirst => "brake first",
            Self::OutOfRange => "vehicle out of range",
            Self::BoatOnDeepWater => "cannot operate a boat on deep water",
            Self::NoDriversSeat => "no working driver's seat",
            Self::SeatOccupied => "someone is in the driver's seat",
            Self::EngineRunning => "stop engine before leaving",
            Self::EngineUnavailable => "engine unavailable",
            Self::EngineStopped => "engine stopped",
            Self::RotorsAloft => "the rotors hold the vehicle in the air",
            Self::Stationary => "vehicle stationary",
            Self::EngineOff => "start the engine first",
            Self::InsufficientWheels => "vehicle has insufficient wheel support",
            Self::NoMovement => "no movement requested",
            Self::CannotRoll => "vehicle cannot roll",
            Self::NoSteering => "steering unavailable",
            Self::AlignCardinalBorder => {
                "align straight (N/S/E/W) before crossing the area boundary"
            }
            Self::OutOfFuel => "not enough fuel or battery power",
        })
    }
}

impl std::error::Error for DriveRefusal {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleAction {
    Board,
    Exit,
    /// Let go of the controls and stay on board.
    Release,
    Start,
    Stop,
    /// Driver's keys. With cruise enabled, throttle changes the target
    /// and only steering or waiting consumes a turn.
    DriverInput {
        steer: i8,
        throttle: i8,
    },
    /// Direct motion for route following and simulation. Both inputs range
    /// from -1 to 1. Positive steer turns clockwise.
    Drive {
        steer: i8,
        throttle: i8,
    },
    Brake,
    /// Fly to the floor above or below.
    Climb {
        up: bool,
    },
    Store(u64),
    StoreAt {
        item: u64,
        part: usize,
    },
    ToggleCooling(super::Cooling),
    /// A physical mount index, independent of any displayed cargo row.
    ToggleCoolingAt(usize),
    Retrieve(u64),
    Refuel {
        item: u64,
        amount: u16,
    },
    /// Charge a portable cell from the vehicle, or feed its charge back.
    Charge {
        item: u64,
        amount: u32,
    },
    Discharge {
        item: u64,
        amount: u32,
    },
    ToggleLights,
}

impl VehicleAction {
    /// Motions that require a route, with the same driver and deck checks.
    pub(super) fn drives(self) -> bool {
        matches!(
            self,
            Self::DriverInput { .. } | Self::Drive { .. } | Self::Brake | Self::Climb { .. }
        )
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize)]
pub struct VehicleReport {
    pub moved: u8,
    pub collision: bool,
    /// Reached a map edge. Local-only drives brake there without damage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edge: Option<Direction>,
    /// BN map id on first arrival. The destination zone is World::active_zone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_region: Option<String>,
    pub transferred: u32,
    pub produced: Vec<u64>,
    pub elapsed: u64,
    /// Every part of any vehicle that this action broke, once and in order.
    /// What breaks in the turns that then pass is not part of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub broken: Vec<BrokenPart>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignition: Option<super::ignition::IgnitionReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Work on the vehicle is not done.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
}

/// What moves the vehicle in a drive.
#[derive(Clone, Copy)]
pub(super) enum Push {
    /// Both inputs range from -1 to 1.
    Pedals {
        steer: i8,
        throttle: i8,
    },
    Brake,
    /// Nobody drives: it rolls so many squares straight on.
    Coast {
        squares: u8,
    },
    /// Cruise control with a driver aboard: moves at `speed` and pays engine fuel.
    Cruise {
        steer: i8,
        speed: i8,
    },
    /// Autopilot or remote control with nobody aboard: pays engine fuel, never moves the player.
    Autopilot {
        steer: i8,
        speed: i8,
    },
    /// Remote braking with nobody aboard: slows by 2 squares without extra fuel or moving the player.
    RemoteBrake {
        squares: u8,
    },
}

impl World<'_> {
    /// A closing metal door damages the contacted mount through the same
    /// path as a collision, including battery limits and stopping the engine.
    /// The answer is whether a vehicle stands there.
    pub(in crate::world) fn gate_impact(&mut self, at: Point, damage: u16) -> bool {
        let Some(vehicle) = self.vehicle_at(at) else {
            return false;
        };
        let index = vehicle
            .parts
            .iter()
            .position(|p| vehicle.position(p.offset) == Some(at))
            .expect("occupied mount");
        let id = vehicle.id;
        self.crash_mount(id, index, damage);
        true
    }

    pub fn vehicle_action(&mut self, id: u32, action: VehicleAction) -> Result<VehicleReport> {
        self.act_vehicle(id, action, None)
    }

    /// Whichever deck is named, one sits on one of them only.
    pub(super) fn handled_deck(&self, id: u32, action: &VehicleAction) -> u32 {
        use VehicleAction::*;
        let handles = matches!(
            action,
            DriverInput { .. } | Drive { .. } | Brake | Board | Exit | Release | Start | Stop
        );
        self.boarded_vehicle()
            .filter(|own| own.has_decks() && handles && self.is_aboard(id))
            .map_or(id, |own| own.id)
    }

    /// What every action needs. True if it goes by remote control.
    pub(super) fn ensure_in_hand(&self, v: &Vehicle, action: &VehicleAction) -> Result<bool> {
        use VehicleAction::*;
        let aboard = self.boarded_vehicle().map(|v| v.id);
        let remote = self.in_wave(crate::world::gates::VEH_CRUISE)
            && v.is_remote()
            && aboard.is_none()
            && matches!(
                action,
                Start | Stop | Brake | Drive { .. } | DriverInput { .. }
            );
        ensure!(
            !self.passenger_only() || !(action.drives() || matches!(action, Start | Stop)),
            DriveRefusal::PassengerOnly
        );
        ensure!(
            !self.grabbed() || matches!(action, Brake | Stop),
            DriveRefusal::Grabbed
        );
        ensure!(
            self.hp > 0
                && (remote || self.nearby(v))
                && aboard.map_or(true, |active| active == v.id),
            "vehicle out of reach"
        );
        let rider = self.rider() && aboard == Some(v.id);
        ensure!(
            v.speed == 0
                || action.drives()
                || matches!(action, Release)
                || rider && matches!(action, Board),
            DriveRefusal::BrakeFirst
        );
        if remote {
            let fleet = self.fleet.as_ref().expect("enabled");
            ensure!(
                self.remote_in_range(v, &fleet.data),
                DriveRefusal::OutOfRange
            );
        }
        Ok(remote)
    }

    pub(super) fn act_vehicle(
        &mut self,
        id: u32,
        action: VehicleAction,
        route: Option<super::travel::Route<'_>>,
    ) -> Result<VehicleReport> {
        use VehicleAction::*;
        let moves = matches!(action, DriverInput { .. } | Drive { .. } | Brake);
        let handles = moves || matches!(action, Board | Exit | Release | Start | Stop);
        let id = self.handled_deck(id, &action);
        let mut v = self.vehicle(id).context("unknown vehicle")?.clone();
        if moves && v.is_upper_deck() && self.is_aboard(id) && !self.passenger_only() {
            ensure!(!self.grabbed() || action == Brake, DriveRefusal::Grabbed);
            return self.at_helm(id, None, |next, base| next.act_vehicle(base, action, route));
        }
        // The engine, the lock and the motion of an upper deck.
        let mut lead = v
            .is_upper_deck()
            .then(|| self.lowest_deck(id).cloned())
            .flatten();
        let running = lead.as_ref().unwrap_or(&v).engine_on;
        let locked = self.ignition_enabled() && lead.as_ref().unwrap_or(&v).locked();
        let aboard = self.boarded_vehicle().map(|v| v.id);
        let remote = self.ensure_in_hand(&v, &action)?;
        let rider = self.rider() && aboard == Some(id);
        let data = self.fleet.as_ref().expect("enabled").data.clone();
        let mut next = self.clone();
        next.clear_action_feedback();
        next.reset_aim();
        next.hold_blows();
        let mut report = VehicleReport::default();
        let mut turns = 1;
        match action {
            Board => {
                ensure!(
                    !self
                        .fleet
                        .as_ref()
                        .and_then(|f| f.native_passenger.as_ref())
                        .is_some_and(|p| p.locked && p.vehicle == id),
                    "saved vehicle controls are locked"
                );
                ensure!(!self.is_riding(), "dismount first");
                ensure!(self.webbed() == 0, "escape the web first");
                ensure!(!self.mutation_powered("SHELL2"), "leave the shell first");
                ensure!(aboard.is_none() || rider, "already aboard");
                ensure!(!rider || self.at_controls(), "go to the controls");
                let hull = lead.as_ref().unwrap_or(&v);
                let water = self.zone_map(&hull.zone).context("unknown vehicle zone")?;
                ensure!(
                    !hull
                        .parts
                        .iter()
                        .filter_map(|p| hull.position(p.offset))
                        .any(|at| afloat(water, at)
                            && self.rolling_cost(hull, water, at).is_none()),
                    DriveRefusal::BoatOnDeepWater
                );
                // Who stands on controls takes those, not the first ones.
                let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
                let stays = self.in_wave(crate::world::gates::VEH_ACCESS_SEATS)
                    && v.occupies(self.player)
                    && v.mount_at(self.player)
                        .is_some_and(|mount| v.steers_with_animal(&data, mount, animal));
                if !stays {
                    next.player = v
                        .seat_with_animal(&data, animal)
                        .ok_or(DriveRefusal::NoDriversSeat)?;
                }
                ensure!(
                    !self.in_wave(crate::world::gates::VEH_ACCESS_DOORS)
                        || self.npc_at(next.player).is_none()
                            && !self.zombies.iter().any(|z| z.position == next.player),
                    DriveRefusal::SeatOccupied
                );
                next.running = false;
                if let Some(mobility) = &mut next.mobility {
                    mobility.posture = crate::Posture::Standing;
                }
                next.enter_water();
                let state = &mut next.fleet.as_mut().expect("enabled").state;
                state.boarded = Some(id);
                state.passenger_only = false;
                let hull = lead.as_mut().unwrap_or(&mut v);
                if rider {
                    if let Some(coast) = hull.systems.coast.take() {
                        hull.speed = coast.pedals();
                    }
                    turns = u32::from(!hull.engine_on);
                }
                let zone = hull.zone.clone();
                next.swap_floor(&zone, |next| next.board_followers(hull, &data));
            }
            Exit => {
                ensure!(aboard == Some(id) && !running, DriveRefusal::EngineRunning);
                if v.is_upper_deck() {
                    next.stand_up(&v)?;
                } else {
                    next.leave_with_passengers(&v)?;
                }
                report.warning = next.exit_water_warning(&v, next.player);
                next.on_player_trap();
                next.search_traps();
            }
            Release => {
                ensure!(
                    self.in_wave(crate::world::gates::VEH_ACCESS_SEATS),
                    "unknown action"
                );
                ensure!(aboard == Some(id) && !self.passenger_only(), "not driving");
                if running
                    || self.aloft(lead.as_ref().unwrap_or(&v), &data).is_some()
                    || !self.vehicle_ground(&self.map, &v, self.player)
                {
                    next.fleet.as_mut().expect("enabled").state.passenger_only = true;
                    let hull = lead.as_mut().unwrap_or(&mut v);
                    hull.systems.coast =
                        (hull.speed != 0).then(|| super::seats::Coast::new(hull.speed));
                } else {
                    ensure!(
                        v.mount_at(self.player)
                            .is_some_and(|mount| v.tread(&data, mount).is_some()),
                        "nowhere to stand here"
                    );
                    next.stand_up(&v)?;
                }
                turns = 0;
            }
            Start => {
                if self.ignition_enabled() {
                    return self.ignite(id, false);
                }
                let hull = lead.as_ref().unwrap_or(&v);
                let ready = (aboard == Some(id) && self.berth(&v, &data) == Some(self.player)
                    || remote)
                    && !running;
                let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
                if ready && self.drive_source(hull, &data, 2).is_none() {
                    ensure!(
                        !self.whole(hull).has_working_engine(&data, animal),
                        DriveRefusal::OutOfFuel
                    );
                }
                ensure!(
                    ready && self.drive_source(hull, &data, 2).is_some(),
                    DriveRefusal::EngineUnavailable
                );
                self.ensure_nobody_stands_in(hull)?;
                lead.as_mut().unwrap_or(&mut v).engine_on = true;
            }
            Stop => {
                ensure!(
                    (aboard == Some(id) || remote) && running,
                    DriveRefusal::EngineStopped
                );
                let hull = lead.as_mut().unwrap_or(&mut v);
                ensure!(
                    !self.aloft(hull, &data).is_some_and(|f| f.needs_rotors()),
                    DriveRefusal::RotorsAloft
                );
                hull.engine_on = false;
                if self.cruise_pedals(hull) {
                    hull.clear_cruise();
                }
                hull.stop_autopilot_if_active();
            }
            Brake => {
                ensure!(
                    (aboard == Some(id) || remote)
                        && (v.speed != 0
                            || self.cruise_pedal_target(id).is_some_and(|goal| goal != 0)),
                    DriveRefusal::Stationary
                );
                v.clear_cruise();
                if v.speed == 0 {
                    turns = 0;
                } else if remote {
                    let next_speed = v.speed.signum() * (v.speed.abs() - 2).max(0);
                    if next_speed == 0 {
                        v.speed = 0;
                        turns = 1;
                    } else {
                        let push = Push::RemoteBrake {
                            squares: next_speed.unsigned_abs(),
                        };
                        turns = next.drive(&mut v, &data, push, &mut report, route)?;
                    }
                } else {
                    turns = next.drive(&mut v, &data, Push::Brake, &mut report, route)?;
                }
            }
            Climb { up } => {
                ensure!(aboard == Some(id), "no driver");
                self.ensure_nobody_stands_in(&v)?;
                turns = next.change_altitude(&mut v, &data, up, &mut report, route)?;
            }
            DriverInput { steer, throttle } | Drive { steer, throttle } => {
                ensure!(
                    (aboard == Some(id) || remote) && v.engine_on,
                    DriveRefusal::EngineOff
                );
                self.ensure_nobody_stands_in(&v)?;
                let goal = match action {
                    DriverInput { .. } => self.cruise_pedal_target(id),
                    _ => None,
                };
                if let Some(goal) = goal {
                    ensure!(
                        (-1..=1).contains(&steer) && (-1..=1).contains(&throttle),
                        "invalid driver input"
                    );
                    let limit = self.cruise_limit(&v, &data);
                    ensure!(limit > 0, DriveRefusal::InsufficientWheels);
                    let target = (goal + throttle).clamp(-limit.min(2), limit);
                    if throttle != 0 {
                        v.aim_cruise(target, self.elapsed_moves / u64::from(MOVES_PER_TURN));
                    }
                    if throttle != 0 && steer == 0 {
                        turns = 0;
                    } else if steer != 0 || target != 0 || v.speed != 0 {
                        let speed = v.speed + (target - v.speed).signum();
                        let push = if remote {
                            Push::Autopilot { steer, speed }
                        } else {
                            Push::Cruise { steer, speed }
                        };
                        turns = next.drive(&mut v, &data, push, &mut report, route)?;
                        if report.collision || report.edge.is_some() || !v.engine_on {
                            v.clear_cruise();
                        }
                    }
                } else {
                    let push = if remote {
                        let limit = if self.vehicle_hazards_enabled() {
                            self.rolling_limit(&v, &data)
                        } else {
                            4
                        };
                        let speed = (v.speed + throttle).clamp(-limit.min(2), limit);
                        Push::Autopilot { steer, speed }
                    } else {
                        Push::Pedals { steer, throttle }
                    };
                    turns = next.drive(&mut v, &data, push, &mut report, route)?;
                }
            }
            ToggleCooling(kind) => {
                ensure!(!locked, "no key: hotwire the vehicle first");
                ensure!(
                    next.vehicle_refrigeration_enabled(),
                    "refrigeration disabled"
                );
                v.switch_cooling(
                    &data,
                    kind,
                    next.vehicle_network_charge_j(id).is_some_and(|j| j > 0),
                    next.tank_liquids_enabled(),
                )?;
            }
            ToggleCoolingAt(part) => {
                ensure!(!locked, "no key: hotwire the vehicle first");
                ensure!(
                    next.compartment_cooling_enabled(),
                    "individual cooling switches disabled"
                );
                v.switch_compartment(
                    &data,
                    part,
                    next.vehicle_network_charge_j(id).is_some_and(|j| j > 0),
                    next.tank_liquids_enabled(),
                )?;
            }
            Store(item) | StoreAt { item, .. } => {
                next.store_cargo(item)?;
                v.cargo.push(item);
                if next.vehicle_refrigeration_enabled() {
                    let part = if let StoreAt { part, .. } = action {
                        Some(part)
                    } else {
                        None
                    };
                    v.cargo_parts.push(next.cargo_destination(id, item, part)?);
                } else {
                    ensure!(
                        matches!(action, Store(_)),
                        "individual cargo compartments disabled"
                    );
                    let available = v
                        .working(&data)
                        .filter(|(_, d)| d.has_flag("CARGO"))
                        .fold(0_u64, |n, (_, d)| n.saturating_add(d.size_ml));
                    ensure!(
                        available > 0 && next.cargo_volume(&v).is_some_and(|n| n <= available),
                        "cargo space exhausted"
                    );
                }
            }
            Retrieve(item) => {
                let i = v
                    .cargo
                    .iter()
                    .position(|n| *n == item)
                    .context("item not in vehicle")?;
                next.retrieve_cargo(item)?;
                v.cargo.remove(i);
                if next.vehicle_refrigeration_enabled() {
                    v.cargo_parts.remove(i);
                }
            }
            Refuel { item, amount } => {
                ensure!(!running, "stop engine before refuelling");
                report.transferred = v.refill(&mut next, &data, item, amount)?;
            }
            Charge { item, amount } | Discharge { item, amount } => {
                report.transferred =
                    next.transfer_vehicle_power(id, item, amount, matches!(action, Charge { .. }))?;
                // Keep remote writes in next and carry the local delta
                // through the common vehicle commit below.
                v.battery_j = next.vehicle(id).expect("active vehicle").battery_j;
            }
            ToggleLights if next.in_wave(crate::world::gates::B_VEHICLE_PARTS) => {
                ensure!(!locked, "no key: hotwire the vehicle first");
                let powered = next.vehicle_network_charge_j(id).is_some_and(|j| j > 0);
                if v.has_decks() {
                    next.switch_deck_lamps(id, &data, powered)?;
                    v = next.vehicle(id).expect("checked").clone();
                } else {
                    v.switch_lamps(&data, powered)?;
                }
            }
            ToggleLights => {
                ensure!(!locked, "no key: hotwire the vehicle first");
                ensure!(
                    v.lights_on
                        || v.lamp_watts(&data) > 0
                            && next.vehicle_network_charge_j(id).is_some_and(|j| j > 0),
                    "lights unavailable"
                );
                v.lights_on = !v.lights_on;
            }
        }
        if let Some(lead) = lead.filter(|_| handles) {
            let base = lead.id;
            *next.vehicle_mut(base) = lead;
        }
        report.broken = next.commit_ride(v);
        if next.active_zone() != self.active_zone() {
            next.arrive_hordes();
        }
        if next.active_zone() == self.active_zone() && next.player != self.player {
            next.rider_scent(self.player);
        }
        next.leave_wheels(route.and_then(super::travel::Route::maps))?;
        let load = next.load();
        let elapsed = (turns * MOVES_PER_TURN).saturating_add(next.trap_delay());
        if action.drives() {
            let done_sec =
                (next.elapsed_moves.saturating_add(u64::from(elapsed))) / u64::from(MOVES_PER_TURN);
            next.vehicle_mut(id).note_driven_second(done_sec);
        }
        // Letting go and taking the wheel of a running vehicle take no time.
        if elapsed > 0 {
            next.advance_clock(Outcome::Waited, elapsed, elapsed, load);
        }
        report.elapsed = next.elapsed_moves - self.elapsed_moves;
        *self = next;
        Ok(report)
    }
    /// Put the copy of a driven or boarded vehicle back into the world, and
    /// return what broke.
    pub(super) fn commit_ride(&mut self, v: Vehicle) -> Vec<BrokenPart> {
        let id = v.id;
        if !v.is_upper_deck() {
            self.carry_decks(&v);
        }
        if self.is_aboard(id) && !v.is_upper_deck() {
            self.move_passengers(&v);
            if self.vehicle_hazards_enabled() {
                self.release_dead_riders();
            }
        }
        *self.vehicle_mut(id) = v;
        self.reconcile_vehicle_power();
        self.refresh_vehicle_sight();
        self.release_blows()
    }

    #[cfg(test)]
    pub(in crate::world) fn drive_autopilot_test(
        &mut self,
        id: u32,
        data: &VehicleCatalog,
        steer: i8,
        speed: i8,
    ) -> Result<VehicleReport> {
        let mut car = self.vehicle(id).context("unknown vehicle")?.clone();
        let mut report = VehicleReport::default();
        self.drive(
            &mut car,
            data,
            Push::Autopilot { steer, speed },
            &mut report,
            None,
        )?;
        *self.vehicle_mut(id) = car;
        Ok(report)
    }

    pub(super) fn drive(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        push: Push,
        report: &mut VehicleReport,
        route: Option<super::travel::Route<'_>>,
    ) -> Result<u32> {
        let (steer, throttle) = match push {
            Push::Pedals { steer, throttle } => (steer, throttle),
            Push::Cruise { steer, .. } | Push::Autopilot { steer, .. } => (steer, 0),
            Push::Brake | Push::Coast { .. } | Push::RemoteBrake { .. } => (0, 0),
        };
        // Who rides on an upper deck goes along with it, see `carry_decks`.
        let upstairs = self.is_aboard(v.id) && self.boarded_vehicle().map(|b| b.id) != Some(v.id);
        let unattended =
            upstairs || matches!(push, Push::Autopilot { .. } | Push::RemoteBrake { .. });
        let powered_move = matches!(
            push,
            Push::Pedals { .. } | Push::Cruise { .. } | Push::Autopilot { .. }
        );
        ensure!(
            (-1..=1).contains(&steer) && (-1..=1).contains(&throttle),
            "invalid driver input"
        );
        let hazards = self.vehicle_hazards_enabled();
        let watercraft =
            self.in_wave(crate::world::gates::VEH_WATERCRAFT) && self.is_watercraft_ready(v, data);
        let drone = unattended && v.is_remote() && v.has_drone_rotors(data);
        let wheels = if watercraft || !hazards {
            4
        } else {
            self.rolling_limit(v, data)
        };
        let craft = self.aircraft(v, data);
        let flying = craft.is_some() && self.adrift(v);
        // Wings need more speed than a road does, and carry no propeller
        // over the ground without wheels.
        let craft = craft.filter(|f| flying || wheels > 0 && f.frame.wing > 0.0);
        let limit = craft.map_or(wheels, |f| f.limits().0.max(i8::from(flying)));
        ensure!(limit > 0, DriveRefusal::InsufficientWheels);
        let speed = match push {
            // Service brakes remove two squares per turn, without driving
            // the motor. A fast vehicle still has a stopping distance.
            Push::Brake | Push::RemoteBrake { .. } => {
                // From the speed of an aircraft, BN brakes by a third.
                let slower = (v.speed.abs() / 3).clamp(2, 5);
                v.speed.signum() * (v.speed.abs() - slower).max(0)
            }
            Push::Pedals { throttle, .. } if craft.is_some() => {
                craft.map_or(0, |f| f.next_speed(throttle, flying))
            }
            Push::Cruise { speed, .. } | Push::Autopilot { speed, .. } if craft.is_some() => {
                let (forward, reverse) = craft.map_or((0, 0), |f| f.limits());
                speed.clamp(-reverse, forward)
            }
            Push::Pedals { .. } => (v.speed + throttle).clamp(-limit.min(2), limit),
            Push::Cruise { speed, .. } | Push::Autopilot { speed, .. } => {
                speed.clamp(-limit.min(2), limit)
            }
            Push::Coast { .. } => v.speed,
        };
        let speed = if matches!(push, Push::Coast { .. }) || unattended {
            speed
        } else {
            self.tow_limited_speed(v.id, v.speed, speed)?
        };
        ensure!(speed != 0 || v.speed != 0, DriveRefusal::NoMovement);
        let before = v.speed;
        v.speed = speed;
        if speed == 0 {
            return Ok(1);
        }
        ensure!(
            (hazards
                || drone
                || watercraft
                || flying
                || v.working(data).filter(|(_, d)| d.has_flag("WHEEL")).count() >= 2)
                && (unattended || self.berth(v, data) == Some(self.player)),
            DriveRefusal::CannotRoll
        );
        ensure!(
            steer == 0
                || drone
                || watercraft
                || flying
                || v.working(data).any(|(_, d)| d.has_flag("STEERABLE")),
            DriveRefusal::NoSteering
        );
        if !unattended {
            self.hold_crew(true);
        }
        // BN releases UNMOUNT_ON_MOVE parts before the first rotation
        // or step. A failed action discards both the drop and the drive.
        report.produced.extend(self.shed_vehicle_cables(v.id));
        let systems = self.systems();
        systems.depart(self, v, &mut Ride { data, report })?;
        let mut heading = FACINGS
            .iter()
            .position(|&dir| dir == v.facing)
            .expect("heading");
        let mut impact = None;
        let mut cost = 2;
        let mut candidate = v.clone();
        if steer != 0 {
            // BN `vehicle::turn` (`src/vehicle/vehicle_move.cpp:331`) flips
            // steering direction while reversing unless REVERSE_STEERING is set.
            let steer = if speed < 0 && self.in_wave(crate::world::gates::VEH_REVERSE_STEER) {
                -steer
            } else {
                steer
            };
            // Keep the original quarter-turn controls for local callers.
            for _ in 0..if route.is_some() { 1 } else { 2 } {
                heading = (heading + 8).wrapping_add_signed(isize::from(steer)) % 8;
                candidate.facing = FACINGS[heading];
                if self.in_wave(crate::world::gates::VEH_WATERCRAFT) && v.can_use_rails(data) {
                    ensure!(
                        super::propulsion::rail_turn_allowed(&self.map, &candidate, data),
                        "rails do not allow that turn"
                    );
                }
                impact = self.bump(v, &candidate, &mut cost);
                if impact.is_some() {
                    break;
                }
                let stop = self.sweep_wheels(&mut candidate, data, Sweep::Local(v))?;
                if self.wheel_hit().is_some() {
                    v.clone_from(&candidate);
                } else {
                    v.facing = candidate.facing;
                }
                systems.step(self, v, &mut Ride { data, report }, Step::Turn)?;
                candidate.clone_from(v);
                if stop {
                    break;
                }
            }
        }
        let direction = FACINGS[(heading + if speed < 0 { 4 } else { 0 }) % 8];
        let squares = match push {
            Push::Coast { squares } | Push::RemoteBrake { squares } => squares,
            _ => speed.unsigned_abs(),
        };
        for _ in 0..squares {
            if impact.is_some() || v.speed == 0 {
                break;
            }
            if self.crosses_edge(v, direction) {
                let direction = if flying {
                    self.straight_across(v, direction)
                } else {
                    direction
                };
                // The floors over the regions of the old campaign end there.
                let route = route.filter(|route| match route {
                    Route::Native(maps) if flying => self.open_air_beside(*maps, direction).is_ok(),
                    Route::Native(_) => true,
                    Route::Roads(_) => !flying,
                });
                if let Some(route) = route {
                    let crossed =
                        self.transfer_vehicle(v, data, direction, route, &mut cost, report)?;
                    report.moved += crossed;
                    if crossed > 0 {
                        systems.step(self, v, &mut Ride { data, report }, Step::Crossing)?;
                    }
                    if flying {
                        self.sweep_air();
                        if crossed > 0 && self.adrift(v) {
                            candidate.clone_from(v);
                            continue;
                        }
                    }
                } else {
                    if !flying {
                        v.speed = 0;
                    }
                    // Whatever is in the air circles there until it turns:
                    // the edge of the map must not bring a plane down.
                    report.edge = Some(direction);
                }
                break;
            }
            candidate.origin = v.origin.neighbor(direction).expect("inside map");
            impact = self.bump(v, &candidate, &mut cost);
            if impact.is_some() {
                break;
            }
            let stop = self.sweep_wheels(&mut candidate, data, Sweep::Local(v))?;
            if self.wheel_hit().is_some() {
                v.clone_from(&candidate);
            } else {
                v.origin = candidate.origin;
            }
            report.moved += 1;
            if !unattended {
                if let Some(at) = self.crew_square(v, data) {
                    self.tear_web(at);
                }
                self.tear_passenger_webs(v);
            }
            systems.step(self, v, &mut Ride { data, report }, Step::Square)?;
            candidate.clone_from(v);
            if stop {
                break;
            }
            if flying && wheels == 0 && !self.adrift(v) {
                break;
            }
            if self.in_wave(crate::world::gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS)
                && v.zone == self.active_zone()
            {
                if let Some(dest) = self.ramp_exit(v.origin) {
                    if unattended {
                        v.speed = 0;
                        break;
                    }
                    let maps = route.and_then(super::travel::Route::maps);
                    if self.transfer_vehicle_ramp(v, data, &dest, maps, &mut cost, report)? {
                        systems.step(self, v, &mut Ride { data, report }, Step::Crossing)?;
                        break;
                    }
                }
            }
        }
        if flying && wheels == 0 && impact.is_none() && !self.adrift(v) {
            // Skids stay where they touch a roof, also behind a border.
            v.speed = 0;
        }
        let turns = u32::from(report.moved)
            .div_ceil(u32::from(speed.unsigned_abs()))
            .max(1);
        if let (true, Some(craft)) = (powered_move, craft.filter(|_| flying || self.adrift(v))) {
            self.burn_aloft(v, data, craft.throttle(before, speed))?;
        } else if powered_move
            && (report.moved > 0 || impact.is_some() || self.wheel_hit().is_some())
        {
            let load = self.drive_load(v, before, speed);
            for _ in 0..turns {
                // A mine can destroy the engine or the fuel tank on the
                // paid move. Never roll back the detonation in that case.
                if !v.engine_on
                    && self.wheel_hit().is_some_and(|hit| hit.exploded)
                    && self.drive_source_at(v, data, cost, load).is_none()
                {
                    break;
                }
                let source = self
                    .drive_source_at(v, data, cost, load)
                    .context(DriveRefusal::OutOfFuel)?;
                self.burn_from(v, data, source)?;
            }
        }
        if matches!(push, Push::Brake) {
            super::noise::coast(self, v, data);
        }
        if !unattended && !self.wheel_hit().is_some_and(|hit| hit.exploded) {
            self.player = self.crew_square(v, data).context("driver seat lost")?;
        }
        let running = v.engine_on;
        if let Some(bump) = impact {
            let mut severity = u16::from(speed.unsigned_abs()).pow(2);
            let damage = severity.saturating_mul(10);
            let rotor =
                bump.deck.is_none() && craft.is_some() && self.rotor_strikes(v, data, bump.part);
            if bump.deck.is_some() {
                self.settle_drive(v, data)?;
                if !self.crash_deck(bump, data, damage) {
                    severity = 0;
                }
            } else if let Some(at) = bump.at {
                if let Some(index) = self.zombies.iter().position(|m| m.position == at) {
                    // Older games resolve the death around the place that
                    // the vehicle left.
                    if self.in_wave(1) {
                        self.settle_drive(v, data)?;
                    }
                    let by = crate::world::mood::Culprit::Character;
                    let hit = self.land_harm(index, by, |world| {
                        world.finish_strike(
                            index,
                            if rotor {
                                ROTOR_BLOW
                            } else {
                                u32::from(damage) * 2
                            },
                        )
                    });
                    ensure!(hit != Outcome::Blocked, "blocked collision loot");
                }
                if let Some(other) = self.vehicle_at(at).filter(|o| o.id != v.id) {
                    let mut other = other.clone();
                    let j = other
                        .parts
                        .iter()
                        .position(|p| other.position(p.offset) == Some(at))
                        .expect("occupied");
                    self.crash_vehicle(&mut other, data, j, damage);
                    let id = other.id;
                    *self.vehicle_mut(id) = other;
                }
            }
            if rotor {
                // BN: the blade alone takes the hit, and nobody is shaken.
                self.break_rotor(v, data, bump.part);
            } else if bump.deck.is_none()
                && craft.is_some()
                && speed.unsigned_abs() > 4
                && !unattended
            {
                self.crash_vehicle(v, data, bump.part, damage);
                self.crash_riders(v, data, speed);
            } else if !unattended || upstairs {
                let own = self.boarded_vehicle().filter(|_| upstairs).unwrap_or(v);
                let at = self.rider_square();
                let belt = self.helm_belt(data).unwrap_or_else(|| {
                    own.mount_at(at)
                        .is_some_and(|mount| own.belted(data, mount))
                });
                let seats = self
                    .fleet
                    .as_ref()
                    .expect("enabled")
                    .state
                    .passengers
                    .clone();
                for (id, offset) in seats {
                    let buckled = v
                        .working(data)
                        .any(|(part, d)| part.offset == offset && d.has_flag("SEATBELT"));
                    self.hurt_npc(id, if buckled { severity } else { severity * 2 });
                }
                self.crash_lowest(v, data, bump, damage);
                if severity > 0 {
                    self.receive_damage(
                        BodyPart::Torso,
                        if belt { severity } else { severity * 2 },
                        InjuryKind::Bash,
                    );
                }
            } else {
                self.crash_lowest(v, data, bump, damage);
            }
            // A crash does not stop an engine in BN, and here it would drop
            // whatever hangs on its rotors.
            v.engine_on |= flying && running && self.drive_source(v, data, 2).is_some();
            report.collision = true;
        } else if self
            .drive_source_at(
                v,
                data,
                2,
                if v.speed == 0 {
                    1000
                } else {
                    self.drive_load(v, v.speed, v.speed)
                },
            )
            .is_none()
        {
            v.engine_on = false;
            v.speed = 0;
        }
        systems.arrive(self, v, &mut Ride { data, report })?;
        if !unattended {
            self.hold_crew(false);
        }
        Ok(turns)
    }

    /// A drive moves a copy of the vehicle. Put that copy and its riders into
    /// the world before an event that asks what stands on a square.
    pub(super) fn settle_drive(&mut self, v: &Vehicle, data: &VehicleCatalog) -> Result<()> {
        self.carry_decks(v);
        if self.boarded_vehicle().map(|b| b.id) == Some(v.id) {
            self.player = self.crew_square(v, data).context("lost driver's seat")?;
        }
        if self.is_aboard(v.id) {
            self.move_passengers(v);
        }
        self.carry_stowaways(v);
        *self.vehicle_mut(v.id) = v.clone();
        self.refresh_vehicle_sight();
        Ok(())
    }

    /// Nobody can walk into a vehicle whose engine runs. Whoever stands in
    /// it must leave before it starts, else it would collide with him.
    pub(super) fn ensure_nobody_stands_in(&self, v: &Vehicle) -> Result<()> {
        let inside = |p: Point| v.occupies(p);
        ensure!(
            !self.in_wave(crate::world::gates::VEH_ACCESS_DOORS)
                || (self.monsters_meet_vehicles()
                    || !self.monsters_in(&v.zone).iter().any(|z| inside(z.position)))
                    && !self.npcs().any(|n| n.alive()
                        && n.zone == v.zone
                        && inside(n.position)
                        && !self.is_vehicle_passenger(n.id)),
            "someone is standing in the vehicle"
        );
        Ok(())
    }

    pub(super) fn square_taken(&self, v: &Vehicle, at: Point) -> bool {
        self.npc_at(at)
            .is_some_and(|n| !self.is_vehicle_passenger(n.id))
            || self
                .zombies
                .iter()
                .any(|z| z.position == at && !self.is_stowaway(z.spawn_index))
            || self.vehicle_at(at).is_some_and(|other| other.id != v.id)
    }

    fn dry_watercraft_squares(&self, v: &Vehicle) -> usize {
        let mut dry = std::collections::BTreeSet::new();
        for p in &v.parts {
            if let Some(at) = v.position(p.offset) {
                if !super::propulsion::is_swimmable(&self.map, at)
                    && !super::propulsion::is_deep_water(&self.map, at)
                {
                    dry.insert((at.x, at.y));
                }
            }
        }
        dry.len()
    }

    /// Allow a floating boat-only hull that partially overlaps dry shore to
    /// slide off squares it already occupies when moving toward more water.
    fn boat_unbeach_cost(&self, from: &Vehicle, to: &Vehicle, at: Point) -> Option<u16> {
        if !self.in_wave(crate::world::gates::VEH_BOAT_UNBEACH)
            || !self.in_wave(crate::world::gates::VEH_WATERCRAFT)
            || !from.occupies(at)
            || self.square_taken(to, at)
            || !super::road(&self.map, at)
        {
            return None;
        }
        let data = &self.fleet.as_ref()?.data;
        if !from.is_boat_only(data)
            || !self.is_watercraft_ready(from, data)
            || !self.is_watercraft_ready(to, data)
            || self.dry_watercraft_squares(to) >= self.dry_watercraft_squares(from)
        {
            return None;
        }
        Some(super::propulsion::WATER_MOVE_COST)
    }

    /// The move cost of a square on this map that nobody stands in, or `None`
    /// if the vehicle would hit something there.
    pub(super) fn open_square(&self, v: &Vehicle, at: Point) -> Option<u16> {
        self.rolling_cost(v, &self.map, at)
            .filter(|_| !self.square_taken(v, at))
    }
    pub(super) fn obstruction(
        &self,
        from: &Vehicle,
        to: &Vehicle,
        cost: &mut u16,
    ) -> Option<(usize, Option<Point>)> {
        for (index, part) in from.parts.iter().enumerate() {
            let Some(target) = to.position(part.offset) else {
                return Some((index, None));
            };
            let origin = from.position(part.offset).expect("registered mount");
            let mut previous = origin;
            for at in origin.line_to(target) {
                if previous.x != at.x && previous.y != at.y {
                    // A diagonal move sweeps the corners on both sides.
                    for side in [
                        Point {
                            x: previous.x,
                            y: at.y,
                        },
                        Point {
                            x: at.x,
                            y: previous.y,
                        },
                    ] {
                        if self.open_square(to, side).is_none()
                            && self.boat_unbeach_cost(from, to, side).is_none()
                        {
                            return Some((index, Some(side)));
                        }
                    }
                }
                previous = at;
                let square = self
                    .open_square(to, at)
                    .or_else(|| self.boat_unbeach_cost(from, to, at));
                let Some(square) = square else {
                    return Some((index, Some(at)));
                };
                *cost = (*cost).max(square);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, Calendar, Cell, Map, Survivor, Wave};

    /// What: a partially grounded boat-only hull may reverse off shore tiles
    /// it already occupies when moving strictly toward more water, cannot drive
    /// deeper onto dry shore, and keeps pre-gate (`0.234.0`) blocking behavior.
    /// Why: reversing a half-beached `pirate_ship` west crashed in place and
    /// shut off the sail engine (`#289`).
    /// How: build a `32x24` map with `t_water_dp` on `x <= 16` and `t_grass` on
    /// `x >= 17`, spawn `CG_patrol_boat` facing east at `(15, 12)` (`bow`
    /// extends 3 tiles onto grass), then test reverse (`throttle = -1`) and
    /// forward (`throttle = 1`) on `Wave::CURRENT` and `0.234.0`.
    #[test]
    fn half_grounded_boat_can_reverse_into_water_but_not_deeper_ashore() {
        let (data, _) = checkout();
        let make = |wave| {
            let cells: Vec<Cell<'static>> = (0..24)
                .flat_map(|_| {
                    (0..32).map(|x| Cell {
                        terrain: data
                            .terrain(if x <= 16 { "t_water_dp" } else { "t_grass" })
                            .unwrap(),
                        furniture: None,
                    })
                })
                .collect();
            let map = Map::from_cells(data, 32, 24, cells);
            let mut w = World::new(map, Point { x: 4, y: 4 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
                .unwrap();
            w.spawn_vehicle(
                "CG_patrol_boat",
                Point { x: 15, y: 12 },
                Direction::East,
                100,
            )
            .unwrap();
            w.player = Point { x: 15, y: 12 };
            w.vehicle_action(1, VehicleAction::Board).unwrap();
            w.vehicle_action(1, VehicleAction::Start).unwrap();
            w
        };

        let mut fwd = make(Wave::CURRENT);
        assert!(fwd.dry_watercraft_squares(fwd.vehicle(1).unwrap()) >= 2);
        let crash = fwd
            .vehicle_action(
                1,
                VehicleAction::Drive {
                    steer: 0,
                    throttle: 1,
                },
            )
            .unwrap();
        assert!(crash.collision);
        assert_eq!(fwd.vehicle(1).unwrap().origin, Point { x: 15, y: 12 });

        let mut rev = make(Wave::CURRENT);
        let before_dry = rev.dry_watercraft_squares(rev.vehicle(1).unwrap());
        let ok = rev
            .vehicle_action(
                1,
                VehicleAction::Drive {
                    steer: 0,
                    throttle: -1,
                },
            )
            .unwrap();
        assert!(!ok.collision);
        assert_eq!(ok.moved, 1);
        assert_eq!(rev.vehicle(1).unwrap().origin, Point { x: 14, y: 12 });
        assert!(rev.dry_watercraft_squares(rev.vehicle(1).unwrap()) < before_dry);

        let mut old = make(Wave::of_release("0.234.0").unwrap());
        let blocked = old
            .vehicle_action(
                1,
                VehicleAction::Drive {
                    steer: 0,
                    throttle: -1,
                },
            )
            .unwrap();
        assert!(blocked.collision);
        assert_eq!(blocked.moved, 0);
    }
}
