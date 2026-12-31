//! Going up and down at the controls, and going on through the air, after BN
//! `check_heli_ascend`, `check_heli_descend`, `pldrive` and `thrust`.
use super::super::{
    drive::{Push, VehicleReport},
    noise,
    power::Source,
    systems::{Ride, Step},
    travel::Route,
    Vehicle, VehicleCatalog, World,
};
use super::Flight;
use crate::{
    overmap::Vertical, world::settlement::construction::aloft::FloorSource, Cell, Direction, Map,
    MapLibrary, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::fmt;

/// Why an aircraft does not leave its floor. The client words it as BN does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClimbRefusal {
    /// Nothing on it can fly.
    NoLift,
    /// It is too heavy, too slow or its engine is off.
    Weak,
    Landed,
    /// Something is in the way below.
    Obstacle,
    /// It stands on a ramp.
    Slope,
    /// No aircraft goes higher.
    Limit,
    /// The way up is blocked over the driver, or over another side of the
    /// vehicle as the driver sees it.
    Blocked {
        by: Blocker,
        side: Option<Direction>,
    },
    /// Nobody flies with a vehicle on a tow line.
    Towing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Blocker {
    Ceiling,
    /// Id of the terrain or furniture.
    Place(String),
    Vehicle(u32),
    /// Id of a kind of monster.
    Monster(String),
    Person(String),
}

impl fmt::Display for ClimbRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot change the altitude: {self:?}")
    }
}

impl std::error::Error for ClimbRefusal {}

fn step(up: bool) -> Vertical {
    if up {
        Vertical::Up
    } else {
        Vertical::Down
    }
}

