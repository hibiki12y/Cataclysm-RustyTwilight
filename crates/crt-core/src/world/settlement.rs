//! Persistent work on an adjacent tile. Construction spends the same
//! physical components and tool charges as crafting. Permanent edits are
//! applied before replaying any subsequent door changes from a snapshot.

mod access;
mod activities;
mod climb;
mod crops;
mod fluid;
mod grid;
mod network;
pub use network::WirePlan;
pub(super) use network::Wiring;
mod save;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{items::has_flag, World};
use crate::{
    crafting::{Consumption, RecipeCatalog},
    random::Random,
    Calendar, Cell, Construction, Device, Map, Point, MOVES_PER_TURN,
};
pub use activities::BuildActivity;
pub use crops::{Crop, CropStage};
pub use grid::GridPower;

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
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    original: Tile,
    current: Tile,
}

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub moves: u32,
    pub consumed: Consumption,
    pub completed: bool,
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

/// Roll what remains of a broken tile before the tile itself changes.
fn debris<'b>(bash: &'b crate::Bash, rolls: &mut Random) -> Vec<(&'b str, u16)> {
    bash.debris
        .iter()
        .filter_map(|d| {
            if rolls.below(100) >= u64::from(d.probability) {
                return None;
            }
            let count = d.min + rolls.below(1 + u64::from(d.max - d.min)) as u16;
            (count > 0).then_some((d.item.as_str(), count))
        })
        .collect()
}

