//! Work that BN keeps inside an item of type `craft`: go on with it as a job
//! (iuse::craft, Character::can_continue_craft) or take it apart.
use super::{history::Part, outcome::Unfinished, World};
use crate::{
    character::{NativeItemState, StartingItem, UnfinishedCraft},
    crafting::{Component, Consumption, CraftReport, Recipe, RecipeCatalog, Requirements},
    world::gates,
    Item,
};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

/// The search for the alternatives of a recipe stops here.
const SEARCH_STEPS: u32 = 10_000;
const UNAVAILABLE: &str = "missing accessible materials, charged tools or required qualities";

/// One unfinished item in reach, for a list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnfinishedItem {
    pub id: u64,
    pub recipe: String,
    pub batch: u16,
    pub percent: u32,
    pub carried: bool,
    /// Moves left at the present speed. None if it cannot go on.
    pub moves: Option<u32>,
    /// Ingredients that must be added first.
    pub missing: Vec<(String, u32)>,
    /// Charges that continuing takes at once, bionic power included.
    pub charges: u32,
    /// A liquid inside is lost when the item is taken apart.
    pub spills: bool,
    pub denial: Option<ResumeDenial>,
}

/// Why an unfinished item cannot go on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResumeDenial {
    /// Another craft is current.
    Busy,
    Mounted,
    /// The recipe is not in this catalog.
    UnknownRecipe,
    /// The ingredients fit no choice of the recipe.
    RecipeChanged,
    /// An ingredient that a job cannot hold.
    Parts,
    /// The charges that are still owed are not in reach.
    Charges,
    /// The reason of any craft that cannot go on.
    Work(String),
}

impl std::fmt::Display for ResumeDenial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "finish or abandon the current craft first",
            Self::Mounted => "you cannot do that while mounted",
            Self::UnknownRecipe => "the recipe is not in this game",
            Self::RecipeChanged => "the recipe has changed",
            Self::Parts => "an ingredient cannot be used",
            Self::Charges => "the tools need more charges",
            Self::Work(reason) => reason,
        })
    }
}

impl std::error::Error for ResumeDenial {}

fn work(error: anyhow::Error) -> ResumeDenial {
    ResumeDenial::Work(error.to_string())
}

/// Which alternative of each group the job uses, so that the sums by item id
/// are exactly `needed` (`comps_used`, which already holds the batch).
fn choices(
    groups: &[Vec<Component>],
    batch: u16,
    needed: &BTreeMap<String, u32>,
) -> Option<Vec<usize>> {
    fn search(
        groups: &[Vec<Component>],
        batch: u16,
        left: &mut BTreeMap<&str, u64>,
        chosen: &mut Vec<usize>,
        budget: &mut u32,
    ) -> bool {
        let Some(group) = groups.get(chosen.len()) else {
            return left.values().all(|&n| n == 0);
        };
        for (i, option) in group.iter().enumerate() {
            let want = u64::from(option.count.unsigned_abs()) * u64::from(batch);
            let Some(n) = left.get_mut(option.id.as_str()).filter(|n| **n >= want) else {
                continue;
            };
            let Some(rest) = budget.checked_sub(1) else {
                return false;
            };
            *budget = rest;
            *n -= want;
            chosen.push(i);
            if search(groups, batch, left, chosen, budget) {
                return true;
            }
            chosen.pop();
            if let Some(n) = left.get_mut(option.id.as_str()) {
                *n += want;
            }
        }
        false
    }
    let mut left = needed
        .iter()
        .map(|(id, &n)| (id.as_str(), u64::from(n)))
        .collect();
    let mut chosen = Vec::new();
    let mut budget = SEARCH_STEPS;
    search(groups, batch, &mut left, &mut chosen, &mut budget).then_some(chosen)
}

