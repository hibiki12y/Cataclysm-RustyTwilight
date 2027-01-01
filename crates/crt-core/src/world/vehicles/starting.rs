//! BN's place_vehicle_nearby searches the surface even for an underground
//! survivor. Fix the destination before the survivor can explore the map.
use super::{road, Vehicle, World, FACINGS, MAX_VEHICLES};
use crate::{
    overmap::{
        geography::{is_road_terrain, spiral},
        Vertical, SECTOR_SIZE,
    },
    random::Random,
    Direction, Map, Point,
};
use anyhow::{Context, Result};

const RANGE: i32 = 30;

#[derive(Clone, Debug)]
pub(super) struct StartingVehicle {
    prototype: String,
    target: [i32; 3],
    seed: u64,
    water: bool,
}

/// A road's shape is part of its terrain ID. Bridges have their own type.
fn parking_terrain(id: &str, water: bool) -> bool {
    if water {
        matches!(id, "river_shore" | "lake_shore" | "lake_surface")
    } else {
        id == "field" || is_road_terrain(id)
    }
}

fn center(map: &Map<'_>, [x, y, z]: [i32; 3]) -> Option<Point> {
    let [ox, oy, floor] = map.absolute_position(Point { x: 0, y: 0 })?;
    let width = i32::from(SECTOR_SIZE);
    let p = Point {
        x: (x * width + width / 2 - ox).try_into().ok()?,
        y: (y * width + width / 2 - oy).try_into().ok()?,
    };
    (floor == z && map.at(p).is_some()).then_some(p)
}

