//! Persistent work on an adjacent tile. Construction spends the same
//! physical components and tool charges as crafting. Permanent edits are
//! applied before replaying any subsequent door changes from a snapshot.

mod access;
mod activities;
mod alarm;
mod bathing;
mod climb;
pub(in crate::world) mod construction;
pub use construction::{GraveReport, TrunkPlankReport};
mod crops;
pub(in crate::world) mod cutting;
pub(super) mod deployables;
pub(super) mod examine;
pub(in crate::world) mod fluid;
pub(super) use fluid::NativeFluids;
pub use fluid::{FluidOmt, FluidStats};
pub(in crate::world) mod drag;
mod fungal_terrain;
mod grid;
mod joins;
mod network;
mod overhead;
pub use joins::{GridJoin, GridKind, GRID_WAYS};
pub use network::WirePlan;
pub(super) use network::{Circuits, Wiring};
pub(super) mod processing;
mod save;
mod sites;
pub(in crate::world) mod smash;
pub(in crate::world) use smash::Hurt;
mod tiles;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{gates, items::has_flag, World};
use crate::{
    catalog::ActiveSpecial,
    crafting::{Consumption, RecipeCatalog},
    random::Random,
    Calendar, Catalog, Cell, Device, Map, Point, MOVES_PER_TURN,
};
pub use activities::BuildActivity;
pub use construction::{
    BuildReport, Piece, RampKind, RampReport, StairKind, StairReport, TakedownBlock,
    TakedownChange, TakedownFailure, Takedowned,
};
pub(in crate::world) use crops::{epoch, epochs, growable, BnPlant};
pub use crops::{Before, Crop, CropStage, Fertilizer, Taint};
pub use grid::GridPower;
pub use processing::{furnaces::FurnaceState, vats::VesselView, ProcessingKind};
pub use sites::{BuildSite, Reclaimed, SiteReport};
pub use smash::{Collapse, Struck};

const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Settlement {
    #[serde(skip)]
    pub(super) calendar: Calendar,
    rules: u64,
    pub(super) rolls: Random,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) water_rolls: Option<Random>,
    zones: BTreeMap<String, Site>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    networks: Option<network::Networks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fluid_networks: Option<fluid::FluidNetworks>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    changes: BTreeMap<u32, Edit>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    retired: BTreeSet<usize>,
    crops: BTreeMap<u32, Crop>,
    stored_kj: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    banks: Option<BTreeMap<u32, u32>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tanks: BTreeMap<u32, fluid::Tank>,
    #[serde(skip)]
    devices: BTreeMap<u32, Device>,
    /// Sparse index of furniture tank capacities (`tile_index -> tank_ml`).
    #[serde(skip)]
    fluid_tanks: BTreeMap<u32, u32>,
    /// Sparse index of fluid transformers and rain collectors (`tile_index -> rule`).
    #[serde(skip)]
    fluid_rules: BTreeMap<u32, crate::catalog::FluidRule>,
    /// Squares where a collapse or a construction changed what is above.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    overhead: BTreeMap<u32, overhead::Overhead>,
    /// Whether those squares of an imported map lay under the open sky before.
    #[serde(skip)]
    ceilings: BTreeMap<u32, overhead::Ceiling>,
    /// Squares whose crop came with the BN import.
    #[serde(skip)]
    imported: BTreeSet<u32>,
    /// What happened to the unfinished constructions of the BN save.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    works: BTreeMap<u32, sites::Work>,
    /// Signs of mapgen that went with a furniture that was taken apart.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    erased: BTreeSet<u32>,
    /// Elapsed second at which the countdown of a square ends.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    timers: BTreeMap<u32, u64>,
    /// The countdown furniture of the floor.
    #[serde(skip)]
    countdowns: BTreeMap<u32, ActiveSpecial>,
    /// The deadlines that the import gave. A saved rest can be longer than
    /// the timer of the definition.
    #[serde(skip)]
    start_timers: BTreeMap<u32, u64>,
    /// Loading only. What the start itself changed, such as a wall that gave
    /// way to a vehicle: the fresh map has it already, and so has the save.
    #[serde(skip)]
    start_changes: BTreeMap<u32, Edit>,
    /// The size of a floor that the work made where no map describes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bare: Option<(u16, u16)>,
}

