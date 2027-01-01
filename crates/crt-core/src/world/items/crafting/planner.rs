//! Allocate complete groups before mutating the inventory. A failed branch
//! releases every reservation, including batteries shared by several tools.
use super::fixtures::{Fixed, GridId, Reach, Store};
use super::World;
use crate::world::items::Batch;
use crate::{
    crafting::{Component, Consumption, RecipeCatalog, Requirements, Usage},
    gates, Freshness, Item, Point,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

struct Source<'a> {
    id: u64,
    /// Number of consecutive uniform unit ids represented (`id..id + units`).
    units: u16,
    name: &'a str,
    vessel: Option<u64>,
    /// Available charges/portions per physical unit.
    available: u32,
    fuel: u32,
    component: bool,
    tool: bool,
    /// The magazines of this copy, once a mod can change them.
    cells: Option<&'a BTreeSet<String>>,
    /// The tool around this cell, which only that tool can use.
    inside: Option<u64>,
    /// BN `item::get_quality`: a vessel that holds something boils nothing.
    full: bool,
}

impl Source<'_> {
    fn total_available(&self) -> u32 {
        self.available * u32::from(self.units)
    }

    fn usage(&self, count: u32, recoverable: bool) -> Usage {
        Usage {
            id: self.id,
            kind: self.name.to_owned(),
            count,
            holder: self.vessel,
            recoverable,
        }
    }
}

struct Planner<'a> {
    recipes: &'a RecipeCatalog,
    stock: Vec<Source<'a>>,
    by_name: BTreeMap<&'a str, Vec<usize>>,
    total_available: BTreeMap<&'a str, u64>,
    cells_inside: BTreeMap<u64, Vec<usize>>,
    requirements: &'a Requirements,
    batch: u16,
    budget: u32,
    nearby_fire: bool,
    implants: Vec<&'a str>,
    implant_j: u64,
    fixtures: Vec<Fixed<'a>>,
}

impl<'a> Planner<'a> {
    /// `rank` puts the worn materials late and the one in the hands last, as
    /// in BN `Character::remove_items_with`.
    fn indexed(mut self, rank: impl Fn(u64) -> u8) -> Self {
        self.stock.sort_by_key(|s| (s.fuel, rank(s.id), s.id));
        for (idx, s) in self.stock.iter().enumerate() {
            self.by_name.entry(s.name).or_default().push(idx);
            if s.component {
                *self.total_available.entry(s.name).or_default() +=
                    u64::from(s.available) * u64::from(s.units);
            }
            if let Some(tool) = s.inside {
                self.cells_inside.entry(tool).or_default().push(idx);
            }
        }
        self
    }

    fn has_tool_candidate(&self, id: &str) -> bool {
        self.by_name.contains_key(id)
            || self.implants.contains(&id)
            || self.fixtures.iter().any(|f| f.tool == id)
    }
}

#[derive(Default, Clone)]
struct Plan {
    spent: BTreeMap<u64, u32>,
    drained: BTreeMap<u64, u32>,
    /// Energy that is already promised from each network.
    grid: BTreeMap<GridId, u32>,
    report: Consumption,
    /// The alternative that serves each tool group, in the order of the groups.
    tools: Vec<String>,
}

impl Plan {
    fn left(&self, s: &Source<'_>) -> u32 {
        s.total_available() - self.spent.get(&s.id).copied().unwrap_or_default()
    }

    fn supplied_range(&self, s: &Source<'_>) -> (u64, usize) {
        if !s.tool || s.available == 0 {
            return (s.id, 0);
        }
        let spent = self.spent.get(&s.id).copied().unwrap_or(0);
        let total = s.total_available();
        if spent >= total {
            return (s.id, 0);
        }
        let first = spent / s.available;
        (
            s.id + u64::from(first),
            usize::from(s.units) - first as usize,
        )
    }

    fn push_consumed(&mut self, s: &Source<'_>, mut used: u32, recoverable: bool) {
        let mut offset = self.spent.get(&s.id).copied().unwrap_or(0);
        *self.spent.entry(s.id).or_default() += used;
        while used > 0 {
            let unit = offset / s.available;
            let room = s.available - offset % s.available;
            let take = room.min(used);
            self.report.components.push(Usage {
                id: s.id + u64::from(unit),
                kind: s.name.to_owned(),
                count: take,
                holder: s.vessel,
                recoverable,
            });
            offset += take;
            used -= take;
        }
    }

    fn consume(&mut self, planner: &Planner<'_>, input: &Component, mut remaining: u32) -> bool {
        let stock = &planner.stock;
        let Some(indices) = planner.by_name.get(input.id.as_str()) else {
            return false;
        };
        // Empty whole vessels first. Taking two portions from a bottle and
        // four from a six-portion canteen leaves nowhere for six clean ones.
        if let Some(vessels) = self.whole_vessels(stock, indices, remaining) {
            for s in vessels {
                let used = self.left(s);
                self.push_consumed(s, used, input.recoverable);
            }
            return true;
        }
        for &idx in indices {
            let s = &stock[idx];
            if !s.component {
                continue;
            }
            let used = self.left(s).min(remaining);
            if used == 0 {
                continue;
            }
            self.push_consumed(s, used, input.recoverable);
            remaining -= used;
            if remaining == 0 {
                return true;
            }
        }
        false
    }

