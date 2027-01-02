//! BN expresses rot as seconds at 18°C. Accumulate only the difference
//! from that clock so old saves and imported food ages retain their units.
use super::{Batch, Ground, World};
use crate::{Point, MOVES_PER_TURN};
use anyhow::{ensure, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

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
    /// The rot of an hour in the warmest weather, from which BN tells how long
    /// food keeps at least (`item::minimum_freshness_duration`).
    pub fn most_rot_per_hour(self) -> u32 {
        self.at(40., false).rot_per_hour
    }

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

#[derive(Clone, Debug)]
struct AgingEntry {
    id: u64,
    position: Option<Point>,
    ages: bool,
    children: Vec<u64>,
}

#[derive(Clone, Debug)]
struct ActiveCache {
    batches_rev: (u64, u64),
    nested_rev: u64,
    entries: Arc<Vec<AgingEntry>>,
    has_carried: bool,
    rates_key: Option<(u32, u64, i8, u32, bool, Option<Point>)>,
    rates: Arc<Vec<i128>>,
}

#[derive(Clone, Debug, Default)]
struct ParkedZoneCache {
    ground_rev: (u64, u64),
    nested_rev: u64,
    entries: Arc<Vec<AgingEntry>>,
    has_nested: bool,
    has_unpositioned: bool,
    min_aging_id: u64,
    max_aging_id: u64,
    rates_key: Option<(u32, u64, i8, u32, bool)>,
    rates: Arc<Vec<i128>>,
    pending_moves: i128,
}

impl ParkedZoneCache {
    fn flush_into(&mut self, parked: &mut BTreeMap<u64, i128>) {
        if self.pending_moves == 0 {
            return;
        }
        let moves = std::mem::take(&mut self.pending_moves);
        for (entry, &rate) in self.entries.iter().zip(self.rates.iter()) {
            if entry.ages {
                let delta = moves * rate;
                if delta != 0 {
                    *parked.entry(entry.id).or_default() += delta;
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
struct CargoAgingEntry {
    vehicle: u32,
    part: usize,
    id: u64,
    ages: bool,
    children: Vec<u64>,
}

#[derive(Clone, Debug)]
struct CargoCache {
    epoch: u64,
    nested_rev: u64,
    cargo_len: usize,
    refrigerated: bool,
    entries: Arc<Vec<CargoAgingEntry>>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FoodClock {
    /// Keep parked maps shared across previews. Materialize their changes
    /// in a snapshot or on entry, keyed by the immutable first batch id.
    parked: BTreeMap<u64, i128>,
    /// Derived active-zone aging index and rate cache (never serialized).
    active_cache: Option<ActiveCache>,
    /// Derived per-parked-zone aging index, rate cache, and deferred moves
    /// accumulated while weather/map/ground/fields stay constant (never serialized).
    parked_cache: BTreeMap<String, ParkedZoneCache>,
    /// Derived vehicle-cargo aging index (never serialized).
    cargo_cache: Option<CargoCache>,
    /// Fast flag: true whenever any entry in `parked_cache` has `pending_moves != 0`.
    any_pending_moves: bool,
}

impl FoodClock {
    pub(super) fn pending(&self, id: u64) -> i128 {
        let mut total = self.parked.get(&id).copied().unwrap_or(0);
        if self.any_pending_moves {
            for cache in self.parked_cache.values() {
                if cache.pending_moves != 0 && id >= cache.min_aging_id && id <= cache.max_aging_id
                {
                    if let Ok(index) = cache.entries.binary_search_by_key(&id, |e| e.id) {
                        if cache.entries[index].ages {
                            total += cache.pending_moves * cache.rates[index];
                        }
                        break;
                    }
                }
            }
        }
        total
    }

    /// An item that does not age moved, and nothing else changed.
    fn keep(&mut self, before: (u64, u64), now: (u64, u64)) {
        if let Some(cache) = &mut self.active_cache {
            if cache.batches_rev == before {
                cache.batches_rev = now;
            }
        }
    }

    fn keep_parked(&mut self, zone: &str, before: (u64, u64), now: (u64, u64)) {
        if let Some(cache) = self.parked_cache.get_mut(zone) {
            if before.0 != 0 && cache.ground_rev == before {
                cache.ground_rev = now;
            }
        }
    }

    fn keep_cargo_epoch(&mut self, before: u64, now: u64) {
        if let Some(cache) = &mut self.cargo_cache {
            if cache.epoch == before {
                cache.epoch = now;
            }
        }
    }

    fn keep_cargo_len(&mut self, before: usize, now: usize) {
        if let Some(cache) = &mut self.cargo_cache {
            if cache.cargo_len == before {
                cache.cargo_len = now;
            }
        }
    }

    pub(super) fn flush_zone(&mut self, zone: &str) {
        if let Some(cache) = self.parked_cache.get_mut(zone) {
            cache.flush_into(&mut self.parked);
        }
    }

    pub(super) fn forget_parked(&mut self, zone: &str, id: u64) {
        self.flush_zone(zone);
        self.parked.remove(&id);
    }

    fn flush_parked(&mut self) {
        if !self.any_pending_moves {
            return;
        }
        for cache in self.parked_cache.values_mut() {
            cache.flush_into(&mut self.parked);
        }
        self.any_pending_moves = false;
    }
}

impl super::Items {
    pub(super) fn keep_food_clock(&mut self, before: (u64, u64), now: (u64, u64)) {
        if let Some(clock) = &mut self.food_clock {
            clock.keep(before, now);
        }
    }

    pub(super) fn keep_parked_food_clock(
        &mut self,
        zone: &str,
        before: (u64, u64),
        now: (u64, u64),
    ) {
        if let Some(clock) = &mut self.food_clock {
            clock.keep_parked(zone, before, now);
        }
    }

    pub(in crate::world) fn keep_cargo_epoch(&mut self, before: u64, now: u64) {
        if let Some(clock) = &mut self.food_clock {
            clock.keep_cargo_epoch(before, now);
        }
    }

    pub(super) fn keep_cargo_len(&mut self, before: usize, now: usize) {
        if let Some(clock) = &mut self.food_clock {
            clock.keep_cargo_len(before, now);
        }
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

    pub(super) fn rot_clock(&self, world: &World<'_>) -> i128 {
        if self.preserved(world) {
            0
        } else {
            i128::from(world.elapsed_moves)
        }
    }

    /// Floor fractional seconds so the first second of a freshness bonus
    /// lasts as long as the first second of ordinary ageing.
    pub(super) fn food_rot(&self, clock: u64) -> i128 {
        let scaled = (i128::from(clock) - self.born_at) * HOUR + self.rot_delta;
        scaled.div_euclid(HOUR * i128::from(MOVES_PER_TURN))
    }

    pub(super) fn food_age(&self, clock: u64) -> u64 {
        self.food_rot(clock).max(0) as u64
    }

    pub(super) fn validate_rot(&self, world: &World<'_>) -> Result<()> {
        if self.rot_delta == 0 {
            return Ok(());
        }
        let elapsed = i128::from(world.elapsed_moves);
        let max_rate = i128::from(world.fastest_rot_options().rot_rate(HOT)).max(HOUR);
        // A weighted mix can round its birth time down by a fraction
        // of one move. Check bounds before adding untrusted save values.
        ensure!(
            world.food_temperature_enabled()
                && elapsed > 0
                && self.ages(world)
                && (-elapsed * HOUR - HOUR + 1..=elapsed * (max_rate - HOUR))
                    .contains(&self.rot_delta)
                && self.food_rot(world.elapsed_moves) >= world.minimum_food_rot(),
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
    /// Only a native import can start with extra shelf life.
    pub(super) fn minimum_food_rot(&self) -> i128 {
        if self.items.native_inventory {
            i128::from(i32::MIN)
        } else {
            0
        }
    }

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
        clock.flush_parked();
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

    /// Build the list of aging batches (and any nested aging descendants) for one floor.
    fn collect_aging_entries(
        &self,
        batches: &BTreeMap<u64, Batch>,
        children: &mut Vec<u64>,
        stack: &mut Vec<u64>,
    ) -> Vec<AgingEntry> {
        let mut entries = Vec::new();
        for (&id, b) in batches {
            children.clear();
            self.push_aging_inside(id, b, children, stack);
            let ages = b.ages(self);
            if ages || !children.is_empty() {
                entries.push(AgingEntry {
                    id,
                    position: b.position,
                    ages,
                    children: children.clone(),
                });
            }
        }
        entries
    }

    /// Whether the clock of the food has an entry for this item.
    pub(in crate::world) fn food_in(&self, id: u64, batch: &Batch) -> bool {
        let mut inside = Vec::new();
        self.push_aging_inside(id, batch, &mut inside, &mut Vec::new());
        batch.ages(self) || !inside.is_empty()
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
        let weather_bits = self.weather().map(|w| w.temperature_c.to_bits());
        let hazards = self.hazard_fields_enabled();
        let layered = self.layered_floors_enabled();
        let rot_scale = self.world_options().rot_rate(3600);
        let nested_rev = self.items.nested.rev();
        let mut active = Vec::new();
        // Food inside an item has the place of the outermost item.
        let mut inside = Vec::new();
        let mut children = Vec::new();
        let mut stack = Vec::new();

        // Active zone: rebuild aging index only when `items.batches` or `items.nested`
        // changed structurally, and reuse per-entry rates while climate, map topology,
        // carried-item player position, and hazard fields remain unchanged.
        let active_rev = self.items.batches.revision();
        let rebuild_active = clock.active_cache.as_ref().map_or(true, |c| {
            c.batches_rev != active_rev || c.nested_rev != nested_rev
        });
        if rebuild_active {
            let entries =
                self.collect_aging_entries(&self.items.batches, &mut children, &mut stack);
            let has_carried = entries.iter().any(|e| e.position.is_none());
            clock.active_cache = Some(ActiveCache {
                batches_rev: active_rev,
                nested_rev,
                entries: Arc::new(entries),
                has_carried,
                rates_key: None,
                rates: Arc::default(),
            });
        }
        if let Some(cache) = clock.active_cache.as_mut() {
            if !cache.entries.is_empty() && moves != 0 {
                let no_fields = !hazards || !self.zone_has_fields(self.active_zone());
                let key = if no_fields {
                    weather_bits.map(|wb| {
                        (
                            wb,
                            self.map.topology_epoch(),
                            self.map.elevation(),
                            rot_scale,
                            layered,
                            cache.has_carried.then_some(self.player),
                        )
                    })
                } else {
                    None
                };
                if let Some(key) = key {
                    if cache.rates_key != Some(key) {
                        let rates: Vec<i128> = cache
                            .entries
                            .iter()
                            .map(|entry| {
                                i128::from(
                                    self.food_temperature_at(
                                        self.active_zone(),
                                        entry.position,
                                        false,
                                    )
                                    .rot_per_hour,
                                ) - HOUR
                            })
                            .collect();
                        cache.rates = Arc::new(rates);
                        cache.rates_key = Some(key);
                    }
                    for (entry, &rate) in cache.entries.iter().zip(cache.rates.iter()) {
                        let delta = moves * rate;
                        if delta != 0 {
                            if entry.ages {
                                active.push((entry.id, delta));
                            }
                            inside.extend(entry.children.iter().map(|&child| (child, delta)));
                        }
                    }
                } else {
                    cache.rates_key = None;
                    for entry in cache.entries.iter() {
                        let delta = correction(self.food_temperature_at(
                            self.active_zone(),
                            entry.position,
                            false,
                        ));
                        if delta != 0 {
                            if entry.ages {
                                active.push((entry.id, delta));
                            }
                            inside.extend(entry.children.iter().map(|&child| (child, delta)));
                        }
                    }
                }
            }
        }

        // Prune cache entries for zones that are no longer parked (flushing any
        // deferred moves first so no batch delta can ever be dropped).
        if clock.parked_cache.len() > self.zones.parked.len() {
            let parked_zones = &self.zones.parked;
            let parked_deltas = &mut clock.parked;
            clock.parked_cache.retain(|zone, cache| {
                if parked_zones.contains_key(zone) {
                    true
                } else {
                    cache.flush_into(parked_deltas);
                    false
                }
            });
        }

        // Parked zones: skip non-aging / unchanged batches entirely, and defer
        // ground-batch accumulation to a single O(1) `pending_moves += moves`
        // while weather, map topology, ground/nested revisions, and fields stay constant.
        for (zone, parked) in &self.zones.parked {
            let ground_rev = parked.ground.batches.revision();
            let cache = match clock.parked_cache.get_mut(zone) {
                Some(cache) => cache,
                None => clock.parked_cache.entry(zone.clone()).or_default(),
            };
            let valid = (ground_rev.0 != 0 || parked.ground.batches.is_empty())
                && cache.ground_rev == ground_rev
                && cache.nested_rev == nested_rev;
            if !valid {
                cache.flush_into(&mut clock.parked);
                let entries =
                    self.collect_aging_entries(&parked.ground.batches, &mut children, &mut stack);
                let mut has_nested = false;
                let mut has_unpositioned = false;
                let mut min_aging_id = u64::MAX;
                let mut max_aging_id = 0;
                for entry in &entries {
                    if !entry.children.is_empty() {
                        has_nested = true;
                    }
                    if entry.position.is_none() {
                        has_unpositioned = true;
                    }
                    if entry.ages {
                        min_aging_id = min_aging_id.min(entry.id);
                        max_aging_id = max_aging_id.max(entry.id);
                    }
                }
                cache.ground_rev = ground_rev;
                cache.nested_rev = nested_rev;
                cache.entries = Arc::new(entries);
                cache.has_nested = has_nested;
                cache.has_unpositioned = has_unpositioned;
                cache.min_aging_id = min_aging_id;
                cache.max_aging_id = max_aging_id;
                cache.rates_key = None;
                cache.rates = Arc::default();
            }
            if cache.entries.is_empty() || moves == 0 {
                continue;
            }
            let no_fields = !hazards || !self.zone_has_fields(zone);
            let key = if no_fields && !cache.has_unpositioned {
                weather_bits.map(|wb| {
                    (
                        wb,
                        parked.map.topology_epoch(),
                        parked.map.elevation(),
                        rot_scale,
                        layered,
                    )
                })
            } else {
                None
            };
            if let Some(key) = key {
                if cache.rates_key != Some(key) {
                    cache.flush_into(&mut clock.parked);
                    let rates: Vec<i128> = cache
                        .entries
                        .iter()
                        .map(|entry| {
                            i128::from(
                                self.food_temperature_at(zone, entry.position, false)
                                    .rot_per_hour,
                            ) - HOUR
                        })
                        .collect();
                    cache.rates = Arc::new(rates);
                    cache.rates_key = Some(key);
                }
                if cache.min_aging_id <= cache.max_aging_id {
                    cache.pending_moves += moves;
                    clock.any_pending_moves = true;
                }
                if cache.has_nested {
                    // The nested table is not part of the shared floor, so
                    // its correction does not wait in the clock.
                    for (entry, &rate) in cache.entries.iter().zip(cache.rates.iter()) {
                        if !entry.children.is_empty() {
                            let delta = moves * rate;
                            if delta != 0 {
                                inside.extend(entry.children.iter().map(|&child| (child, delta)));
                            }
                        }
                    }
                }
            } else {
                cache.flush_into(&mut clock.parked);
                cache.rates_key = None;
                for entry in cache.entries.iter() {
                    let delta = correction(self.food_temperature_at(zone, entry.position, false));
                    if delta != 0 {
                        if entry.ages {
                            *clock.parked.entry(entry.id).or_default() += delta;
                        }
                        inside.extend(entry.children.iter().map(|&child| (child, delta)));
                    }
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
        let cargo_epoch = self.cargo_epoch();
        let cargo_len = self.items.cargo.len();
        let cargo_entries = {
            let valid = clock.cargo_cache.as_ref().is_some_and(|c| {
                c.epoch == cargo_epoch
                    && c.nested_rev == nested_rev
                    && c.cargo_len == cargo_len
                    && c.refrigerated == refrigerated
            });
            if valid {
                Arc::clone(
                    &clock
                        .cargo_cache
                        .as_ref()
                        .expect("valid cargo cache")
                        .entries,
                )
            } else {
                let mut entries = Vec::new();
                for v in self.vehicles().filter(|v| !v.cargo.is_empty()) {
                    if refrigerated {
                        for (&id, &part) in v.cargo.iter().zip(&v.cargo_parts) {
                            let batch = &self.items.cargo[&id];
                            children.clear();
                            self.push_aging_inside(id, batch, &mut children, &mut stack);
                            let ages = batch.ages(self);
                            if ages || !children.is_empty() {
                                entries.push(CargoAgingEntry {
                                    vehicle: v.id,
                                    part,
                                    id,
                                    ages,
                                    children: children.clone(),
                                });
                            }
                        }
                    } else {
                        for &id in &v.cargo {
                            let batch = &self.items.cargo[&id];
                            children.clear();
                            self.push_aging_inside(id, batch, &mut children, &mut stack);
                            let ages = batch.ages(self);
                            if ages || !children.is_empty() {
                                entries.push(CargoAgingEntry {
                                    vehicle: v.id,
                                    part: 0,
                                    id,
                                    ages,
                                    children: children.clone(),
                                });
                            }
                        }
                    }
                }
                let entries = Arc::new(entries);
                clock.cargo_cache = Some(CargoCache {
                    epoch: cargo_epoch,
                    nested_rev,
                    cargo_len,
                    refrigerated,
                    entries: Arc::clone(&entries),
                });
                entries
            }
        };
        if !cargo_entries.is_empty() && moves != 0 {
            let mut ambient_deltas: BTreeMap<u32, i128> = BTreeMap::new();
            for entry in cargo_entries.iter() {
                let Some(v) = self.vehicle(entry.vehicle) else {
                    continue;
                };
                let delta = if refrigerated {
                    let part = entry.part;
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
                    delta
                } else {
                    *ambient_deltas.entry(v.id).or_insert_with(|| {
                        let mode = if self.engine_heater_on(v) {
                            FoodStorage::Heater
                        } else {
                            FoodStorage::Ambient
                        };
                        correction(
                            self.rotted(
                                mode.at(self.ambient_temperature_at(&v.zone, v.origin), false),
                            ),
                        )
                    })
                };
                if entry.ages {
                    cargo.push((entry.id, delta));
                }
                inside.extend(entry.children.iter().map(|&child| (child, delta)));
            }
        }
        for (id, delta) in active {
            self.items.batches.add_rot_delta(id, delta);
        }
        for (id, delta) in inside {
            self.items.nested.add_rot_delta(id, delta);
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
    use crate::{setup::WorldSetup, Calendar, MapSpec, Survivor, Wave};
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
            let kind = w.items.isolate(can).kind;
            w.items.move_batch_to(can, Some(HERE));
            w.items.quantities.get_mut(&kind).unwrap().carried -= 1;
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

    /// Uncached reference implementation of `advance_food_temperature` for active
    /// and parked floors, used by differential tests to prove byte-exact parity.
    fn advance_food_temperature_reference(w: &mut World<'_>, start: u64) {
        let Some(mut clock) = w.items.food_clock.take() else {
            w.advance_tank_liquids(start, &Default::default());
            return;
        };
        clock.flush_parked();
        clock.active_cache = None;
        clock.parked_cache.clear();
        let moves = i128::from(w.elapsed_moves - start);
        let correction = |t: FoodTemperature| moves * (i128::from(t.rot_per_hour) - HOUR);
        let mut active = Vec::new();
        let mut inside = Vec::new();
        let mut children = Vec::new();
        let mut stack = Vec::new();
        for (&id, b) in &w.items.batches {
            children.clear();
            w.push_aging_inside(id, b, &mut children, &mut stack);
            let ages = b.ages(w);
            if ages || !children.is_empty() {
                let delta = correction(w.food_temperature_at(w.active_zone(), b.position, false));
                if ages {
                    active.push((id, delta));
                }
                inside.extend(children.iter().map(|&child| (child, delta)));
            }
        }
        for (zone, parked) in &w.zones.parked {
            for (&id, b) in &parked.ground.batches {
                children.clear();
                w.push_aging_inside(id, b, &mut children, &mut stack);
                let ages = b.ages(w);
                if ages || !children.is_empty() {
                    let delta = correction(w.food_temperature_at(zone, b.position, false));
                    if delta != 0 && ages {
                        *clock.parked.entry(id).or_default() += delta;
                    }
                    inside.extend(children.iter().map(|&child| (child, delta)));
                }
            }
        }
        for (id, delta) in active {
            w.items.batches.add_rot_delta(id, delta);
        }
        for (id, delta) in inside {
            w.items.nested.add_rot_delta(id, delta);
        }
        w.items.food_clock = Some(clock);
    }

    /// What: Cached `advance_food_temperature` (with `ActiveCache`, `ParkedZoneCache`,
    /// and deferred `pending_moves`) produces 100% byte-identical `WorldSnapshot` JSON
    /// to the uncached reference across `0.209.0` and `Wave::CURRENT`.
    /// Why: `LPB-03` eliminates per-second full scans of non-aging/unchanged parked
    /// batches; every mutation path (nested bags, sealed cans, fridge blackouts,
    /// parked fire fields, `drop_ground`, `dismiss_item`, `send_to_zone`, `clone`)
    /// must remain strictly equivalent.
    /// How: Run parallel cached vs reference worlds through multi-zone mutations,
    /// minute/weather changes, parked fire, clone isolation, and mid-minute snapshots.
    #[test]
    fn cached_food_temperature_matches_uncached_reference_across_edge_cases() {
        let data = crate::catalog::checkout::data();
        let make_floor = |row: &str| {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [row],
                "fill_ter": "t_floor",
                "furniture": {"f": "f_glass_fridge_on"}
            }))
            .unwrap();
            spec.build(data).unwrap()
        };
        for wave in [Wave::of_release("0.209.0").unwrap(), Wave::CURRENT] {
            let mut cached = World::new(make_floor("...."), HERE).unwrap();
            cached.enable_wave(wave).unwrap();
            cached.set_survivor(Survivor::new(data)).unwrap();
            cached.enable_injuries().unwrap();
            cached.enable_combat().unwrap();
            cached.enable_needs().unwrap();
            let cal = Calendar::new(45, 12, 30).unwrap();
            cached.enable_environment(cal, 42).unwrap();
            cached.enable_thermoregulation().unwrap();
            cached.enable_hazard_fields().unwrap();
            cached.enable_settlement(cal).unwrap();
            cached.enable_food_temperature().unwrap();

            // Active floor: non-aging clutter, aging apple, carried apple, nested open bag & sealed can.
            let _ = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "rock")
                .unwrap();
            let _ = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "apple")
                .unwrap();
            let _ = cached
                .give_starting_item(data.item_kind("apple").unwrap())
                .unwrap();
            let bag = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "bag_canvas")
                .unwrap();
            let bag_apple = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "apple")
                .unwrap();
            cached.nest(bag_apple, bag);
            let can = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "can_medium")
                .unwrap();
            let can_beans = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "can_beans")
                .unwrap();
            cached.nest(can_beans, can);

            // Parked zone A: powered glass fridge (will black out after 10 min) + clutter + nested apple.
            let mut z_a = World::new(make_floor(".f.."), Point { x: 0, y: 0 }).unwrap();
            z_a.enable_wave(wave).unwrap();
            let _ = z_a
                .place_single_by_id(Point { x: 2, y: 0 }, "rock")
                .unwrap();
            let _ = z_a
                .place_single_by_id(Point { x: 1, y: 0 }, "apple")
                .unwrap();
            let a_dismiss = z_a
                .place_single_by_id(Point { x: 3, y: 0 }, "apple")
                .unwrap();
            cached.enter_zone("zone_a", Some(z_a)).unwrap();
            let a_bag = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "bag_canvas")
                .unwrap();
            let a_nested = cached
                .place_single_by_id(Point { x: 2, y: 0 }, "apple")
                .unwrap();
            cached.nest(a_nested, a_bag);

            // Parked zone B: active fire field + aging apple.
            let mut z_b = World::new(make_floor("...."), Point { x: 0, y: 0 }).unwrap();
            z_b.enable_wave(wave).unwrap();
            let _ = z_b
                .place_single_by_id(Point { x: 2, y: 0 }, "apple")
                .unwrap();
            cached.enter_zone("zone_b", Some(z_b)).unwrap();
            cached
                .add_field(Point { x: 3, y: 0 }, crate::FieldKind::Fire, 2)
                .unwrap();

            // Parked zone C: non-aging clutter only (zero aging items).
            let mut z_c = World::new(make_floor("...."), Point { x: 0, y: 0 }).unwrap();
            z_c.enable_wave(wave).unwrap();
            for _ in 0..20 {
                let _ = z_c
                    .place_single_by_id(Point { x: 2, y: 0 }, "rock")
                    .unwrap();
            }
            cached.enter_zone("zone_c", Some(z_c)).unwrap();
            cached.enter_zone("valley", None).unwrap();

            let mut reference = cached.clone();
            // Step 1: 45 individual 1-second ticks (sub-minute deferred pending_moves + mid-minute snapshot).
            for _ in 0..45 {
                let s = cached.elapsed_moves;
                cached.elapsed_moves += u64::from(MOVES_PER_TURN);
                cached.advance_food_temperature(s);
                reference.elapsed_moves += u64::from(MOVES_PER_TURN);
                advance_food_temperature_reference(&mut reference, s);
            }
            assert_eq!(
                serde_json::to_vec(&cached.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&reference.snapshot().unwrap()).unwrap(),
                "mid-minute snapshot mismatch for wave {wave:?}"
            );

            // Step 2: Verify clone isolation — mutating a clone's parked ground must not corrupt original.
            let mut branch = cached.clone();
            branch.dismiss_item(a_dismiss);
            for _ in 0..10 {
                let s = branch.elapsed_moves;
                branch.elapsed_moves += u64::from(MOVES_PER_TURN);
                branch.advance_food_temperature(s);
            }
            assert_eq!(
                serde_json::to_vec(&cached.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&reference.snapshot().unwrap()).unwrap(),
                "clone isolation violated for wave {wave:?}"
            );

            // Step 3: Parked->parked `drop_ground` + `dismiss_item` + 15 minutes (crossing fridge blackout).
            cached.drop_ground(
                ("zone_a", Point { x: 1, y: 0 }),
                ("zone_c", Point { x: 1, y: 0 }),
            );
            reference.drop_ground(
                ("zone_a", Point { x: 1, y: 0 }),
                ("zone_c", Point { x: 1, y: 0 }),
            );
            cached.dismiss_item(a_dismiss);
            reference.dismiss_item(a_dismiss);
            for _ in 0..15 {
                // Full minute step via real `advance_time` (triggers weather & settlement fridge blackout).
                cached.advance_time(60 * MOVES_PER_TURN).unwrap();
                // Advance reference through the exact same minute with its cache cleared each step.
                if let Some(c) = &mut reference.items.food_clock {
                    c.flush_parked();
                    c.active_cache = None;
                    c.parked_cache.clear();
                }
                reference.advance_time(60 * MOVES_PER_TURN).unwrap();
            }
            assert_eq!(
                serde_json::to_vec(&cached.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&reference.snapshot().unwrap()).unwrap(),
                "post-blackout + drop_ground mismatch for wave {wave:?}"
            );

            // Step 4: Re-enter zone_c and zone_a to verify `resume_food_temperature` matches identically.
            for z in ["zone_c", "zone_a", "zone_b", "valley"] {
                cached.enter_zone(z, None).unwrap();
                reference.enter_zone(z, None).unwrap();
            }
            assert_eq!(
                serde_json::to_vec(&cached.snapshot().unwrap()).unwrap(),
                serde_json::to_vec(&reference.snapshot().unwrap()).unwrap(),
                "post-reentry mismatch for wave {wave:?}"
            );
        }
    }

    /// What: `Batch::validate_rot` scales its upper bound with `ROT_RATE`,
    /// clamps `max_rate >= HOUR` for low/zero `ROT_RATE`, and still rejects
    /// out-of-bounds `rot_delta`.
    /// Why: `ROT_RATE > 1` previously failed reload (`invalid temperature-adjusted
    /// food age`) because `validate_rot` used unscaled `HOT`, while unclamped
    /// `ROT_RATE < 0.17` would reject items born after turn 0.
    /// How: heat a pear beside fire under `ROT_RATE` in `{2, 5, 10, 100, 0, 0.1, 0.5}`,
    /// round-trip through `snapshot`/`restore_snapshot`, and tamper `rot_delta`
    /// just past the scaled bounds.
    #[test]
    fn validate_rot_scales_with_world_setup_rot_rate_and_clamps_low_rates() {
        fn make<'a>(data: &'a crate::Catalog) -> World<'a> {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
            let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_environment(Calendar::new(135, 14, 91).unwrap(), 7)
                .unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_food_temperature().unwrap();
            w
        }
        let spot = Point { x: 2, y: 0 };
        let fire = Point { x: 3, y: 0 };

        for (rate, mult) in [("2", 2_u32), ("5", 5), ("10", 10), ("100", 100)] {
            let mut setup = WorldSetup::default();
            setup.set_option("ROT_RATE", rate).unwrap();
            let data = crate::catalog::checkout::data().for_world(&setup).unwrap();
            let mut w = make(&data);
            let pear = w.place_single_by_id(spot, "pear").unwrap();
            w.add_field(fire, crate::FieldKind::Fire, 3).unwrap();
            let max_rate = HOT * mult;
            let actual = w.food(pear).unwrap().temperature.unwrap().rot_per_hour;
            assert!(
                actual > HOT && actual <= max_rate,
                "ROT_RATE={rate}: expected {HOT} < actual ({actual}) <= {max_rate}"
            );
            w.advance_time(600).unwrap();

            let snap = w.snapshot().unwrap();
            let mut reloaded = make(&data);
            reloaded
                .restore_snapshot(&snap, |_| unreachable!())
                .unwrap_or_else(|e| panic!("ROT_RATE={rate} should reload: {e:#}"));
            assert_eq!(reloaded.food(pear), w.food(pear));

            // One unit past the scaled ceiling and one unit past the floor must fail.
            let elapsed = i128::from(w.elapsed_moves);
            for bad in [
                elapsed * (i128::from(max_rate) - HOUR) + 1,
                -elapsed * HOUR - HOUR,
            ] {
                let mut raw = serde_json::to_value(&snap).unwrap();
                raw["zones"][0]["ground"][0]["object"]["rot_delta"] = json!(bad);
                let forged = serde_json::from_value(raw).unwrap();
                let err = make(&data)
                    .restore_snapshot(&forged, |_| unreachable!())
                    .unwrap_err();
                assert!(
                    format!("{err:#}").contains("invalid temperature-adjusted food age"),
                    "ROT_RATE={rate} bad={bad}: {err:#}"
                );
            }
        }

        for (rate, bad_upper) in [
            ("0", 1_i128),
            ("0.1", 1),
            ("0.5", 600 * (i128::from(HOT / 2) - HOUR) + 1),
        ] {
            let mut setup = WorldSetup::default();
            setup.set_option("ROT_RATE", rate).unwrap();
            let data = crate::catalog::checkout::data().for_world(&setup).unwrap();
            let mut w = make(&data);
            let early = w.place_single_by_id(spot, "pear").unwrap();
            w.add_field(fire, crate::FieldKind::Fire, 3).unwrap();
            w.advance_time(300).unwrap();
            let late = w.place_single_by_id(spot, "pear").unwrap();
            w.advance_time(300).unwrap();

            let snap = w.snapshot().unwrap();
            let mut reloaded = make(&data);
            reloaded
                .restore_snapshot(&snap, |_| unreachable!())
                .unwrap_or_else(|e| panic!("ROT_RATE={rate} should reload: {e:#}"));
            assert_eq!(reloaded.food(early), w.food(early));
            assert_eq!(reloaded.food(late), w.food(late));
            if rate == "0" {
                assert_eq!(reloaded.food(early).unwrap().age_seconds, 0);
                assert_eq!(reloaded.food(late).unwrap().age_seconds, 0);
            }

            let mut raw = serde_json::to_value(&snap).unwrap();
            raw["zones"][0]["ground"][0]["object"]["rot_delta"] = json!(bad_upper);
            let forged = serde_json::from_value(raw).unwrap();
            let err = make(&data)
                .restore_snapshot(&forged, |_| unreachable!())
                .unwrap_err();
            assert!(
                format!("{err:#}").contains("invalid temperature-adjusted food age"),
                "ROT_RATE={rate} bad_upper={bad_upper}: {err:#}"
            );
        }
    }

    /// What: In-game `WorldSetting::Rot` increases are honored on reload even
    /// after lowering `ROT_RATE` again, while forged `most_rot > 10_000` is rejected.
    /// Why: `Batch::validate_rot` must read `fastest_rot_options()` so peak
    /// mid-game spoilage stays valid across reloads without opening an unbounded
    /// `most_rot` loophole.
    /// How: raise `ROT_RATE` to 5x beside fire, age food, lower to 0x, reload,
    /// and check rejection of both `rot_delta` above 5x `HOT` and `most_rot = 10_001`.
    #[test]
    fn validate_rot_tracks_fastest_in_game_setting_and_bounds_most_rot() {
        let data = crate::catalog::checkout::data();
        let make = || {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
            let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_needs().unwrap();
            w.enable_environment(Calendar::default(), 7).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_food_temperature().unwrap();
            w
        };
        let spot = Point { x: 2, y: 0 };
        let fire = Point { x: 3, y: 0 };

        let mut w = make();
        let pear = w.place_single_by_id(spot, "pear").unwrap();
        w.add_field(fire, crate::FieldKind::Fire, 3).unwrap();
        w.set_world_setting(crate::WorldSetting::Rot, 500).unwrap();
        w.advance_time(600).unwrap();
        w.set_world_setting(crate::WorldSetting::Rot, 0).unwrap();
        w.advance_time(300).unwrap();

        let snap = w.snapshot().unwrap();
        let mut reloaded = make();
        reloaded
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(reloaded.food(pear), w.food(pear));

        // Exceeding the peak 5x rate must fail rot validation.
        let elapsed = i128::from(w.elapsed_moves);
        let mut over = serde_json::to_value(&snap).unwrap();
        over["zones"][0]["ground"][0]["object"]["rot_delta"] =
            json!(elapsed * (i128::from(HOT * 5) - HOUR) + 1);
        let err = make()
            .restore_snapshot(&serde_json::from_value(over).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid temperature-adjusted food age"),
            "{err:#}"
        );

        // Forging `most_rot` above the maximum 10_000 (ROT_RATE=100.00) must fail.
        let mut forged = serde_json::to_value(&snap).unwrap();
        forged["features"]["settings"]["most_rot"] = json!(10_001);
        let err = make()
            .restore_snapshot(&serde_json::from_value(forged).unwrap(), |_| unreachable!())
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid world options"),
            "{err:#}"
        );
    }
}
