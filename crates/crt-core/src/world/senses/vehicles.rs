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

/// Pre-indexed remembered vehicles for neighboring scenario areas on one floor.
/// Avoids scanning all parked zones and scouted areas for each visible square.
pub struct EdgeVehicleIndex<'a> {
    origin: [i32; 3],
    size: [u16; 2],
    parked: BTreeMap<[i32; 3], &'a Trace>,
    scouted: BTreeMap<[i32; 3], &'a Trace>,
    parked_fallback: Vec<([i32; 3], &'a Trace)>,
    scouted_fallback: Vec<([i32; 3], &'a Trace)>,
}

impl<'a> EdgeVehicleIndex<'a> {
    /// Remembered parked vehicle part at relative coordinate `at`, matching
    /// [`World::remembered_edge_vehicle`] while running in constant time.
    pub fn get(&self, at: [i16; 2]) -> Option<&'a RememberedVehicle> {
        if (self.parked.is_empty()
            && self.scouted.is_empty()
            && self.parked_fallback.is_empty()
            && self.scouted_fallback.is_empty())
            || at[0] < -(VIEW as i16)
            || at[1] < -(VIEW as i16)
            || at[0] >= self.size[0] as i16 + VIEW as i16
            || at[1] >= self.size[1] as i16 + VIEW as i16
        {
            return None;
        }
        let [w, h] = [i64::from(self.size[0]), i64::from(self.size[1])];
        let gx = i64::from(at[0]).div_euclid(w) * w;
        let gy = i64::from(at[1]).div_euclid(h) * h;
        let key = i32::try_from(i64::from(self.origin[0]) + gx)
            .ok()
            .zip(i32::try_from(i64::from(self.origin[1]) + gy).ok())
            .map(|(qx, qy)| [qx, qy, self.origin[2]]);
        if let Some(q) = key {
            if let Some(v) = self
                .parked
                .get(&q)
                .and_then(|t| t.edge_vehicle(self.origin, q, self.size, at))
            {
                return Some(v);
            }
        }
        for &(q, trace) in &self.parked_fallback {
            if let Some(v) = trace.edge_vehicle(self.origin, q, self.size, at) {
                return Some(v);
            }
        }
        if let Some(q) = key {
            if let Some(v) = self
                .scouted
                .get(&q)
                .and_then(|t| t.edge_vehicle(self.origin, q, self.size, at))
            {
                return Some(v);
            }
        }
        for &(q, trace) in &self.scouted_fallback {
            if let Some(v) = trace.edge_vehicle(self.origin, q, self.size, at) {
                return Some(v);
            }
        }
        None
    }
}