/// Hand the parts to the component groups. A stack counted by charges is
/// divided only when two groups share it. None if anything is left over.
fn distribute(
    groups: &[Vec<Component>],
    choice: Vec<usize>,
    batch: u16,
    mut pool: Vec<Part>,
) -> Option<Vec<(usize, Vec<Part>)>> {
    let mut held = Vec::new();
    for (group, choice) in groups.iter().zip(choice) {
        let option = group.get(choice)?;
        let mut need = u64::from(option.count.unsigned_abs()) * u64::from(batch);
        let mut parts = Vec::new();
        let exact = pool
            .iter()
            .position(|p| p.kind == option.id && u64::from(p.count) == need);
        if let Some(i) = exact {
            parts.push(pool.remove(i));
            need = 0;
        }
        while need > 0 {
            let Some(i) = pool.iter().position(|p| p.kind == option.id) else {
                break;
            };
            let take = need.min(u64::from(pool[i].count)) as u32;
            need -= u64::from(take);
            if take == pool[i].count {
                parts.push(pool.remove(i));
            } else {
                parts.push(pool[i].split(take));
            }
        }
        for part in &mut parts {
            part.recoverable = option.recoverable;
        }
        held.push((choice, parts));
    }
    pool.is_empty().then_some(held)
}

/// A group of one tool alternative: a component when it is used up.
fn demand(tool: Component, counted: bool) -> Requirements {
    let mut needs = Requirements::default();
    if counted {
        needs.components.push(vec![tool]);
    } else {
        needs.tools.push(vec![tool]);
    }
    needs
}

/// What one tool group still has to pay.
struct Due {
    group: usize,
    /// Tools that are drained or used.
    ordinary: Vec<Component>,
    /// Stacks counted by charges, which are used up like components.
    counted: Vec<Component>,
}

/// The names of the item types of a row and of everything inside it.
fn row_names<'a>(row: &'a StartingItem, names: &mut Vec<&'a str>) {
    names.push(&row.id);
    names.extend(
        [&row.container, &row.magazine, &row.ammo]
            .into_iter()
            .flatten()
            .map(String::as_str),
    );
    for inner in row.contents.iter().chain(&row.gun_mods) {
        row_names(inner, names);
    }
}