impl World<'_> {
    /// The intended parking spot in absolute overmap coordinates. Other
    /// traffic can displace the vehicle when this area is first drawn.
    pub fn scenario_vehicle_target(&self) -> Option<[i32; 3]> {
        Some(self.fleet.as_ref()?.starting.as_ref()?.target)
    }

    pub(in crate::world) fn plan_scenario_vehicle(
        &mut self,
        prototype: &str,
        grounded: bool,
        seed: u64,
    ) -> Result<()> {
        if self.scenario_vehicle_target().is_some()
            || self.vehicle_prototype_name(prototype).is_none()
        {
            return Ok(());
        }
        let [x, y, _] = self.scenario_origin().context("missing scenario start")?;
        let vehicle = self.instantiate_vehicle(prototype, self.player, Direction::East, 0)?;
        let data = &self.fleet.as_ref().expect("vehicles enabled").data;
        let water = !grounded
            && vehicle.flagged(data, "FLOATS").next().is_some()
            && vehicle.can_float(data, self.propulsion_mass_kg(&vehicle, data));
        self.cover_scenario_start(RANGE)?;
        let zone = self.active_zone().to_owned();
        for [i, j] in spiral([x, y], RANGE) {
            let target = [i, j, 0];
            if !self
                .scenario_terrain(target)
                .is_some_and(|s| parking_terrain(s, water))
            {
                continue;
            }
            let plan = StartingVehicle {
                prototype: prototype.to_owned(),
                target,
                seed,
                water,
            };
            if let Some(at) = center(&self.map, target) {
                if !self.park_scenario_vehicle(&zone, &plan, at)? {
                    continue;
                }
            }
            self.fleet.as_mut().expect("vehicles enabled").starting = Some(plan);
            break;
        }
        Ok(())
    }

    /// Only a freshly drawn area calls this. A checkpoint already contains
    /// all vehicles of the areas it requests, wherever they have moved since.
    pub(in crate::world) fn draw_scenario_vehicle(&mut self, zone: &str) -> Result<()> {
        let Some(plan) = self.fleet.as_ref().and_then(|f| f.starting.clone()) else {
            return Ok(());
        };
        let Some(at) = self.zone_map(zone).and_then(|m| center(m, plan.target)) else {
            return Ok(());
        };
        if self.park_scenario_vehicle(zone, &plan, at)? {
            return Ok(());
        }
        // A full lot or a mostly dry shore can reject every orientation.
        // Try the other suitable tiles here without blocking stair travel.
        let [x, y, _] = self.scenario_origin().context("missing scenario start")?;
        for [i, j] in spiral([x, y], RANGE) {
            let target = [i, j, 0];
            let Some(at) = self.zone_map(zone).and_then(|m| center(m, target)) else {
                continue;
            };
            if target != plan.target
                && self
                    .scenario_terrain(target)
                    .is_some_and(|s| parking_terrain(s, plan.water))
                && self.park_scenario_vehicle(zone, &plan, at)?
            {
                break;
            }
        }
        Ok(())
    }

    fn park_scenario_vehicle(
        &mut self,
        zone: &str,
        plan: &StartingVehicle,
        at: Point,
    ) -> Result<bool> {
        let map = self.zone_map(zone).context("missing parking area")?;
        let mut rolls = Random(plan.seed ^ u64::from_le_bytes(*b"startcar"));
        let first = rolls.below(4) as usize;
        let fuel = 50 + rolls.below(31) as u8;
        let mut vehicle = self.instantiate_vehicle(&plan.prototype, at, Direction::East, fuel)?;
        vehicle.zone = zone.to_owned();
        // BN registers the profession vehicle as soon as it is parked.
        vehicle.systems.tracking_on = self.in_wave(crate::world::gates::VEH_TRACKING);
        let count = self
            .fleet
            .as_ref()
            .expect("vehicles enabled")
            .state
            .vehicles
            .len();
        if count >= MAX_VEHICLES {
            return Ok(false);
        }
        vehicle.id = count as u32 + 1;
        // Try the OMT center first. A wreck, tree or creature may occupy
        // the parking spot by the time the surface is drawn.
        let half = i32::from(SECTOR_SIZE / 2);
        let water_deep = plan.water && self.in_wave(crate::world::gates::VEH_WATER_START_DEEP);
        let water_any = plan.water && self.in_wave(crate::world::gates::VEH_WATER_START);
        let is_water = |pos| {
            map.at(pos).is_some_and(|c| {
                c.terrain.has_flag("SWIMMABLE") || c.terrain.has_flag("DEEP_WATER")
            })
        };
        let all_water = |v: &Vehicle| {
            v.parts
                .iter()
                .all(|p| v.position(p.offset).is_some_and(is_water))
        };
        let fits_water = |v: &Vehicle, tier: u8| match tier {
            0 => v.is_in_deep_water(map) && all_water(v),
            1 => all_water(v),
            _ => v.is_in_water(map),
        };
        let tiers: &[u8] = if water_deep {
            &[0, 1, 2]
        } else if water_any {
            &[2]
        } else {
            &[3]
        };
        for &tier in tiers {
            for [dx, dy] in spiral([0, 0], half) {
                if dx == half || dy == half {
                    continue;
                }
                vehicle.origin = Point {
                    x: (i32::from(at.x) + dx) as u16,
                    y: (i32::from(at.y) + dy) as u16,
                };
                if plan.water
                    && !map.at(vehicle.origin).is_some_and(|c| {
                        c.terrain.has_flag("SWIMMABLE")
                            || (water_deep && c.terrain.has_flag("DEEP_WATER"))
                    })
                {
                    continue;
                }
                for turn in 0..4 {
                    vehicle.facing = FACINGS[((first + turn) % 4) * 2];
                    if !self.parking_clear(&vehicle, map) {
                        continue;
                    }
                    if plan.water && tier <= 2 && !fits_water(&vehicle, tier) {
                        continue;
                    }
                    let id = vehicle.id;
                    self.fleet
                        .as_mut()
                        .expect("vehicles enabled")
                        .state
                        .vehicles
                        .push(vehicle);
                    if self.ownership_enabled() {
                        self.set_vehicle_owner(id, Some("your_followers"))?;
                    }
                    self.raise_decks(id, super::decks::Finish::Worn { fuel, wear: 100 })?;
                    self.stock_vehicles(&[id], plan.seed)?;
                    self.refresh_vehicle_sight();
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn parking_clear(&self, vehicle: &Vehicle, map: &Map<'_>) -> bool {
        let zone = &vehicle.zone;
        let (player, monsters) = if let Some(area) = self.zones.parked.get(zone) {
            (area.player, &area.monsters)
        } else {
            (self.player, &self.zombies)
        };
        vehicle.parts.iter().all(|part| {
            let Some(at) = vehicle.position(part.offset) else {
                return false;
            };
            at != player
                && (road(map, at) || self.rolling_cost(vehicle, map, at).is_some())
                && map
                    .at(at)
                    .is_some_and(|c| !Vertical::Up.available(c) && !Vertical::Down.available(c))
                && self.npc_in_zone(zone, at).is_none()
                && self.vehicle_in_zone(zone, at).is_none()
                && !monsters.iter().any(|m| m.position == at)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};

    fn shelter() -> Result<World<'static>> {
        let (data, maps) = checkout();
        let characters = data.character_catalog()?;
        let (mut initial, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: characters.start_location("sloc_lmoe_empty").unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        initial.enable_settlement(Calendar::default())?;
        initial.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
        let job = &characters.professions["neighborhood_watch"];
        initial.plan_scenario_vehicle(job.vehicle.as_deref().unwrap(), false, 42)?;
        Ok(initial)
    }

    fn stand_on_stairs(world: &mut World<'_>) {
        world.player = (48..72)
            .flat_map(|y| (48..72).map(move |x| Point { x, y }))
            .find(|&p| world.map.at(p).is_some_and(|c| Vertical::Up.available(c)))
            .unwrap();
    }

    /// The profession's pickup must appear only on the first draw of the
    /// surface above an actual shelter. Restore on both sides of the stairs
    /// and check that the same vehicle keeps its parking spot and cargo.
    #[test]
    fn scenario_vehicle_waits_for_the_surface() -> Result<()> {
        let (_, maps) = checkout();
        let initial = shelter()?;
        let target = initial.scenario_vehicle_target().unwrap();
        assert_eq!(initial.elevation(), -1);
        assert_eq!(target[2], 0);
        assert!(parking_terrain(
            initial.scenario_terrain(target).unwrap(),
            false
        ));
        assert_eq!(initial.vehicles().count(), 0);
        let restore = |world: &World<'static>| -> Result<World<'static>> {
            let saved = world.snapshot()?;
            let mut fresh = initial.clone();
            fresh.redraw_native_areas(&saved, maps)?;
            fresh.restore_snapshot(&saved, |_| unreachable!())?;
            Ok(fresh)
        };
        let mut world = restore(&initial)?;
        stand_on_stairs(&mut world);
        world.draw_native_floor(maps, Vertical::Up)?;
        world.draw_native_floor(maps, Vertical::Up)?;
        assert_eq!(world.vehicles().count(), 1);
        let parked = world.vehicle(1).unwrap().clone();
        assert_eq!(parked.prototype, "pickup");
        assert_ne!(parked.zone, world.active_zone());
        let map = world.zone_map(&parked.zone).unwrap();
        let [x, y, z] = map.absolute_position(parked.origin).unwrap();
        assert_eq!([x.div_euclid(24), y.div_euclid(24), z], target);
        world.travel_native(Vertical::Up)?;
        assert_eq!(world.active_zone(), parked.zone);
        let mut loaded = restore(&world)?;
        assert_eq!(loaded.vehicle(1), Some(&parked));
        loaded.travel_native(Vertical::Down)?;
        let again = restore(&loaded)?;
        assert_eq!(again.vehicles().count(), 1);
        assert_eq!(again.vehicle(1), Some(&parked));
        Ok(())
    }

    /// Fill the intended lot, then all the lots on the surface. The first
    /// case should find another place, and neither may strand the survivor.
    #[test]
    fn blocked_parking_never_prevents_the_ascent() -> Result<()> {
        use std::sync::Arc;

        let (data, maps) = checkout();
        let mut base = shelter()?;
        stand_on_stairs(&mut base);
        let plan = base.fleet.as_mut().unwrap().starting.take().unwrap();
        base.draw_native_floor(maps, Vertical::Up)?;
        let zone = base
            .visited_zones()
            .find(|&id| id != base.active_zone())
            .unwrap()
            .to_owned();
        let [x, y, _] = base.scenario_origin().unwrap();
        let surface = base.zone_map(&zone).unwrap();
        let lots = spiral([x, y], 2)
            .into_iter()
            .map(|[i, j]| [i, j, 0])
            .filter(|&p| {
                base.scenario_terrain(p)
                    .is_some_and(|id| parking_terrain(id, false))
            })
            .map(|p| (p, center(surface, p).unwrap()))
            .collect::<Vec<_>>();
        assert!(lots.len() > 1);
        for full in [false, true] {
            let mut world = base.clone();
            world.fleet.as_mut().unwrap().starting = Some(plan.clone());
            let map = &mut Arc::make_mut(world.zones.parked.get_mut(&zone).unwrap()).map;
            for &(tile, at) in &lots {
                if tile != plan.target && !full {
                    continue;
                }
                for y in at.y - 12..at.y + 12 {
                    for x in at.x - 12..at.x + 12 {
                        map.rebuild_tile(
                            Point { x, y },
                            crate::Cell {
                                terrain: data.terrain("t_rock").unwrap(),
                                furniture: None,
                            },
                        );
                    }
                }
            }
            world.draw_scenario_vehicle(&zone)?;
            world.travel_native(Vertical::Up)?;
            assert_eq!(world.elevation(), 0);
            assert_eq!(world.vehicles().count(), usize::from(!full));
            if let Some(v) = world.vehicle(1) {
                let [x, y, z] = world.map.absolute_position(v.origin).unwrap();
                assert_ne!([x.div_euclid(24), y.div_euclid(24), z], plan.target);
            }
        }
        Ok(())
    }

    /// Grounding a buoyant craft should switch its overmap search to
    /// roads and fields. At a real lakeshore the normal craft starts afloat.
    #[test]
    fn scenario_boat_respects_the_grounded_flag() -> Result<()> {
        use crate::{
            character::StartLocation,
            overmap::{OterMatch, TerrainTarget},
        };

        let (data, maps) = checkout();
        let location = StartLocation {
            flags: ["ALLOW_OUTSIDE".into()].into(),
            absolute_place_location: Default::default(),
            targets: vec![TerrainTarget {
                name: "lake_shore".into(),
                matching: OterMatch::Exact,
            }],
        };
        let (mut base, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: &location,
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        base.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
        for grounded in [false, true] {
            let mut world = base.clone();
            world.plan_scenario_vehicle("boat_motor_smuggler", grounded, 42)?;
            let target = world.scenario_vehicle_target().unwrap();
            assert!(parking_terrain(
                world.scenario_terrain(target).unwrap(),
                !grounded
            ));
            if !grounded {
                let boat = world.vehicle(1).unwrap();
                assert_eq!(world.vehicle_can_float(boat.id), Some(true));
                assert!(world
                    .map
                    .at(boat.origin)
                    .unwrap()
                    .terrain
                    .has_flag("SWIMMABLE"));
            }
        }
        Ok(())
    }

    /// Boats prefer BN's shore and lake types. A grounded vehicle uses a
    /// field or a linear road, never a bridge over the river.
    #[test]
    fn vehicle_sites_match_land_or_water() {
        for id in ["road", "road_ew", "road_end_east", "field"] {
            assert!(parking_terrain(id, false));
            assert!(!parking_terrain(id, true));
        }
        for id in ["lake_shore", "lake_surface", "river_shore"] {
            assert!(!parking_terrain(id, false));
            assert!(parking_terrain(id, true));
        }
        for id in [
            "bridge_north",
            "forest",
            "lake_bed",
            "field_camp",
            "road_nesw_manhole",
            "road_block",
        ] {
            assert!(!parking_terrain(id, false) && !parking_terrain(id, true));
        }
    }

    /// What: a water scenario spawn must leave at least half of the boat's
    /// mounts on water tiles rather than beaching it on a one-tile puddle.
    /// Why: `pirate_ship` spawned mostly on grass/swamp when only `origin`
    /// checked `SWIMMABLE` (`#254`).
    /// How: call `park_scenario_vehicle` with `pirate_ship` on a `24x24` map
    /// holding a single `t_water_sh` tile surrounded by grass; verify pre-gate
    /// `0.232.0` beaches it while `Wave::CURRENT` rejects the spot.
    #[test]
    fn scenario_boat_must_float_on_majority_of_hull() -> Result<()> {
        let (data, _maps) = checkout();
        let rows: Vec<String> = (0..24)
            .map(|y| {
                (0..24)
                    .map(|x| if x == 12 && y == 12 { '~' } else { '.' })
                    .collect()
            })
            .collect();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": rows,
            "terrain": { "~": "t_water_sh", ".": "t_grass" }
        }))?;
        let plan = StartingVehicle {
            prototype: "pirate_ship".to_owned(),
            target: [0, 0, 0],
            seed: 42,
            water: true,
        };
        let make = |wave| -> Result<World<'static>> {
            let mut w = World::new(spec.build(data)?, Point { x: 0, y: 0 })?;
            w.enable_wave(wave)?;
            w.set_survivor(Survivor::new(data))?;
            w.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
            Ok(w)
        };
        let zone = "test";
        let mut current = make(Wave::CURRENT)?;
        current.zones.active = Some(zone.to_owned());
        assert!(!current.park_scenario_vehicle(zone, &plan, Point { x: 12, y: 12 })?);
        let mut old = make(Wave::of_release("0.232.0").context("missing 0.232.0")?)?;
        old.zones.active = Some(zone.to_owned());
        assert!(old.park_scenario_vehicle(zone, &plan, Point { x: 12, y: 12 })?);
        assert!(!old.vehicle(1).unwrap().is_in_water(&old.map));
        Ok(())
    }

    /// What: water scenario spawns prefer deep, fully submerged hulls over
    /// shallow marsh puddles or half-grounded shore spots, fall back to any
    /// fully submerged spot when no deep water exists, and leave pre-gate
    /// waves (`0.234.0`) at their earlier first-match behavior.
    /// Why: after `#254`, `jetski` stopped in a 2-tile marsh puddle and
    /// `pirate_ship` grounded its bow on grass (`#285`).
    /// How: build `24x24` maps with a 2-tile `t_water_sh` puddle at `(12,12)`
    /// beside `x <= 8` of `t_water_dp` (tier 0) or `t_water_sh` (tier 1), and
    /// spawn `jetski` centered at `(12,12)` on `Wave::CURRENT` and `0.234.0`.
    #[test]
    fn scenario_water_start_prefers_deep_lake_over_marsh_puddle() -> Result<()> {
        let (data, _maps) = checkout();
        let build_map = |lake: &str| -> Result<crate::Map<'static>> {
            let rows: Vec<String> = (0..24)
                .map(|y| {
                    (0..24)
                        .map(|x| {
                            if x <= 8 {
                                '~'
                            } else if (x == 12 || x == 13) && y == 12 {
                                'w'
                            } else {
                                '.'
                            }
                        })
                        .collect()
                })
                .collect();
            let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
                "rows": rows,
                "terrain": { "~": lake, "w": "t_water_sh", ".": "t_grass" }
            }))?;
            spec.build(data)
        };
        let plan = StartingVehicle {
            prototype: "jetski".to_owned(),
            target: [0, 0, 0],
            seed: 42,
            water: true,
        };
        let make = |wave, lake| -> Result<World<'static>> {
            let mut w = World::new(build_map(lake)?, Point { x: 20, y: 20 })?;
            w.enable_wave(wave)?;
            w.set_survivor(Survivor::new(data))?;
            w.enable_vehicles(data.vehicle_catalog()?, Calendar::default())?;
            Ok(w)
        };
        let all_water = |w: &World<'_>, boat: &Vehicle| {
            boat.parts.iter().all(|p| {
                boat.position(p.offset).is_some_and(|pos| {
                    w.map.at(pos).is_some_and(|c| {
                        c.terrain.has_flag("SWIMMABLE") || c.terrain.has_flag("DEEP_WATER")
                    })
                })
            })
        };
        let zone = "test";
        let mut current = make(Wave::CURRENT, "t_water_dp")?;
        current.zones.active = Some(zone.to_owned());
        assert!(current.park_scenario_vehicle(zone, &plan, Point { x: 12, y: 12 })?);
        let boat = current.vehicle(1).unwrap();
        assert!(boat.is_in_deep_water(&current.map));
        assert!(all_water(&current, boat));

        let mut shallow = make(Wave::CURRENT, "t_water_sh")?;
        shallow.zones.active = Some(zone.to_owned());
        assert!(shallow.park_scenario_vehicle(zone, &plan, Point { x: 12, y: 12 })?);
        let boat = shallow.vehicle(1).unwrap();
        assert!(!boat.is_in_deep_water(&shallow.map));
        assert!(all_water(&shallow, boat));

        let mut prev = make(
            Wave::of_release("0.234.0").context("missing 0.234.0")?,
            "t_water_dp",
        )?;
        prev.zones.active = Some(zone.to_owned());
        assert!(prev.park_scenario_vehicle(zone, &plan, Point { x: 12, y: 12 })?);
        assert!(!prev.vehicle(1).unwrap().is_in_deep_water(&prev.map));
        Ok(())
    }
}
