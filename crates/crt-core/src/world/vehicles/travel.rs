//! A crossing is committed only after the last mount has cleared the seam.
//! No intermediate state can put half a vehicle on a parked map.
use super::{hazards::Sweep, Vehicle, VehicleAction, VehicleCatalog, VehicleReport, World};
use crate::{
    overmap::{Building, Frontier, RegionCoord},
    world::settlement::construction::aloft::FloorSource,
    Direction, MapLibrary, Point, WorldSnapshot,
};
use anyhow::{ensure, Context, Result};

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

/// A generated building can have a wider floor and missing exits. Preserve
/// the original gates on both sides of a crossing, including in reverse.
#[derive(Clone, Copy)]
pub(super) struct Roads<'a> {
    plan: &'a Frontier,
    maps: &'a MapLibrary,
    gates: &'a dyn Fn(RegionCoord) -> Option<[Option<Point>; 4]>,
}

#[derive(Clone, Copy)]
pub(super) enum Route<'a> {
    Roads(Roads<'a>),
    Native(Option<&'a MapLibrary>),
}

impl<'a> Route<'a> {
    /// The maps from which a floor beyond the vehicle can be drawn.
    pub(super) fn maps(self) -> Option<&'a MapLibrary> {
        match self {
            Self::Native(maps) => maps,
            Self::Roads(roads) => Some(roads.maps),
        }
    }
}

impl<'a> Roads<'a> {
    /// Where the floors over a region come from.
    pub fn floors(self) -> FloorSource<'a> {
        FloorSource::Campaign(self.plan, self.maps)
    }

    fn gate(&self, at: RegionCoord, map: &crate::Map, dir: Direction) -> Option<Point> {
        if let Some(gates) = (self.gates)(at) {
            return gates[SIDES.iter().position(|&d| d == dir)?];
        }
        self.plan.exit(at, map, dir)
    }
}

impl Frontier {
    /// Drive the boarded vehicle one action. Positive steering turns clockwise
    /// in 45 degree increments. Only a road gate permits regional travel.
    pub fn drive_vehicle(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        steer: i8,
        throttle: i8,
    ) -> Result<VehicleReport> {
        self.drive_with_site(world, maps, None, VehicleAction::Drive { steer, throttle })
    }

    /// Drive or brake along the same roads and original building entrances
    /// available to this campaign's on-foot traveler.
    pub fn drive_with_site(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        building: Option<&Building>,
        action: VehicleAction,
    ) -> Result<VehicleReport> {
        self.drive_with_gates(world, maps, action, |at| {
            building
                .filter(|_| at == Building::REGION)
                .map(|b| SIDES.map(|d| b.gate(d)))
        })
    }

    /// Reserve every hand-placed mission area. As for the starting
    /// building, a vehicle can enter once the gate has been visited.
    pub fn drive_with_gates(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        action: VehicleAction,
        gates: impl Fn(RegionCoord) -> Option<[Option<Point>; 4]>,
    ) -> Result<VehicleReport> {
        ensure!(
            matches!(
                action,
                VehicleAction::Drive { .. } | VehicleAction::Brake | VehicleAction::Climb { .. }
            ),
            "expected driving input"
        );
        let id = world.boarded_vehicle().context("no driver")?.id;
        let route = Roads {
            plan: self,
            maps,
            gates: &gates,
        };
        world.act_vehicle(id, action, Some(Route::Roads(route)))
    }
}

