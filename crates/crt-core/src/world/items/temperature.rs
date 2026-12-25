//! BN expresses rot as seconds at 18°C. Accumulate only the difference
//! from that clock so old saves and imported food ages retain their units.
use super::{Batch, Ground, World};
use crate::{Point, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::collections::BTreeMap;

const HOUR: i128 = 3600;
const HOT: u32 = 21240;
/// src/rot/rot_calculation.cpp, indexed by the nearest whole °C.
const RATES: [u32; 41] = [
    0, 372, 744, 1118, 1219, 1273, 1388, 1514, 1651, 1800, 1880, 2050, 2235, 2438, 2658, 2776,
    3027, 3301, 3600, 3926, 4100, 4471, 4875, 5317, 5798, 6054, 6602, 7200, 7852, 8562, 8941, 9751,
    10633, 11595, 12645, 13205, 14400, 15703, 17125, 18674, 19501,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FoodStorage {
    Ambient,
    Fridge,
    Freezer,
    RootCellar,
    Heater,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FoodTemperature {
    pub storage: FoodStorage,
    pub temperature_c: i16,
    /// Seconds of room-temperature ageing per elapsed hour, zero when paused.
    pub rot_per_hour: u32,
}

impl FoodStorage {
    pub(in crate::world) fn at(self, ambient: f32, paused: bool) -> FoodTemperature {
        let temp = match self {
            Self::Ambient => ambient,
            Self::Fridge => ambient.min(2.),
            Self::Freezer => ambient.min(-5.),
            Self::RootCellar => 6.,
            Self::Heater => ambient.max(21.),
        };
        let temperature_c = temp.round() as i16;
        let rot_per_hour = if paused || temp < 0. {
            0
        } else if temp > 40. {
            HOT
        } else {
            RATES[temperature_c as usize]
        };
        FoodTemperature {
            storage: self,
            temperature_c,
            rot_per_hour,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct FoodClock {
    /// Keep parked maps shared across previews. Materialize their changes
    /// in a snapshot or on entry, keyed by the immutable first batch id.
    parked: BTreeMap<u64, i128>,
}

impl FoodClock {
    pub(super) fn pending(&self, id: u64) -> i128 {
        self.parked.get(&id).copied().unwrap_or(0)
    }
}

impl Batch {
    fn ages(&self, world: &World<'_>) -> bool {
        let item = self.contents.map_or(self.kind, |l| l.kind);
        world
            .map
            .catalog()
            .food_stats(item)
            .is_some_and(|s| s.spoils_seconds > 0)
            && !self.preserved(world)
    }

    pub(super) fn preserved(&self, world: &World<'_>) -> bool {
        world.tracks_seals()
            && self.contents.is_some()
            && world
                .item_definition(self.kind)
                .is_some_and(|d| d.preserves && d.unseals_into.is_some())
    }

    pub(super) fn food_age(&self, clock: u64) -> u64 {
        let scaled = (i128::from(clock) - self.born_at) * HOUR + self.rot_delta;
        (scaled / (HOUR * i128::from(MOVES_PER_TURN))) as u64
    }

    pub(super) fn validate_rot(&self, world: &World<'_>) -> Result<()> {
        if self.rot_delta == 0 {
            return Ok(());
        }
        let elapsed = i128::from(world.elapsed_moves);
        // A weighted mix can round its birth time down by a fraction
        // of one move. Check bounds before adding untrusted save values.
        ensure!(
            world.food_temperature_enabled()
                && elapsed > 0
                && self.ages(world)
                && (-elapsed * HOUR - HOUR + 1..=elapsed * (i128::from(HOT) - HOUR))
                    .contains(&self.rot_delta)
                && (elapsed - self.born_at) * HOUR + self.rot_delta >= 0,
            "invalid temperature-adjusted food age"
        );
        Ok(())
    }

    /// Blend the two ages by charge count. Keep the old birth-time rounding
    /// exactly for liquids without a temperature correction.
    pub(super) fn mix_age(&mut self, born: i128, delta: i128, n: u16, total: u16) {
        let (n, total) = (i128::from(n), i128::from(total));
        let old = total - n;
        let next = (old * self.born_at + n * born).div_euclid(total);
        if self.rot_delta != 0 || delta != 0 {
            let scaled = old * (self.rot_delta - self.born_at * HOUR) + n * (delta - born * HOUR);
            self.rot_delta = scaled.div_euclid(total) + next * HOUR;
        }
        self.born_at = next;
    }
}

impl World<'_> {
    pub fn enable_food_temperature(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.needs.is_some()
                && self.environment.is_some()
                && !self.food_temperature_enabled(),
            "food temperature requires a fresh world with needs and weather"
        );
        self.items.food_clock = Some(FoodClock::default());
        Ok(())
    }

    pub fn food_temperature_enabled(&self) -> bool {
        self.items.food_clock.is_some()
    }

    pub(in crate::world) fn food_temperature_at(
        &self,
        zone: &str,
        position: Option<Point>,
        paused: bool,
    ) -> FoodTemperature {
        let map = self.zone_map(zone).expect("food location");
        let storage = match position.and_then(|p| map.at(p)) {
            Some(c) if c.terrain.id == "t_rootcellar" => FoodStorage::RootCellar,
            Some(c) if c.furniture.is_some_and(|f| f.flags.contains("FREEZER")) => {
                FoodStorage::Freezer
            }
            Some(c) if c.furniture.is_some_and(|f| f.flags.contains("FRIDGE")) => {
                FoodStorage::Fridge
            }
            _ => FoodStorage::Ambient,
        };
        self.rotted(storage.at(
            self.ambient_temperature_at(zone, position.unwrap_or(self.player)),
            paused,
        ))
    }

    /// ROT_RATE of an imported world speeds up or slows down every spoilage.
    pub(in crate::world) fn rotted(&self, mut at: FoodTemperature) -> FoodTemperature {
        at.rot_per_hour = self.world_options().rot_rate(at.rot_per_hour);
        at
    }

    pub(in crate::world) fn resume_food_temperature(&mut self, ground: &mut Ground) {
        let Some(clock) = &mut self.items.food_clock else {
            return;
        };
        for (&id, b) in &mut ground.batches {
            b.rot_delta += clock.parked.remove(&id).unwrap_or(0);
        }
    }

    /// BN `item::is_in_preserving_container` (`src/rot/item_rot.cpp:74-83`).
    pub(in crate::world) fn in_preserving_container(&self, id: u64) -> bool {
        if !self.in_wave(crate::world::gates::B_SEALED_CANS) {
            return false;
        }
        let mut parent = self.items.nested.parent(id);
        while let Some(p) = parent {
            let kind = self
                .items
                .nested
                .get(p)
                .or_else(|| self.items.cargo.get(&p))
                .copied()
                .or_else(|| self.items.batch(p).map(|(_, b)| b))
                .or_else(|| {
                    self.zones
                        .parked
                        .values()
                        .find_map(|z| z.ground.batches.get(&p).copied())
                })
                .map(|b| b.kind);
            if kind
                .and_then(|kind| self.item_definition(kind))
                .is_some_and(|d| d.preserves)
            {
                return true;
            }
            parent = self.items.nested.parent(p);
        }
        false
    }

    /// BN `mark_rot_checked_now` on perishable descendants that just left a
    /// preserving container (`B_SEALED_CANS`). Stops at nested preserving
    /// containers so their own contents stay frozen until opened.
    pub(in crate::world) fn release_preserved_children(&mut self, id: u64) {
        if !self.in_wave(crate::world::gates::B_SEALED_CANS) || self.in_preserving_container(id) {
            return;
        }
        let now = i128::from(self.elapsed_moves);
        let mut stack = self.items.nested.children(id).to_vec();
        while let Some(child) = stack.pop() {
            let Some(batch) = self.items.nested.get(child).copied() else {
                continue;
            };
            let edible = batch.contents.map_or(batch.kind, |l| l.kind);
            let spoils = self
                .map
                .catalog()
                .food_stats(edible)
                .is_some_and(|s| s.spoils_seconds > 0);
            let preserves = self
                .item_definition(batch.kind)
                .is_some_and(|d| d.preserves);
            if spoils && !batch.preserved(self) {
                if let Some(slot) = self.items.nested.get_mut(child) {
                    slot.born_at += now;
                }
            }
            if !preserves {
                stack.extend_from_slice(self.items.nested.children(child));
            }
        }
    }

    /// Append aging food inside `id`, at any depth, skipping subtrees inside a
    /// preserving container (`B_SEALED_CANS`, BN `item::is_in_preserving_container`)
    /// and avoiding allocation for non-containers.
    fn push_aging_inside(&self, id: u64, root: &Batch, out: &mut Vec<u64>, stack: &mut Vec<u64>) {
        let direct = self.items.nested.children(id);
        if direct.is_empty() {
            return;
        }
        let seals = self.in_wave(crate::world::gates::B_SEALED_CANS);
        if seals && self.item_definition(root.kind).is_some_and(|d| d.preserves) {
            return;
        }
        stack.clear();
        stack.extend_from_slice(direct);
        while let Some(child) = stack.pop() {
            let Some(batch) = self.items.nested.get(child) else {
                continue;
            };
            if batch.ages(self) {
                out.push(child);
            }
            if !seals
                || !self
                    .item_definition(batch.kind)
                    .is_some_and(|d| d.preserves)
            {
                let kids = self.items.nested.children(child);
                if !kids.is_empty() {
                    stack.extend_from_slice(kids);
                }
            }
        }
    }

    /// Use the climate and operating appliances from the beginning of this
    /// interval, before weather and grid updates switch to the next minute.
    pub(in crate::world) fn advance_food_temperature(&mut self, start: u64) {
        let Some(mut clock) = self.items.food_clock.take() else {
            // A tank has its own absolute rot clock. Vehicles without
            // cargo refrigeration still age the contents of their tanks.
            self.advance_tank_liquids(start, &Default::default());
            return;
        };
        let moves = i128::from(self.elapsed_moves - start);
        let correction = |t: FoodTemperature| moves * (i128::from(t.rot_per_hour) - HOUR);
        let mut active = Vec::new();
        // Food inside an item has the place of the outermost item.
        let mut inside = Vec::new();
        let mut children = Vec::new();
        let mut stack = Vec::new();
        for (&id, b) in &self.items.batches {
            children.clear();
            self.push_aging_inside(id, b, &mut children, &mut stack);
            let ages = b.ages(self);
            if ages || !children.is_empty() {
                let delta =
                    correction(self.food_temperature_at(self.active_zone(), b.position, false));
                if ages {
                    active.push((id, delta));
                }
                inside.extend(children.iter().map(|&child| (child, delta)));
            }
        }
        for (zone, parked) in &self.zones.parked {
            for (&id, b) in &parked.ground.batches {
                children.clear();
                self.push_aging_inside(id, b, &mut children, &mut stack);
                let ages = b.ages(self);
                if ages || !children.is_empty() {
                    let delta = correction(self.food_temperature_at(zone, b.position, false));
                    if delta != 0 && ages {
                        *clock.parked.entry(id).or_default() += delta;
                    }
                    // The nested table is not part of the shared floor, so
                    // its correction does not wait in the clock.
                    inside.extend(children.iter().map(|&child| (child, delta)));
                }
            }
        }
        // Use the same complete seconds as the lamps and solar panels.
        // A long action can straddle a blackout, including on parked maps.
        let refrigerated = self.vehicle_refrigeration_enabled();
        let outages = if refrigerated {
            self.advance_vehicle_power(start)
        } else {
            Default::default()
        };
        self.advance_tank_liquids(start, &outages);
        let mut cargo = Vec::new();
        for v in self.vehicles().filter(|v| !v.cargo.is_empty()) {
            if refrigerated {
                for (&id, &part) in v.cargo.iter().zip(&v.cargo_parts) {
                    let batch = &self.items.cargo[&id];
                    children.clear();
                    self.push_aging_inside(id, batch, &mut children, &mut stack);
                    let ages = batch.ages(self);
                    if !ages && children.is_empty() {
                        continue;
                    }
                    let current =
                        self.compartment_temperature(v, part, v.cooling_parts.contains(&part));
                    let mut delta = correction(current);
                    if let Some((at, _)) = outages
                        .get(&v.id)
                        .filter(|(_, running)| running.contains(&part))
                    {
                        let cooled = self.compartment_temperature(v, part, true);
                        delta += i128::from(*at - start)
                            * (i128::from(cooled.rot_per_hour) - i128::from(current.rot_per_hour));
                    }
                    if ages {
                        cargo.push((id, delta));
                    }
                    inside.extend(children.iter().map(|&child| (child, delta)));
                }
                continue;
            }
            let mode = if self.engine_heater_on(v) {
                FoodStorage::Heater
            } else {
                FoodStorage::Ambient
            };
            let mut delta = None;
            for &id in &v.cargo {
                let batch = &self.items.cargo[&id];
                children.clear();
                self.push_aging_inside(id, batch, &mut children, &mut stack);
                let ages = batch.ages(self);
                if !ages && children.is_empty() {
                    continue;
                }
                let d = *delta.get_or_insert_with(|| {
                    correction(
                        self.rotted(mode.at(self.ambient_temperature_at(&v.zone, v.origin), false)),
                    )
                });
                if ages {
                    cargo.push((id, d));
                }
                inside.extend(children.iter().map(|&child| (child, d)));
            }
        }
        for (id, delta) in active {
            self.items
                .batches
                .get_mut(&id)
                .expect("active food")
                .rot_delta += delta;
        }
        for (id, delta) in inside {
            self.items
                .nested
                .get_mut(id)
                .expect("nested food")
                .rot_delta += delta;
        }
        for (id, delta) in cargo {
            self.items
                .cargo
                .get_mut(&id)
                .expect("vehicle food")
                .rot_delta += delta;
        }
        self.items.food_clock = Some(clock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    fn world(wave: Wave) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 7).unwrap();
        w.enable_food_temperature().unwrap();
        w
    }

    /// What: `B_SEALED_CANS` stops rot for nested solids inside a preserving
    /// container, releases `born_at` exactly once on `shatter`, and keeps
    /// release `0.209.0` aging unchanged.
    /// Why: BN `item::is_in_preserving_container` applies only in the new wave,
    /// and `open_vessel` + `unwrap_item` must not double-add `elapsed_moves`.
    /// How: nest `can_beans` in `can_medium`, advance 2 days at both waves,
    /// and shatter the current-wave can on the floor.
    #[test]
    fn preserving_container_stops_rot_only_in_b_sealed_cans() {
        let mut old = world(Wave::of_release("0.209.0").unwrap());
        let mut cur = world(Wave::CURRENT);
        let setup = |w: &mut World<'static>| {
            let can = w
                .give_starting_item(w.map.catalog().item_kind("can_medium").unwrap())
                .unwrap();
            let beans = w
                .give_starting_item(w.map.catalog().item_kind("can_beans").unwrap())
                .unwrap();
            w.nest(beans, can);
            let outer = w.items.isolate(can);
            outer.position = Some(HERE);
            let kind = outer.kind;
            w.items.quantities.get_mut(&kind).unwrap().carried -= 1;
            w.items.add_ground(HERE, kind, 1);
            (can, beans)
        };
        let (old_can, old_beans) = setup(&mut old);
        let (cur_can, cur_beans) = setup(&mut cur);
        let (outer, inner, pea) = (
            cur.give_starting_item(cur.map.catalog().item_kind("can_medium").unwrap())
                .unwrap(),
            cur.give_starting_item(cur.map.catalog().item_kind("can_medium").unwrap())
                .unwrap(),
            cur.give_starting_item(cur.map.catalog().item_kind("can_beans").unwrap())
                .unwrap(),
        );
        cur.nest(pea, inner);
        cur.nest(inner, outer);
        let day = 86_400 * MOVES_PER_TURN;
        old.advance_time(2 * day).unwrap();
        cur.advance_time(2 * day).unwrap();
        // Old wave still adjusted rot_delta inside the sealed can.
        assert_ne!(old.items.nested.get(old_beans).unwrap().rot_delta, 0);
        assert!(old.items.nested.get(old_can).is_none());
        // Current wave kept nested beans frozen.
        assert_eq!(cur.items.nested.get(cur_beans).unwrap().born_at, 0);
        assert_eq!(cur.items.nested.get(cur_beans).unwrap().rot_delta, 0);
        // Shattering unseals and sets born_at once (not 2x elapsed_moves).
        cur.shatter(cur_can, HERE);
        let now = i128::from(cur.elapsed_moves);
        assert_eq!(cur.items.batches.get(&cur_beans).unwrap().born_at, now);
        // Opening an inner preserving can while inside an outer preserving can
        // must not advance born_at early (would double-add when the outer opens).
        cur.release_preserved_children(inner);
        assert_eq!(cur.items.nested.get(pea).unwrap().born_at, 0);
        cur.release_preserved_children(outer);
        assert_eq!(cur.items.nested.get(pea).unwrap().born_at, 0);
        cur.open_vessel(outer);
        assert_eq!(cur.items.nested.get(pea).unwrap().born_at, 0);
    }

    /// What: `push_aging_inside` matches recursive aging traversal for empty items,
    /// open containers holding nested food, and sealed preserving containers.
    /// Why: reusing buffers with an early empty-children return must not drop or
    /// duplicate aging descendants across loop iterations.
    /// How: nest `can_beans` in an open `backpack` and a sealed `can_medium`, plus
    /// an empty `rock`, and compare `push_aging_inside` outputs across repeated calls.
    #[test]
    fn push_aging_inside_matches_nested_and_sealed_rules() {
        let mut w = world(Wave::CURRENT);
        let rock = w
            .give_starting_item(w.map.catalog().item_kind("rock").unwrap())
            .unwrap();
        let bag = w
            .give_starting_item(w.map.catalog().item_kind("backpack").unwrap())
            .unwrap();
        let loose_beans = w
            .give_starting_item(w.map.catalog().item_kind("can_beans").unwrap())
            .unwrap();
        let can = w
            .give_starting_item(w.map.catalog().item_kind("can_medium").unwrap())
            .unwrap();
        let sealed_beans = w
            .give_starting_item(w.map.catalog().item_kind("can_beans").unwrap())
            .unwrap();
        w.nest(loose_beans, bag);
        w.nest(sealed_beans, can);
        let (mut out, mut stack) = (Vec::new(), Vec::new());
        let rock_b = w.items.batch(rock).unwrap().1;
        w.push_aging_inside(rock, &rock_b, &mut out, &mut stack);
        assert!(out.is_empty());
        let bag_b = w.items.batch(bag).unwrap().1;
        w.push_aging_inside(bag, &bag_b, &mut out, &mut stack);
        assert_eq!(out, vec![loose_beans]);
        out.clear();
        let can_b = w.items.batch(can).unwrap().1;
        w.push_aging_inside(can, &can_b, &mut out, &mut stack);
        assert!(out.is_empty());
    }
}
