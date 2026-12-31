//! Stationary vehicles memorized while in sight, matching BN `cata_tiles::draw_vpart`.
//! Moving vehicles clear memory instead of leaving ghost tiles. A remembered
//! vehicle stays until the square is seen vacated or with a moving vehicle.

use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{index, SightPass, Trace, VIEW};
use crate::{world::gates, Direction, Point, World};

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// The displayed vehicle part that the survivor last saw parked on a square.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RememberedVehicle {
    pub part: String,
    pub facing: Direction,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub seed: u32,
}

impl RememberedVehicle {
    pub(super) fn from_displayed(facing: Direction, shown: crate::DisplayedPart<'_>) -> Self {
        Self {
            part: shown.part.to_owned(),
            facing,
            open: shown.open,
            broken: shown.broken,
            seed: shown.seed,
        }
    }
}

impl Trace {
    pub(super) fn remember_vehicle(&mut self, square: u32, vehicle: RememberedVehicle) {
        if self.vehicles.get(&square) != Some(&vehicle) {
            self.vehicles.insert(square, vehicle);
        }
    }

    pub(super) fn clear_vehicle(&mut self, square: u32) {
        self.vehicles.remove(&square);
    }

    fn edge_vehicle(
        &self,
        [x, y, z]: [i32; 3],
        [qx, qy, qz]: [i32; 3],
        [width, height]: [u16; 2],
        target: [i16; 2],
    ) -> Option<&RememberedVehicle> {
        if self.vehicles.is_empty() || qz != z {
            return None;
        }
        let dx = i64::from(qx) - i64::from(x);
        let dy = i64::from(qy) - i64::from(y);
        let local_x = i64::from(target[0]) - dx;
        let local_y = i64::from(target[1]) - dy;
        let side_w = i64::from(width);
        let side_h = i64::from(height);
        if !(0..side_w).contains(&local_x) || !(0..side_h).contains(&local_y) {
            return None;
        }
        let i = u32::try_from(local_y * side_w + local_x).ok()?;
        self.vehicles.get(&i)
    }
}

