//! Multi-OMT fluid plumbing networks from BN `src/fluid_grid.cpp`.
//! Connects orthogonally adjacent 24x24 overmap tiles (horizontally and
//! vertically across z-levels), merges/splits liquid storage by capacity ratio,
//! and enforces BN's water/clean-water contamination rules.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{index, Map, Point, World};
use crate::world::gates;

mod import;
mod pairs;
pub(in crate::world) use import::NativeFluids;

/// Overmap-tile coordinate `(omt_x, omt_y, z)`.
pub type FluidOmt = (i32, i32, i32);

const WATER: &str = "water";
const WATER_CLEAN: &str = "water_clean";
const SIX_DIRS: [(i32, i32, i32); 6] = [
    (1, 0, 0),
    (-1, 0, 0),
    (0, 1, 0),
    (0, -1, 0),
    (0, 0, 1),
    (0, 0, -1),
];

/// Aggregate storage statistics for the connected fluid network at an OMT.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FluidStats {
    pub stored_ml: u64,
    pub capacity_ml: u64,
    pub tank_count: usize,
    pub stored_by_type: BTreeMap<String, u64>,
}

/// Optional saved state for `W15:network`. Omitted from snapshots when empty.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::settlement) struct FluidNetworks {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    links: BTreeSet<(FluidOmt, FluidOmt)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty", with = "pairs")]
    stores: BTreeMap<FluidOmt, BTreeMap<String, u64>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    assigned: BTreeMap<String, BTreeMap<u32, String>>,
}

fn edge(a: FluidOmt, b: FluidOmt) -> (FluidOmt, FluidOmt) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn orthogonal(a: FluidOmt, b: FluidOmt) -> bool {
    let dx = a.0.abs_diff(b.0);
    let dy = a.1.abs_diff(b.1);
    let dz = a.2.abs_diff(b.2);
    dx.saturating_add(dy).saturating_add(dz) == 1
}

pub(super) fn omt_at(map: &Map<'_>, p: Point) -> FluidOmt {
    let [x, y, z] = map.absolute_position(p).unwrap_or([
        i32::from(p.x),
        i32::from(p.y),
        i32::from(map.elevation()),
    ]);
    (x.div_euclid(24), y.div_euclid(24), z)
}

fn volume_from_charges(world: &World<'_>, liquid_id: &str, charges: u32) -> Option<u64> {
    if charges == 0 {
        return Some(0);
    }
    let def = world.map.catalog().item_definition(liquid_id)?;
    if !def.count_by_charges || !def.liquid || def.volume_ml <= 0 || def.stack_size == 0 {
        return None;
    }
    let total = u128::from(charges) * u128::from(def.volume_ml as u64);
    let stack = u128::from(def.stack_size);
    Some(total.div_ceil(stack).min(u128::from(u64::MAX)) as u64)
}

fn charges_from_volume(world: &World<'_>, liquid_id: &str, volume_ml: u64) -> u32 {
    if volume_ml == 0 {
        return 0;
    }
    let Some(def) = world.map.catalog().item_definition(liquid_id) else {
        return 0;
    };
    if !def.count_by_charges || !def.liquid || def.volume_ml <= 0 || def.stack_size == 0 {
        return 0;
    }
    u32::try_from(
        u128::from(volume_ml) * u128::from(def.stack_size) / u128::from(def.volume_ml as u64),
    )
    .unwrap_or(u32::MAX)
}

fn is_supported_liquid(world: &World<'_>, liquid_id: &str) -> bool {
    world
        .map
        .catalog()
        .item_definition(liquid_id)
        .is_some_and(|d| d.count_by_charges && d.liquid && d.volume_ml > 0 && d.stack_size > 0)
}

fn stored_total(store: &BTreeMap<String, u64>) -> u64 {
    store.values().copied().fold(0_u64, u64::saturating_add)
}

/// BN `merge_storage_states`.
fn merge_stores(lhs: &BTreeMap<String, u64>, rhs: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    let mut merged = lhs.clone();
    for (id, &ml) in rhs {
        if ml > 0 {
            *merged.entry(id.clone()).or_insert(0) += ml;
        }
    }
    merged
}