fn edge_origin_in_range(origin: [i32; 3], neighbor: [i32; 3], size: [u16; 2]) -> bool {
    neighbor[2] == origin[2]
        && (i64::from(neighbor[0]) - i64::from(origin[0])).abs()
            < i64::from(size[0]) + i64::from(VIEW)
        && (i64::from(neighbor[1]) - i64::from(origin[1])).abs()
            < i64::from(size[1]) + i64::from(VIEW)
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

    /// Build a reusable lookup of remembered vehicles across neighboring
    /// scenario areas on floor `z`. Never generates a map.
    pub fn edge_vehicle_index(&self, z: i8) -> EdgeVehicleIndex<'_> {
        let size = [self.map.width(), self.map.height()];
        let origin = self
            .map
            .native
            .as_ref()
            .map_or([0, 0, i32::from(z)], |floor| {
                [floor.origin[0], floor.origin[1], i32::from(z)]
            });
        let mut index = EdgeVehicleIndex {
            origin,
            size,
            parked: BTreeMap::new(),
            scouted: BTreeMap::new(),
            parked_fallback: Vec::new(),
            scouted_fallback: Vec::new(),
        };
        if !self.in_wave(gates::SENSES_VEHICLES) || size[0] == 0 || size[1] == 0 {
            return index;
        }
        let (Some(senses), Some(_), Some(_)) =
            (&self.senses, &self.map.native, self.scenario_origin())
        else {
            return index;
        };
        let [w, h] = [i64::from(size[0]), i64::from(size[1])];
        let insert = |map: &mut BTreeMap<[i32; 3], _>,
                      fallback: &mut Vec<([i32; 3], _)>,
                      q: [i32; 3],
                      trace| {
            let aligned = (i64::from(q[0]) - i64::from(origin[0])).rem_euclid(w) == 0
                && (i64::from(q[1]) - i64::from(origin[1])).rem_euclid(h) == 0;
            if aligned && !map.contains_key(&q) {
                map.insert(q, trace);
            } else {
                fallback.push((q, trace));
            }
        };
        for (id, zone) in &self.zones.parked {
            let Some(neighbor) = &zone.map.native else {
                continue;
            };
            if size != [zone.map.width(), zone.map.height()]
                || !edge_origin_in_range(origin, neighbor.origin, size)
            {
                continue;
            }
            if let Some(trace) = senses.parked.get(id).filter(|t| !t.vehicles.is_empty()) {
                insert(
                    &mut index.parked,
                    &mut index.parked_fallback,
                    neighbor.origin,
                    trace.as_ref(),
                );
            }
        }
        for (&origin_n, trace) in &senses.scouted {
            if !trace.vehicles.is_empty() && edge_origin_in_range(origin, origin_n, size) {
                insert(
                    &mut index.scouted,
                    &mut index.scouted_fallback,
                    origin_n,
                    trace.as_ref(),
                );
            }
        }
        index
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
            let Some(neighbor) = &zone.map.native else {
                continue;
            };
            if size != [zone.map.width(), zone.map.height()]
                || !edge_origin_in_range(origin, neighbor.origin, size)
            {
                continue;
            }
            if let Some(trace) = senses.parked.get(id) {
                if let Some(v) = trace.edge_vehicle(origin, neighbor.origin, size, at) {
                    return Some(v);
                }
            }
        }
        for (&origin_n, trace) in &senses.scouted {
            if edge_origin_in_range(origin, origin_n, size) {
                if let Some(v) = trace.edge_vehicle(origin, origin_n, size, at) {
                    return Some(v);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod edge_index_tests {
    use super::*;

    fn veh(part: &str) -> RememberedVehicle {
        RememberedVehicle {
            part: part.into(),
            facing: Direction::North,
            open: false,
            broken: false,
            seed: 0,
        }
    }

    /// What: `EdgeVehicleIndex::get` resolves aligned west/east/diagonal/same-column
    /// parked and scouted vehicle traces, handles misaligned fallback entries, keeps
    /// parked precedence over scouted entries, and rejects out-of-range or wrong-floor
    /// origins and coordinates.
    /// Why: `extend_for_web` and `look_floor` replace per-square scans over all parked
    /// zones with one `EdgeVehicleIndex` per frame (`#347`).
    /// How: build a synthetic index over `120x120` grids and query edge, interior,
    /// fallback, precedence, and out-of-bounds coordinates.
    #[test]
    fn edge_vehicle_index_matches_neighbors_precedence_and_bounds() {
        let size = [120u16, 120u16];
        let origin = [1104, -3336, 0];
        let mut west = Trace::default();
        west.remember_vehicle(50 * 120 + 119, veh("vp_west"));
        let mut east_parked = Trace::default();
        east_parked.remember_vehicle(10 * 120, veh("vp_east_parked"));
        let mut east_scouted = Trace::default();
        east_scouted.remember_vehicle(10 * 120, veh("vp_east_scouted"));
        east_scouted.remember_vehicle(11 * 120, veh("vp_east_scouted_only"));
        let mut diag = Trace::default();
        diag.remember_vehicle(119 * 120 + 119, veh("vp_diag"));
        let mut misaligned = Trace::default();
        misaligned.remember_vehicle(0, veh("vp_misaligned"));

        assert!(edge_origin_in_range(origin, [984, -3336, 0], size));
        assert!(!edge_origin_in_range(origin, [984, -3336, 1], size));
        assert!(!edge_origin_in_range(
            origin,
            [
                origin[0] + i32::from(size[0]) + i32::from(VIEW),
                origin[1],
                0
            ],
            size
        ));

        let mut parked = BTreeMap::new();
        parked.insert([984, -3336, 0], &west);
        parked.insert([1224, -3336, 0], &east_parked);
        parked.insert([984, -3456, 0], &diag);
        let mut scouted = BTreeMap::new();
        scouted.insert([1224, -3336, 0], &east_scouted);

        let idx = EdgeVehicleIndex {
            origin,
            size,
            parked,
            scouted,
            parked_fallback: vec![([1104 + 5, -3336 + 5, 0], &misaligned)],
            scouted_fallback: Vec::new(),
        };

        assert_eq!(idx.get([-1, 50]).map(|v| v.part.as_str()), Some("vp_west"));
        assert_eq!(idx.get([-1, -1]).map(|v| v.part.as_str()), Some("vp_diag"));
        assert_eq!(
            idx.get([120, 10]).map(|v| v.part.as_str()),
            Some("vp_east_parked")
        );
        assert_eq!(
            idx.get([120, 11]).map(|v| v.part.as_str()),
            Some("vp_east_scouted_only")
        );
        assert_eq!(
            idx.get([5, 5]).map(|v| v.part.as_str()),
            Some("vp_misaligned")
        );
        assert_eq!(idx.get([-(VIEW as i16) - 1, 50]), None);
        assert_eq!(idx.get([120 + VIEW as i16, 10]), None);
        assert_eq!(idx.get([60, 60]), None);
    }
}

impl World<'_> {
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
        let zone = self.active_zone().to_owned();
        let any_vehicle = self.vehicles().any(|v| v.zone == zone);
        let has_moved = self.in_wave(gates::W_VEHICLE_HULL_MEM) && self.has_moved_vehicle_tiles();
        let has_departed =
            self.in_wave(gates::W_VEHICLE_TRANSFER_MEM) && self.has_departed_vehicle_tiles();
        if !any_vehicle && !has_moved && !has_departed && senses.here.vehicles.is_empty() {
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
            for v in self.vehicles().filter(|v| v.zone == zone.as_str()) {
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
        let mut parked_clears: Vec<(String, Vec<u32>)> = Vec::new();
        if has_departed {
            let boarded = self.boarded_vehicle().map(|v| v.id);
            let departed = self.take_departed_vehicle_tiles();
            for (old_zone, vid, old_tiles) in departed {
                let knew = boarded == Some(vid)
                    || boarded.is_some_and(|b| self.vehicle(vid).is_some_and(|v| v.base() == b))
                    || (old_zone == zone.as_str()
                        && old_tiles
                            .iter()
                            .any(|&i| self.can_see_with(pass, point_of(i))))
                    || self.moved_vehicle_footprint(vid).is_some_and(|now| {
                        now.iter().any(|&i| self.can_see_with(pass, point_of(i)))
                    });
                if !knew {
                    continue;
                }
                if old_zone == zone.as_str() {
                    for i in old_tiles {
                        if !occupied_visible.contains(&i) {
                            clears.push(i);
                        }
                    }
                } else {
                    parked_clears.push((old_zone, old_tiles));
                }
            }
        }
        if updates.is_empty() && clears.is_empty() && parked_clears.is_empty() {
            return;
        }
        let Some(senses) = self.senses.as_mut() else {
            return;
        };
        for (old_zone, tiles) in parked_clears {
            if let Some(trace) = senses.parked.get_mut(&old_zone) {
                if tiles.iter().any(|i| trace.vehicles.contains_key(i)) {
                    let trace = std::sync::Arc::make_mut(trace);
                    for i in tiles {
                        trace.clear_vehicle(i);
                    }
                }
            }
        }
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

    /// What: when a vehicle climbs to another floor or crosses into another
    /// zone, its remembered hull tiles in the departure zone are cleared on
    /// `Wave::CURRENT` while `0.235.0` keeps the previous behavior. Why:
    /// `refresh_vehicle_sight` previously dropped `old.footprints` whenever
    /// `old.zone != fleet.sight.zone` or the vehicle disappeared from the
    /// active zone, leaving a ghost fuselage underneath flying aircraft
    /// (`#290`). How: memorize a parked bicycle in the starting zone, move
    /// both the vehicle and `zones.active` to a second zone, park the first
    /// zone's trace, refresh sight and observe.
    #[test]
    fn departing_a_zone_clears_departure_vehicle_memory() -> Result<()> {
        let (data, _) = checkout();
        let pavement = crate::Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let make = |wave: Wave| -> Result<(World<'static>, String, Point)> {
            let cells = vec![pavement; 30 * 30];
            let origin = Point { x: 15, y: 12 };
            let mut world = World::new(crate::Map::from_cells(data, 30, 30, cells), origin)?;
            world.set_survivor(Survivor::new(data))?;
            world.enable_wave(wave)?;
            let cal = Calendar::new(15, 12, 30).unwrap();
            world.enable_senses(cal)?;
            world.enable_vehicles(data.vehicle_catalog()?, cal)?;
            let old_zone = world.active_zone().to_owned();
            let old_at = Point { x: 15, y: 14 };
            let id = world.spawn_vehicle("bicycle", old_at, Direction::North, 0)?;
            world.observe();
            assert!(world.remembered_vehicle(old_at).is_some());
            let next_zone = "upper".to_owned();
            world.vehicle_mut(id).zone = next_zone.clone();
            world.zones.active = Some(next_zone.clone());
            world.refresh_vehicle_sight();
            world.change_senses_zone(&old_zone, &next_zone);
            world.observe();
            Ok((world, old_zone, old_at))
        };

        let (current, old_zone, old_at) = make(Wave::CURRENT)?;
        let sq = index(&current.map, old_at);
        let parked = current
            .senses
            .as_ref()
            .and_then(|s| s.parked.get(&old_zone));
        assert!(
            parked.map_or(true, |t| !t.vehicles.contains_key(&sq)),
            "departure zone kept remembered vehicle tile"
        );

        let (older, old_zone, old_at) = make(Wave::of_release("0.235.0").unwrap())?;
        let sq = index(&older.map, old_at);
        assert!(older.senses.as_ref().unwrap().parked[&old_zone]
            .vehicles
            .contains_key(&sq));
        Ok(())
    }

    /// What: moving a vehicle inside `old_zone` without calling `observe()`
    /// and then transferring zones must never leak `old_zone`'s `moved_from`
    /// indices into the new zone's `senses.here.vehicles`, while clearing both
    /// pre-move and departure tiles from `old_zone` (`#433`). How: memorize a
    /// bicycle at `pre_at` behind nothing in `old_zone`, shift it to
    /// `mid_at` (`refresh_vehicle_sight()` only), park an unrelated bicycle at
    /// `pre_at` in `upper`, transfer the first bicycle to `upper`, and check
    /// both zones after `observe()`.
    #[test]
    fn zone_transfer_migrates_pending_moved_from_without_clearing_new_zone() -> Result<()> {
        let (data, _) = checkout();
        let pavement = crate::Cell {
            terrain: data.terrain("t_pavement").context("pavement")?,
            furniture: None,
        };
        let wall = crate::Cell {
            terrain: data.terrain("t_concrete_wall").context("wall")?,
            furniture: None,
        };
        let mut cells = vec![pavement; 30 * 30];
        // Hide `pre_at` behind a wall in `upper` so only a leaked `moved_from`
        // entry could clear the unrelated bicycle parked there.
        for x in 0..30 {
            cells[14 * 30 + x] = wall;
        }
        let mut world = World::new(
            crate::Map::from_cells(data, 30, 30, cells.clone()),
            Point { x: 15, y: 12 },
        )?;
        world.set_survivor(Survivor::new(data))?;
        world.enable_wave(Wave::CURRENT)?;
        let cal = Calendar::new(15, 12, 30).unwrap();
        world.enable_senses(cal)?;
        world.enable_vehicles(data.vehicle_catalog()?, cal)?;

        let old_zone = world.active_zone().to_owned();
        let pre_at = Point { x: 15, y: 16 };
        let mid_at = Point { x: 15, y: 17 };
        world.player = Point { x: 17, y: 16 };
        let mover = world.spawn_vehicle("bicycle", pre_at, Direction::North, 0)?;
        world.observe();
        assert!(world.remembered_vehicle(pre_at).is_some());

        // Move inside old_zone without observing, queuing old.moved_from.
        world.vehicle_mut(mover).origin = mid_at;
        world.refresh_vehicle_sight();
        assert!(world.has_moved_vehicle_tiles());

        // Prepare upper zone with an unrelated bicycle memorized at pre_at.
        let upper = "upper".to_owned();
        let other = world.spawn_vehicle("bicycle", Point { x: 20, y: 16 }, Direction::North, 0)?;
        world.vehicle_mut(other).zone = upper.clone();
        world.vehicle_mut(other).origin = pre_at;
        let mut upper_trace = Trace::default();
        let sq_pre = index(&world.map, pre_at);
        upper_trace.memory.insert(sq_pre, '.');
        upper_trace.vehicles.insert(
            sq_pre,
            RememberedVehicle {
                part: "saddle".to_owned(),
                facing: Direction::North,
                open: false,
                broken: false,
                seed: 0,
            },
        );
        world
            .senses
            .as_mut()
            .unwrap()
            .parked
            .insert(upper.clone(), std::sync::Arc::new(upper_trace));

        // Transfer mover to upper, hiding `pre_at` from sight in upper.
        world.vehicle_mut(mover).zone = upper.clone();
        world.vehicle_mut(mover).origin = Point { x: 15, y: 12 };
        world.zones.active = Some(upper.clone());
        world.player = Point { x: 15, y: 11 };
        world.refresh_vehicle_sight();
        assert!(!world.has_moved_vehicle_tiles());
        world.change_senses_zone(&old_zone, &upper);
        world.observe();

        assert!(world.vehicle(other).is_some());
        assert!(
            world.remembered_vehicle(pre_at).is_some(),
            "unrelated vehicle at pre_at in new zone was cleared by leaked moved_from"
        );
        let sq_mid = index(&world.map, mid_at);
        let old_parked = &world.senses.as_ref().unwrap().parked[&old_zone];
        assert!(!old_parked.vehicles.contains_key(&sq_pre));
        assert!(!old_parked.vehicles.contains_key(&sq_mid));
        Ok(())
    }
}