impl Site {
    fn bare(&self) -> Option<(u16, u16)> {
        self.bare
    }

    fn set_bare(&mut self, width: u16, height: u16) {
        self.bare = Some((width, height));
    }

    fn overhead_at(&self, i: u32) -> Option<&overhead::Overhead> {
        self.overhead.get(&i)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tile {
    terrain: String,
    furniture: Option<String>,
}

impl Tile {
    fn from(cell: Cell<'_>) -> Self {
        Self {
            terrain: cell.terrain.id.clone(),
            furniture: cell.furniture.map(|d| d.id.clone()),
        }
    }

    fn cell<'a>(&self, data: &'a Catalog) -> Result<Cell<'a>> {
        Ok(Cell {
            terrain: data
                .terrain(&self.terrain)
                .context("unknown built terrain")?,
            furniture: self
                .furniture
                .as_deref()
                .map(|name| data.furniture(name).context("unknown installed furniture"))
                .transpose()?,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    original: Tile,
    current: Tile,
}

pub(super) fn index(map: &Map<'_>, p: Point) -> u32 {
    u32::from(p.y) * u32::from(map.width()) + u32::from(p.x)
}

pub(super) fn point(map: &Map<'_>, i: u32) -> Point {
    let width = u32::from(map.width());
    Point {
        x: (i % width) as u16,
        y: (i / width) as u16,
    }
}

fn range(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl Settlement {
    /// Whether the record of this zone says that no map describes it.
    pub(super) fn made(&self, id: &str) -> bool {
        self.zones.get(id).is_some_and(|s| s.bare.is_some())
    }

    /// A nested mapgen tile that supplies both layers supersedes the
    /// entire construction edit. Keep crops, tanks and live grid devices
    /// in place until the survivor can safely move them.
    pub(super) fn replace_base_tile<'a>(
        &mut self,
        zone: &str,
        map: &mut Map<'a>,
        at: Point,
        cell: Cell<'a>,
    ) -> Result<()> {
        let site = self
            .zones
            .get_mut(zone)
            .context("missing settlement floor")?;
        let i = index(map, at);
        site.check_fixture(i)?;
        site.set_tile(map, at, cell);
        site.changes.remove(&i);
        site.erased.remove(&i);
        site.reset_overhead(map, i);
        Ok(())
    }

    /// Furniture alone supersedes earlier fixture work, while a built
    /// wall or doorway keeps its independent terrain edit.
    pub(super) fn replace_base_furniture(
        &mut self,
        zone: &str,
        map: &Map<'_>,
        at: Point,
        cell: Cell<'_>,
    ) -> Result<()> {
        let site = self
            .zones
            .get_mut(zone)
            .context("missing settlement floor")?;
        let i = index(map, at);
        let old = map.at(at).context("missing work site tile")?;
        // A nested plan can repeat a working refrigerator on the same
        // square. An identical fixture still owns its grid and tank state.
        if old.furniture.map(|f| &f.id) != cell.furniture.map(|f| &f.id) {
            site.check_fixture(i)?;
        }
        if let Some(edit) = site.changes.get_mut(&i) {
            let furniture = cell.furniture.map(|f| f.id.clone());
            edit.original.furniture.clone_from(&furniture);
            edit.current.furniture = furniture;
            if edit.original == edit.current {
                site.changes.remove(&i);
            }
        }
        site.update_fixture(i, old, cell);
        site.erased.remove(&i);
        Ok(())
    }

    /// A translation changes the original lock, leaving an already
    /// broken doorframe as an independent player edit.
    pub(super) fn translate_base_lock(
        &mut self,
        zone: &str,
        map: &Map<'_>,
        at: Point,
    ) -> Result<()> {
        let site = self
            .zones
            .get_mut(zone)
            .context("missing settlement floor")?;
        let i = index(map, at);
        if let Some(edit) = site.changes.get_mut(&i) {
            for layer in [&mut edit.original, &mut edit.current] {
                if layer.terrain == "t_door_metal_locked" {
                    layer.terrain = "t_door_metal_c".into();
                }
            }
            if edit.original == edit.current {
                site.changes.remove(&i);
            }
        }
        Ok(())
    }

    /// A mission can replace terrain the survivor has already dismantled.
    /// Keep any furniture change relative to the newly generated floor.
    pub(super) fn replace_base_terrain(
        &mut self,
        zone: &str,
        map: &mut Map<'_>,
        at: Point,
        terrain: &str,
    ) -> Result<()> {
        let site = self
            .zones
            .get_mut(zone)
            .context("missing settlement floor")?;
        let i = index(map, at);
        if let Some(edit) = site.changes.get_mut(&i) {
            terrain.clone_into(&mut edit.original.terrain);
            terrain.clone_into(&mut edit.current.terrain);
            if edit.original == edit.current {
                site.changes.remove(&i);
            }
        }
        site.reset_overhead(map, i);
        Ok(())
    }
}

impl Site {
    fn check_fixture(&self, i: u32) -> Result<()> {
        ensure!(
            !self.crops.contains_key(&i)
                && !self.tanks.contains_key(&i)
                && !self.devices.contains_key(&i),
            "work site in use"
        );
        Ok(())
    }

    pub(super) fn set_tile<'a>(&mut self, map: &mut Map<'a>, p: Point, cell: Cell<'a>) {
        let i = index(map, p);
        let old = map.rebuild_tile(p, cell);
        let entry = self.changes.entry(i).or_insert_with(|| Edit {
            original: Tile::from(old),
            current: Tile::from(cell),
        });
        entry.current = Tile::from(cell);
        if entry.current == entry.original {
            self.changes.remove(&i);
        }
        self.update_fixture(i, old, cell);
    }

    fn update_fixture(&mut self, i: u32, old: Cell<'_>, cell: Cell<'_>) {
        if old.furniture.map(|f| &f.id) != cell.furniture.map(|f| &f.id) {
            self.tanks.remove(&i);
            self.timers.remove(&i);
            self.countdowns.remove(&i);
            let countdown = cell
                .furniture
                .and_then(|f| f.site.special.as_ref())
                .filter(|s| matches!(s, ActiveSpecial::Countdown { .. }));
            if let Some(countdown) = countdown {
                self.countdowns.insert(i, countdown.clone());
            }
        }
        self.devices.remove(&i);
        if let Some(d) = cell.furniture.and_then(|f| f.site.device.as_ref()) {
            self.devices.insert(i, d.clone());
        }
        self.fluid_tanks.remove(&i);
        self.fluid_rules.remove(&i);
        if let Some(f) = cell.furniture {
            if let Some(ml) = f.site.tank_ml {
                self.fluid_tanks.insert(i, ml);
            }
            if let Some(rule) = f
                .site
                .fluid
                .as_deref()
                .filter(|r| !matches!(r, crate::catalog::FluidRule::Fixture { .. }))
            {
                self.fluid_rules.insert(i, rule.clone());
            }
        }
        if let Some(banks) = &mut self.banks {
            if let Some(Device::Battery { capacity }) = self.devices.get(&i) {
                let stored = banks.entry(i).or_default();
                *stored = (*stored).min(*capacity);
            } else {
                banks.remove(&i);
            }
        }
    }
}

impl<'a> World<'a> {
    pub fn enable_settlement(&mut self, calendar: Calendar) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.zones.parked.is_empty()
                && self.matches_climate(calendar)
                && self.settlement.is_none(),
            "settlement requires a new world"
        );
        let data = self.map.catalog();
        let mut rules = data.site_hash(calendar)?;
        if self.in_wave(smash::WAVE) {
            rules = data.smash_hash(rules)?;
        }
        if self.in_wave(gates::COMBAT_COVER_DAMAGE) {
            rules = data.cover_hash(rules)?;
        }
        if self.in_wave(crate::gates::ITEMS_METAL_CUTTING) {
            rules = data.cutting_hash(rules)?;
        }
        if self.in_wave(crate::world::gates::W_MAPGEN_VEHICLES) {
            rules = data.clearing_hash(rules)?;
        }
        if self.in_wave(super::gates::B_PLANTED_CROPS) {
            rules = data.plant_hash(rules)?;
        }
        if self.in_wave(super::gates::COMBAT_BLAST_BREACH) {
            rules = data.blast_hash(rules, self.wave)?;
        }
        if self.in_wave(gates::COMBAT_BURNING_AMMO) {
            rules = data.ammo_effect_hash(rules)?;
        }
        if self.in_wave(gates::COMBAT_FLASH_AND_GAS) {
            rules = data.payload_rules(rules)?;
        }
        if self.in_wave(crate::world::gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            rules = data.construction_hash(rules)?;
        }
        if self.in_wave(gates::B_PARTIAL_CONSTRUCTION) {
            rules = data.unfinished_hash(rules)?;
        }
        if self.takedowns_open() {
            rules = data.takedown_hash(rules)?;
        }
        if self.special_builds_open() {
            rules = data.special_build_hash(rules)?;
        }
        if self.in_wave(super::gates::W_LOCKS) {
            rules = data.lock_hash(rules)?;
        }
        if self.in_wave(gates::W_FORAGE) {
            rules = data.forage_hash(rules)?;
        }
        self.settlement = Some(Settlement {
            calendar,
            rules,
            rolls: Random(self.combat.0 ^ 0x6372_745f_6661_726d),
            water_rolls: None,
            zones: BTreeMap::new(),
            networks: None,
            fluid_networks: None,
        });
        self.enter_settlement(0);
        Ok(())
    }