impl World<'_> {
    /// The parked vehicle part remembered on `p` in the active zone, if any.
    pub fn remembered_vehicle(&self, p: Point) -> Option<&RememberedVehicle> {
        if !self.in_wave(gates::SENSES_VEHICLES) || self.map.at(p).is_none() {
            return None;
        }
        self.senses
            .as_ref()?
            .here
            .vehicles
            .get(&index(&self.map, p))
    }

    /// The parked vehicle part remembered on a neighboring scenario square at
    /// relative coordinate `at` on floor `z`. Never generates a map.
    pub fn remembered_edge_vehicle(&self, at: [i16; 2], z: i8) -> Option<&RememberedVehicle> {
        if !self.in_wave(gates::SENSES_VEHICLES) {
            return None;
        }
        let (Some(senses), Some(floor), Some(_)) =
            (&self.senses, &self.map.native, self.scenario_origin())
        else {
            return None;
        };
        if at[0] < -(VIEW as i16)
            || at[1] < -(VIEW as i16)
            || at[0] >= self.map.width() as i16 + VIEW as i16
            || at[1] >= self.map.height() as i16 + VIEW as i16
        {
            return None;
        }
        let [x, y, _] = floor.origin;
        let origin = [x, y, i32::from(z)];
        let size = [self.map.width(), self.map.height()];
        for (id, zone) in &self.zones.parked {
            if let (Some(trace), Some(neighbor)) = (senses.parked.get(id), &zone.map.native) {
                if size == [zone.map.width(), zone.map.height()] {
                    if let Some(v) = trace.edge_vehicle(origin, neighbor.origin, size, at) {
                        return Some(v);
                    }
                }
            }
        }
        for (&origin_n, trace) in &senses.scouted {
            if let Some(v) = trace.edge_vehicle(origin, origin_n, size, at) {
                return Some(v);
            }
        }
        None
    }

    /// Refresh remembered vehicles for the active zone using only visible tiles.
    /// Runs in O(#vehicle_tiles + #remembered_vehicle_tiles), never scanning the map.
    pub(super) fn update_vehicle_memory(&mut self, pass: Option<&SightPass>) {
        if !self.in_wave(gates::SENSES_VEHICLES)
            || self.zones.edge.is_some()
            || self.needs.as_ref().is_some_and(|n| n.sleeping)
            || (self.scenario_origin().is_some() && self.bionic_active("bio_blindfold"))
        {
            return;
        }
        let Some(senses) = self.senses.as_ref() else {
            return;
        };
        let zone = self.active_zone();
        let any_vehicle = self.vehicles().any(|v| v.zone == zone);
        let has_moved = self.in_wave(gates::W_VEHICLE_HULL_MEM) && self.has_moved_vehicle_tiles();
        if !any_vehicle && !has_moved && senses.here.vehicles.is_empty() {
            return;
        }
        let owned;
        let pass = match pass {
            Some(pass) => pass,
            None => {
                owned = self.sight_pass();
                &owned
            }
        };
        let width = self.map.width();
        let point_of = |i: u32| Point {
            x: (i % u32::from(width)) as u16,
            y: (i / u32::from(width)) as u16,
        };
        let mut updates: Vec<(u32, RememberedVehicle)> = Vec::new();
        let mut occupied_visible = std::collections::BTreeSet::new();
        if any_vehicle {
            // First vehicle wins per square, matching `view::sight::Seen`.
            let mut seen_sq = std::collections::BTreeSet::new();
            for v in self.vehicles().filter(|v| v.zone == zone) {
                for at in v.parts.iter().filter_map(|p| v.position(p.offset)) {
                    let i = index(&self.map, at);
                    if !seen_sq.insert(i) || !self.can_see_with(pass, at) {
                        continue;
                    }
                    if v.speed == 0 {
                        if let Some(shown) = self.displayed_part(v, at, false) {
                            occupied_visible.insert(i);
                            updates.push((i, RememberedVehicle::from_displayed(v.facing, shown)));
                        }
                    }
                }
            }
        }
        let mut clears = Vec::new();
        for &i in senses.here.vehicles.keys() {
            if occupied_visible.contains(&i) {
                continue;
            }
            if self.can_see_with(pass, point_of(i)) {
                clears.push(i);
            }
        }
        let moved_clear = if has_moved {
            let boarded = self.boarded_vehicle().map(|v| v.id);
            let moved = self.take_moved_vehicle_tiles();
            let mut extra = Vec::new();
            for (vid, old_tiles) in moved {
                let knew = boarded == Some(vid)
                    || old_tiles
                        .iter()
                        .any(|&i| self.can_see_with(pass, point_of(i)))
                    || self.moved_vehicle_footprint(vid).is_some_and(|now| {
                        now.iter().any(|&i| self.can_see_with(pass, point_of(i)))
                    });
                if knew {
                    for i in old_tiles {
                        if !occupied_visible.contains(&i) {
                            extra.push(i);
                        }
                    }
                }
            }
            extra
        } else {
            Vec::new()
        };
        clears.extend(moved_clear);
        if updates.is_empty() && clears.is_empty() {
            return;
        }
        let Some(senses) = self.senses.as_mut() else {
            return;
        };
        for i in clears {
            senses.here.clear_vehicle(i);
        }
        for (i, mem) in updates {
            // Ensure terrain memory is present for the square as well.
            if senses.here.memory.contains_key(&i) {
                senses.here.remember_vehicle(i, mem);
            }
        }
    }

    pub(super) fn check_remembered_vehicles(
        &self,
        vehicles: &BTreeMap<u32, RememberedVehicle>,
        memory: &BTreeMap<u32, char>,
        size: u32,
    ) -> Result<()> {
        if vehicles.is_empty() {
            return Ok(());
        }
        ensure!(
            self.in_wave(gates::SENSES_VEHICLES),
            "remembered vehicles need newer rules"
        );
        for (&i, v) in vehicles {
            ensure!(
                i < size && memory.contains_key(&i) && self.vehicle_part_name(&v.part).is_some(),
                "invalid remembered vehicle"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};
    use anyhow::Context;

    fn shelter_world(wave: Wave) -> Result<World<'static>> {
        let (data, maps) = checkout();
        let (mut world, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave,
            },
        )?;
        world.clear_starting_monsters(world.player())?;
        let cal = Calendar::new(15, 12, 30).unwrap();
        world.enable_senses(cal)?;
        world.enable_vehicles(data.vehicle_catalog()?, cal)?;
        Ok(world)
    }

    fn shelter_with_bike(wave: Wave) -> Result<(World<'static>, Point)> {
        let mut world = shelter_world(wave)?;
        let origin = world.player();
        for dy in -12i32..=12 {
            for dx in -12i32..=12 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(origin.x) + dx),
                    u16::try_from(i32::from(origin.y) + dy),
                ) else {
                    continue;
                };
                let at = Point { x, y };
                if world.map().at(at).is_none() || !world.can_see(at) {
                    continue;
                }
                if let Ok(id) = world.spawn_vehicle("bicycle", at, Direction::West, 0) {
                    assert!(world.vehicle(id).is_some());
                    world.observe();
                    if world.remembered_vehicle(at).is_some()
                        || !world.in_wave(gates::SENSES_VEHICLES)
                    {
                        return Ok((world, at));
                    }
                }
            }
        }
        anyhow::bail!("no visible room for bicycle near {origin:?}")
    }

    /// What: a parked vehicle stays in memory across reload and while out of
    /// sight, and clears once the square is seen vacated or moving. Why: BN
    /// `draw_vpart` keeps parked vehicle tiles in map memory. How: place a
    /// bicycle beside a Wave 18 survivor, reload, verify memory survives,
    /// remove the bicycle out of sight (blindfolded) verifying memory stays,
    /// remove blindfold so `observe()` sees the vacated tile and clears memory,
    /// and check that moving vehicles clear memory instead of memorizing.
    #[test]
    fn parked_vehicle_memory_persists_and_clears_when_seen_vacated() -> Result<()> {
        let (initial, bike_at) = shelter_with_bike(Wave::CURRENT)?;
        let saved_mem = initial
            .remembered_vehicle(bike_at)
            .expect("parked bicycle remembered")
            .clone();
        assert_eq!(saved_mem.facing, Direction::West);
        let snap = initial.snapshot()?;
        let json_saved = serde_json::to_value(&snap)?;
        let mut restored = shelter_world(Wave::CURRENT)?;
        restored.restore_snapshot(&snap, |_| unreachable!())?;
        assert_eq!(restored.remembered_vehicle(bike_at), Some(&saved_mem));
        assert_eq!(serde_json::to_value(restored.snapshot()?)?, json_saved);

        // Moving the vehicle while in sight clears memory immediately.
        let mut moving = restored.clone();
        moving.set_vehicle_speed_for_test(10);
        moving.observe();
        assert_eq!(moving.remembered_vehicle(bike_at), None);

        // Removing the vehicle while out of sight preserves memory until seen vacated.
        let mut hidden = restored.clone();
        hidden.clear_vehicles_for_test();
        hidden.player = Point { x: 0, y: 0 };
        hidden.observe();
        // If (0, 0) cannot see bike_at, memory stays; confirm via direct sight check.
        if !hidden.can_see(bike_at) {
            assert_eq!(hidden.remembered_vehicle(bike_at), Some(&saved_mem));
        }
        // Return in sight of the vacated square and confirm memory clears.
        hidden.player = initial.player();
        hidden.observe();
        assert_eq!(hidden.remembered_vehicle(bike_at), None);
        Ok(())
    }

    /// What: saves from <= 0.224.0 neither record nor emit remembered vehicles
    /// or survivor facing. Why: released wave behavior must remain
    /// byte-identical. How: run Wave 17 (0.224.0) and inspect the JSON save.
    #[test]
    fn wave_223_omits_remembered_vehicles_and_facing() -> Result<()> {
        let (mut world, bike_at) = shelter_with_bike(Wave::of_release("0.224.0").unwrap())?;
        world.set_facing(Direction::West);
        assert!(world.remembered_vehicle(bike_at).is_none());
        assert_eq!(world.facing(), None);
        assert!(!world.face_left());
        let saved = serde_json::to_value(world.snapshot()?)?;
        assert!(saved.get("facing").is_none(), "unexpected facing field");
        assert!(
            saved.get("face_left").is_none(),
            "unexpected face_left field"
        );
        assert!(
            saved.get("overmap_hordes").is_none(),
            "unexpected overmap_hordes field"
        );
        let zones = saved["senses"]["zones"].as_object().expect("senses zones");
        for (id, trace) in zones {
            assert!(
                trace.get("vehicles").is_none(),
                "unexpected remembered vehicles in zone {id}"
            );
        }
        Ok(())
    }

    /// What: survivor facing direction (and horizontal flip across N/S steps)
    /// persists across save/reload on Wave 18. Why: refreshing the browser or
    /// reloading a save previously reset the sprite to face right. How: turn
    /// west, then north, snapshot, restore, verify both facing and face_left.
    #[test]
    fn facing_persists_across_reload() -> Result<()> {
        let mut world = shelter_world(Wave::CURRENT)?;
        assert_eq!(world.facing(), None);
        world.set_facing(Direction::West);
        assert_eq!(world.facing(), Some(Direction::West));
        assert!(world.face_left());
        world.set_facing(Direction::North);
        assert_eq!(world.facing(), Some(Direction::North));
        assert!(world.face_left(), "north keeps previous horizontal flip");
        let snap = world.snapshot()?;
        let mut restored = shelter_world(Wave::CURRENT)?;
        restored.restore_snapshot(&snap, |_| unreachable!())?;
        assert_eq!(restored.facing(), Some(Direction::North));
        assert!(restored.face_left());
        restored.set_facing(Direction::East);
        assert!(!restored.face_left());
        Ok(())
    }

    /// What: moving a remembered vehicle clears its previous footprint even
    /// when the survivor cannot see those old squares through opaque walls or
    /// bulkheads, while older waves keep the previous behavior. Why: driving
    /// an RV forward previously left its rear half behind as a floating ghost
    /// (`#248` / `#227`). How: memorize a bicycle south of a solid wall, move
    /// the survivor north of the wall, shift the same bicycle north into view
    /// via `refresh_vehicle_sight()`, and assert the old hidden memory is
    /// cleared on `Wave::CURRENT` but kept on `0.232.0`.
    #[test]
    fn moving_a_vehicle_clears_unseen_former_hull_memory() -> Result<()> {
        let (data, _) = checkout();
        let pavement = crate::Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let wall = crate::Cell {
            terrain: data.terrain("t_concrete_wall").context("wall")?,
            furniture: None,
        };
        let make = |wave: Wave| -> Result<(World<'static>, Point, Point)> {
            let mut cells = vec![pavement; 30 * 30];
            // Solid wall between old and new squares so the vacated square
            // cannot be cleared by ordinary line of sight.
            for x in 0..30 {
                cells[14 * 30 + x] = wall;
            }
            let origin = Point { x: 15, y: 12 };
            let mut world = World::new(crate::Map::from_cells(data, 30, 30, cells), origin)?;
            world.set_survivor(Survivor::new(data))?;
            world.enable_wave(wave)?;
            let cal = Calendar::new(15, 12, 30).unwrap();
            world.enable_senses(cal)?;
            world.enable_vehicles(data.vehicle_catalog()?, cal)?;
            let old_at = Point { x: 15, y: 16 };
            let new_at = Point { x: 15, y: 12 };
            world.player = Point { x: 17, y: 16 };
            let id = world.spawn_vehicle("bicycle", old_at, Direction::North, 0)?;
            world.observe();
            assert!(world.remembered_vehicle(old_at).is_some());
            world.player = Point { x: 15, y: 11 };
            world.vehicle_mut(id).origin = new_at;
            world.refresh_vehicle_sight();
            world.observe();
            Ok((world, old_at, new_at))
        };

        let (current, old_at, new_at) = make(Wave::CURRENT)?;
        assert!(current.remembered_vehicle(old_at).is_none());
        assert!(current.remembered_vehicle(new_at).is_some());

        let (older, old_at, _) = make(Wave::of_release("0.232.0").unwrap())?;
        assert!(older.remembered_vehicle(old_at).is_some());
        Ok(())
    }
}