fn source(route: Option<Route<'_>>) -> FloorSource<'_> {
    match route {
        Some(Route::Roads(roads)) => roads.floors(),
        Some(Route::Native(Some(maps))) => FloorSource::Maps(maps),
        Some(Route::Native(None)) | None => FloorSource::Bare,
    }
}

/// The direction in which a square lies, as BN `direction_from`.
fn toward(from: Point, to: Point) -> Option<Direction> {
    use std::cmp::Ordering::{Equal, Greater, Less};
    use Direction::*;
    Some(match (to.x.cmp(&from.x), to.y.cmp(&from.y)) {
        (Equal, Equal) => return None,
        (Equal, Less) => North,
        (Greater, Less) => NorthEast,
        (Greater, Equal) => East,
        (Greater, Greater) => SouthEast,
        (Equal, Greater) => South,
        (Less, Greater) => SouthWest,
        (Less, Equal) => West,
        (Less, Less) => NorthWest,
    })
}

fn flagged(cell: Cell<'_>, flag: &str) -> bool {
    cell.terrain.has_flag(flag) || cell.furniture.is_some_and(|f| f.flags.contains(flag))
}

impl Vehicle {
    /// The squares under the vehicle, each once, without the mounts of parts
    /// that pass whatever is on the given side.
    fn footprint(&self, data: &VehicleCatalog, passes: &str) -> Vec<Point> {
        let mut squares: Vec<_> = self
            .parts
            .iter()
            .filter(|p| data.part_def(p).location == "structure")
            .filter(|p| {
                !self
                    .parts
                    .iter()
                    .any(|q| q.offset == p.offset && data.part_def(q).has_flag(passes))
            })
            .filter_map(|p| self.position(p.offset))
            .collect();
        squares.sort_unstable_by_key(|p| (p.y, p.x));
        squares.dedup();
        squares
    }

    /// Take the energy of electric engines for one second at `load`
    /// thousandths of full throttle.
    fn drain_battery(&mut self, data: &VehicleCatalog, load: u32) {
        let joules = noise::electric_watts(self, data).saturating_mul(u64::from(load)) / 1000;
        self.battery_j = self.battery_j.saturating_sub(joules);
    }
}

impl World<'_> {
    /// Whether a floor or something on the floor below carries a vehicle on
    /// this square (BN `has_floor_or_support`).
    pub(super) fn holds_up(&self, map: &Map<'_>, below: Option<&str>, p: Point) -> bool {
        map.at(p).map_or(true, |c| map.supported(c))
            || below.is_some_and(|id| {
                let ter_support = self.in_wave(crate::world::gates::VEH_FLIGHT_TERRAIN_SUPPORT);
                let solid = |m: &Map<'_>| {
                    m.at(p).is_some_and(|c| {
                        if ter_support {
                            c.terrain.cost <= 0
                        } else {
                            c.move_cost().is_none()
                        }
                    })
                };
                self.zone_map(id).is_some_and(solid) || self.vehicle_in_zone(id, p).is_some()
            })
    }

    /// Whether nothing at all carries the vehicle: it flies or it falls.
    pub(in crate::world::vehicles) fn adrift(&self, v: &Vehicle) -> bool {
        let Some(map) = self.zone_map(&v.zone).filter(|m| m.elevation() != 0) else {
            return false;
        };
        let below = self.floor_id(&v.zone, Vertical::Down);
        v.folded_item.is_none()
            && v.systems.racked.is_none()
            && v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .all(|p| !self.holds_up(map, below.as_deref(), p))
    }

    /// The aircraft in the air that `v` is.
    pub(in crate::world::vehicles) fn aloft(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> Option<Flight> {
        self.aircraft(v, data).filter(|_| self.adrift(v))
    }

    /// Why the driver of this vehicle cannot go up or down now. A floor that
    /// only the map generator knows counts as free until somebody climbs.
    pub fn climb_refusal(&self, id: u32, up: bool) -> Option<ClimbRefusal> {
        let v = self.vehicle(id)?;
        let data = &self.fleet.as_ref()?.data;
        self.check_climb(v, data, up).err()
    }

    pub(super) fn check_climb(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        up: bool,
    ) -> Result<(), ClimbRefusal> {
        let flight = self.aircraft(v, data).ok_or(ClimbRefusal::NoLift)?;
        if self.towed_by_vehicle(v.id).is_some()
            || self.vehicle_tows().iter().any(|t| t.towed == v.id)
        {
            return Err(ClimbRefusal::Towing);
        }
        let map = self.zone_map(&v.zone).ok_or(ClimbRefusal::Limit)?;
        if up {
            if !flight.flies_at(v.speed) {
                return Err(ClimbRefusal::Weak);
            }
            self.check_ascent(v, data, map)
        } else {
            self.check_descent(v, data, map)
        }
    }

    fn check_ascent(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        map: &Map<'_>,
    ) -> Result<(), ClimbRefusal> {
        let squares = v.footprint(data, "NOCOLLIDEABOVE");
        let ramp = |p: Point| {
            map.at(p).is_some_and(|c| {
                ["RAMP", "RAMP_UP", "RAMP_DOWN"]
                    .iter()
                    .any(|flag| flagged(c, flag))
            })
        };
        if !self.adrift(v) && squares.iter().any(|&p| ramp(p)) {
            return Err(ClimbRefusal::Slope);
        }
        let above = self
            .floor_id(&v.zone, Vertical::Up)
            .ok_or(ClimbRefusal::Limit)?;
        for p in squares {
            let Some(cell) = self.floor_square(&v.zone, Vertical::Up, p) else {
                continue;
            };
            let by = if !cell.terrain.has_flag("NO_FLOOR") {
                Some(Blocker::Ceiling)
            } else if cell.move_cost().is_none() {
                let place = cell
                    .furniture
                    .filter(|_| cell.terrain.cost > 0)
                    .map_or(&cell.terrain.id, |f| &f.id);
                Some(Blocker::Place(place.clone()))
            } else {
                self.vehicle_in_zone(&above, p)
                    .filter(|o| {
                        !o.parts.iter().any(|q| {
                            o.position(q.offset) == Some(p)
                                && data.part_def(q).has_flag("NOCOLLIDEBELOW")
                        })
                    })
                    .map(|o| Blocker::Vehicle(o.id))
                    .or_else(|| self.body_on(&above, p))
            };
            if let Some(by) = by {
                let side = toward(self.player, p);
                return Err(ClimbRefusal::Blocked { by, side });
            }
        }
        Ok(())
    }

    fn check_descent(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        map: &Map<'_>,
    ) -> Result<(), ClimbRefusal> {
        let squares = v.footprint(data, "NOCOLLIDEBELOW");
        if squares
            .iter()
            .any(|&p| map.at(p).map_or(true, |c| map.supported(c)))
        {
            return Err(ClimbRefusal::Landed);
        }
        let below = self
            .floor_id(&v.zone, Vertical::Down)
            .ok_or(ClimbRefusal::Landed)?;
        let floats = v.can_float(data, self.propulsion_mass_kg(v, data));
        let free = |p: Point| {
            self.floor_square(&v.zone, Vertical::Down, p)
                .map_or(true, |c| {
                    c.move_cost().is_some()
                        && !flagged(c, "RAMP_DOWN")
                        // BN lets a hull that leaks sink there.
                        && (floats || !c.terrain.has_flag("DEEP_WATER"))
                })
                && self.vehicle_in_zone(&below, p).is_none()
                && self.body_on(&below, p).is_none()
        };
        if squares.into_iter().all(free) {
            Ok(())
        } else {
            Err(ClimbRefusal::Obstacle)
        }
    }

    /// How many monsters and residents of the active floor are on the squares
    /// of a vehicle.
    fn bodies_in(&self, v: &Vehicle) -> usize {
        let monsters = self
            .zombies
            .iter()
            .filter(|m| m.hp > 0 && v.occupies(m.position));
        let people = self
            .npcs()
            .filter(|n| n.alive() && n.zone == v.zone && v.occupies(n.position));
        monsters.count() + people.count()
    }

    /// A monster or a resident on a square of another floor.
    fn body_on(&self, zone: &str, p: Point) -> Option<Blocker> {
        let monsters = self.zones.parked.get(zone).map(|z| &z.monsters);
        monsters
            .into_iter()
            .flatten()
            .find(|m| m.position == p && m.hp > 0)
            .map(|m| Blocker::Monster(m.kind.id().to_owned()))
            .or_else(|| {
                self.npc_in_zone(zone, p)
                    .map(|n| Blocker::Person(n.name.clone()))
            })
    }

    /// One floor up or down, and then on at the speed that it has.
    pub(in crate::world::vehicles) fn change_altitude(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        up: bool,
        report: &mut VehicleReport,
        route: Option<Route<'_>>,
    ) -> Result<u32> {
        self.check_climb(v, data, up)?;
        let next = self.ensure_floor(&v.zone, step(up), source(route))?;
        // Now also what only the generator knew.
        self.check_climb(v, data, up)?;
        let load = self
            .aircraft(v, data)
            .map_or(0, |flight| flight.cruise_load(up));
        let aboard = self.bodies_in(v);
        self.fly_to_floor(v, data, &next, report)?;
        if !up && self.bodies_in(v) > aboard {
            // The floor below has caught up, and somebody walked there.
            return Err(ClimbRefusal::Obstacle.into());
        }
        self.sweep_air();
        self.burn_aloft(v, data, load)?;
        self.systems()
            .step(self, v, &mut Ride { data, report }, Step::Crossing)?;
        if v.speed == 0 {
            return Ok(1);
        }
        if self.aloft(v, data).is_none() && v.rolling_limit(data, self.map.catalog()) == 0 {
            // Skids do not roll.
            v.speed = 0;
            return Ok(1);
        }
        let level = Push::Pedals {
            steer: 0,
            throttle: 0,
        };
        self.drive(v, data, level, report, route)
    }

    /// Move the vehicle to the floor `dest` over or under it, at the same
    /// squares, with whatever is on it. The caller has looked for obstacles.
    pub(super) fn fly_to_floor(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        dest: &str,
        report: &mut VehicleReport,
    ) -> Result<()> {
        ensure!(
            self.active_explosives().is_empty(),
            "active explosive aboard"
        );
        let old = v.zone.clone();
        // A pet or a zombie on board comes along.
        let riders: Vec<_> = self
            .zombies
            .iter()
            .filter(|m| v.occupies(m.position))
            .map(|m| (m.spawn_index, m.position))
            .filter(|(slot, _)| !v.parts.iter().any(|p| p.systems.harness == Some(*slot)))
            .collect();
        // So does everybody who stands between the seats.
        let standing: Vec<_> = self
            .npcs()
            .filter(|n| n.alive() && n.zone == old && v.occupies(n.position))
            .map(|n| n.id)
            .collect();
        for id in standing {
            self.npc_mut(id).zone = dest.to_owned();
        }
        report.produced.extend(self.shed_vehicle_cables(v.id));
        let mut next = v.clone();
        next.zone = dest.to_owned();
        if self.boarded_vehicle().map(|b| b.id) == Some(v.id) {
            self.board_floor(v, data, (next, None), report)?;
            for (slot, at) in riders {
                self.bring_monster_here(&old, slot, at);
            }
        } else {
            *self.vehicle_mut(v.id) = next.clone();
            self.move_racked_with(v.id, dest, next.origin);
            for (slot, at) in riders {
                self.send_monster(slot, dest, at);
            }
            *v = next;
        }
        Ok(())
    }

    /// Burn what one second in the air takes, at `load` thousandths of full
    /// throttle. A skilled driver spares some of it.
    pub(in crate::world::vehicles) fn burn_aloft(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        load: u32,
    ) -> Result<()> {
        if !v.engine_on || load == 0 {
            return Ok(());
        }
        if let Some(legs @ (Source::Pedals | Source::Animal | Source::Wind)) = v.source_with_flags(
            data,
            2,
            self.in_wave(crate::world::gates::VEH_WIND_ENGINE),
            self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE),
        ) {
            return v.run_engine(self, data, legs);
        }
        let load = noise::skilled(load.min(1000), self.skill("driving"));
        let second = self.elapsed_moves / u64::from(MOVES_PER_TURN) + 1;
        v.idle_fuel(data, load, second);
        v.drain_battery(data, load);
        noise::coast(self, v, data);
        Ok(())
    }

    /// What a rotorcraft that hangs in the air spends in one second, and
    /// whether it does at all.
    pub(in crate::world::vehicles) fn hover_second(
        &mut self,
        id: u32,
        data: &VehicleCatalog,
        idle: u32,
    ) -> u32 {
        let load = self
            .vehicle(id)
            .and_then(|v| self.aloft(v, data))
            .map_or(0, |flight| flight.hover_load());
        if load == 0 {
            return idle;
        }
        let load = load.max(idle);
        self.vehicle_mut(id).drain_battery(data, load);
        load
    }

    /// The side by which a vehicle that flies diagonally leaves the map.
    pub(in crate::world::vehicles) fn straight_across(
        &self,
        v: &Vehicle,
        direction: Direction,
    ) -> Direction {
        use Direction::*;
        let parts = match direction {
            NorthEast => [North, East],
            NorthWest => [North, West],
            SouthEast => [South, East],
            SouthWest => [South, West],
            _ => return direction,
        };
        parts
            .into_iter()
            .find(|&side| self.crosses_edge(v, side))
            .unwrap_or(direction)
    }

    /// The area beside the active one at the same height in a BN world. The
    /// ground there is drawn as on a visit, and the air over it is made.
    /// Staged atomically so a failure leaves no partial floors behind.
    pub(in crate::world::vehicles) fn open_air_beside(
        &mut self,
        maps: Option<&MapLibrary>,
        direction: Direction,
    ) -> Result<()> {
        let height = self.map.elevation();
        let floors = maps.map_or(FloorSource::Bare, FloorSource::Maps);
        let mut next = self.clone();
        let mut zone = next
            .ground_beside(maps, direction)?
            .context("nothing is known of the ground there")?;
        for _ in 0..height {
            zone = next.ensure_floor(&zone, Vertical::Up, floors)?;
        }
        *self = next;
        Ok(())
    }
}