impl World<'_> {
    /// Follow a saved BN border on this floor without generating a region.
    pub fn drive_native_vehicle(&mut self, action: VehicleAction) -> Result<VehicleReport> {
        self.drive_across_areas(action, None)
    }

    /// Scenario vehicles reach the same generated ground as pedestrians.
    /// Resolve the new map inside the ordinary transactional vehicle sweep.
    pub fn drive_scenario_vehicle(
        &mut self,
        maps: &MapLibrary,
        action: VehicleAction,
    ) -> Result<VehicleReport> {
        ensure!(self.scenario_origin().is_some(), "missing scenario atlas");
        self.drive_across_areas(action, Some(maps))
    }

    fn drive_across_areas(
        &mut self,
        action: VehicleAction,
        maps: Option<&MapLibrary>,
    ) -> Result<VehicleReport> {
        ensure!(
            self.map.native.is_some()
                && matches!(
                    action,
                    VehicleAction::Drive { .. }
                        | VehicleAction::Brake
                        | VehicleAction::Climb { .. }
                ),
            "expected driving input on a saved BN map"
        );
        let vehicle = self.boarded_vehicle().context("no driver")?;
        let id = vehicle.id;
        let rolling_brake = action == VehicleAction::Brake && vehicle.speed > 2;
        match self.act_vehicle(id, action, Some(Route::Native(maps))) {
            // A fast vehicle rolls one or two more tiles under braking. If a
            // blocked border rejects the transfer, the local brake can still
            // stop at that edge. The failed attempt did not commit any state.
            Err(_) if rolling_brake => self.vehicle_action(id, action),
            result => result,
        }
    }

    pub(super) fn crosses_edge(&self, v: &Vehicle, direction: Direction) -> bool {
        std::iter::once(v.origin)
            .chain(v.parts.iter().filter_map(|p| v.position(p.offset)))
            .chain(self.high_squares(v))
            .any(|at| {
                at.neighbor(direction)
                    .and_then(|p| self.map.at(p))
                    .is_none()
            })
    }

    pub(super) fn transfer_vehicle(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        direction: Direction,
        route: Route<'_>,
        cost: &mut u16,
        report: &mut VehicleReport,
    ) -> Result<u8> {
        use Direction::*;
        ensure!(
            self.active_explosives().is_empty(),
            "active explosive aboard"
        );
        ensure!(
            !self.vehicle_tows().iter().any(|t| t.towed == v.id),
            "a towed vehicle cannot leave its tower"
        );
        // Both vehicles of a line cross together or neither does.
        let towed = self.towed_by_vehicle(v.id).cloned();
        let mounts = |v: &Vehicle| {
            v.parts
                .iter()
                .filter_map(|part| v.position(part.offset))
                .collect::<Vec<_>>()
        };
        let towed_mounts = towed.as_ref().map(mounts).unwrap_or_default();
        let mut fresh = None;
        let mut population = None;
        let maps = route.maps();
        let (id, gate, entrance) = match route {
            Route::Native(maps) => {
                if matches!(direction, NorthWest | NorthEast | SouthWest | SouthEast) {
                    return Err(super::drive::DriveRefusal::AlignCardinalBorder.into());
                }
                if let Some(maps) = maps {
                    self.draw_native_neighbor(maps, direction)?;
                }
                self.native_vehicle_crossing(
                    direction,
                    mounts(v).into_iter().chain(towed_mounts.iter().copied()),
                )
                .context("no aligned saved BN vehicle crossing")?
            }
            Route::Roads(route) => {
                let (frontier, maps) = (route.plan, route.maps);
                let from = RegionCoord::from_zone_id(self.active_zone())
                    .context("not on a surface road")?;
                let to = from
                    .neighbor(direction)
                    .context("align vehicle with a cardinal road")?;
                ensure!(frontier.road(from, direction), "no road across boundary");
                let gate = route
                    .gate(from, &self.map, direction)
                    .context("no open road gate")?;
                ensure!(v.occupies(gate), "align leading edge with road gate");
                let id = to.zone_id();
                let entrance = if let Some(map) = self.zone_map(&id) {
                    let side = SIDES
                        .iter()
                        .position(|&dir| dir == direction)
                        .expect("cardinal road");
                    route
                        .gate(to, map, SIDES[(side + 2) % 4])
                        .context("blocked road entrance")?
                } else {
                    ensure!(
                        to != RegionCoord::VALLEY
                            && (route.gates)(to).is_none()
                            && self.visited_zones().count() < WorldSnapshot::MAX_ZONES,
                        "invalid destination or too many regions"
                    );
                    let region = frontier.generate(self.map.catalog(), maps, to)?;
                    let entrance = frontier
                        .entry(to, &region.generated.map, direction)
                        .context("missing road entrance")?;
                    fresh = Some(World::from_frontier(
                        region.generated,
                        region.seed,
                        entrance,
                    )?);
                    population = Some((region.map_id, region.seed, frontier.world_seed()));
                    entrance
                };
                (id, gate, entrance)
            }
        };
        let (map, monsters) = match &fresh {
            Some(world) => (world.map(), world.monsters()),
            None => {
                let parked = &self.zones.parked[&id];
                (&parked.map, parked.monsters.as_slice())
            }
        };
        // Retain the lane relative to the shared gate, even when one side
        // is a 120-square valley and the other is a 24-square map.
        let along = |p: Point| match direction {
            East | West => p.x,
            _ => p.y,
        };
        let extent = std::iter::once(v.origin)
            .chain(v.parts.iter().filter_map(|part| v.position(part.offset)))
            .chain(self.high_squares(v))
            .chain(towed_mounts.iter().copied())
            .chain(towed.as_ref().map(|towed| towed.origin))
            .map(|p| along(p).abs_diff(along(gate)))
            .max()
            .context("no mounts")?;
        let depth = along(v.origin).abs_diff(along(gate));
        let shift = i32::from(extent - depth);
        let lane =
            |a: u16, b: u16, c: u16| u16::try_from(i32::from(a) + i32::from(b) - i32::from(c));
        let longitudinal = |e: u16, sign: i32| u16::try_from(i32::from(e) + sign * shift);
        let mut next = v.clone();
        next.origin = match direction {
            East | West => Point {
                x: longitudinal(entrance.x, if direction == East { 1 } else { -1 })?,
                y: lane(entrance.y, v.origin.y, gate.y)?,
            },
            North | South => Point {
                x: lane(entrance.x, v.origin.x, gate.x)?,
                y: longitudinal(entrance.y, if direction == South { 1 } else { -1 })?,
            },
            _ => unreachable!("checked cardinal neighbor"),
        };
        ensure!(
            map.at(next.origin).is_some(),
            "vehicle origin outside region"
        );
        // The towed vehicle keeps its place behind the tower.
        let towed_next = towed
            .as_ref()
            .map(|towed| -> Result<Vehicle> {
                let shifted = |at: u16, to: u16, from: u16| {
                    u16::try_from(i32::from(at) + i32::from(to) - i32::from(from))
                        .context("towed vehicle outside region")
                };
                let mut moved = towed.clone();
                moved.origin = Point {
                    x: shifted(towed.origin.x, next.origin.x, v.origin.x)?,
                    y: shifted(towed.origin.y, next.origin.y, v.origin.y)?,
                };
                ensure!(
                    map.at(moved.origin).is_some(),
                    "towed vehicle origin outside region"
                );
                moved.zone.clone_from(&id);
                Ok(moved)
            })
            .transpose()?;
        for arriving in std::iter::once(&next).chain(&towed_next) {
            for part in &arriving.parts {
                let end = arriving
                    .position(part.offset)
                    .context("vehicle outside region")?;
                let start = match direction {
                    East | West => Point {
                        x: entrance.x,
                        ..end
                    },
                    _ => Point {
                        y: entrance.y,
                        ..end
                    },
                };
                for p in std::iter::once(start).chain(start.line_to(end)) {
                    let square = self.rolling_cost(arriving, map, p);
                    let taken = if square.is_none() {
                        Some("terrain")
                    } else if self.vehicle_in_zone(&id, p).is_some() {
                        Some("vehicle")
                    } else if self.npc_in_zone(&id, p).is_some() {
                        Some("NPC")
                    } else if monsters.iter().any(|m| m.position == p) {
                        Some("monster")
                    } else {
                        None
                    };
                    if let Some(reason) = taken {
                        anyhow::bail!("blocked vehicle entrance by {reason} at {p:?}");
                    }
                    *cost = square.map_or(*cost, |square| square.max(*cost));
                }
            }
        }
        next.zone.clone_from(&id);
        for arriving in std::iter::once(&next).chain(&towed_next) {
            self.ensure_decks_fit(arriving, false)?;
        }
        // Sweep the source half too. A narrow trailer must not drag an
        // offset load through a wall just because its nose is at the gate.
        for leaving in std::iter::once(&*v).chain(&towed) {
            for part in &leaving.parts {
                let at = leaving
                    .position(part.offset)
                    .context("invalid departure mount")?;
                let end = match direction {
                    East | West => Point { x: gate.x, ..at },
                    _ => Point { y: gate.y, ..at },
                };
                for p in at.line_to(end) {
                    // The two do not block each other: they move as one.
                    let partner = self.vehicle_at(p).filter(|o| {
                        o.id != leaving.id
                            && (o.id == v.id || towed.as_ref().is_some_and(|t| o.id == t.id))
                    });
                    let square = match partner {
                        Some(_) => self.rolling_cost(leaving, &self.map, p),
                        None => self.open_square(leaving, p),
                    }
                    .with_context(|| format!("blocked departure lane {p:?}"))?;
                    *cost = (*cost).max(square);
                }
            }
        }
        // Commit the two halves only after both lanes pass obstruction
        // checks. Broken departure wheels keep the entire car on this map.
        let horizontal = matches!(direction, East | West);
        if self.sweep_wheels(v, data, Sweep::Depart { gate, horizontal })? {
            report.edge = Some(direction);
            return Ok(0);
        }
        if self.wheel_hit().is_some() {
            next.parts.clone_from(&v.parts);
        }
        let arrival = self
            .crew_square(&next, data)
            .context("missing arrival seat")?;
        self.player = self.crew_square(v, data).context("lost driver's seat")?;
        let mut decks = vec![(None, self.upstairs(v.id))];
        *self.vehicle_mut(v.id) = next.clone();
        self.move_passengers(&next);
        self.move_racked_with(v.id, &id, next.origin);
        if let Some(towed) = towed_next {
            decks.push((Some(towed.clone()), self.upstairs(towed.id)));
            // UNMOUNT_ON_MOVE cables stay behind with the departing map.
            report.produced.extend(self.shed_vehicle_cables(towed.id));
            let towed_id = towed.id;
            let towed_origin = towed.origin;
            *self.vehicle_mut(towed_id) = towed;
            self.move_racked_with(towed_id, &id, towed_origin);
        }
        let old_zone = self.active_zone().to_owned();
        self.transition(
            &id,
            fresh,
            Some(arrival),
            Some(crate::world::zones::Crossing {
                driver: Some(v.id),
                deck: None,
                from: gate,
                to: entrance,
            }),
        )?;
        self.carry_harnessed_crossing(&old_zone, &mut next)?;
        // The place is known now, and so are its upper floors.
        for (towed, upstairs) in decks {
            let base = towed.as_ref().unwrap_or(&next);
            self.ensure_decks_fit(base, false)?;
            self.bring_decks(base, upstairs, maps)?;
        }
        *self.vehicle_mut(v.id) = next.clone();
        self.tear_web(arrival);
        self.tear_passenger_webs(&next);
        if let Some((name, seed, world_seed)) = population {
            // Visiting on foot and driving in use the same seed and
            // resolve resident positions before parked vehicles.
            if self.community_enabled() {
                self.populate_residents(None, world_seed)?;
            }
            self.populate_vehicle_sections(None, seed)?;
            report.new_region = Some(name);
        }
        report.edge = Some(direction);
        *v = next;
        self.sweep_wheels(
            v,
            data,
            Sweep::Enter {
                gate: entrance,
                horizontal,
            },
        )?;
        Ok(u8::try_from(u32::from(extent) + 1)?)
    }

    /// Shift a driven vehicle (and any towed trailer) onto the adjacent
    /// visited floor at the same `(origin, facing)` after its reference square
    /// enters a ramp. Unattended vehicles are stopped by the caller so riders
    /// and harnessed animals are never stranded.
    pub(super) fn transfer_vehicle_ramp(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        dest_zone: &str,
        maps: Option<&MapLibrary>,
        cost: &mut u16,
        report: &mut VehicleReport,
    ) -> Result<bool> {
        ensure!(
            self.active_explosives().is_empty(),
            "active explosive aboard"
        );
        ensure!(
            !self.vehicle_tows().iter().any(|t| t.towed == v.id),
            "a towed vehicle cannot leave its tower"
        );
        let parked = self
            .zones
            .parked
            .get(dest_zone)
            .context("destination floor not visited")?;
        let (map, monsters) = (&parked.map, parked.monsters.as_slice());
        let towed = self.towed_by_vehicle(v.id).cloned();
        let mut next = v.clone();
        next.zone = dest_zone.to_owned();
        let towed_next = towed.as_ref().map(|t| {
            let mut moved = t.clone();
            moved.zone = dest_zone.to_owned();
            moved
        });
        for arriving in std::iter::once(&next).chain(&towed_next) {
            for part in &arriving.parts {
                let p = arriving
                    .position(part.offset)
                    .context("vehicle outside destination floor")?;
                let square = self.rolling_cost(arriving, map, p);
                // Its own next deck makes room.
                let other = self.vehicle_in_zone(dest_zone, p);
                let own = other.is_some_and(|o| o.base() == arriving.id);
                let taken = if square.is_none() {
                    Some("terrain")
                } else if own {
                    None
                } else if other.is_some() {
                    Some("vehicle")
                } else if self.npc_in_zone(dest_zone, p).is_some() {
                    Some("NPC")
                } else if monsters.iter().any(|m| m.position == p) {
                    Some("monster")
                } else {
                    None
                };
                if let Some(reason) = taken {
                    anyhow::bail!("blocked ramp landing by {reason} at {p:?}");
                }
                *cost = square.map_or(*cost, |sq| sq.max(*cost));
            }
        }
        for arriving in std::iter::once(&next).chain(&towed_next) {
            self.ensure_decks_fit(arriving, true)?;
            let upstairs = self.upstairs(arriving.id);
            self.bring_decks(arriving, upstairs, maps)?;
        }
        self.board_floor(v, data, (next, towed_next), report)?;
        Ok(true)
    }

    /// Put a driven vehicle, and the one it tows, on the floor that the two
    /// copies name, with everybody on their lowest decks. The upper decks have
    /// gone ahead.
    pub(super) fn board_floor(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        (mut next, towed_next): (Vehicle, Option<Vehicle>),
        report: &mut VehicleReport,
    ) -> Result<()> {
        let dest_zone = next.zone.clone();
        let dest_zone = dest_zone.as_str();
        let old_zone = self.active_zone().to_owned();
        let old_origin = v.origin;
        self.player = self.crew_square(v, data).context("lost driver's seat")?;
        let arrival = self
            .crew_square(&next, data)
            .context("missing arrival seat")?;
        *self.vehicle_mut(v.id) = next.clone();
        self.move_passengers(&next);
        self.move_racked_with(v.id, dest_zone, next.origin);
        if let Some(towed) = towed_next {
            report.produced.extend(self.shed_vehicle_cables(towed.id));
            let towed_id = towed.id;
            let towed_origin = towed.origin;
            *self.vehicle_mut(towed_id) = towed;
            self.move_racked_with(towed_id, dest_zone, towed_origin);
        }
        self.transition(
            dest_zone,
            None,
            Some(arrival),
            Some(crate::world::zones::Crossing {
                driver: Some(v.id),
                deck: None,
                from: old_origin,
                to: next.origin,
            }),
        )?;
        self.carry_harnessed_crossing(&old_zone, &mut next)?;
        *self.vehicle_mut(v.id) = next.clone();
        self.tear_web(arrival);
        self.tear_passenger_webs(&next);
        *v = next;
        Ok(())
    }
}