    /// Find an exact subset without depending on item creation order. Bound
    /// the dynamic program for unusually large or modded inventories, then
    /// fall back to the ordinary partial-stack allocator.
    fn whole_vessels<'a, 'd>(
        &self,
        stock: &'a [Source<'d>],
        indices: &[usize],
        amount: u32,
    ) -> Option<Vec<&'a Source<'d>>> {
        let mut available = indices
            .iter()
            .map(|&idx| &stock[idx])
            .filter(|s| s.component && s.vessel.is_some() && self.left(s) > 0)
            .peekable();
        available.peek()?;
        let mut vessels = Vec::new();
        for source in available {
            let n = self.left(source);
            if n == amount {
                return Some(vec![source]);
            }
            if n < amount {
                vessels.push(source);
            }
        }
        let target = usize::from(u16::try_from(amount).ok()?);
        if vessels.len() < 2 || vessels.len().saturating_mul(target) > 65_536 {
            return None;
        }
        let mut previous = vec![None; target + 1];
        for (i, source) in vessels.iter().enumerate() {
            let n = self.left(source) as usize;
            for sum in (n..=target).rev() {
                if previous[sum].is_none() && (sum == n || previous[sum - n].is_some()) {
                    previous[sum] = Some(i);
                }
            }
            if previous[target].is_some() {
                break;
            }
        }
        let mut result = Vec::new();
        let mut required = target;
        while required > 0 {
            let s = vessels[previous[required]?];
            result.push(s);
            required -= self.left(s) as usize;
        }
        result.reverse();
        Some(result)
    }

    fn reusable_indices(&mut self, stock: &[Source<'_>], indices: &[usize], count: u32) -> bool {
        let need = count as usize;
        if need == 0 {
            return true;
        }
        let mut found = Vec::with_capacity(need);
        for &idx in indices {
            let (first, avail) = self.supplied_range(&stock[idx]);
            let take = avail.min(need - found.len());
            found.extend(first..first + take as u64);
            if found.len() == need {
                self.report.reusable.extend(found);
                return true;
            }
        }
        false
    }

    fn reusable(
        &mut self,
        stock: &[Source<'_>],
        count: u32,
        matches: impl Fn(&Source<'_>) -> bool,
    ) -> bool {
        let need = count as usize;
        if need == 0 {
            return true;
        }
        let mut found = Vec::with_capacity(need);
        for s in stock {
            if !matches(s) {
                continue;
            }
            let (first, avail) = self.supplied_range(s);
            let take = avail.min(need - found.len());
            found.extend(first..first + take as u64);
            if found.len() == need {
                self.report.reusable.extend(found);
                return true;
            }
        }
        false
    }

    fn tool(&mut self, planner: &Planner<'_>, input: &Component, mut remaining: u32) -> bool {
        let stock = &planner.stock;
        let id = input.id.as_str();
        let integrated = planner.implants.contains(&id);
        let fixed = || planner.fixtures.iter().filter(|f| f.tool == id);
        if input.count < 0 {
            let present = u32::from(integrated) + fixed().count() as u32;
            let indices = planner.by_name.get(id).map(Vec::as_slice).unwrap_or(&[]);
            return self.reusable_indices(stock, indices, remaining.saturating_sub(present));
        }
        // Of one id, the furniture is asked before the carried tools.
        for furniture in fixed() {
            if self.fixture(stock, furniture, &mut remaining) {
                return true;
            }
        }
        let powered = planner.recipes.batteries(id);
        let mut found = Vec::new();
        if let Some(indices) = planner.by_name.get(id) {
            for &idx in indices {
                let s = &stock[idx];
                if self.supplied_range(s).1 > 0 {
                    found.push(s);
                    if s.fuel > 0 && self.drain(s, &mut remaining) {
                        return true;
                    }
                }
            }
        }
        // BN adds the charges of every such tool. The cells inside them go
        // before the loose ones, preserving `(fuel, id)` order across tools.
        let mut cell_indices = Vec::new();
        for t in &found {
            if let Some(list) = planner.cells_inside.get(&t.id) {
                cell_indices.extend_from_slice(list);
            }
        }
        if found.len() > 1 {
            cell_indices.sort_unstable();
        }
        for idx in cell_indices {
            let cell = &stock[idx];
            let Some(tool) = found.iter().find(|t| cell.inside == Some(t.id)) else {
                continue;
            };
            let before = remaining;
            let done = self.drain(cell, &mut remaining);
            if remaining < before {
                self.report.reusable.insert(tool.id);
            }
            if done {
                return true;
            }
        }
        // Each copy takes its own magazines. Without mods they are all those
        // of the type, and the last copy stands for the others.
        let mut mag_indices = Vec::new();
        for tool in found.into_iter().rev() {
            let Some(cells) = tool.cells.or(powered) else {
                continue;
            };
            if cells.is_empty() {
                continue;
            }
            self.report.reusable.insert(tool.id);
            mag_indices.clear();
            for cell_name in cells {
                if let Some(list) = planner.by_name.get(cell_name.as_str()) {
                    mag_indices.extend_from_slice(list);
                }
            }
            if cells.len() > 1 {
                mag_indices.sort_unstable();
            }
            for &idx in &mag_indices {
                let cell = &stock[idx];
                if self.supplied_range(cell).1 > 0 && self.drain(cell, &mut remaining) {
                    return true;
                }
            }
            if tool.cells.is_none() {
                break;
            }
        }
        if integrated && id == "toolset" {
            let need = u64::from(remaining) * 1000;
            if planner.implant_j.saturating_sub(self.report.implant_j) >= need {
                self.report.implant_j += need;
                return true;
            }
        }
        false
    }

    /// Take from the store of a tool of furniture. True when all is paid.
    fn fixture(&mut self, stock: &[Source<'_>], fixed: &Fixed<'_>, remaining: &mut u32) -> bool {
        match &fixed.store {
            Store::Nothing => {}
            Store::Grid { store, kj } => {
                let spent = self.grid.entry(*store).or_default();
                let n = (*remaining).min(kj.saturating_sub(*spent));
                if n > 0 {
                    *spent += n;
                    *remaining -= n;
                    let entry = self.report.fixture(fixed.at, fixed.tool);
                    entry.kj = entry.kj.saturating_add(n);
                }
            }
            Store::Fuel(ids) => {
                for s in stock.iter().filter(|s| ids.contains(&s.id)) {
                    let n = self.left(s).min(*remaining);
                    if n > 0 {
                        *self.spent.entry(s.id).or_default() += n;
                        *remaining -= n;
                        let used = s.usage(n, false);
                        self.report.fixture(fixed.at, fixed.tool).fuel.push(used);
                    }
                }
            }
        }
        *remaining == 0
    }

    fn drain(&mut self, s: &Source<'_>, remaining: &mut u32) -> bool {
        let spent = self.drained.entry(s.id).or_default();
        let n = (*remaining).min(s.fuel - *spent);
        if n > 0 {
            self.report.reusable.insert(s.id);
            self.report.tools.push(s.usage(n, false));
            *spent += n;
            *remaining -= n;
        }
        *remaining == 0
    }
}

impl Planner<'_> {
    fn search(&mut self, index: usize, mut plan: Plan) -> Result<Option<Plan>> {
        let req = self.requirements;
        let materials = req.components.len();
        if index == materials {
            for group in &req.qualities {
                if !group.iter().any(|q| {
                    let qualifies = |name: &str| {
                        self.recipes
                            .quality(name, &q.id)
                            .is_some_and(|v| v >= q.level)
                    };
                    let count = self
                        .implants
                        .iter()
                        .copied()
                        .chain(self.fixtures.iter().map(|f| f.tool))
                        .filter(|name| qualifies(name))
                        .count() as u32;
                    plan.reusable(
                        &self.stock,
                        u32::from(q.amount).saturating_sub(count),
                        |s| !(s.full && q.id == "BOIL") && qualifies(s.name),
                    )
                }) {
                    return Ok(None);
                }
            }
        }
        let choices = if index < materials {
            &req.components[index]
        } else if let Some(group) = req.tools.get(index - materials) {
            group
        } else {
            return Ok(Some(plan));
        };
        // BN supplies the pseudo-tool "fire" from the surroundings. Prefer
        // an actual burning tile to draining a battery or a fuel canister.
        if index >= materials
            && self.nearby_fire
            && choices
                .iter()
                .any(|tool| tool.id == "fire" && tool.count == -1)
        {
            plan.tools.push("fire".to_owned());
            return self.search(index + 1, plan);
        }
        for input in choices {
            self.budget = self
                .budget
                .checked_sub(1)
                .context("too many crafting alternatives")?;
            ensure!(
                input.count != 0 && (index >= materials || input.count > 0),
                "invalid crafting count"
            );
            let amount = if input.count < 0 {
                input.count.unsigned_abs()
            } else {
                (input.count as u32)
                    .checked_mul(u32::from(self.batch))
                    .context("crafting count overflow")?
            };
            if index < materials {
                if self
                    .total_available
                    .get(input.id.as_str())
                    .copied()
                    .unwrap_or(0)
                    < u64::from(amount)
                {
                    continue;
                }
            } else if !self.has_tool_candidate(input.id.as_str()) {
                continue;
            }
            let mut next = plan.clone();
            let success = if index < materials {
                next.consume(self, input, amount)
            } else {
                next.tools.push(input.id.clone());
                next.tool(self, input, amount)
            };
            if success {
                if let Some(plan) = self.search(index + 1, next)? {
                    return Ok(Some(plan));
                }
            }
        }
        Ok(None)
    }
}

impl World<'_> {
    /// The tools of implants that work as if carried.
    pub(in crate::world) fn crafting_implants(&self) -> impl Iterator<Item = &str> + '_ {
        self.installed_bionics()
            .filter(|(b, _)| {
                matches!(b.id.as_str(), "bio_surgical_razor" | "bio_razors")
                    || b.id == "bio_tools" && self.bionic_active(&b.id)
            })
            .filter_map(|(b, _)| b.fake_item.as_deref())
    }

    /// `BN Character::get_enchantment_fake_items` for active mutations
    /// (such as `ARCANA_DRAGONCLAWS` -> `fake_arcana_curved_claws` and
    /// `BURROWING` -> `fake_burrowing`).
    pub(in crate::world) fn mutation_fake_items(&self) -> impl Iterator<Item = &str> + '_ {
        self.in_wave(gates::MUTATION_FAKE_ITEMS)
            .then(|| self.mutations())
            .into_iter()
            .flatten()
            .flat_map(|m| m.traits.fake_items.iter().map(String::as_str))
    }

    /// Remaining charges of a material, medicine, food pack or loose ammo.
    pub fn pack_charges(&self, id: u64) -> Option<u16> {
        self.pack_charges_for(self.instance(id)?)
    }

    pub(in crate::world) fn pack_charges_for(&self, item: crate::ItemInstance) -> Option<u16> {
        let id = item.id;
        let def = self
            .item_definition(item.kind)
            .filter(|d| d.count_by_charges)?;
        if item.kind == Item::Bandage {
            return Some(item.count);
        }
        Some(
            self.items
                .portions
                .get(&id)
                .copied()
                .unwrap_or(def.default_charges),
        )
    }

    /// Whether the contents of this vessel keep it from boiling. The cells in a
    /// tool do not.
    fn boils_nothing(&self, id: u64, placed: Batch) -> bool {
        self.in_wave(gates::ITEMS_FILL_BUCKETS)
            && self
                .item_definition(placed.kind)
                .is_some_and(|d| d.container.is_some())
            && (placed.contents.is_some() || self.holds_solids(id))
    }

    /// 1 for a worn item and 2 for the wielded one where they count as
    /// materials, otherwise 0.
    fn equipped_component_rank(&self, id: u64) -> u8 {
        if self.items.weapon == Some(id) {
            return 2 * u8::from(self.in_wave(gates::ITEMS_WIELDED_COMPONENT));
        }
        let worn = self.in_wave(gates::ITEMS_WORN_COMPONENT)
            && self.cuffs_locked() != Some(id)
            && self.items.worn.ids().any(|worn| worn == id);
        u8::from(worn)
    }

    /// The item with this id as a material and a tool, with its contents.
    fn push_source<'s>(&'s self, id: u64, placed: Batch, stock: &mut Vec<Source<'s>>) {
        let name = self.item_id(placed.kind);
        let spoiled = self
            .food(id)
            .is_some_and(|f| f.freshness == Freshness::Rotten);
        let loaded = self.items.ammo.loads.contains_key(&id)
            || self.items.ammo.has_attachments(id)
            || self.tool_running(id);
        let on_body = self.items.equipped(id);
        let component = (!on_body || self.equipped_component_rank(id) > 0)
            && !self.item_favorite(id)
            && !self.holds_animal(id)
            && self.conjured_seconds(id).is_none()
            && !loaded
            && placed.contents.is_none()
            && !self.holds_items(id)
            && self.toolmods(id).is_empty()
            && !spoiled
            && !self.needs_container(placed.kind);
        let stored = self.items.cargo.get(&id);
        let fuel = self
            .tool_charges(id)
            .or_else(|| self.battery(id).map(|b| b.charges))
            .or_else(|| stored.and_then(|b| b.stored_charges))
            .unwrap_or(0);
        let charges = self
            .pack_charges(id)
            .or_else(|| self.pack_charges_for(self.cargo_item(id)?));
        stock.push(Source {
            id,
            units: 1,
            name,
            vessel: None,
            available: charges.map_or(1, u32::from),
            fuel,
            component,
            tool: true,
            cells: self.battery_cells(id).filter(|_| self.toolmods_enabled()),
            inside: None,
            full: self.boils_nothing(id, placed),
        });
        for (child, fuel) in self.inner_cells(id) {
            let Some(batch) = self.items.nested.get(child) else {
                continue;
            };
            stock.push(Source {
                id: child,
                units: 1,
                name: self.item_id(batch.kind),
                vessel: None,
                available: 1,
                fuel,
                component: false,
                tool: false,
                cells: None,
                inside: Some(id),
                full: false,
            });
        }
        if let Some(liquid) = placed.contents {
            stock.push(Source {
                id: liquid.id,
                units: 1,
                name: self.item_id(liquid.kind),
                vessel: Some(id),
                available: u32::from(liquid.charges),
                fuel: 0,
                component: !spoiled,
                tool: false,
                cells: None,
                inside: None,
                full: false,
            });
        }
        if self.in_wave(gates::ITEMS_NESTED_STORAGE_USE)
            && super::super::nesting::visits_contents(self, placed.kind)
        {
            for (child_id, child) in self.crafting_nested(id) {
                self.push_nested_source(child_id, child, stock);
            }
        }
    }

    fn push_nested_source<'s>(&'s self, id: u64, placed: Batch, stock: &mut Vec<Source<'s>>) {
        let name = self.item_id(placed.kind);
        let spoiled = self.nested_item_rotten(id, placed);
        let loaded = self.items.ammo.loads.contains_key(&id)
            || self.items.ammo.has_attachments(id)
            || self.tool_running(id);
        let component = !self.holds_animal(id)
            && self.conjured_seconds(id).is_none()
            && !loaded
            && placed.contents.is_none()
            && !self.holds_items(id)
            && self.toolmods(id).is_empty()
            && !spoiled
            && !self.needs_container(placed.kind);
        let fuel = self
            .nested_tool_charges(id)
            .or_else(|| self.battery(id).map(|b| b.charges))
            .or(placed.stored_charges)
            .unwrap_or(0);
        let charges = self.pack_charges_for(placed.instance(id, false));
        stock.push(Source {
            id,
            units: 1,
            name,
            vessel: None,
            available: charges.map_or(1, u32::from),
            fuel,
            component,
            tool: true,
            cells: self.battery_cells(id).filter(|_| self.toolmods_enabled()),
            inside: None,
            full: self.boils_nothing(id, placed),
        });
        for (cell_id, cell_fuel) in self.inner_cells(id) {
            let Some(batch) = self.items.nested.get(cell_id) else {
                continue;
            };
            stock.push(Source {
                id: cell_id,
                units: 1,
                name: self.item_id(batch.kind),
                vessel: None,
                available: 1,
                fuel: cell_fuel,
                component: false,
                tool: false,
                cells: None,
                inside: Some(id),
                full: false,
            });
        }
        if let Some(liquid) = placed.contents {
            stock.push(Source {
                id: liquid.id,
                units: 1,
                name: self.item_id(liquid.kind),
                vessel: Some(id),
                available: u32::from(liquid.charges),
                fuel: 0,
                component: !spoiled,
                tool: false,
                cells: None,
                inside: None,
                full: false,
            });
        }
    }

    /// Whether these physical items, carried, on the ground or in cargo, meet
    /// the requirements with the search of crafting. As BN's
    /// are_requirements_nearby, no fire and no implant counts.
    pub(in crate::world) fn met_by(
        &self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        ids: &[u64],
    ) -> Result<bool> {
        let mut stock = Vec::new();
        for &id in ids {
            let placed = self
                .items
                .batch(id)
                .map(|(_, batch)| batch)
                .or_else(|| self.items.cargo.get(&id).copied());
            if let Some(placed) = placed {
                self.push_source(id, placed, &mut stock);
            }
        }
        let mut planner = Planner {
            recipes,
            stock,
            by_name: BTreeMap::new(),
            total_available: BTreeMap::new(),
            cells_inside: BTreeMap::new(),
            requirements,
            batch: 1,
            budget: 65_536,
            nearby_fire: false,
            implants: Vec::new(),
            implant_j: 0,
            fixtures: Vec::new(),
        }
        .indexed(|_| 0);
        Ok(planner.search(0, Plan::default())?.is_some())
    }

    /// Consume `requirements` strictly from `ids` (ground stacks, deduplicated
    /// by batch head, resident-carried cargo components when `npc` owns them,
    /// and non-consumed cargo tools), without touching survivor inventory or
    /// implants.
    pub(in crate::world) fn consume_from_ids(
        &mut self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        npc: u32,
        ids: &[u64],
    ) -> Result<Consumption> {
        let carried_by_npc: BTreeSet<u64> = self
            .npc(npc)
            .and_then(|n| n.gear.as_ref())
            .map_or_else(BTreeSet::new, |g| g.carried.iter().copied().collect());
        let mut seen = BTreeSet::new();
        let mut stock = Vec::new();
        for &id in ids {
            if !seen.insert(id) {
                continue;
            }
            if let Some((_, batch)) = self.items.batch(id) {
                self.push_source(id, batch, &mut stock);
            } else if let Some(&batch) = self.items.cargo.get(&id) {
                let start = stock.len();
                self.push_source(id, batch, &mut stock);
                if let Some(entry) = stock.get_mut(start) {
                    if !carried_by_npc.contains(&id) {
                        entry.component = false;
                        entry.available = 1;
                    }
                    entry.fuel = 0;
                    entry.cells = None;
                }
                stock.truncate(start + 1);
            }
        }
        let mut planner = Planner {
            recipes,
            stock,
            by_name: BTreeMap::new(),
            total_available: BTreeMap::new(),
            cells_inside: BTreeMap::new(),
            requirements,
            batch: 1,
            budget: 65_536,
            nearby_fire: false,
            implants: Vec::new(),
            implant_j: 0,
            fixtures: Vec::new(),
        }
        .indexed(|_| 0);
        let plan = planner
            .search(0, Plan::default())?
            .context("missing requirements")?;
        let mut usage = plan.report;
        let mut ground = Vec::new();
        let mut cargo_spent = Vec::new();
        for spent in usage.components.drain(..) {
            if spent.holder.is_none() && self.items.cargo.contains_key(&spent.id) {
                cargo_spent.push(spent);
            } else {
                ground.push(spent);
            }
        }
        usage.components = ground;
        self.apply_consumption(&usage);
        for spent in cargo_spent {
            let count = spent.count as u16;
            let Some(item) = self.cargo_item(spent.id) else {
                continue;
            };
            let kind = item.kind;
            let remaining = self
                .pack_charges_for(item)
                .unwrap_or(1)
                .saturating_sub(count);
            if kind == crate::world::Item::Bandage {
                let mut alive = true;
                for _ in 0..count {
                    alive = self.consume_cargo_portion(spent.id);
                }
                if !alive {
                    self.drop_spent_gear(npc, spent.id);
                }
            } else if remaining == 0 {
                if !self.consume_cargo_portion(spent.id) {
                    self.drop_spent_gear(npc, spent.id);
                }
            } else {
                self.items.portions.insert(spent.id, remaining);
            }
        }
        Ok(usage)
    }

    /// `inventory::count_item`: how many of an item lie within reach of work,
    /// also in containers. A stack with charges counts its charges.
    pub fn nearby_amount(&self, id: &str) -> u64 {
        let stock = self.nearby_stock();
        let found = stock.iter().filter(|source| source.name == id);
        found.map(|source| u64::from(source.available)).sum()
    }

    /// How many of each item within reach a recipe can use up, counted as in
    /// [`World::nearby_amount`].
    pub fn nearby_materials(&self) -> BTreeMap<&str, u64> {
        let mut found = BTreeMap::new();
        for source in self.nearby_stock().iter().filter(|s| s.component) {
            *found.entry(source.name).or_default() += u64::from(source.available);
        }
        found
    }

    fn nearby_stock(&self) -> Vec<Source<'_>> {
        let mut stock = Vec::new();
        for (first, placed) in self.items.batches() {
            if self.within_reach(placed.position, false) && self.foreign_item(first).is_none() {
                for id in first..=first + u64::from(placed.units() - 1) {
                    self.push_source(id, placed, &mut stock);
                }
            }
        }
        stock
    }

    /// Use the same reach and sealed-storage checks as manual pickup.
    pub fn check_requirements(
        &self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        batch: u16,
    ) -> Result<Consumption> {
        self.plan_requirements(recipes, requirements, batch, false)
    }

    /// Whether work can use a thing that lies at `position`, or is carried.
    pub(in crate::world::items) fn within_reach(
        &self,
        position: Option<Point>,
        underfoot: bool,
    ) -> bool {
        position.map_or(true, |p| {
            (!underfoot || p == self.player) && self.can_access_items(p)
        })
    }

    pub(in crate::world) fn plan_requirements(
        &self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        batch: u16,
        underfoot: bool,
    ) -> Result<Consumption> {
        let reach = if underfoot {
            Reach::Underfoot
        } else {
            Reach::Near
        };
        self.plan_reaching(recipes, requirements, batch, &reach)
    }

    /// As [`World::check_requirements`], with the tools of furniture that
    /// `reach` names.
    pub(super) fn plan_reaching(
        &self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        batch: u16,
        reach: &Reach<'_>,
    ) -> Result<Consumption> {
        Ok(self.plan_choosing(recipes, requirements, batch, reach)?.0)
    }

    /// A plan and the alternative that serves each of its tool groups.
    pub(super) fn plan_choosing(
        &self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        batch: u16,
        reach: &Reach<'_>,
    ) -> Result<(Consumption, Vec<String>)> {
        ensure!(
            self.hp > 0 && batch > 0,
            "crafting requires a living survivor and a positive batch"
        );
        ensure!(
            requirements
                .components
                .len()
                .saturating_add(requirements.tools.len())
                <= 128,
            "too many crafting groups"
        );
        // Fuel on sealed furniture can only feed the tool of that furniture.
        let fixtures = self.fixtures(reach, requirements);
        let fuel_ids: BTreeSet<u64> = fixtures
            .iter()
            .filter_map(|fixed| match &fixed.store {
                Store::Fuel(ids) => Some(ids.iter().copied()),
                _ => None,
            })
            .flatten()
            .collect();
        let mut stock = Vec::new();
        for (first, placed) in self.items.batches() {
            // Other people's things serve no recipe, BN `form_from_map`.
            if !self.within_reach(placed.position, matches!(reach, Reach::Underfoot))
                || self.foreign_item(first).is_some()
            {
                continue;
            }
            if self.can_compress_batch(recipes, first, placed, &fuel_ids) {
                let start = stock.len();
                self.push_source(first, placed, &mut stock);
                if stock.len() == start + 1
                    && stock[start].cells.is_none()
                    && stock[start].fuel == 0
                    && stock[start].available > 0
                    && stock[start]
                        .available
                        .checked_mul(u32::from(placed.units()))
                        .is_some()
                {
                    stock[start].units = placed.units();
                    continue;
                }
                for id in first + 1..=first + u64::from(placed.units() - 1) {
                    self.push_source(id, placed, &mut stock);
                }
                continue;
            }
            for id in first..=first + u64::from(placed.units() - 1) {
                self.push_source(id, placed, &mut stock);
            }
        }
        // An examination uses the tool of the furniture, not another one of the
        // same kind.
        if let Reach::Furniture { tool, .. } = reach {
            for own in stock.iter_mut().filter(|s| s.name == *tool) {
                own.tool = false;
            }
        }
        for &id in &fuel_ids {
            if stock.iter().any(|s| s.id == id) {
                continue;
            }
            let item = self.instance(id).context("missing fuel")?;
            stock.push(Source {
                id,
                units: 1,
                name: self.item_id(item.kind),
                vessel: None,
                available: self.pack_charges(id).map_or(1, u32::from),
                fuel: 0,
                component: false,
                tool: false,
                cells: None,
                inside: None,
                full: false,
            });
        }
        let mut implants: Vec<&str> = self
            .crafting_implants()
            .chain(self.mutation_fake_items())
            .collect();
        if self.in_wave(gates::MUTATION_FAKE_ITEMS) && implants.len() > 1 {
            implants.sort_unstable();
            implants.dedup();
        }
        let mut planner = Planner {
            recipes,
            stock,
            by_name: BTreeMap::new(),
            total_available: BTreeMap::new(),
            cells_inside: BTreeMap::new(),
            requirements,
            batch,
            budget: 65_536,
            nearby_fire: self.nearby_fire(),
            implants,
            implant_j: self.bionic_power_j(),
            fixtures,
        }
        .indexed(|id| self.equipped_component_rank(id));
        let plan = planner
            .search(0, Plan::default())?
            .context("missing accessible materials, charged tools or required qualities")?;
        Ok((plan.report, plan.tools))
    }

    fn can_compress_batch(
        &self,
        recipes: &RecipeCatalog,
        first: u64,
        placed: Batch,
        fuel_ids: &BTreeSet<u64>,
    ) -> bool {
        let units = placed.units();
        if units <= 1 || placed.contents.is_some() {
            return false;
        }
        if self.in_wave(gates::ITEMS_NESTED_STORAGE_USE)
            && super::super::nesting::visits_contents(self, placed.kind)
        {
            return false;
        }
        let last = first + u64::from(units - 1);
        let name = self.item_id(placed.kind);
        recipes.batteries(name).is_none()
            && self.battery_cells(first).is_none()
            && fuel_ids.range(first..=last).next().is_none()
            && !self.items.native.has_in_range(first, last)
            && self.items.portions.range(first..=last).next().is_none()
            && self.carriers.range(first..=last).next().is_none()
            && self.items.weapon.map_or(true, |w| w < first || w > last)
            && !self.items.worn.ids().any(|w| w >= first && w <= last)
            && self.items.ammo.loads.range(first..=last).next().is_none()
            && self
                .items
                .ammo
                .installed
                .range(first..=last)
                .next()
                .is_none()
            && self.items.ammo.mods.range(first..=last).next().is_none()
            && self.items.nested.children(first).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::Quality;

    /// What: compressed multi-unit `Source` ranges and `by_name`/`total_available`/
    /// `cells_inside` indexes produce identical `Consumption` to unit-per-entry search.
    /// Why: batch compression and early rejection must preserve physical ids, ascending
    /// `(fuel, id)` order, partial consumption, reusable tools, and inner-cell drain.
    /// How: compare `Planner::search` on compressed ranges vs expanded `units = 1` entries
    /// covering multi-unit materials, reusable tools, missing alternatives, and two tools
    /// holding inner cells with interleaved `(fuel, id)` order.
    #[test]
    fn compressed_batches_and_indexes_match_expanded_search() {
        let recipes = RecipeCatalog::from_json(
            &serde_json::json!([
                {"type":"tool_quality","id":"HAMMER","name":"hammering"},
                {"id":"hammer","type":"TOOL","name":"hammer","qualities":[["HAMMER",1]]}
            ])
            .to_string(),
        )
        .unwrap();
        let recipes = &recipes;
        let req = Requirements {
            components: vec![vec![
                Component {
                    id: "missing_comp".into(),
                    count: 1,
                    recoverable: false,
                },
                Component {
                    id: "rag".into(),
                    count: 4,
                    recoverable: false,
                },
            ]],
            tools: vec![
                vec![
                    Component {
                        id: "missing_tool".into(),
                        count: -1,
                        recoverable: false,
                    },
                    Component {
                        id: "stick".into(),
                        count: -2,
                        recoverable: false,
                    },
                ],
                vec![Component {
                    id: "flashlight".into(),
                    count: 5,
                    recoverable: false,
                }],
            ],
            qualities: vec![vec![Quality {
                id: "HAMMER".into(),
                level: 1,
                amount: 1,
            }]],
        };
        let make = |id, units, name, available, fuel, component, tool, inside| Source {
            id,
            units,
            name,
            vessel: None,
            available,
            fuel,
            component,
            tool,
            cells: None,
            inside,
            full: false,
        };
        let compressed = vec![
            make(10, 3, "rag", 2, 0, true, true, None),
            make(20, 4, "stick", 1, 0, false, true, None),
            make(30, 1, "hammer", 1, 0, false, true, None),
            make(40, 1, "flashlight", 1, 0, false, true, None),
            make(41, 1, "flashlight", 1, 0, false, true, None),
            make(50, 1, "light_battery_cell", 1, 3, false, false, Some(41)),
            make(51, 1, "light_battery_cell", 1, 2, false, false, Some(40)),
        ];
        let mut expanded = Vec::new();
        for s in &compressed {
            for offset in 0..u64::from(s.units) {
                expanded.push(make(
                    s.id + offset,
                    1,
                    s.name,
                    s.available,
                    s.fuel,
                    s.component,
                    s.tool,
                    s.inside,
                ));
            }
        }
        let run = |stock: Vec<Source<'_>>| {
            let mut planner = Planner {
                recipes,
                stock,
                by_name: BTreeMap::new(),
                total_available: BTreeMap::new(),
                cells_inside: BTreeMap::new(),
                requirements: &req,
                batch: 1,
                budget: 65_536,
                nearby_fire: false,
                implants: Vec::new(),
                implant_j: 0,
                fixtures: Vec::new(),
            }
            .indexed(|_| 0);
            planner.search(0, Plan::default()).unwrap().unwrap()
        };
        let a = run(compressed);
        let b = run(expanded);
        assert_eq!(a.tools, b.tools);
        assert_eq!(a.report.components, b.report.components);
        assert_eq!(a.report.tools, b.report.tools);
        assert_eq!(a.report.reusable, b.report.reusable);
        assert_eq!(a.report.fixtures, b.report.fixtures);
        assert_eq!(a.report.implant_j, b.report.implant_j);
        assert_eq!(
            a.report
                .components
                .iter()
                .map(|u| (u.id, u.count))
                .collect::<Vec<_>>(),
            vec![(10, 2), (11, 2)]
        );
        assert_eq!(
            a.report
                .tools
                .iter()
                .map(|u| (u.id, u.count))
                .collect::<Vec<_>>(),
            vec![(51, 2), (50, 3)]
        );
    }

    /// What: inline `mut_enchantments` and named `enchantments` `fake_items`
    /// satisfy crafting tool qualities (`CUT`, `DIG`), deduplicate identical
    /// ids like BN's `std::set<itype_id>`, and respect `MUTATION_FAKE_ITEMS`.
    /// Why: `Arcana_BN` `ARCANA_DRAGONCLAWS` (`fake_arcana_curved_claws`) and
    /// core `BURROWING` (`fake_burrowing`) rely on mutation fake items.
    /// How: build a minimal catalog/recipe set with inline, duplicate, and
    /// named `fake_items`, then check `0.267.0` pre-gate vs `Wave::CURRENT`
    /// and a control world without the mutations.
    #[test]
    fn mutation_fake_items_satisfy_crafting_and_respect_wave() {
        let json = serde_json::json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"tool_quality","id":"CUT","name":"cutting"},
            {"type":"tool_quality","id":"DIG","name":"digging"},
            {"type":"TOOL","id":"fake_claws","name":"draconic claws","qualities":[["CUT",1]]},
            {"type":"TOOL","id":"fake_burrow","name":"teeth and claws","qualities":[["DIG",3]]},
            {"type":"enchantment","id":"burrow_ench","fake_items":["fake_burrow"]},
            {"type":"mutation","id":"CLAWS","name":{"str":"Claws"},"points":1,"description":"x",
             "mut_enchantments":[{"fake_items":["fake_claws"]}]},
            {"type":"mutation","id":"CLAWS_DUP","name":{"str":"Claws 2"},"points":1,"description":"x",
             "mut_enchantments":[{"fake_items":["fake_claws"]}]},
            {"type":"mutation","id":"BURROW","name":{"str":"Burrow"},"points":1,"description":"x",
             "enchantments":["burrow_ench"]}
        ])
        .to_string();
        let data = crate::Catalog::from_json(&json).unwrap();
        let recipes = RecipeCatalog::from_json(&json).unwrap();
        let map: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"floor"})).unwrap();
        let q = |id: &str, level: i16, amount: u16| Requirements {
            components: Vec::new(),
            tools: Vec::new(),
            qualities: vec![vec![Quality {
                id: id.into(),
                level,
                amount,
            }]],
        };
        let make = |wave: crate::Wave, traits: &[&str]| {
            let mut w = World::new(map.build(&data).unwrap(), Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(crate::Survivor::new(&data)).unwrap();
            w.enable_mutations(traits).unwrap();
            w
        };

        let old = make(
            crate::Wave::of_release("0.267.0").unwrap(),
            &["CLAWS", "CLAWS_DUP", "BURROW"],
        );
        assert!(old.mutation_fake_items().next().is_none());
        assert!(old
            .plan_choosing(&recipes, &q("CUT", 1, 1), 1, &Reach::Underfoot)
            .is_err());
        assert!(old
            .plan_choosing(&recipes, &q("DIG", 3, 1), 1, &Reach::Underfoot)
            .is_err());

        let cur = make(crate::Wave::CURRENT, &["CLAWS", "CLAWS_DUP", "BURROW"]);
        let found: BTreeSet<&str> = cur.mutation_fake_items().collect();
        assert_eq!(found, BTreeSet::from(["fake_burrow", "fake_claws"]));
        assert!(cur
            .plan_choosing(&recipes, &q("CUT", 1, 1), 1, &Reach::Underfoot)
            .is_ok());
        assert!(cur
            .plan_choosing(&recipes, &q("CUT", 1, 2), 1, &Reach::Underfoot)
            .is_err());
        assert!(cur
            .plan_choosing(&recipes, &q("DIG", 3, 1), 1, &Reach::Underfoot)
            .is_ok());

        let bare = make(crate::Wave::CURRENT, &[]);
        assert!(bare.mutation_fake_items().next().is_none());
        assert!(bare
            .plan_choosing(&recipes, &q("CUT", 1, 1), 1, &Reach::Underfoot)
            .is_err());
    }
}