    /// Rescan the active zone after unsaved submaps are drawn into it at turn 0.
    pub(in crate::world) fn refresh_drawn_settlement(&mut self) {
        let Some(s) = &mut self.settlement else {
            return;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        if let Some(existing) = s.zones.get_mut(id) {
            let native_grid = s.networks.as_ref().is_some_and(|n| !n.is_local());
            let mut scanned = Site::scan(&self.map);
            scanned.stored_kj = existing.stored_kj;
            if native_grid {
                scanned.banks = Some(scanned.initial_banks(&self.map));
            }
            *existing = scanned;
        }
    }

    pub fn enable_water_sources(&mut self, seed: u64) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.settlement_enabled()
                && self.food_temperature_enabled()
                && !self.water_sources_enabled(),
            "water quality requires a new settlement with food temperature"
        );
        let data = self.map.catalog();
        let state = self.settlement.as_mut().expect("settlement");
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&("water_sources", state.rules, seed))?;
        for m in data.mutations().filter(|m| m.food_poison_immune) {
            hash.record(&("mutation", &m.id))?;
        }
        for b in data.bionics().filter(|b| b.food_poison_immune) {
            hash.record(&("bionic", &b.id))?;
        }
        for name in ["water", "water_clean", "water_sewage", "salt_water"] {
            hash.record(&(name, data.item_definition(name)))?;
        }
        for d in data
            .item_definitions()
            .filter(|d| d.use_actions.contains("WATER_PURIFIER"))
        {
            hash.record(&(&d.id, d, d.tool_capacity, d.tool_initial, &d.tool_cells))?;
        }
        state.rules = hash.finish();
        state.water_rolls = Some(Random(seed ^ 0x7761_7465_725f_626e));
        Ok(())
    }

    pub fn settlement_enabled(&self) -> bool {
        self.settlement.is_some()
    }

    /// BN uncovers a blocking coffin under the digger. Only the recorded
    /// excavation can serve as the survivor's origin, never a destination.
    pub(super) fn on_exhumed_grave(&self, zone: &str, map: &Map<'_>, at: Point) -> bool {
        let Some(cell) = map.resident(at) else {
            return false;
        };
        let Some(coffin) = cell
            .furniture
            .filter(|f| f.cost < 0 && matches!(f.id.as_str(), "f_coffin_c" | "f_coffin_o"))
        else {
            return false;
        };
        self.in_wave(gates::W_DIG)
            && map.supported(cell)
            && cell.terrain.cost > 0
            && map
                .catalog()
                .terrain("t_grave")
                .and_then(|t| t.site.earth.dig.as_ref())
                .is_some_and(|dig| dig.result == cell.terrain.id)
            && self
                .settlement
                .as_ref()
                .and_then(|s| s.zones.get(zone))
                .and_then(|site| site.changes.get(&index(map, at)))
                .is_some_and(|edit| {
                    edit.current.terrain == cell.terrain.id
                        && edit.current.furniture.as_ref() == Some(&coffin.id)
                })
    }

    fn site(&self) -> Option<&Site> {
        self.settlement.as_ref()?.zones.get(self.active_zone())
    }

    #[cfg(test)]
    pub(in crate::world) fn site_fixture_counts(&self) -> (usize, usize, usize) {
        self.site().map_or((0, 0, 0), |s| {
            (
                s.fluid_tanks.len(),
                s.devices.len(),
                s.banks.as_ref().map_or(0, |b| b.len()),
            )
        })
    }

    fn site_mut(&mut self) -> &mut Site {
        let id = self.zones.active.as_deref().unwrap_or("valley");
        self.settlement
            .as_mut()
            .expect("settlement enabled")
            .zones
            .get_mut(id)
            .expect("visited zone")
    }

    pub(super) fn edit_site(&mut self, p: Point, cell: Cell<'a>) {
        self.set_site_tile(p, cell);
        self.refresh_senses();
    }

    /// Change many tiles of the active floor and look around once.
    pub(super) fn edit_sites(&mut self, cells: impl IntoIterator<Item = (Point, Cell<'a>)>) {
        for (p, cell) in cells {
            self.set_site_tile(p, cell);
        }
        self.refresh_senses();
    }

    /// Edit only the map to which a smart remote was bound. Parked maps
    /// may be shared with previews and snapshots, so copy before editing.
    #[cfg(feature = "lua")]
    pub(super) fn operate_remote(
        &mut self,
        zone: &str,
        base: Point,
        edits: &[(Point, String)],
        kj: u32,
    ) -> Result<()> {
        ensure!(
            self.grid_in_zone(zone, base)
                .is_some_and(|g| g.available_kj() >= u64::from(kj)),
            "insufficient grid charge"
        );
        let active = zone == self.active_zone();
        for (p, id) in edits {
            let mut cell = self
                .zone_map(zone)
                .and_then(|m| m.at(*p))
                .context("invalid remote tile")?;
            cell.terrain = self
                .map
                .catalog()
                .terrain(id)
                .context("missing remote target")?;
            let monsters = if active {
                &self.zombies
            } else {
                &self
                    .zones
                    .parked
                    .get(zone)
                    .context("unknown home")?
                    .monsters
            };
            ensure!(
                cell.move_cost().is_some()
                    || ((!active || *p != self.player)
                        && self.npc_in_zone(zone, *p).is_none()
                        && self.vehicle_in_zone(zone, *p).is_none()
                        && !monsters.iter().any(|m| m.position == *p)),
                "remote target occupied"
            );
            if active {
                self.edit_site(*p, cell);
            } else {
                self.edit_floor(zone, *p, cell)?;
            }
        }
        if self.has_native_networks() {
            self.draw_native(Some(zone), base, kj);
        } else {
            let site = self
                .settlement
                .as_mut()
                .and_then(|s| s.zones.get_mut(zone))
                .context("missing grid")?;
            site.stored_kj = site
                .stored_kj
                .checked_sub(u64::from(kj))
                .context("grid exhausted")?;
        }
        Ok(())
    }

    pub(in crate::world) fn set_site_tile(&mut self, p: Point, cell: Cell<'a>) {
        let id = self.active_zone().to_owned();
        self.edit_floor(&id, p, cell).expect("visited zone");
    }

    /// Synchronize settlement fixture caches after a spell edits `p` directly
    /// on `self.map` (without going through `Site::set_tile`).
    pub(in crate::world) fn sync_site_fixture(&mut self, p: Point, old: Cell<'a>, cell: Cell<'a>) {
        if self.settlement.is_none() {
            return;
        }
        let i = index(&self.map, p);
        let id = self.active_zone().to_owned();
        if let Some(site) = self.settlement.as_mut().and_then(|s| s.zones.get_mut(&id)) {
            if old.furniture.map(|f| &f.id) != cell.furniture.map(|f| &f.id) {
                site.crops.remove(&i);
            }
            site.update_fixture(i, old, cell);
            site.stored_kj = site.stored_kj.min(site.capacity());
        }
        if self
            .settlement
            .as_ref()
            .is_some_and(|s| s.fluid_networks.is_some())
        {
            self.prune_fluid_tanks();
        }
    }

    /// Place a test fixture through the same persistent edits as construction.
    /// Client tests can then exercise both sides of an actual area boundary
    /// without forging the regenerated map or its saved fingerprint.
    #[cfg(feature = "test-fixtures")]
    #[doc(hidden)]
    pub fn place_test_terrain(&mut self, zone: &str, at: Point, terrain: &str) -> Result<()> {
        let map = self.zone_map(zone).context("missing fixture map")?;
        ensure!(map.at(at).is_some(), "fixture outside map");
        let cell = Cell {
            terrain: map
                .catalog()
                .terrain(terrain)
                .context("missing fixture terrain")?,
            furniture: None,
        };
        self.edit_floor(zone, at, cell)?;
        self.invalidate_visibility();
        self.refresh_senses();
        Ok(())
    }

    /// Put a piece of furniture on the active floor, as a construction does.
    /// Client tests examine a machine without building it first.
    #[cfg(feature = "test-fixtures")]
    #[doc(hidden)]
    pub fn place_test_furniture(&mut self, at: Point, furniture: &str) -> Result<()> {
        let data = self.map.catalog();
        let cell = Cell {
            terrain: self.map.at(at).context("fixture outside map")?.terrain,
            furniture: Some(
                data.furniture(furniture)
                    .context("missing fixture furniture")?,
            ),
        };
        self.edit_site(at, cell);
        self.invalidate_visibility();
        self.refresh_senses();
        Ok(())
    }

    /// Change a tile of any visited floor. Crops of a tile that turns into
    /// something else are up to the caller.
    pub(in crate::world) fn edit_floor(
        &mut self,
        zone: &str,
        p: Point,
        cell: Cell<'a>,
    ) -> Result<()> {
        let (map, site) = self.floor_parts(zone)?;
        site.set_tile(map, p, cell);
        site.stored_kj = site.stored_kj.min(site.capacity());
        Ok(())
    }

    /// The map of a visited floor together with its record.
    fn floor_parts(&mut self, zone: &str) -> Result<(&mut Map<'a>, &mut Site)> {
        let map = if zone == self.zones.active.as_deref().unwrap_or("valley") {
            &mut self.map
        } else {
            let parked = self.zones.parked.get_mut(zone).context("missing home")?;
            &mut std::sync::Arc::make_mut(parked).map
        };
        let sites = &mut self.settlement.as_mut().context("no settlement")?.zones;
        Ok((map, sites.get_mut(zone).context("missing settlement")?))
    }

    pub(super) fn enter_settlement(&mut self, start: u64) {
        let Some(settlement) = &mut self.settlement else {
            return;
        };
        let native_grid = settlement.networks.as_ref().is_some_and(|n| !n.is_local());
        let id = self.zones.active.as_deref().unwrap_or("valley");
        settlement.zones.entry(id.to_owned()).or_insert_with(|| {
            let mut site = Site::scan(&self.map);
            if native_grid {
                site.banks = Some(site.initial_banks(&self.map));
            }
            site
        });
        // Food-temperature campaigns already ticked parked devices.
        self.tick_site(if self.food_temperature_enabled() {
            self.elapsed_moves
        } else {
            start
        });
        self.tick_flora(start);
    }

    /// Countdown furniture changes when its time is up, on every floor, by
    /// the global clock. Only imported grids run them. Returns whether the
    /// active floor changed.
    fn advance_tile_timers(&mut self, start: u64) -> bool {
        if !self.in_wave(gates::B_ACTIVE_TILES) || !self.has_native_networks() {
            return false;
        }
        let now = self.elapsed_moves / SECOND;
        let active = self.active_zone().to_owned();
        let mut due = Vec::new();
        for (id, site) in &mut self.settlement.as_mut().expect("native grid").zones {
            for (&i, countdown) in &site.countdowns {
                if let ActiveSpecial::Countdown { seconds, next } = countdown {
                    let end = *site
                        .timers
                        .entry(i)
                        .or_insert(start / SECOND + u64::from(*seconds));
                    if end <= now {
                        due.push((id.clone(), i, next.clone()));
                    }
                }
            }
        }
        let mut changed = false;
        for (id, i, next) in due {
            let next = next.and_then(|name| self.map.catalog().furniture(&name));
            let Some(map) = self.zone_map(&id) else {
                continue;
            };
            let p = point(map, i);
            let Some(mut cell) = map.at(p) else {
                continue;
            };
            cell.furniture = next;
            changed |= id == active;
            self.edit_floor(&id, p, cell).expect("visited zone");
        }
        changed
    }

    pub(super) fn advance_settlement(&mut self, start: u64) {
        self.prune_grid_entries();
        let mut changed = self.settle_floor();
        changed |= self.advance_tile_timers(start);
        changed |= self.advance_networks(start);
        if self.food_temperature_enabled()
            && start / (60 * SECOND) != self.elapsed_moves / (60 * SECOND)
        {
            if let Some(s) = &mut self.settlement {
                for (id, zone) in &mut self.zones.parked {
                    let Some(site) = s.zones.get_mut(id) else {
                        continue;
                    };
                    if site.banks.is_none() && !site.devices.is_empty() {
                        site.advance_grid(
                            &mut std::sync::Arc::make_mut(zone).map,
                            s.calendar,
                            start,
                            self.elapsed_moves,
                            self.environment.as_ref().map(|e| e.seed),
                        );
                    }
                }
            }
        }
        changed |= self.tick_site(start);
        if self.tick_flora(start) || changed {
            self.refresh_senses();
        }
    }

    /// Advance planted crop stages and furniture on the active zone after a
    /// debug clock jump so saves and harvest actions match the new clock (`#504`).
    pub(in crate::world) fn settle_debug_crops(&mut self) -> bool {
        let Some(s) = &mut self.settlement else {
            return false;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        s.zones
            .get_mut(id)
            .is_some_and(|site| site.grow(&mut self.map, s.calendar, self.elapsed_moves))
    }

    fn tick_site(&mut self, start: u64) -> bool {
        let Some(s) = &mut self.settlement else {
            return false;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let site = s.zones.get_mut(id).expect("visited zone");
        let mut changed = site.grow(&mut self.map, s.calendar, self.elapsed_moves);
        changed |= site.advance_grid(
            &mut self.map,
            s.calendar,
            start,
            self.elapsed_moves,
            self.environment.as_ref().map(|e| e.seed),
        );
        changed
    }

    pub(in crate::world) fn work_site_clear(&self, p: Point) -> bool {
        self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && self.camp().map_or(true, |camp| camp.position != p)
            && !self.zombies.iter().any(|m| m.position == p)
    }

    pub(super) fn work_square(&self, p: Point) -> Result<Cell<'a>> {
        self.work_square_from(self.player, p)
    }

    pub(super) fn work_square_from(&self, stand: Point, p: Point) -> Result<Cell<'a>> {
        ensure!(
            self.settlement_enabled() && self.hp > 0,
            "settlement work is disabled"
        );
        ensure!(
            range(stand, p) == 1 && self.work_site_clear(p),
            "expected an unoccupied adjacent tile"
        );
        self.map.at(p).context("outside the map")
    }

    fn strength(&self) -> u16 {
        self.survivor.map_or(8, |s| u16::from(s.strength))
    }

    pub(super) fn work(&mut self, moves: u32) -> Result<()> {
        self.reset_aim();
        self.running = false;
        self.advance_time(moves)
    }

    /// Like [`Self::work`] for work whose result is already in the news of
    /// this action.
    pub(super) fn work_on(&mut self, moves: u32) -> Result<()> {
        self.reset_aim();
        self.running = false;
        self.advance_after(moves)
    }

    /// Resolve liquid sources in the same order as BN map::water_from.
    pub fn source_liquid(&self, p: Point) -> Option<crate::Item> {
        // A survivor can examine shallow water while standing in it.
        let cell = if p == self.player && self.hp > 0 && self.settlement_enabled() {
            self.map.at(p)?
        } else {
            self.work_square(p).ok()?
        };
        let terrain = cell.terrain;
        let furn = cell.furniture.and_then(|f| f.site.liquid_source.as_deref());
        let id = if has_flag(cell, "SALT_WATER") {
            "salt_water"
        } else if terrain.id == "t_sewage" {
            "water_sewage"
        } else if terrain.site.liquid_source.as_deref() == Some("water") || furn == Some("water") {
            "water"
        } else {
            terrain.site.liquid_source.as_deref().or(furn)?
        };
        self.map.catalog().item_kind(id)
    }

    /// Fill a chosen rigid or flexible vessel. A rejected load must not
    /// consume time or reserve a child id in the survivor's inventory.
    pub fn fill_from_source(&mut self, p: Point, vessel: u64) -> Result<u16> {
        let liquid = self.source_liquid(p).context("no liquid source")?;
        let target = self.instance(vessel).context("missing vessel")?;
        ensure!(
            target.position.map_or(true, |q| self.can_access_items(q)),
            "container out of reach"
        );
        let amount = self.remaining_charges(vessel, liquid);
        ensure!(amount > 0, "no room for this liquid");
        let before = self.load();
        let mut next = self.clone();
        let poison = next.draw_water_poison(p);
        // BN's receiving liquid keeps its own poison, see item::fill_with.
        let keeps = self.contents(vessel).is_some() && self.in_wave(super::gates::B_TAINTED_FOOD);
        next.add_liquid(vessel, liquid, amount)?;
        next.mix_water_poison(vessel, if keeps { 0 } else { poison });
        next.validate_liquid_load(before)?;
        next.work(self.elapsed_cost(100 * u32::from(amount)))?;
        *self = next;
        Ok(amount)
    }

    /// Move only ordinary furniture. Installed equipment, sealed containers
    /// and a square occupied by another actor or loose contents are excluded.
    pub fn move_furniture(&mut self, from: Point, to: Point) -> Result<()> {
        let mut a = self.work_square(from)?;
        let mut b = self.work_square(to)?;
        let f = a.furniture.context("no furniture")?;
        ensure!(self.movable(f, from, to, b), "cannot move furniture");
        b.furniture = a.furniture.take();
        self.carry_fire(from, to, false);
        self.carry_cooker(from, to);
        self.set_site_tile(from, a);
        self.edit_site(to, b);
        self.noise(to, 65, self.elapsed_moves);
        self.work(self.elapsed_cost(200))
    }
}