fn range(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl Settlement {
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
        map: &Map<'_>,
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

    fn set_tile<'a>(&mut self, map: &mut Map<'a>, p: Point, cell: Cell<'a>) {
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
        }
        self.devices.remove(&i);
        if let Some(d) = cell.furniture.and_then(|f| f.site.device.as_ref()) {
            self.devices.insert(i, d.clone());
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
        self.settlement = Some(Settlement {
            calendar,
            rules: self.map.catalog().site_hash(calendar)?,
            rolls: Random(self.combat.0 ^ 0x6372_745f_6661_726d),
            water_rolls: None,
            zones: BTreeMap::new(),
            networks: None,
        });
        self.enter_settlement(0);
        Ok(())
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
        for id in data.item_ids() {
            if let Some(d) = data
                .item_definition(id)
                .filter(|d| d.use_actions.contains("WATER_PURIFIER"))
            {
                hash.record(&(id, d, d.tool_capacity, d.tool_initial, &d.tool_cells))?;
            }
        }
        state.rules = hash.finish();
        state.water_rolls = Some(Random(seed ^ 0x7761_7465_725f_626e));
        Ok(())
    }

    pub fn settlement_enabled(&self) -> bool {
        self.settlement.is_some()
    }

    fn site(&self) -> Option<&Site> {
        self.settlement.as_ref()?.zones.get(self.active_zone())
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
                .is_some_and(|g| g.stored_kj >= u64::from(kj)),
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
                let map = &mut std::sync::Arc::make_mut(
                    self.zones.parked.get_mut(zone).context("missing home")?,
                )
                .map;
                let site = self
                    .settlement
                    .as_mut()
                    .and_then(|s| s.zones.get_mut(zone))
                    .context("missing settlement")?;
                site.set_tile(map, *p, cell);
                site.stored_kj = site.stored_kj.min(site.capacity());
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

    fn set_site_tile(&mut self, p: Point, cell: Cell<'a>) {
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let site = self
            .settlement
            .as_mut()
            .expect("settlement enabled")
            .zones
            .get_mut(id)
            .expect("visited zone");
        site.set_tile(&mut self.map, p, cell);
        site.stored_kj = site.stored_kj.min(site.capacity());
    }

    pub(super) fn enter_settlement(&mut self, start: u64) {
        let Some(settlement) = &mut self.settlement else {
            return;
        };
        let id = self.zones.active.as_deref().unwrap_or("valley");
        settlement
            .zones
            .entry(id.to_owned())
            .or_insert_with(|| Site::scan(&self.map));
        // Food-temperature campaigns already ticked parked devices.
        self.tick_site(if self.food_temperature_enabled() {
            self.elapsed_moves
        } else {
            start
        });
    }

    pub(super) fn advance_settlement(&mut self, start: u64) {
        let changed = self.advance_networks(start);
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
        if self.tick_site(start) || changed {
            self.refresh_senses();
        }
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

    fn work_site_clear(&self, p: Point) -> bool {
        self.npc_at(p).is_none()
            && self.vehicle_at(p).is_none()
            && self.camp().map_or(true, |camp| camp.position != p)
            && !self.zombies.iter().any(|m| m.position == p)
    }

    pub(super) fn work_square(&self, p: Point) -> Result<Cell<'a>> {
        ensure!(
            self.settlement_enabled() && self.hp > 0,
            "settlement work is disabled"
        );
        ensure!(
            range(self.player, p) == 1 && self.work_site_clear(p),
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

    fn blueprint(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
    ) -> Result<(&'a Construction, Cell<'a>)> {
        let mut cell = self.work_square(p)?;
        let data = self.map.catalog();
        let plan = data.construction(id).context("unsupported construction")?;
        ensure!(
            plan.skills
                .iter()
                .all(|(skill, &level)| skills.get(skill).copied().unwrap_or(0) >= level),
            "insufficient construction skills"
        );
        ensure!(
            plan.flags.iter().all(|flag| has_flag(cell, flag)),
            "terrain flags do not match"
        );
        ensure!(
            plan.pre_terrain
                .as_ref()
                .map_or(true, |t| t == &cell.terrain.id)
                && plan.pre_furniture.as_deref() == cell.furniture.map(|f| f.id.as_str()),
            "wrong construction starting tile"
        );
        ensure!(
            !plan.check_empty || (has_flag(cell, "FLAT") && cell.move_cost().is_some()),
            "construction requires a flat surface"
        );
        ensure!(
            self.items_at(p).is_empty() && self.crop_at(p).is_none(),
            "site occupied"
        );
        if let Some(id) = &plan.post_terrain {
            cell.terrain = data.terrain(id).context("unknown construction terrain")?;
        }
        if let Some(id) = &plan.post_furniture {
            cell.furniture = if id == "f_null" {
                None
            } else {
                Some(
                    data.furniture(id)
                        .context("unknown construction furniture")?,
                )
            };
        }
        ensure!(
            Tile::from(cell) != Tile::from(self.map.at(p).expect("site")),
            "already built"
        );
        Ok((plan, cell))
    }

    pub fn construction_preview(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let (plan, _) = self.blueprint(p, id, skills)?;
        let needs = recipes.resolve(&plan.requirements)?;
        Ok(BuildReport {
            moves: self.building_time(p, id, plan.duration_moves)?,
            consumed: self.check_requirements(recipes, &needs, 1)?,
            completed: false,
        })
    }

    pub fn construct(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        if self.mobility_enabled() {
            return self.construct_for(p, id, skills, recipes, u32::MAX);
        }
        let (plan, cell) = self.blueprint(p, id, skills)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        self.work(self.construction_time(plan.duration_moves))?;
        let completed = self.hp > 0 && self.work_site_clear(p);
        if completed {
            self.edit_site(p, cell);
        }
        Ok(BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed,
            completed,
        })
    }

    /// Resolve liquid sources in the same order as BN map::water_from.
    pub fn source_liquid(&self, p: Point) -> Option<crate::Item> {
        let cell = self.work_square(p).ok()?;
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
        next.add_liquid(vessel, liquid, amount)?;
        next.mix_water_poison(vessel, poison);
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
        self.set_site_tile(from, a);
        self.edit_site(to, b);
        self.noise(to, 65, self.elapsed_moves);
        self.work(self.elapsed_cost(200))
    }

    /// One strike spends time even when the strength roll fails. Debris
    /// placement and the permanent tile update commit together.
    pub fn bash_at(&mut self, p: Point) -> Result<bool> {
        self.work_square(p)?;
        let force = self.strength().saturating_add(
            self.weapon_instance()
                .and_then(|id| self.weapon_condition(id))
                .map_or(0, |w| w.bashing),
        );
        let success = self.bash_with_force(p, force)?;
        self.noise(p, 95, self.elapsed_moves);
        self.work(self.elapsed_cost(self.attack_cost()))?;
        Ok(success)
    }

    /// Resolve a data-defined transition before changing the map or rolling
    /// any dice. Only pressure can collapse a structural wall to bare floor.
    pub(super) fn bash_result(
        &self,
        p: Point,
        collapse: bool,
    ) -> Result<(Cell<'a>, &'a crate::Bash)> {
        let mut cell = self.map.at(p).context("outside the map")?;
        let target = cell.furniture.unwrap_or(cell.terrain);
        let bash = target.site.bash.as_ref().context("nothing to bash")?;
        if cell.furniture.is_some() {
            cell.furniture = bash
                .furniture
                .as_deref()
                .map(|id| {
                    self.map
                        .catalog()
                        .furniture(id)
                        .context("missing debris furniture")
                })
                .transpose()?;
        } else {
            let id = match bash.terrain.as_deref() {
                Some("t_null") if collapse && cell.terrain.flags.contains("WALL") => {
                    "t_rock_floor_no_roof"
                }
                Some("t_null") | None => anyhow::bail!("unsupported terrain collapse"),
                Some(id) => id,
            };
            cell.terrain = self
                .map
                .catalog()
                .terrain(id)
                .context("unknown bash result")?;
        }
        Ok((cell, bash))
    }

    /// Pressure tests only solid cover, once per wave. Apply the minimum
    /// breaking force and scatter the debris with the rolls of the blast,
    /// without spending the survivor's bashing rolls.
    pub(super) fn breach_cover(&mut self, p: Point, pressure: u16, rolls: &mut Random) {
        if !self
            .map
            .resident(p)
            .is_some_and(|c| c.move_cost().is_none())
        {
            return;
        }
        let Ok((cell, bash)) = self.bash_result(p, true) else {
            return;
        };
        if pressure < bash.min {
            return;
        }
        let drops = debris(bash, rolls);
        let i = index(&self.map, p);
        self.site_mut().crops.remove(&i);
        self.edit_site(p, cell);
        if cell.terrain.cost > 0 {
            for (name, count) in drops {
                // An unknown item or a full stack is lost in the blast.
                let _ = self.place_item_by_id(p, name, u32::from(count));
            }
        }
    }

    pub(super) fn bash_with_force(&mut self, p: Point, force: u16) -> Result<bool> {
        let (cell, bash) = self.bash_result(p, false)?;
        let mut candidate = self.clone();
        let rolls = &mut candidate.settlement.as_mut().expect("settlement").rolls;
        let threshold = bash.min + rolls.below(1 + u64::from(bash.max - bash.min)) as u16;
        let success = force >= threshold;
        if success {
            let drops = debris(bash, rolls);
            let i = index(&self.map, p);
            candidate.site_mut().crops.remove(&i);
            candidate.edit_site(p, cell);
            if cell.terrain.cost > 0 {
                for (name, count) in drops {
                    if self.map.catalog().item_kind(name).is_some() {
                        candidate.place_item_by_id(p, name, u32::from(count))?;
                    }
                }
            }
        }
        *self = candidate;
        Ok(success)
    }
}