impl World<'_> {
    /// The unfinished items that the survivor carries or can reach.
    pub fn unfinished_items(&self, recipes: &RecipeCatalog) -> Vec<UnfinishedItem> {
        if !self.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME) {
            return Vec::new();
        }
        let in_reach = self
            .instances()
            .filter(|it| it.position.map_or(true, |p| self.can_access_items(p)));
        in_reach
            .filter_map(|it| {
                let craft = self.item_state(it.id)?.craft.as_deref()?;
                let data = self.map().catalog();
                let spills = craft.parts.iter().any(|part| {
                    let mut names = Vec::new();
                    row_names(part, &mut names);
                    names
                        .iter()
                        .any(|n| data.item_definition(n).is_some_and(|d| d.liquid))
                });
                let mut entry = UnfinishedItem {
                    id: it.id,
                    recipe: craft.recipe.clone(),
                    batch: craft.batch,
                    percent: craft.percent(),
                    carried: it.position.is_none(),
                    moves: None,
                    missing: Vec::new(),
                    charges: 0,
                    spills,
                    denial: None,
                };
                let mut next = self.clone();
                match next.open_item(recipes, it.id) {
                    Err(denial) => entry.denial = Some(denial),
                    Ok(paid) => {
                        let drawn = paid.tools.iter().chain(&paid.components);
                        entry.charges = drawn
                            .fold(0u32, |n, u| n.saturating_add(u.count))
                            .saturating_add((paid.implant_j / 1000) as u32);
                        match next.preview_work(recipes, &craft.recipe, craft.batch) {
                            Err(error) => entry.denial = Some(work(error)),
                            Ok(report) => {
                                entry.moves = Some(report.moves);
                                let mut missing = BTreeMap::new();
                                for used in report.consumption.components {
                                    *missing.entry(used.kind).or_insert(0) += used.count;
                                }
                                entry.missing = missing.into_iter().collect();
                            }
                        }
                    }
                }
                Some(entry)
            })
            .collect()
    }

    /// Go on with an unfinished item for at most `budget` moves. The item
    /// becomes the current job. A refusal changes nothing.
    pub fn resume_item(
        &mut self,
        recipes: &RecipeCatalog,
        id: u64,
        budget: u32,
    ) -> Result<CraftReport> {
        ensure!(budget > 0, "empty crafting interval");
        let craft = self.reachable_craft(id)?;
        let (recipe, batch) = (craft.recipe.clone(), craft.batch);
        let mut next = self.clone();
        let paid = next.open_item(recipes, id)?;
        let mut report = next.work_for(recipes, &recipe, batch, budget)?;
        let spent = &mut report.consumption;
        spent.components.extend(paid.components);
        spent.tools.extend(paid.tools);
        spent.reusable.extend(paid.reusable);
        spent.implant_j = spent
            .implant_j
            .checked_add(paid.implant_j)
            .context("bionic power overflow")?;
        *self = next;
        Ok(report)
    }

    /// Put the ingredients of an unfinished item on the floor and remove it.
    /// Liquids are lost. BN keeps the item; this is a rule of CRT, the same
    /// as for an abandoned job. It costs no time.
    pub fn take_apart(&mut self, id: u64) -> Result<()> {
        let parts = self.reachable_craft(id)?.parts.clone();
        let mut next = self.clone();
        next.dismiss_item(id);
        let place = next.product_square()?;
        let mut ids = Vec::new();
        for row in &parts {
            let data = next.map().catalog();
            if data.item_definition(&row.id).is_some_and(|d| d.liquid) && row.container.is_none() {
                continue;
            }
            match Part::from_gear(&next, row) {
                Some(held) => {
                    for part in held {
                        part.drop_part(&mut next, place, &mut ids)?;
                    }
                }
                None => next.place_part_row(place, row)?,
            }
        }
        *self = next;
        Ok(())
    }

    /// A row that a job cannot hold keeps what is inside it.
    fn place_part_row(&mut self, place: crate::Point, row: &StartingItem) -> Result<()> {
        let ids = self.place_bn_stack(place, std::slice::from_ref(row))?;
        if self.needs.is_none() {
            return Ok(());
        }
        // The importer counts rot from turn zero, but BN froze it until now.
        let now = i128::from(self.elapsed_moves);
        for id in ids {
            let Some((_, batch)) = self.items.batch(id) else {
                continue;
            };
            let edible = batch.contents.map_or(batch.kind, |liquid| liquid.kind);
            let spoils = self
                .map()
                .catalog()
                .food_stats(edible)
                .is_some_and(|s| s.spoils_seconds > 0);
            let sealed = self.tracks_seals()
                && batch.contents.is_some()
                && self
                    .item_definition(batch.kind)
                    .is_some_and(|d| d.preserves && d.unseals_into.is_some());
            if spoils && !sealed {
                self.items.isolate(id).born_at += now;
            }
        }
        Ok(())
    }

    /// The work of an item that the survivor can act on now.
    fn reachable_craft(&self, id: u64) -> Result<&UnfinishedCraft> {
        ensure!(
            self.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME),
            "unfinished items are unavailable"
        );
        ensure!(self.hp > 0, "work requires a living survivor");
        ensure!(
            !self.boarded_vehicle().is_some_and(|v| v.speed != 0),
            "stop the vehicle first"
        );
        let it = self.instance(id).context("missing work item")?;
        ensure!(
            it.position.map_or(true, |p| self.can_access_items(p)),
            "work item is out of reach"
        );
        self.item_state(id)
            .and_then(|state| state.craft.as_deref())
            .context("this item holds no work")
    }

    /// Turn the item into the current job and pay the charges that are still
    /// owed. Only call this on a copy: a refusal leaves it half done.
    fn open_item(
        &mut self,
        recipes: &RecipeCatalog,
        id: u64,
    ) -> Result<Consumption, ResumeDenial> {
        let craft = self.reachable_craft(id).map_err(work)?.clone();
        if self.is_riding() {
            return Err(ResumeDenial::Mounted);
        }
        if self.current_craft().is_some() {
            return Err(ResumeDenial::Busy);
        }
        let recipe = recipes
            .get(&craft.recipe)
            .ok_or(ResumeDenial::UnknownRecipe)?;
        let options = &recipe.requirements.components;
        let chosen =
            choices(options, craft.batch, &craft.needed).ok_or(ResumeDenial::RecipeChanged)?;
        let mut pool = Vec::new();
        for row in &craft.parts {
            pool.extend(Part::from_gear(self, row).ok_or(ResumeDenial::Parts)?);
        }
        let groups = distribute(options, chosen, craft.batch, pool)
            .ok_or(ResumeDenial::RecipeChanged)?;
        let mut job = self.open_job(recipe, craft.batch).map_err(work)?;
        job.imported = Some(id);
        // Before the payment, so that the item is never its own tool.
        self.dismiss_item(id);
        let (paid, spent_tools) = self.pay_tools(recipes, recipe, &craft)?;
        let held = Unfinished::from_item(
            self,
            &mut job,
            groups,
            craft.counter,
            craft.failure,
            id,
            spent_tools,
        );
        self.items.craft = Some(job);
        self.items.unfinished = Some(held);
        Ok(paid)
    }

    fn counted_by_charges(&self, id: &str) -> bool {
        self.map()
            .catalog()
            .item_definition(id)
            .is_some_and(|d| d.count_by_charges)
    }

    fn can_supply(&self, recipes: &RecipeCatalog, needs: &Requirements) -> bool {
        self.check_requirements(recipes, needs, 1).is_ok()
    }

    /// The charges that BN would still take with each started twentieth, all
    /// at once. Returns also the groups that never need their tool again.
    fn pay_tools(
        &mut self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        craft: &UnfinishedCraft,
    ) -> Result<(Consumption, BTreeSet<usize>), ResumeDenial> {
        let batch = i64::from(craft.batch);
        let left = 20 - i64::from(craft.counter / 500_000);
        let step = |count: i32| i64::from(count.max(0)) * batch / 20;
        let owed = |count: i32| i32::try_from(left * step(count)).unwrap_or(i32::MAX);
        let with = |tool: &Component, count: i32| Component {
            count,
            ..tool.clone()
        };
        let mut used = vec![false; craft.tools.len()];
        let mut spent = BTreeSet::new();
        let mut due = Vec::new();
        for (i, group) in recipe.requirements.tools.iter().enumerate() {
            let kept = craft.tools.iter().enumerate().find_map(|(n, tool)| {
                let option = group.iter().find(|o| o.id == tool.id && !used[n])?;
                Some((n, tool, option))
            });
            if let Some((n, tool, option)) = kept {
                used[n] = true;
                let pay = if craft.prepaid { 0 } else { owed(tool.count) };
                let counted = tool.count >= 0 && self.counted_by_charges(&tool.id);
                if counted && pay == 0 {
                    spent.insert(i);
                    continue;
                }
                let need = with(option, if pay == 0 { -1 } else { pay });
                if self.can_supply(recipes, &demand(need.clone(), counted)) {
                    if pay > 0 {
                        let (ordinary, counted) = if counted {
                            (Vec::new(), vec![need])
                        } else {
                            (vec![need], Vec::new())
                        };
                        due.push(Due {
                            group: i,
                            ordinary,
                            counted,
                        });
                    }
                    continue;
                }
            }
            // A new tool. It pays its own count, also in a prepaid craft.
            let mut fresh = Due {
                group: i,
                ordinary: Vec::new(),
                counted: Vec::new(),
            };
            let mut free = false;
            for option in group {
                let counted = option.count > 0 && self.counted_by_charges(&option.id);
                let present = if option.count < 0 {
                    option.count
                } else {
                    i32::try_from(step(option.count).max(1)).unwrap_or(i32::MAX)
                };
                if !self.can_supply(recipes, &demand(with(option, present), counted)) {
                    continue;
                }
                let pay = owed(option.count);
                let first = fresh.ordinary.is_empty() && fresh.counted.is_empty();
                if pay == 0 && first {
                    free = true;
                    if counted {
                        spent.insert(i);
                    }
                    break;
                }
                match (counted, pay) {
                    (true, 0) => {}
                    (true, _) => fresh.counted.push(with(option, pay)),
                    (false, 0) => fresh.ordinary.push(with(option, -1)),
                    (false, _) => fresh.ordinary.push(with(option, pay)),
                }
            }
            if free {
                continue;
            }
            if fresh.ordinary.is_empty() && fresh.counted.is_empty() {
                let tools = group.iter().map(|o| with(o, -1)).collect();
                let there = Requirements {
                    tools: vec![tools],
                    ..Default::default()
                };
                return Err(if self.can_supply(recipes, &there) {
                    ResumeDenial::Charges
                } else {
                    ResumeDenial::Work(UNAVAILABLE.into())
                });
            }
            due.push(fresh);
        }
        // One plan for all, so that two groups cannot spend the same charge.
        // A group with both kinds asks its ordinary tools first.
        let plan = |counted_first: bool| {
            let mut needs = Requirements::default();
            let mut consumed = Vec::new();
            for group in &due {
                let counted = !group.counted.is_empty()
                    && (counted_first || group.ordinary.is_empty());
                if counted {
                    needs.components.push(group.counted.clone());
                    consumed.push(group.group);
                } else {
                    needs.tools.push(group.ordinary.clone());
                }
            }
            (needs, consumed)
        };
        let (mut needs, mut consumed) = plan(false);
        let mut paid = self.check_requirements(recipes, &needs, 1);
        if paid.is_err() {
            (needs, consumed) = plan(true);
            paid = self.check_requirements(recipes, &needs, 1);
        }
        let paid = match paid {
            Ok(paid) => paid,
            Err(error) => {
                for tool in needs.tools.iter_mut().flatten() {
                    tool.count = -1;
                }
                for stack in needs.components.iter_mut().flatten() {
                    stack.count = 1;
                }
                return Err(if self.can_supply(recipes, &needs) {
                    ResumeDenial::Charges
                } else {
                    work(error)
                });
            }
        };
        spent.extend(consumed);
        self.apply_consumption(&paid);
        Ok((paid, spent))
    }

    /// item::weight and item::volume of a craft: what its parts weigh.
    pub(in crate::world) fn unfinished_dimensions(&self, id: u64) -> Option<(u64, u64)> {
        let craft = self.item_state(id)?.craft.as_deref()?;
        let sum = |(mass, volume): (u64, u64), row| {
            let (m, v) = self.row_size(row);
            (mass.saturating_add(m), volume.saturating_add(v))
        };
        Some(craft.parts.iter().fold((0, 0), sum))
    }

    /// Mass and volume of all copies of a row. What is inside an item adds
    /// only its mass.
    fn row_size(&self, row: &StartingItem) -> (u64, u64) {
        let data = self.map().catalog();
        let copies = u64::from(row.count);
        let stacked = data
            .item_definition(&row.id)
            .filter(|d| d.count_by_charges);
        let (mut mass, mut volume) = match (stacked, data.item_definition(&row.id)) {
            (Some(def), _) => {
                // All copies of a stack share the sum of their charges.
                let each = row.charges.unwrap_or(u32::from(def.default_charges.max(1)));
                let mut left = u64::from(each).saturating_mul(copies);
                let (mut mass, mut volume) = (0u64, 0u64);
                while left > 0 {
                    let n = left.min(u64::from(u16::MAX)) as u16;
                    mass = mass.saturating_add(def.weight_for(n));
                    volume = volume.saturating_add(def.volume_for(n));
                    left -= u64::from(n);
                }
                (mass, volume)
            }
            (None, Some(def)) => {
                let charges = def.default_charges.max(1);
                (def.weight_for(charges), def.volume_for(charges))
            }
            (None, None) => (0, 0),
        };
        if let Some(vessel) = &row.container {
            let (m, v) = data
                .item_definition(vessel)
                .map_or((0, 0), |d| (d.weight_for(1), d.volume_for(1)));
            mass = mass.saturating_add(m);
            volume = v;
        }
        for inner in row.contents.iter().chain(&row.gun_mods) {
            mass = mass.saturating_add(self.row_size(inner).0);
        }
        if stacked.is_none() {
            mass = mass.saturating_mul(copies);
            volume = volume.saturating_mul(copies);
        }
        (mass, volume)
    }

    /// Only the item `craft` can hold work, and only under the gate.
    pub(in crate::world::items) fn check_unfinished_item(
        &self,
        kind: Item,
        state: &NativeItemState,
    ) -> Result<()> {
        let Some(craft) = &state.craft else {
            return Ok(());
        };
        let mut names = Vec::new();
        for part in &craft.parts {
            row_names(part, &mut names);
        }
        ensure!(
            self.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME)
                && self.item_id(kind) == "craft"
                && state.magazine.is_none()
                && names
                    .iter()
                    .all(|name| self.map().catalog().item_kind(name).is_some()),
            "invalid unfinished item"
        );
        Ok(())
    }

    /// The item types inside unfinished items and inside a job from one.
    pub(in crate::world::items) fn unfinished_kinds(&self) -> Vec<Item> {
        let mut names = Vec::new();
        for craft in self.items.native.crafts() {
            for part in &craft.parts {
                row_names(part, &mut names);
            }
        }
        let imported = self.current_craft().is_some_and(|job| job.imported.is_some());
        if let Some(held) = self.items.unfinished.as_ref().filter(|_| imported) {
            names.extend(held.parts().map(|p| p.kind.as_str()));
        }
        let data = self.map().catalog();
        names
            .into_iter()
            .filter_map(|name| data.item_kind(name))
            .collect()
    }
}