/// BN `split_storage_state` (`src/fluid_grid.cpp:844-883`).
fn split_stores(
    state: &BTreeMap<String, u64>,
    lhs_capacity: u64,
    rhs_capacity: u64,
) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
    let mut lhs = BTreeMap::new();
    let mut rhs = BTreeMap::new();
    let total = lhs_capacity.saturating_add(rhs_capacity);
    if total == 0 {
        return (lhs, rhs);
    }
    let ratio = lhs_capacity as f64 / total as f64;
    for (id, &ml) in state {
        if ml == 0 {
            continue;
        }
        let lhs_ml = ((ml as f64) * ratio).round() as u64;
        let lhs_ml = lhs_ml.min(ml);
        let rhs_ml = ml - lhs_ml;
        if lhs_ml > 0 {
            lhs.insert(id.clone(), lhs_ml);
        }
        if rhs_ml > 0 {
            rhs.insert(id.clone(), rhs_ml);
        }
    }
    (lhs, rhs)
}

/// BN `taint_clean_water` (`src/fluid_grid.cpp:392-404`).
fn taint_clean_water(state: &mut BTreeMap<String, u64>, allow_mixed: bool) {
    if allow_mixed {
        return;
    }
    if let Some(clean_ml) = state.remove(WATER_CLEAN) {
        if clean_ml > 0 {
            *state.entry(WATER.to_owned()).or_insert(0) += clean_ml;
        }
    }
}

/// BN `add_liquid_to_storage` (water/water_clean mixing rule).
fn add_liquid_to_store(
    state: &mut BTreeMap<String, u64>,
    liquid_id: &str,
    volume_ml: u64,
    allow_mixed: bool,
) {
    if volume_ml == 0 {
        return;
    }
    if liquid_id == WATER_CLEAN {
        if !allow_mixed && state.get(WATER).copied().unwrap_or(0) > 0 {
            *state.entry(WATER.to_owned()).or_insert(0) += volume_ml;
        } else {
            *state.entry(WATER_CLEAN.to_owned()).or_insert(0) += volume_ml;
        }
    } else if liquid_id == WATER {
        taint_clean_water(state, allow_mixed);
        *state.entry(WATER.to_owned()).or_insert(0) += volume_ml;
    } else {
        *state.entry(liquid_id.to_owned()).or_insert(0) += volume_ml;
    }
}

impl FluidNetworks {
    pub(in crate::world::settlement) fn is_empty(&self) -> bool {
        self.links.is_empty() && self.stores.is_empty() && self.assigned.is_empty()
    }

