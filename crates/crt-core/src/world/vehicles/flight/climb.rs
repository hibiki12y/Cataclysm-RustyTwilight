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

    /// Whether nothing at all carries any part of the vehicle, so it can drop
    /// straight through to the floor below without clipping into a roof, solid
    /// terrain, or lower vehicle.
    pub(super) fn can_fall(&self, v: &Vehicle) -> bool {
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

    /// Whether the vehicle is airborne rather than resting on a supporting
    /// floor. Under `VEH_FLIGHT_ROOF_SUPPORT`, every part must sit on a
    /// supported floor to count as landed so grazing a roof edge keeps the
    /// craft airborne.
    pub(in crate::world::vehicles) fn adrift(&self, v: &Vehicle) -> bool {
        let Some(map) = self.zone_map(&v.zone).filter(|m| m.elevation() != 0) else {
            return false;
        };
        if v.folded_item.is_some() || v.systems.racked.is_some() {
            return false;
        }
        if self.in_wave(crate::world::gates::VEH_FLIGHT_ROOF_SUPPORT) {
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .any(|p| !map.at(p).map_or(true, |c| map.supported(c)))
        } else {
            let below = self.floor_id(&v.zone, Vertical::Down);
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .all(|p| !self.holds_up(map, below.as_deref(), p))
        }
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
            return Err(
                if self.in_wave(crate::world::gates::VEH_FLIGHT_ROOF_SUPPORT) && self.adrift(v) {
                    ClimbRefusal::Obstacle
                } else {
                    ClimbRefusal::Landed
                },
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout,
        vehicles::{DriveRefusal, VehicleAction::*},
        Action, Calendar, Cell, Map, Point, Survivor, Wave,
    };

    fn test_world(wave: Wave) -> World<'static> {
        let data = &checkout().0;
        let pavement = Cell {
            terrain: data.terrain("t_pavement").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 60, 60, vec![pavement; 60 * 60]),
            Point { x: 1, y: 1 },
        )
        .unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_wave(wave).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.enable_traps(42).unwrap();
        w.enable_vehicle_hazards(42).unwrap();
        w
    }

    fn reload_check(initial: &World<'static>, world: &World<'static>) -> Result<World<'static>> {
        let text = serde_json::to_string(&world.snapshot()?)?;
        let mut fresh = initial.clone();
        fresh.restore_snapshot(&serde_json::from_str(&text)?, |_| unreachable!())?;
        assert_eq!(serde_json::to_string(&fresh.snapshot()?)?, text);
        Ok(fresh)
    }

    fn board_helicopter(
        initial: &World<'static>,
        origin: Point,
        facing: Direction,
    ) -> Result<World<'static>> {
        let mut w = initial.clone();
        let id = w.spawn_vehicle("2seater2", origin, facing, 100)?;
        let near = (0..60).flat_map(|y| (0..60).map(move |x| Point { x, y }));
        let mut w = near
            .filter(|&p| w.vehicle_at(p).is_none())
            .find_map(|p| {
                let mut cand = w.clone();
                cand.player = p;
                cand.vehicle_action(id, Board).ok().map(|_| cand)
            })
            .context("no way into 2seater2")?;
        w.vehicle_action(id, Start)?;
        Ok(w)
    }

    /// What: grazing a z=2 roof with a few nose/side tiles keeps the
    /// helicopter airborne instead of silently landing over `t_open_air`,
    /// while flying squarely onto a wide roof lands cleanly with valid saves.
    /// Why: reproduces `#652`, where touching one `t_flat_roof` tile flipped
    /// `adrift` to `false`, zeroed speed over open air, and let Stop+Release
    /// produce an unloadable `vehicle overlaps player` save.
    /// How: fly `2seater2` east at `z=2` past a side-grazing `t_flat_roof`
    /// strip and onto a wide `t_flat_roof`, checking flight state, refusals,
    /// and snapshot reload at every step.
    #[test]
    fn grazing_z2_roof_does_not_land_over_open_air_or_corrupt_save() -> Result<()> {
        let data = &checkout().0;
        let roof = Cell {
            terrain: data.terrain("t_flat_roof").context("roof")?,
            furniture: None,
        };

        // Part 1: side/nose graze where pilot seat stays over t_open_air.
        let initial = test_world(Wave::CURRENT);
        let mut w = board_helicopter(&initial, Point { x: 20, y: 30 }, Direction::East)?;
        w.vehicle_action(1, Climb { up: true })?;
        w.vehicle_action(1, Climb { up: true })?;
        assert_eq!(w.map().elevation(), 2);
        let z2 = w.active_zone().to_owned();
        for x in 24..34 {
            for y in 24..30 {
                w.edit_floor(&z2, Point { x, y }, roof)?;
            }
        }
        w.invalidate_visibility();
        w.refresh_senses();
        // Accelerate east so nose/north strip (y=29) overlaps the roof while
        // pilot seat (y=30) and bulk remain over t_open_air.
        for _ in 0..3 {
            w.vehicle_action(
                1,
                Drive {
                    steer: 0,
                    throttle: 1,
                },
            )?;
            let v = w.vehicle(1).context("heli")?;
            assert!(
                w.flight_report(1).context("flight")?.flying,
                "grazing roof at origin {:?} must stay airborne",
                v.origin
            );
            assert!(
                v.speed > 0,
                "grazing roof at origin {:?} must not silently drop speed to 0",
                v.origin
            );
            w = reload_check(&initial, &w)?;
        }
        // Now brake while straddling the roof edge (y=29 on roof, y=30 on air).
        while w.vehicle(1).context("heli")?.speed != 0 {
            w.vehicle_action(1, Brake)?;
        }
        let v = w.vehicle(1).context("heli")?;
        assert!(
            v.parts
                .iter()
                .filter_map(|p| v.position(p.offset))
                .any(|p| w.map().at(p).is_some_and(|c| c.terrain.id == "t_flat_roof")),
            "expected vehicle to straddle roof at {:?}",
            v.origin
        );
        assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_open_air");
        assert!(w.flight_report(1).context("flight")?.flying);
        assert_eq!(
            w.vehicle_action(1, Stop)
                .unwrap_err()
                .downcast::<DriveRefusal>()
                .ok(),
            Some(DriveRefusal::RotorsAloft),
            "must refuse stopping rotors while hanging over open air"
        );
        w.vehicle_action(1, Release)?;
        assert!(
            w.boarded_vehicle().is_some() && w.passenger_only(),
            "releasing controls over open air must keep pilot aboard"
        );
        reload_check(&initial, &w)?;

        // Part 2: flying straight onto a wide z=2 roof lands only once fully supported.
        let initial2 = test_world(Wave::CURRENT);
        let mut w2 = board_helicopter(&initial2, Point { x: 18, y: 30 }, Direction::East)?;
        w2.vehicle_action(1, Climb { up: true })?;
        w2.vehicle_action(1, Climb { up: true })?;
        let z2 = w2.active_zone().to_owned();
        for x in 26..48 {
            for y in 25..36 {
                w2.edit_floor(&z2, Point { x, y }, roof)?;
            }
        }
        w2.invalidate_visibility();
        w2.refresh_senses();
        let mut landed = false;
        for _ in 0..20 {
            w2.vehicle_action(
                1,
                Drive {
                    steer: 0,
                    throttle: 1,
                },
            )?;
            let v = w2.vehicle(1).context("heli")?;
            if !w2.flight_report(1).context("flight")?.flying {
                // Must only land once the entire helicopter (including pilot seat) is on roof.
                assert_eq!(v.speed, 0);
                assert_eq!(w2.map().at(w2.player()).unwrap().terrain.id, "t_flat_roof");
                assert!(v
                    .parts
                    .iter()
                    .filter_map(|p| v.position(p.offset))
                    .all(|p| w2
                        .map()
                        .at(p)
                        .is_some_and(|c| c.terrain.id == "t_flat_roof")));
                assert_eq!(w2.climb_refusal(1, false), Some(ClimbRefusal::Landed));
                landed = true;
                break;
            }
            w2 = reload_check(&initial2, &w2)?;
        }
        assert!(landed, "helicopter should land once fully on wide roof");
        w2.vehicle_action(1, Stop)?;
        w2.vehicle_action(1, Release)?;
        assert!(w2.boarded_vehicle().is_none());
        reload_check(&initial2, &w2)?;
        Ok(())
    }

    /// What: descending onto a roof edge keeps the helicopter airborne, refuses
    /// further descent with `Obstacle`, and losing fuel over that roof edge
    /// does not drop the craft through the roof into walls below or corrupt saves.
    /// Why: ensures `adrift` and `plummet` stay safe when a craft straddles a
    /// roof above building walls.
    /// How: place `t_wall` on `z=0` under a `z=1` `t_flat_roof` edge, descend
    /// `2seater2` from `z=2` to `z=1` straddling the edge, empty fuel, wait,
    /// release controls, and reload.
    #[test]
    fn roof_edge_descent_and_fuel_loss_stay_safe_and_loadable() -> Result<()> {
        let data = &checkout().0;
        let roof = Cell {
            terrain: data.terrain("t_flat_roof").context("roof")?,
            furniture: None,
        };
        let wall = Cell {
            terrain: data.terrain("t_wall").context("wall")?,
            furniture: None,
        };
        let mut initial = test_world(Wave::CURRENT);
        let z0 = initial.active_zone().to_owned();
        for x in 21..30 {
            for y in 27..34 {
                initial.edit_floor(&z0, Point { x, y }, wall)?;
            }
        }
        initial.invalidate_visibility();
        initial.refresh_senses();
        // Spawn east-facing 2seater2 at (12, 30) clear of the wall, climb to z=2,
        // move east so nose (x=21) is over the z=1 roof while origin (x=20) is over open air.
        let mut w = board_helicopter(&initial, Point { x: 12, y: 30 }, Direction::East)?;
        w.vehicle_action(1, Climb { up: true })?;
        let z1 = w.active_zone().to_owned();
        for x in 21..30 {
            for y in 27..34 {
                w.edit_floor(&z1, Point { x, y }, roof)?;
            }
        }
        w.invalidate_visibility();
        w.refresh_senses();
        w.vehicle_action(1, Climb { up: true })?;
        // Fly east until origin.x == 20.
        while w.vehicle(1).context("heli")?.origin.x < 20 {
            let gap = 20 - w.vehicle(1).context("heli")?.origin.x;
            let throttle = if gap > 2 {
                1
            } else if w.vehicle(1).context("heli")?.speed > 1 {
                -1
            } else {
                0
            };
            w.vehicle_action(1, Drive { steer: 0, throttle })?;
        }
        while w.vehicle(1).context("heli")?.speed != 0 {
            w.vehicle_action(1, Brake)?;
        }
        w.vehicle_mut(1).origin = Point { x: 20, y: 30 };
        w.player = Point { x: 20, y: 30 };
        w.refresh_vehicle_sight();

        w.vehicle_action(1, Climb { up: false })?;
        assert_eq!(w.map().elevation(), 1);
        assert!(w.flight_report(1).context("flight")?.flying);
        assert_eq!(w.climb_refusal(1, false), Some(ClimbRefusal::Obstacle));
        assert_eq!(
            w.vehicle_action(1, Stop)
                .unwrap_err()
                .downcast::<DriveRefusal>()
                .ok(),
            Some(DriveRefusal::RotorsAloft)
        );
        w = reload_check(&initial, &w)?;

        // Empty tanks while straddling the roof edge above z=0 walls.
        for part in &mut w.vehicle_mut(1).parts {
            part.charges = 0;
            part.liquid = None;
            part.fuel = None;
        }
        w.advance_wait(100)?;
        w.advance_wait(100)?;
        // Must not phase through the roof into z=0 walls.
        assert_eq!(w.map().elevation(), 1);
        assert!(!w.vehicle(1).context("heli")?.engine_on);
        w.vehicle_action(1, Release)?;
        assert!(w.boarded_vehicle().is_some() && w.passenger_only());
        reload_check(&initial, &w)?;
        Ok(())
    }

    /// What: `Release`, `stand_up`, and `leave_seat` never leave an unboarded
    /// player or NPC passenger on `t_open_air`, even on pre-gate waves or when
    /// a parked vehicle overhangs a roof edge.
    /// Why: `save.rs` rejects any unboarded occupant on a tile without
    /// `vehicle_foothold` (`vehicle overlaps player` / `invalid or obstructed mount`).
    /// How: park a helicopter on a `z=1` roof edge with engine off, verify
    /// `Release` over `t_open_air` keeps the player boarded as a rider, opening
    /// an adjacent roof door keeps them boarded, stepping onto `t_flat_roof`
    /// unboards cleanly, and `stand_up` relocates an overhanging NPC passenger.
    #[test]
    fn release_and_stand_up_never_leave_unboarded_occupants_on_open_air() -> Result<()> {
        let data = &checkout().0;
        let roof = Cell {
            terrain: data.terrain("t_flat_roof").context("roof")?,
            furniture: None,
        };
        let closed_door = Cell {
            terrain: data.terrain("t_door_c").context("door")?,
            furniture: None,
        };
        // Use an older wave (0.284.0) where partial roof overlap still marks
        // `!adrift`, proving the Release/stand_up guard protects old waves too.
        let mut initial = test_world(Wave::of_release("0.284.0").context("0.284.0")?);
        let comm = crate::community::CommunityCatalog::from_json(
            &serde_json::json!([
                {"type":"npc_class","id":"pal","name":"pal","job_description":"test"},
                {"type":"faction","id":"your_followers","name":"followers","likes_u":0,"respects_u":0,"trusts_u":0,"known_by_u":true,"size":10,"power":10,"food_supply":{"rations":0},"wealth":0,"currency":"USD"},
                {"type":"npc","id":"pal","name_suffix":"pal","class":"pal","faction":"your_followers"}
            ])
            .to_string(),
        )?;
        initial.enable_community(&comm)?;
        let mut w = board_helicopter(&initial, Point { x: 20, y: 30 }, Direction::East)?;
        w.vehicle_action(1, Climb { up: true })?;
        let z1 = w.active_zone().to_owned();
        // Roof only under nose (x=21) and north of pilot (20, 29); pilot seat
        // (20, 30) and co-pilot seat (20, 31) stay over t_open_air.
        for x in 21..26 {
            for y in 27..35 {
                w.edit_floor(&z1, Point { x, y }, roof)?;
            }
        }
        w.edit_floor(&z1, Point { x: 20, y: 28 }, closed_door)?;
        w.edit_floor(&z1, Point { x: 19, y: 28 }, roof)?;
        w.invalidate_visibility();
        w.refresh_senses();
        w.vehicle_action(1, Stop)?;
        assert!(!w.vehicle(1).context("heli")?.engine_on);
        assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_open_air");

        // Release must keep pilot boarded as a rider over t_open_air.
        w.vehicle_action(1, Release)?;
        assert!(w.boarded_vehicle().is_some() && w.passenger_only());
        reload_check(&initial, &w)?;

        // Case 2: pilot on roof tile, follower passenger on overhanging t_open_air seat.
        let mut w2 = board_helicopter(&initial, Point { x: 20, y: 30 }, Direction::East)?;
        w2.vehicle_action(1, Climb { up: true })?;
        let z1 = w2.active_zone().to_owned();
        // Cover origin (20, 30) and north/west exits with roof, leave (20, 31) as t_open_air.
        for x in 14..24 {
            for y in 27..=30 {
                w2.edit_floor(&z1, Point { x, y }, roof)?;
            }
        }
        w2.invalidate_visibility();
        w2.refresh_senses();
        let npc_id = w2.spawn_npc("pal", Point { x: 15, y: 28 })?;
        w2.npc_mut(npc_id).duty = crate::community::Duty::Follow;
        w2.npc_mut(npc_id).position = Point { x: 20, y: 31 };
        w2.fleet
            .as_mut()
            .unwrap()
            .state
            .passengers
            .insert(npc_id, [0, 1]);
        assert_eq!(
            w2.map().at(Point { x: 20, y: 31 }).unwrap().terrain.id,
            "t_open_air"
        );
        w2.vehicle_action(1, Stop)?;
        w2.vehicle_action(1, Release)?;
        assert!(w2.boarded_vehicle().is_none());
        let npc_pos = w2.npc(npc_id).context("npc")?.position;
        assert_ne!(
            w2.map().at(npc_pos).unwrap().terrain.id,
            "t_open_air",
            "stand_up must not leave passenger unboarded on t_open_air"
        );
        reload_check(&initial, &w2)?;

        // Case 3: rider on overhanging seat opening an adjacent building door
        // must not stay unboarded on t_open_air.
        let mut w3 = board_helicopter(&initial, Point { x: 20, y: 30 }, Direction::East)?;
        w3.vehicle_action(1, Climb { up: true })?;
        let z1 = w3.active_zone().to_owned();
        // Put t_flat_roof under nose (21, 30) so old wave says !adrift, and
        // place a closed door off the vehicle directly north of (-1, -1) -> (19, 28).
        w3.edit_floor(&z1, Point { x: 21, y: 30 }, roof)?;
        w3.edit_floor(&z1, Point { x: 19, y: 28 }, closed_door)?;
        w3.edit_floor(&z1, Point { x: 18, y: 28 }, roof)?;
        w3.invalidate_visibility();
        w3.refresh_senses();
        w3.vehicle_action(1, Stop)?;
        w3.vehicle_action(1, Release)?;
        // Walk from (20, 30) -> (19, 30) -> open door at (19, 29) -> (19, 29) (still over t_open_air).
        assert_eq!(
            w3.apply(Action::Step(Direction::West)),
            crate::Outcome::Moved
        );
        assert_eq!(
            w3.apply(Action::Step(Direction::North)),
            crate::Outcome::Opened
        );
        assert_eq!(
            w3.apply(Action::Step(Direction::North)),
            crate::Outcome::Moved
        );
        assert_eq!(w3.player(), Point { x: 19, y: 29 });
        assert_eq!(w3.map().at(w3.player()).unwrap().terrain.id, "t_open_air");
        // Bump closed building door at (19, 28) off the vehicle: opens door without moving off (19, 29).
        assert_eq!(
            w3.apply(Action::Step(Direction::North)),
            crate::Outcome::Opened
        );
        assert_eq!(w3.player(), Point { x: 19, y: 29 });
        assert!(
            w3.boarded_vehicle().is_some(),
            "opening an adjacent door from an overhanging seat must keep rider aboard"
        );
        reload_check(&initial, &w3)?;
        // Now step through the opened door onto (19, 28): unboards cleanly!
        assert_eq!(
            w3.apply(Action::Step(Direction::North)),
            crate::Outcome::Moved
        );
        assert_eq!(w3.player(), Point { x: 19, y: 28 });
        assert!(w3.boarded_vehicle().is_none());
        reload_check(&initial, &w3)?;
        Ok(())
    }
}
