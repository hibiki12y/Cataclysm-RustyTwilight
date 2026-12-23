//! Allocate complete groups before mutating the inventory. A failed branch
//! releases every reservation, including batteries shared by several tools.
use super::World;
use crate::{
    crafting::{Component, Consumption, RecipeCatalog, Requirements, Usage},
    Freshness, Item, Point,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

struct Source<'a> {
    id: u64,
    name: &'a str,
    vessel: Option<u64>,
    available: u32,
    fuel: u32,
    component: bool,
    tool: bool,
    /// The tool around this cell, which only that tool can use.
    inside: Option<u64>,
}

impl Source<'_> {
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
    requirements: &'a Requirements,
    batch: u16,
    budget: u32,
    nearby_fire: bool,
    implants: Vec<&'a str>,
    implant_j: u64,
}

#[derive(Default, Clone)]
struct Plan {
    spent: BTreeMap<u64, u32>,
    drained: BTreeMap<u64, u32>,
    report: Consumption,
}

impl Plan {
    fn left(&self, s: &Source<'_>) -> u32 {
        s.available - self.spent.get(&s.id).copied().unwrap_or_default()
    }

    fn supplied(&self, s: &Source<'_>) -> bool {
        s.tool && self.left(s) > 0
    }

    fn consume(&mut self, stock: &[Source<'_>], input: &Component, mut remaining: u32) -> bool {
        // Empty whole vessels first. Taking two portions from a bottle and
        // four from a six-portion canteen leaves nowhere for six clean ones.
        if let Some(vessels) = self.whole_vessels(stock, &input.id, remaining) {
            for s in vessels {
                let used = self.left(s);
                self.spent.insert(s.id, s.available);
                self.report
                    .components
                    .push(s.usage(used, input.recoverable));
            }
            return true;
        }
        for s in stock.iter().filter(|s| s.component && s.name == input.id) {
            let used = self.left(s).min(remaining);
            if used == 0 {
                continue;
            }
            *self.spent.entry(s.id).or_default() += used;
            self.report
                .components
                .push(s.usage(used, input.recoverable));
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
        id: &str,
        amount: u32,
    ) -> Option<Vec<&'a Source<'d>>> {
        let mut available = stock
            .iter()
            .filter(|s| s.component && s.vessel.is_some() && s.name == id && self.left(s) > 0)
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

    fn reusable(
        &mut self,
        stock: &[Source<'_>],
        count: u32,
        matches: impl Fn(&str) -> bool,
    ) -> bool {
        let found: Vec<_> = stock
            .iter()
            .filter(|s| self.supplied(s) && matches(s.name))
            .take(count as usize)
            .map(|s| s.id)
            .collect();
        if found.len() != count as usize {
            return false;
        }
        self.report.reusable.extend(found);
        true
    }

    fn tool(&mut self, planner: &Planner<'_>, input: &Component, mut remaining: u32) -> bool {
        let stock = &planner.stock;
        let id = input.id.as_str();
        let integrated = planner.implants.contains(&id);
        if input.count < 0 {
            return self.reusable(
                stock,
                remaining.saturating_sub(u32::from(integrated)),
                |name| name == id,
            );
        }
        let powered = planner.recipes.batteries(id);
        let mut found = BTreeSet::new();
        let mut last = None;
        for s in stock {
            if s.name == id && self.supplied(s) {
                found.insert(s.id);
                last = Some(s.id);
                if s.fuel > 0 && self.drain(s, &mut remaining) {
                    return true;
                }
            }
        }
        if let (Some(tool), Some(cells)) = (last, powered) {
            self.report.reusable.insert(tool);
            // BN adds the charges of every such tool. The cells inside them
            // go before the loose ones.
            let own = stock
                .iter()
                .filter(|c| c.inside.is_some_and(|t| found.contains(&t)));
            for cell in own.chain(stock) {
                let usable = cell.inside.is_some_and(|t| found.contains(&t)) || self.supplied(cell);
                if usable && cells.contains(cell.name) {
                    let before = remaining;
                    let done = self.drain(cell, &mut remaining);
                    if remaining < before {
                        self.report.reusable.extend(cell.inside);
                    }
                    if done {
                        return true;
                    }
                }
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
    fn search(&mut self, index: usize, mut plan: Plan) -> Result<Option<Consumption>> {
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
                    let count = self.implants.iter().filter(|name| qualifies(name)).count() as u32;
                    plan.reusable(
                        &self.stock,
                        u32::from(q.amount).saturating_sub(count),
                        qualifies,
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
            return Ok(Some(plan.report));
        };
        // BN supplies the pseudo-tool "fire" from the surroundings. Prefer
        // an actual burning tile to draining a battery or a fuel canister.
        if index >= materials
            && self.nearby_fire
            && choices
                .iter()
                .any(|tool| tool.id == "fire" && tool.count == -1)
        {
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
            let mut next = plan.clone();
            let success = if index < materials {
                next.consume(&self.stock, input, amount)
            } else {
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
    pub(super) fn within_reach(&self, position: Option<Point>, underfoot: bool) -> bool {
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
        let mut stock = Vec::new();
        for (first, placed) in self.items.batches() {
            if !self.within_reach(placed.position, underfoot) {
                continue;
            }
            let name = self.item_id(placed.kind);
            for id in first..=first + u64::from(placed.units() - 1) {
                let spoiled = self
                    .food(id)
                    .is_some_and(|f| f.freshness == Freshness::Rotten);
                let loaded = self.items.ammo.loads.contains_key(&id)
                    || self.items.ammo.has_attachments(id)
                    || self.tool_running(id);
                let component = !self.items.equipped(id)
                    && self.caged_cat(id).is_none()
                    && self.conjured_seconds(id).is_none()
                    && !loaded
                    && !self.holds_items(id)
                    && !spoiled
                    && !self.needs_container(placed.kind);
                let fuel = self
                    .tool_charges(id)
                    .or_else(|| self.battery(id).map(|b| b.charges))
                    .unwrap_or(0);
                stock.push(Source {
                    id,
                    name,
                    vessel: None,
                    available: self.pack_charges(id).map_or(1, u32::from),
                    fuel,
                    component,
                    tool: true,
                    inside: None,
                });
                for (child, fuel) in self.inner_cells(id) {
                    let Some(batch) = self.items.nested.get(child) else {
                        continue;
                    };
                    stock.push(Source {
                        id: child,
                        name: self.item_id(batch.kind),
                        vessel: None,
                        available: 1,
                        fuel,
                        component: false,
                        tool: false,
                        inside: Some(id),
                    });
                }
                if let Some(liquid) = placed.contents {
                    stock.push(Source {
                        id: liquid.id,
                        name: self.item_id(liquid.kind),
                        vessel: Some(id),
                        available: u32::from(liquid.charges),
                        fuel: 0,
                        component: !spoiled,
                        tool: false,
                        inside: None,
                    });
                }
            }
        }
        // Keep charged copies available to power a later tool requirement.
        stock.sort_by_key(|s| (s.fuel, s.id));
        let mut planner = Planner {
            recipes,
            stock,
            requirements,
            batch,
            budget: 65_536,
            nearby_fire: self.nearby_fire(),
            implants: self
                .installed_bionics()
                .filter(|(b, _)| {
                    matches!(b.id.as_str(), "bio_surgical_razor" | "bio_razors")
                        || b.id == "bio_tools" && self.bionic_active(&b.id)
                })
                .filter_map(|(b, _)| b.fake_item.as_deref())
                .collect(),
            implant_j: self.bionic_power_j(),
        };
        planner
            .search(0, Plan::default())?
            .context("missing accessible materials, charged tools or required qualities")
    }
}