    fn grid_at(&self, start: FluidOmt) -> BTreeSet<FluidOmt> {
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        seen.insert(start);
        queue.push_back(start);
        while let Some(cur) = queue.pop_front() {
            for (dx, dy, dz) in SIX_DIRS {
                let (Some(x), Some(y), Some(z)) = (
                    cur.0.checked_add(dx),
                    cur.1.checked_add(dy),
                    cur.2.checked_add(dz),
                ) else {
                    continue;
                };
                let next = (x, y, z);
                if self.links.contains(&edge(cur, next)) && seen.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        seen
    }

    fn anchor(grid: &BTreeSet<FluidOmt>) -> FluidOmt {
        *grid.iter().next().expect("non-empty grid")
    }

    pub(in crate::world::settlement) fn restore(
        saved: Option<&Self>,
        world: &World<'_>,
    ) -> Result<Option<Self>> {
        let Some(saved) = saved else {
            return Ok(None);
        };
        ensure!(
            world.in_wave(gates::W_FLUID_NETWORK),
            "fluid networks require w-fluid-network rules"
        );
        ensure!(!saved.is_empty(), "empty fluid network state");
        for &(a, b) in &saved.links {
            ensure!(a < b && orthogonal(a, b), "invalid fluid network edge");
        }
        for (&anchor, store) in &saved.stores {
            let grid = saved.grid_at(anchor);
            ensure!(
                Self::anchor(&grid) == anchor && !store.is_empty(),
                "invalid fluid network store anchor"
            );
            for (id, &ml) in store {
                ensure!(
                    ml > 0 && is_supported_liquid(world, id),
                    "invalid stored fluid {id}"
                );
            }
        }
        for (zone, tiles) in &saved.assigned {
            ensure!(!tiles.is_empty(), "empty fluid assignment zone");
            let map = world.zone_map(zone).context("unknown fluid zone")?;
            let limit = u32::from(map.width()) * u32::from(map.height());
            for (&key, id) in tiles {
                ensure!(key < limit, "invalid fluid tank key");
                ensure!(
                    is_supported_liquid(world, id),
                    "invalid fluid tank assignment"
                );
            }
        }
        Ok(Some(saved.clone()))
    }
}

/// One plumbed tank of a grid.
struct GridTank {
    zone: String,
    key: u32,
    ml: u64,
    assigned: Option<String>,
}

/// BN `calculate_liquid_capacity_for_grid`: the tanks of the liquid and the
/// free tanks, which every liquid can still take.
fn liquid_capacity(tanks: &[GridTank], liquid: &str) -> u64 {
    tanks
        .iter()
        .filter(|t| t.assigned.as_deref().map_or(true, |id| id == liquid))
        .fold(0, |sum, t| sum.saturating_add(t.ml))
}

fn assigned_capacity(tanks: &[GridTank], liquid: &str) -> u64 {
    tanks
        .iter()
        .filter(|t| t.assigned.as_deref() == Some(liquid))
        .fold(0, |sum, t| sum.saturating_add(t.ml))
}

impl World<'_> {
    fn require_fluid_network(&self) -> Result<()> {
        ensure!(
            self.in_wave(gates::W_FLUID_NETWORK),
            "fluid networks require w-fluid-network rules"
        );
        ensure!(self.settlement.is_some(), "settlement disabled");
        Ok(())
    }

    fn fluid_networks(&self) -> Option<&FluidNetworks> {
        self.settlement.as_ref()?.fluid_networks.as_ref()
    }

    fn fluid_networks_mut(&mut self) -> &mut FluidNetworks {
        self.settlement
            .as_mut()
            .expect("settlement enabled")
            .fluid_networks
            .get_or_insert_with(FluidNetworks::default)
    }

    fn prune_fluid_networks(&mut self) {
        if let Some(s) = self.settlement.as_mut() {
            if s.fluid_networks
                .as_ref()
                .is_some_and(FluidNetworks::is_empty)
            {
                s.fluid_networks = None;
            }
        }
    }

    /// Returns the overmap-tile coordinate `(omt_x, omt_y, z)` of `p` in the active zone.
    pub fn fluid_omt_of(&self, p: Point) -> FluidOmt {
        omt_at(&self.map, p)
    }

    /// Returns the sorted set of connected overmap tiles containing `start`.
    pub fn fluid_grid_at(&self, start: FluidOmt) -> BTreeSet<FluidOmt> {
        match self.fluid_networks() {
            Some(net) => net.grid_at(start),
            None => BTreeSet::from([start]),
        }
    }

    fn grid_tanks(&self, grid: &BTreeSet<FluidOmt>) -> Vec<GridTank> {
        let mut tanks = Vec::new();
        for zone in self.visited_zones() {
            let Some(map) = self.zone_map(zone) else {
                continue;
            };
            let assigned = self.fluid_networks().and_then(|net| net.assigned.get(zone));
            for y in 0..map.height() {
                for x in 0..map.width() {
                    let p = Point { x, y };
                    if !grid.contains(&omt_at(map, p)) {
                        continue;
                    }
                    if let Some(ml) = map
                        .at(p)
                        .and_then(|c| c.furniture)
                        .and_then(|f| f.site.tank_ml)
                    {
                        let key = index(map, p);
                        tanks.push(GridTank {
                            zone: zone.to_owned(),
                            key,
                            ml: u64::from(ml),
                            assigned: assigned.and_then(|t| t.get(&key)).cloned(),
                        });
                    }
                }
            }
        }
        tanks
    }

    fn grid_tank_metrics(&self, grid: &BTreeSet<FluidOmt>) -> (u64, usize) {
        let tanks = self.grid_tanks(grid);
        let capacity = tanks.iter().fold(0_u64, |sum, t| sum.saturating_add(t.ml));
        (capacity, tanks.len())
    }

    /// BN `add_charges`: what is left for one liquid, which its own and the
    /// free tanks limit. In a single tank the two waters are one liquid.
    fn fluid_free_ml(&self, grid: &BTreeSet<FluidOmt>, liquid_id: &str) -> (u64, String, u64, u64) {
        let tanks = self.grid_tanks(grid);
        let total = tanks.iter().fold(0_u64, |sum, t| sum.saturating_add(t.ml));
        let anchor = FluidNetworks::anchor(grid);
        let empty = BTreeMap::new();
        let store = self
            .fluid_networks()
            .and_then(|net| net.stores.get(&anchor))
            .unwrap_or(&empty);
        let held = |id: &str| store.get(id).copied().unwrap_or(0);
        let water = tanks.len() <= 1 && matches!(liquid_id, WATER | WATER_CLEAN);
        let (kind, stored, capacity) = if water {
            let free = tanks
                .iter()
                .filter(|t| t.assigned.is_none())
                .fold(0_u64, |sum, t| sum.saturating_add(t.ml));
            (
                WATER,
                held(WATER).saturating_add(held(WATER_CLEAN)),
                liquid_capacity(&tanks, WATER)
                    .saturating_add(liquid_capacity(&tanks, WATER_CLEAN))
                    .saturating_sub(free),
            )
        } else {
            (
                liquid_id,
                held(liquid_id),
                liquid_capacity(&tanks, liquid_id),
            )
        };
        let free = total
            .saturating_sub(stored_total(store))
            .min(capacity.saturating_sub(stored));
        (
            free,
            kind.to_owned(),
            stored,
            assigned_capacity(&tanks, kind),
        )
    }

    /// BN `assign_autofill_tanks`: free tanks take the liquid until `needed`
    /// millilitres have a tank of their own.
    fn fluid_autofill(&mut self, grid: &BTreeSet<FluidOmt>, liquid_id: &str, mut needed: u64) {
        if needed == 0 {
            return;
        }
        for tank in self.grid_tanks(grid) {
            if needed == 0 {
                break;
            }
            if tank.assigned.is_some() {
                continue;
            }
            needed = needed.saturating_sub(tank.ml);
            self.fluid_networks_mut()
                .assigned
                .entry(tank.zone)
                .or_default()
                .insert(tank.key, liquid_id.to_owned());
        }
    }

    /// Tanks that are gone lose their liquid name (BN drops the variables of
    /// the furniture). What their liquid cannot stay in runs out onto the
    /// square (BN `on_tank_removed`).
    pub(super) fn prune_fluid_tanks(&mut self) {
        let Some(net) = self.fluid_networks() else {
            return;
        };
        let mut gone = Vec::new();
        for (zone, tiles) in &net.assigned {
            let Some(map) = self.zone_map(zone) else {
                continue;
            };
            let width = u32::from(map.width());
            for (&key, id) in tiles {
                let p = Point {
                    x: (key % width) as u16,
                    y: u16::try_from(key / width).unwrap_or(u16::MAX),
                };
                if map
                    .at(p)
                    .and_then(|c| c.furniture)
                    .and_then(|f| f.site.tank_ml)
                    .is_none()
                {
                    gone.push((zone.clone(), key, p, id.clone(), omt_at(map, p)));
                }
            }
        }
        for (zone, key, p, id, omt) in gone {
            let net = self.fluid_networks_mut();
            if let Some(tiles) = net.assigned.get_mut(&zone) {
                tiles.remove(&key);
                if tiles.is_empty() {
                    net.assigned.remove(&zone);
                }
            }
            let grid = self.fluid_grid_at(omt);
            let tanks = self.grid_tanks(&grid);
            let anchor = FluidNetworks::anchor(&grid);
            let held = self
                .fluid_networks()
                .and_then(|net| net.stores.get(&anchor))
                .and_then(|s| s.get(&id))
                .copied()
                .unwrap_or(0);
            let spilled = held.saturating_sub(liquid_capacity(&tanks, &id));
            // BN `remove_tank_storage` caps the spill of one broken tank at 300 L.
            let mut left = charges_from_volume(self, &id, spilled.min(300_000));
            if spilled > 0 {
                if let Some(store) = self.fluid_networks_mut().stores.get_mut(&anchor) {
                    store.insert(id.clone(), held - spilled);
                    store.retain(|_, ml| *ml > 0);
                    if store.is_empty() {
                        self.fluid_networks_mut().stores.remove(&anchor);
                    }
                }
                if zone == self.active_zone() {
                    if let Some(kind) = self.map.catalog().item_kind(&id) {
                        while left > 0 {
                            let part = u16::try_from(left).unwrap_or(u16::MAX);
                            left -= u32::from(part);
                            // As in BN, liquid without room is lost.
                            let _ = self.drop_loose_liquid(p, kind, part, None);
                        }
                    }
                }
            }
            let left = held - spilled;
            self.fluid_autofill(
                &grid,
                &id,
                left.saturating_sub(assigned_capacity(&tanks, &id)),
            );
        }
        self.prune_fluid_networks();
    }

    /// BN `reduce_storage` of a grid whose tanks hold less than they did.
    pub(super) fn clamp_fluid_stores(&mut self) {
        let Some(net) = self.fluid_networks() else {
            return;
        };
        let anchors: Vec<FluidOmt> = net.stores.keys().copied().collect();
        for anchor in anchors {
            let (capacity, _) = self.grid_tank_metrics(&self.fluid_grid_at(anchor));
            let net = self.fluid_networks_mut();
            let Some(store) = net.stores.get_mut(&anchor) else {
                continue;
            };
            let excess = stored_total(store).saturating_sub(capacity);
            if excess > 0 {
                import::reduce(store, excess);
                if store.is_empty() {
                    net.stores.remove(&anchor);
                }
            }
        }
        self.prune_fluid_networks();
    }

    /// BN `fluid_grid::storage_stats_at`.
    pub fn fluid_storage_stats_at(&self, omt: FluidOmt) -> FluidStats {
        let grid = self.fluid_grid_at(omt);
        let anchor = FluidNetworks::anchor(&grid);
        let (capacity_ml, tank_count) = self.grid_tank_metrics(&grid);
        let stored_by_type = self
            .fluid_networks()
            .and_then(|net| net.stores.get(&anchor))
            .cloned()
            .unwrap_or_default();
        let stored_ml = stored_total(&stored_by_type);
        FluidStats {
            stored_ml,
            capacity_ml,
            tank_count,
            stored_by_type,
        }
    }

    /// BN `fluid_grid::would_contaminate`: true when adding `liquid_id` to a
    /// single-tank grid would mix `water` and `water_clean`.
    pub fn fluid_would_contaminate(&self, omt: FluidOmt, liquid_id: &str) -> bool {
        let stats = self.fluid_storage_stats_at(omt);
        let allow_mixed = stats.tank_count > 1;
        if allow_mixed {
            return false;
        }
        stats.stored_by_type.iter().any(|(existing, &ml)| {
            ml > 0
                && existing != liquid_id
                && ((existing == WATER && liquid_id == WATER_CLEAN)
                    || (existing == WATER_CLEAN && liquid_id == WATER))
        })
    }

    /// BN `fluid_grid::add_liquid_charges`. Returns the whole charges actually stored.
    pub fn fluid_add_liquid_charges(
        &mut self,
        omt: FluidOmt,
        liquid_id: &str,
        charges: u32,
    ) -> Result<u32> {
        self.require_fluid_network()?;
        ensure!(
            is_supported_liquid(self, liquid_id),
            "unsupported liquid {liquid_id}"
        );
        if charges == 0 {
            return Ok(0);
        }
        let grid = self.fluid_grid_at(omt);
        let anchor = FluidNetworks::anchor(&grid);
        let (_, tank_count) = self.grid_tank_metrics(&grid);
        let allow_mixed = tank_count > 1;
        let (free_ml, kind, stored, assigned) = self.fluid_free_ml(&grid, liquid_id);
        let max_charges = charges_from_volume(self, liquid_id, free_ml);
        let added = charges.min(max_charges);
        if added == 0 {
            return Ok(0);
        }
        let added_ml = volume_from_charges(self, liquid_id, added).context("invalid liquid")?;
        let needed = added_ml.saturating_add(stored).saturating_sub(assigned);
        self.fluid_autofill(&grid, &kind, needed);
        let net = self.fluid_networks_mut();
        let store = net.stores.entry(anchor).or_default();
        add_liquid_to_store(store, liquid_id, added_ml, allow_mixed);
        Ok(added)
    }

    /// BN `fluid_grid::drain_liquid_charges`. Returns the whole charges drained.
    pub fn fluid_drain_liquid_charges(
        &mut self,
        omt: FluidOmt,
        liquid_id: &str,
        charges: u32,
    ) -> Result<u32> {
        self.require_fluid_network()?;
        ensure!(
            is_supported_liquid(self, liquid_id),
            "unsupported liquid {liquid_id}"
        );
        if charges == 0 {
            return Ok(0);
        }
        let grid = self.fluid_grid_at(omt);
        let anchor = FluidNetworks::anchor(&grid);
        let available_ml = self
            .fluid_networks()
            .and_then(|net| net.stores.get(&anchor))
            .and_then(|s| s.get(liquid_id))
            .copied()
            .unwrap_or(0);
        let max_charges = charges_from_volume(self, liquid_id, available_ml);
        let drained = charges.min(max_charges);
        if drained == 0 {
            return Ok(0);
        }
        let drained_ml = volume_from_charges(self, liquid_id, drained)
            .context("invalid liquid")?
            .min(available_ml);
        let net = self.fluid_networks_mut();
        if let Some(store) = net.stores.get_mut(&anchor) {
            let left = available_ml - drained_ml;
            if left == 0 {
                store.remove(liquid_id);
            } else {
                store.insert(liquid_id.to_owned(), left);
            }
            if store.is_empty() {
                net.stores.remove(&anchor);
            }
        }
        self.prune_fluid_networks();
        Ok(drained)
    }

    /// Run up to `batches` of a transformer of BN on the network at `omt`.
    /// Inputs and free room limit it. Unlike pouring, the result does not mix
    /// with what is stored (BN `process_transformers_at`).
    pub(super) fn fluid_transform(
        &mut self,
        omt: FluidOmt,
        inputs: &[(String, u64)],
        outputs: &[(String, u64)],
        batches: u64,
    ) {
        let stats = self.fluid_storage_stats_at(omt);
        let mut store = stats.stored_by_type;
        let mut scale = batches as f64;
        for (id, ml) in inputs {
            scale = scale.min(store.get(id).copied().unwrap_or(0) as f64 / *ml as f64);
        }
        let net = outputs.iter().map(|o| o.1 as f64).sum::<f64>()
            - inputs.iter().map(|i| i.1 as f64).sum::<f64>();
        if net > 0.0 {
            let free = stats.capacity_ml.saturating_sub(stats.stored_ml);
            scale = scale.min(free as f64 / net);
        }
        let grid = self.fluid_grid_at(omt);
        let tanks = self.grid_tanks(&grid);
        let used = |id: &str| {
            inputs
                .iter()
                .filter(|i| i.0 == id)
                .map(|i| i.1 as f64)
                .sum::<f64>()
        };
        for (id, ml) in outputs {
            let gained = *ml as f64 - used(id);
            if gained > 0.0 {
                let held = store.get(id).copied().unwrap_or(0);
                let room = liquid_capacity(&tanks, id).saturating_sub(held);
                scale = scale.min(room as f64 / gained);
            }
        }
        if scale <= 0.0 {
            return;
        }
        let mut changed = false;
        for (id, ml) in inputs {
            let used = (*ml as f64 * scale) as u64;
            if let Some(held) = store.get_mut(id) {
                *held = held.saturating_sub(used);
                changed |= used > 0;
            }
        }
        for (id, ml) in outputs {
            let made = (*ml as f64 * scale) as u64;
            if made > 0 && is_supported_liquid(self, id) {
                *store.entry(id.clone()).or_insert(0) += made;
                changed = true;
            }
        }
        if !changed {
            return;
        }
        store.retain(|_, ml| *ml > 0);
        for (id, _) in outputs {
            let held = store.get(id).copied().unwrap_or(0);
            let own = assigned_capacity(&self.grid_tanks(&grid), id);
            self.fluid_autofill(&grid, id, held.saturating_sub(own));
        }
        let anchor = FluidNetworks::anchor(&grid);
        if store.is_empty() {
            self.fluid_networks_mut().stores.remove(&anchor);
        } else {
            self.fluid_networks_mut().stores.insert(anchor, store);
        }
        self.prune_fluid_networks();
    }

    /// BN `fluid_grid::add_grid_connection`: connects two orthogonally adjacent
    /// OMTs (horizontally or vertically) and merges their stored liquids.
    pub fn fluid_add_connection(&mut self, lhs: FluidOmt, rhs: FluidOmt) -> Result<()> {
        self.require_fluid_network()?;
        ensure!(
            orthogonal(lhs, rhs),
            "fluid connections require orthogonally adjacent tiles"
        );
        let e = edge(lhs, rhs);
        let already = self.fluid_networks().is_some_and(|n| n.links.contains(&e));
        ensure!(!already, "fluid tiles already connected");

        let lhs_grid = self.fluid_grid_at(lhs);
        let rhs_grid = self.fluid_grid_at(rhs);
        let same_grid = lhs_grid.contains(&rhs);
        let lhs_anchor = FluidNetworks::anchor(&lhs_grid);
        let rhs_anchor = FluidNetworks::anchor(&rhs_grid);

        let net = self.fluid_networks_mut();
        net.links.insert(e);
        if !same_grid {
            let lhs_store = net.stores.remove(&lhs_anchor).unwrap_or_default();
            let rhs_store = net.stores.remove(&rhs_anchor).unwrap_or_default();
            let merged = merge_stores(&lhs_store, &rhs_store);
            if !merged.is_empty() {
                let new_anchor = lhs_anchor.min(rhs_anchor);
                net.stores.insert(new_anchor, merged);
            }
        }
        Ok(())
    }

    /// BN `fluid_grid::remove_grid_connection`: disconnects two adjacent OMTs
    /// and splits stored liquids by capacity ratio if the graph separates.
    pub fn fluid_remove_connection(&mut self, lhs: FluidOmt, rhs: FluidOmt) -> Result<()> {
        self.require_fluid_network()?;
        ensure!(
            orthogonal(lhs, rhs),
            "fluid connections require orthogonally adjacent tiles"
        );
        let e = edge(lhs, rhs);
        let exists = self.fluid_networks().is_some_and(|n| n.links.contains(&e));
        ensure!(exists, "fluid tiles are not connected");

        let old_grid = self.fluid_grid_at(lhs);
        let old_anchor = FluidNetworks::anchor(&old_grid);
        let old_store = self
            .fluid_networks_mut()
            .stores
            .remove(&old_anchor)
            .unwrap_or_default();
        self.fluid_networks_mut().links.remove(&e);

        let lhs_grid = self.fluid_grid_at(lhs);
        if lhs_grid.contains(&rhs) {
            if !old_store.is_empty() {
                self.fluid_networks_mut()
                    .stores
                    .insert(old_anchor, old_store);
            }
        } else {
            let rhs_grid = self.fluid_grid_at(rhs);
            let (lhs_cap, _) = self.grid_tank_metrics(&lhs_grid);
            let (rhs_cap, _) = self.grid_tank_metrics(&rhs_grid);
            let (lhs_store, rhs_store) = split_stores(&old_store, lhs_cap, rhs_cap);
            let net = self.fluid_networks_mut();
            if !lhs_store.is_empty() {
                net.stores
                    .insert(FluidNetworks::anchor(&lhs_grid), lhs_store);
            }
            if !rhs_store.is_empty() {
                net.stores
                    .insert(FluidNetworks::anchor(&rhs_grid), rhs_store);
            }
        }
        self.prune_fluid_networks();
        Ok(())
    }

    fn tank_ml(&self, p: Point) -> Option<u32> {
        self.map.at(p)?.furniture?.site.tank_ml
    }

    /// BN `fluid_grid::assign_tank_liquid`: assigns a liquid type to a tank
    /// tile. A tank holds to its liquid until it is unassigned.
    pub fn fluid_assign_tank_liquid(&mut self, p: Point, liquid_id: &str) -> Result<()> {
        self.require_fluid_network()?;
        ensure!(self.tank_ml(p).is_some(), "tile has no fluid tank");
        ensure!(
            is_supported_liquid(self, liquid_id),
            "unsupported liquid {liquid_id}"
        );
        ensure!(
            self.fluid_assigned_tank_liquid(p)
                .map_or(true, |held| held == liquid_id),
            "the tank is assigned to a different liquid"
        );
        let zone = self.active_zone().to_owned();
        let key = index(&self.map, p);
        self.fluid_networks_mut()
            .assigned
            .entry(zone)
            .or_default()
            .insert(key, liquid_id.to_owned());
        Ok(())
    }

    /// Whether the rest of the network can hold what is stored without the
    /// tank at `p` (BN `unassign_tank_liquid`).
    pub(super) fn fluid_tank_is_spare(&self, p: Point) -> bool {
        self.fluid_assigned_tank_liquid(p).is_some() && self.fluid_tank_is_removable(p)
    }

    /// The same for any tank (BN `disconnect_tank`).
    pub(super) fn fluid_tank_is_removable(&self, p: Point) -> bool {
        let Some(own) = self.tank_ml(p) else {
            return false;
        };
        let omt = self.fluid_omt_of(p);
        let stats = self.fluid_storage_stats_at(omt);
        if stats.stored_ml > stats.capacity_ml.saturating_sub(u64::from(own)) {
            return false;
        }
        self.fluid_assigned_tank_liquid(p).map_or(true, |liquid| {
            let held = stats.stored_by_type.get(liquid).copied().unwrap_or(0);
            held <= self.fluid_room_for(&self.fluid_grid_at(omt), liquid, p)
        })
    }

    /// The free tanks of the network take over from the tank at `p`, which
    /// loses its liquid name.
    pub(super) fn fluid_release_tank(&mut self, p: Point) -> Result<()> {
        let Some(liquid) = self.fluid_assigned_tank_liquid(p).map(str::to_owned) else {
            return Ok(());
        };
        let omt = self.fluid_omt_of(p);
        let grid = self.fluid_grid_at(omt);
        let held = self
            .fluid_storage_stats_at(omt)
            .stored_by_type
            .get(&liquid)
            .copied()
            .unwrap_or(0);
        let own = self.tank_ml(p).context("no tank")?;
        let others =
            assigned_capacity(&self.grid_tanks(&grid), &liquid).saturating_sub(u64::from(own));
        // While this tank has its liquid, so that it is not taken again.
        self.fluid_autofill(&grid, &liquid, held.saturating_sub(others));
        let zone = self.active_zone().to_owned();
        let key = index(&self.map, p);
        let net = self.fluid_networks_mut();
        if let Some(tiles) = net.assigned.get_mut(&zone) {
            tiles.remove(&key);
            if tiles.is_empty() {
                net.assigned.remove(&zone);
            }
        }
        self.prune_fluid_networks();
        Ok(())
    }

    /// The capacity of the other tanks of the network that can take `liquid`.
    fn fluid_room_for(&self, grid: &BTreeSet<FluidOmt>, liquid: &str, skip: Point) -> u64 {
        let mut room = 0_u64;
        for zone in self.visited_zones() {
            let Some(map) = self.zone_map(zone) else {
                continue;
            };
            let assigned = self.fluid_networks().and_then(|net| net.assigned.get(zone));
            for y in 0..map.height() {
                for x in 0..map.width() {
                    let p = Point { x, y };
                    let Some(ml) = map
                        .at(p)
                        .and_then(|c| c.furniture)
                        .and_then(|f| f.site.tank_ml)
                    else {
                        continue;
                    };
                    let other = assigned.and_then(|tiles| tiles.get(&index(map, p)));
                    if (zone == self.active_zone() && p == skip)
                        || !grid.contains(&omt_at(map, p))
                        || other.is_some_and(|id| id != liquid)
                    {
                        continue;
                    }
                    room = room.saturating_add(u64::from(ml));
                }
            }
        }
        room
    }

    /// BN `fluid_grid::unassign_tank_liquid`: clears a tank tile's assigned
    /// liquid, if the rest of the network can hold what is stored.
    pub fn fluid_unassign_tank_liquid(&mut self, p: Point) -> Result<()> {
        self.require_fluid_network()?;
        ensure!(
            self.fluid_assigned_tank_liquid(p).is_some(),
            "the tank is not assigned"
        );
        ensure!(
            self.fluid_tank_is_spare(p),
            "the rest of the fluid grid cannot hold this tank's liquid"
        );
        self.fluid_release_tank(p)
    }

    /// Returns the liquid assigned to the tank at `p`, if any. A tank that is
    /// gone has no assignment.
    pub fn fluid_assigned_tank_liquid(&self, p: Point) -> Option<&str> {
        self.tank_ml(p)?;
        let zone = self.active_zone();
        let key = index(&self.map, p);
        self.fluid_networks()?
            .assigned
            .get(zone)?
            .get(&key)
            .map(String::as_str)
    }

    /// Whether the two neighbouring tiles have a plumbing connection.
    pub fn fluid_connected(&self, lhs: FluidOmt, rhs: FluidOmt) -> bool {
        self.fluid_networks()
            .is_some_and(|n| n.links.contains(&edge(lhs, rhs)))
    }

    /// Move what a save holds in the old sprinkler tanks into the network
    /// store. Nothing is lost, also when it is more than the tanks take.
    pub(super) fn fluid_take_over(&mut self, omt: FluidOmt, liquid_id: &str, charges: u32) {
        let Some(ml) = volume_from_charges(self, liquid_id, charges).filter(|&ml| ml > 0) else {
            return;
        };
        let grid = self.fluid_grid_at(omt);
        let anchor = FluidNetworks::anchor(&grid);
        let allow_mixed = self.grid_tank_metrics(&grid).1 > 1;
        let store = self.fluid_networks_mut().stores.entry(anchor).or_default();
        add_liquid_to_store(store, liquid_id, ml, allow_mixed);
        let held = store.get(liquid_id).copied().unwrap_or(0);
        let own = assigned_capacity(&self.grid_tanks(&grid), liquid_id);
        self.fluid_autofill(&grid, liquid_id, held.saturating_sub(own));
    }

    /// The whole charges of one liquid on the network at `omt`, and how many
    /// more would fit.
    pub(super) fn fluid_charges_and_room(&self, omt: FluidOmt, liquid_id: &str) -> (u32, u32) {
        let stats = self.fluid_storage_stats_at(omt);
        let held = stats.stored_by_type.get(liquid_id).copied().unwrap_or(0);
        let (free, ..) = self.fluid_free_ml(&self.fluid_grid_at(omt), liquid_id);
        (
            charges_from_volume(self, liquid_id, held),
            charges_from_volume(self, liquid_id, free),
        )
    }
}
