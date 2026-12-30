//! Work from wave 2 on. The job takes its ingredients at the start, moves at
//! the speed of the place, and fails at points that BN rolls ahead of time.
use super::Reach;
use super::{history::Part, Delivery, World};
use crate::{
    crafting::{
        instalments, Component, Consumption, CraftActivity, CraftOutcome, CraftReport, CraftStop,
        Recipe, RecipeCatalog, Requirements,
    },
    gates,
    random::Random,
    world::{items::inherited, Marks},
    Direction, Point, MOVES_PER_TURN,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Progress counts ten-thousandths of a normal move, so a speed in
/// hundredths of a percent never has to be rounded.
const MOVE: u64 = 10_000;
/// Skill grows after every twentieth of the job.
const STEPS: u64 = 20;
/// Keeps these rolls apart from the other streams with the same seed.
const STREAM: u64 = 0x6372_6166_745f_7732;

/// BN skills with the tag `combat_skill`. They never grow from crafting as
/// the second skill of a recipe.
const COMBAT: &[&str] = &[
    "archery", "gun", "launcher", "pistol", "rifle", "shotgun", "smg", "throw", "melee", "bashing",
    "cutting", "dodge", "stabbing", "unarmed",
];

/// The ingredients inside a started job and what fate has in store for it.
/// The progress itself is in [`CraftActivity`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Unfinished {
    groups: Vec<Group>,
    /// Progress below a hundredth of a move.
    #[serde(default, skip_serializing_if = "none")]
    carry: u8,
    /// Twentieths of the job that already gave practice.
    #[serde(default, skip_serializing_if = "none")]
    steps: u8,
    /// The progress at which the next mistake happens, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failure: Option<u64>,
    rolls: Random,
    /// Tool groups that need nothing any more: a stack counted by charges
    /// that is paid may be used up. Only a job from an unfinished item has
    /// them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    spent_tools: BTreeSet<usize>,
    /// The charges of the tools are paid with each twentieth of the work, as
    /// the start could not pay all of them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    owing: bool,
    /// BN's cached tool selections: the alternative of each tool group that an
    /// owing job pays. Empty if the job owes nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tools: Vec<String>,
}

/// One component group of the recipe: the chosen alternative and what is
/// left of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    choice: usize,
    parts: Vec<Part>,
}

fn none(n: &u8) -> bool {
    *n == 0
}

impl Unfinished {
    /// The job that goes on from an unfinished item. `counter` and `failure`
    /// are ten-millionths of the work, and `groups` holds one entry for each
    /// component group of the recipe: the alternative and its parts.
    pub(super) fn from_item(
        world: &World<'_>,
        job: &mut CraftActivity,
        groups: Vec<(usize, Vec<Part>)>,
        counter: u32,
        failure: Option<u32>,
        id: u64,
        spent_tools: BTreeSet<usize>,
    ) -> Self {
        let total = u64::from(job.total);
        // Ten-millionths of `total` moves in ten-thousandths of a move.
        let scaled = |share: u32| u64::from(share) * total / 1000;
        let seed = world.combat.0 ^ STREAM ^ job.started.rotate_left(17) ^ id.rotate_left(41);
        let mut held = Self {
            groups: groups
                .into_iter()
                .map(|(choice, parts)| Group { choice, parts })
                .collect(),
            carry: 0,
            steps: (counter / 500_000) as u8,
            failure: failure.map(scaled),
            rolls: Random(seed),
            spent_tools,
            owing: false,
            tools: Vec::new(),
        };
        held.set_progress(job, scaled(counter));
        held
    }

    pub(super) fn parts(&self) -> impl DoubleEndedIterator<Item = &Part> {
        self.groups.iter().flat_map(|g| &g.parts)
    }

    fn progress(&self, job: &CraftActivity) -> u64 {
        let done = i64::from(job.worked) * 100 + job.adjustment;
        done.max(0) as u64 * (MOVE / 100) + u64::from(self.carry)
    }

    fn set_progress(&mut self, job: &mut CraftActivity, done: u64) {
        job.adjustment = (done / (MOVE / 100)) as i64 - i64::from(job.worked) * 100;
        self.carry = (done % (MOVE / 100)) as u8;
    }

    /// The chosen component of each group and the amount that is missing.
    fn missing<'r>(&self, recipe: &'r Recipe, batch: u16) -> Vec<(usize, &'r Component, u32)> {
        let options = &recipe.requirements.components;
        self.groups
            .iter()
            .zip(options)
            .enumerate()
            .filter_map(|(i, (group, options))| {
                let choice = options.get(group.choice)?;
                let needed = choice.count.unsigned_abs() * u32::from(batch);
                let held: u32 = group.parts.iter().map(|p| p.count).sum();
                let lack = needed.saturating_sub(held);
                (lack > 0).then_some((i, choice, lack))
            })
            .collect()
    }

    /// destroy_random_component. Counted charges are one component, every
    /// other object counts on its own.
    fn destroy_one(&mut self, world: &World<'_>) -> Option<(String, u32)> {
        let units: Vec<(usize, Option<usize>)> = self
            .groups
            .iter()
            .enumerate()
            .flat_map(|(i, group)| {
                let n = group.parts.len();
                let stack = group.parts.first().is_some_and(|p| world.is_stack(&p.kind));
                let whole = (stack && n > 0).then_some((i, None));
                let single = (0..if stack { 0 } else { n }).map(move |j| (i, Some(j)));
                whole.into_iter().chain(single)
            })
            .collect();
        if units.is_empty() {
            return None;
        }
        let (i, j) = units[self.rolls.below(units.len() as u64) as usize];
        let parts = &mut self.groups[i].parts;
        let gone = match j {
            Some(j) => vec![parts.remove(j)],
            None => std::mem::take(parts),
        };
        let count = gone.iter().map(|p| p.count).sum();
        Some((gone.into_iter().next()?.kind, count))
    }

    fn component_count(&self, world: &World<'_>) -> usize {
        self.groups
            .iter()
            .filter_map(|g| Some((g.parts.first()?, g.parts.len())))
            .map(|(first, n)| if world.is_stack(&first.kind) { 1 } else { n })
            .sum()
    }

    /// Whole numbers stay, the rest is the chance of one more.
    fn round(&mut self, value: f64) -> u32 {
        let whole = value.floor();
        whole as u32 + u32::from(self.rolls.uniform() < value - whole)
    }

    fn dice(&mut self, count: i32, sides: u64) -> u64 {
        (0..count).map(|_| 1 + self.rolls.below(sides)).sum()
    }
}

/// Everything that one request starts or continues.
struct Work<'r> {
    recipe: &'r Recipe,
    batch: u16,
    job: CraftActivity,
    held: Unfinished,
    /// Ingredients and charges that this request spent.
    spent: Consumption,
}

/// Result of a read-only crafting availability check (`craft_availability`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CraftAvailability {
    pub owing: bool,
    pub moves: u32,
}

impl World<'_> {
    /// The ingredients that a paused job needs before it can go on.
    pub fn craft_missing(&self, recipes: &RecipeCatalog) -> Vec<(String, u32)> {
        let Some((job, held)) = self.current_craft().zip(self.items.unfinished.as_ref()) else {
            return Vec::new();
        };
        recipes.get(&job.recipe).map_or_else(Vec::new, |recipe| {
            held.missing(recipe, job.batch)
                .into_iter()
                .map(|(_, c, n)| (c.id.clone(), n))
                .collect()
        })
    }

    /// Whether the paused job contains a liquid, which is lost when the
    /// survivor takes the work apart.
    pub fn craft_spills(&self) -> bool {
        self.items
            .unfinished
            .as_ref()
            .is_some_and(|held| held.parts().any(|p| self.is_liquid(&p.kind)))
    }

    /// Mutations give or take dice, see crafting_success_roll.
    pub fn craft_dice(&self, skill: &str) -> i16 {
        self.craft_mutations()
            .filter_map(|m| m.traits.craft_skill_bonus.get(skill))
            .fold(0, |sum, &more| sum.saturating_add(more))
    }

    pub(super) fn craft_time_left(&self, job: &CraftActivity) -> Option<u32> {
        let recipes = self.map().catalog().recipe_catalog().ok()?;
        let speed = self.craft_speed(recipes, &job.recipe, job.batch)?;
        let held = self.items.unfinished.as_ref()?;
        let left = (u64::from(job.total) * MOVE).saturating_sub(held.progress(job));
        Some(
            left.div_ceil(u64::from(speed.rate()))
                .min(u64::from(u32::MAX)) as u32,
        )
    }

    /// Read-only equivalent of `craft_preview(...).is_ok()` paired with
    /// `craft_instalments(...)` so UI previews run the planner once and skip
    /// cloning `World` for fresh solid recipes.
    pub fn craft_availability(
        &self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
    ) -> Result<CraftAvailability> {
        if !self.in_wave(2) {
            let recipe = recipes
                .get(id)
                .with_context(|| format!("unknown recipe {id}"))?;
            let job = self.open_job(recipe, batch)?;
            self.product_square()?;
            let spent = self.check_requirements(recipes, &recipe.requirements, batch)?;
            let needs_fallback = self.spent_may_affect_work(&spent)
                || (self.items.workshop.is_some() && self.keeps_components(recipes, recipe))
                || !self.check_solid_delivery(recipe, batch)?;
            let moves = if needs_fallback {
                self.clone().fabricate(recipes, id, batch, None)?.moves
            } else {
                job.remaining_at(self.craft_rate())
            };
            return Ok(CraftAvailability {
                owing: false,
                moves,
            });
        }
        if self.items.unfinished.is_some() {
            let report = self.clone().preview_work(recipes, id, batch)?;
            let owing = self
                .current_craft()
                .is_some_and(|job| job.recipe == id && job.batch == batch)
                && self.items.unfinished.as_ref().is_some_and(|h| h.owing);
            return Ok(CraftAvailability {
                owing,
                moves: report.moves,
            });
        }
        let recipe = recipes
            .get(id)
            .with_context(|| format!("unknown recipe {id}"))?;
        let job = self.open_job(recipe, batch)?;
        let bare = self.speed_of_work(recipe, self.bulk(std::iter::empty()));
        if let Some(stop) = bare.stop() {
            bail!(stop.reason());
        }
        let (spent, owing, _tools) = self.start_payment(recipes, recipe, batch)?;
        let needs_fallback = self.spent_may_affect_work(&spent)
            || (self.items.workshop.is_some() && self.keeps_components(recipes, recipe))
            || !self.check_solid_delivery(recipe, batch)?;
        let moves = if needs_fallback {
            self.clone().preview_work(recipes, id, batch)?.moves
        } else {
            let parts = spent.components.iter().map(|c| (c.kind.as_str(), c.count));
            let speed = self.speed_of_work(recipe, self.bulk(parts));
            if let Some(stop) = speed.stop() {
                bail!(stop.reason());
            }
            self.product_square()?;
            let left = u64::from(job.total) * MOVE;
            u32::try_from(left.div_ceil(u64::from(speed.rate()))).unwrap_or(u32::MAX)
        };
        Ok(CraftAvailability { owing, moves })
    }

    /// Whether consuming `spent` can alter `speed_of_work` (weight/light/gear/
    /// running tools/relics/fixtures/implants) or hit fallible part/history
    /// checks in `chosen_parts`/`check_parts`/`divide_parts`.
    fn spent_may_affect_work(&self, spent: &Consumption) -> bool {
        if spent.implant_j > 0 || !spent.fixtures.is_empty() {
            return true;
        }
        let overburdened = self.survivor.is_some() && {
            let load = self.load();
            load.weight_mg > load.capacity_mg
        };
        let data = self.map.catalog();
        for used in spent.components.iter().chain(&spent.tools) {
            let Some((_, batch)) = self.items.batch(used.id) else {
                return true;
            };
            let carried = batch.position.is_none();
            if carried
                && (overburdened
                    || self.weapon_instance() == Some(used.id)
                    || self.worn_armor_ids().any(|w| w == used.id))
            {
                return true;
            }
            if !data.relic_passives(batch.kind).is_empty()
                || self.tool_running(used.id)
                || self.items.native.get(used.id).is_some()
                || self.items.provenance.contains_key(&used.id)
                || self.items.alterations.contains_key(&used.id)
                || batch.damage > 0
                || batch.stored_charges.is_some()
            {
                return true;
            }
            if self
                .item_definition(batch.kind)
                .is_some_and(|def| def.flags.iter().any(|f| f.starts_with("LIGHT_")))
            {
                return true;
            }
        }
        false
    }

    /// Returns `Ok(true)` when all outputs/byproducts are solid and fit within
    /// quantity/object limits without consuming inputs; `Ok(false)` requests a
    /// fallback clone check (liquid outputs or near-limit counts).
    fn check_solid_delivery(&self, recipe: &Recipe, batch: u16) -> Result<bool> {
        let data = self.map.catalog();
        let total = recipe.output(data, batch)?;
        let container = if recipe.contained {
            Some(
                recipe
                    .container
                    .as_deref()
                    .or_else(|| {
                        data.item_definition(&recipe.result)?
                            .default_container
                            .as_deref()
                    })
                    .context("missing recipe packaging")?,
            )
        } else {
            None
        };
        let packages = if container.is_some() {
            u32::from(batch)
        } else {
            1
        };
        let mut added = std::collections::BTreeMap::<crate::Item, u32>::new();
        let mut added_ids = 0_u64;
        for _ in 0..packages {
            if !self.check_solid_output(
                &recipe.result,
                total / packages,
                container,
                &mut added,
                &mut added_ids,
            )? {
                return Ok(false);
            }
        }
        for (by_id, &n) in &recipe.byproducts {
            let def = data
                .item_definition(by_id)
                .with_context(|| format!("unknown byproduct {by_id}"))?;
            let amount = n
                .checked_mul(u32::from(batch))
                .and_then(|n| n.checked_mul(u32::from(def.default_charges.max(1))))
                .context("byproduct overflow")?;
            if !self.check_solid_output(by_id, amount, None, &mut added, &mut added_ids)? {
                return Ok(false);
            }
        }
        let Some(last) = self.items.last_id.checked_add(added_ids) else {
            return Ok(false);
        };
        if self.check_new_objects(last).is_err() {
            return Ok(false);
        }
        let limit = self.quantity_limit();
        for (kind, extra) in added {
            let have = self.items.quantities.get(&kind).map_or(0, |q| q.total);
            if have.checked_add(extra).map_or(true, |sum| sum > limit) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn check_solid_output(
        &self,
        name: &str,
        amount: u32,
        container: Option<&str>,
        added: &mut std::collections::BTreeMap<crate::Item, u32>,
        added_ids: &mut u64,
    ) -> Result<bool> {
        let data = self.map.catalog();
        let kind = data
            .item_kind(name)
            .with_context(|| format!("unknown item {name}"))?;
        let def = data.definition_for_item(kind).context("missing product")?;
        ensure!(
            !self.needs_container(kind),
            "product needs a supported container"
        );
        let left = u16::try_from(amount).context("product quantity overflow")?;
        ensure!(left > 0, "empty product");
        if def.liquid {
            return Ok(false);
        }
        if self.gun_mods_enabled && data.default_mods(kind).next().is_some() {
            return Ok(false);
        }
        if let Some(name) = container {
            let vessel = data.item_kind(name).context("unknown recipe container")?;
            if self.gun_mods_enabled && data.default_mods(vessel).next().is_some() {
                return Ok(false);
            }
            let entry = added.entry(vessel).or_default();
            *entry = entry.checked_add(1).context("product quantity overflow")?;
            *added_ids = added_ids
                .checked_add(1)
                .context("item instance ids exhausted")?;
        }
        if kind == crate::Item::Bandage || !def.count_by_charges {
            let entry = added.entry(kind).or_default();
            *entry = entry
                .checked_add(u32::from(left))
                .context("product quantity overflow")?;
            let units = if kind == crate::Item::Bandage {
                1
            } else {
                u64::from(left)
            };
            *added_ids = added_ids
                .checked_add(units)
                .context("item instance ids exhausted")?;
        } else {
            let per = u32::from(def.default_charges.max(1));
            let stacks = u32::from(left).div_ceil(per);
            let entry = added.entry(kind).or_default();
            *entry = entry
                .checked_add(stacks)
                .context("product quantity overflow")?;
            *added_ids = added_ids
                .checked_add(u64::from(stacks))
                .context("item instance ids exhausted")?;
        }
        Ok(true)
    }

    /// The finished product of this request, on a copy of the world.
    pub(super) fn preview_work(
        mut self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
    ) -> Result<CraftReport> {
        let work = self.open_work(recipes, id, batch)?;
        let speed = self.work_speed(&work);
        let left = (u64::from(work.job.total) * MOVE).saturating_sub(work.held.progress(&work.job));
        let moves = left.div_ceil(u64::from(speed.rate()));
        let mut report = report(&work, u32::try_from(moves).unwrap_or(u32::MAX));
        self.finish_work(recipes, &work, &mut report)?;
        Ok(report)
    }

    /// Start or continue a job for at most `budget` moves.
    pub(super) fn work_for(
        &mut self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
        budget: u32,
    ) -> Result<CraftReport> {
        let mut work = self.open_work(recipes, id, batch)?;
        let mut report = report(&work, 0);
        // Never lock ingredients into a job that has no room for its result.
        self.clone()
            .finish_work(recipes, &work, &mut report.clone())?;
        let mut outcome = CraftOutcome::default();
        let total = u64::from(work.job.total) * MOVE;
        while self.hp > 0 {
            let done = work.held.progress(&work.job);
            if done >= total {
                let (mut next, mut finished) = (self.clone(), report.clone());
                if next.finish_work(recipes, &work, &mut finished).is_ok() {
                    (*self, report) = (next, finished);
                } else {
                    outcome.stop = Some(CraftStop::Storage);
                }
                break;
            }
            if report.moves >= budget {
                break;
            }
            let speed = self.work_speed(&work);
            outcome.stop = speed.stop();
            if outcome.stop.is_some() {
                break;
            }
            let rate = u64::from(speed.rate());
            // BN reads the speed again and checks for mistakes every turn.
            let turn = self.elapsed_moves % u64::from(MOVES_PER_TURN);
            let slice = (u64::from(MOVES_PER_TURN) - turn)
                .min(u64::from(budget - report.moves))
                .min((total - done).div_ceil(rate)) as u32;
            let before = self.elapsed_moves;
            let undisturbed = self.advance_tending(slice, |_| true)?;
            let passed = (self.elapsed_moves - before) as u32;
            report.moves += passed;
            work.job.worked = work
                .job
                .worked
                .checked_add(passed)
                .context("craft time overflow")?;
            let done = (done + u64::from(passed) * rate).min(total);
            work.held.set_progress(&mut work.job, done);
            if self.hp == 0 {
                break;
            }
            if done >= total || self.elapsed_moves % u64::from(MOVES_PER_TURN) == 0 {
                let steps = self.practise_craft(&mut work)?;
                if !self.pay_steps(recipes, &work, steps, &mut report, &mut outcome)? {
                    break;
                }
                if done < total && work.held.failure.is_some_and(|at| done >= at) {
                    self.botch(&mut work, &mut outcome);
                    if outcome.stop.is_some() {
                        break;
                    }
                }
            }
            if !undisturbed && done < total {
                break;
            }
        }
        let over = report.completed || self.hp == 0 || outcome.stop == Some(CraftStop::Ruined);
        report.outcome = (outcome != CraftOutcome::default()).then_some(outcome);
        self.items.craft = (!over).then_some(work.job);
        self.items.unfinished = (!over).then_some(work.held);
        Ok(report)
    }

    /// Check the place, take the ingredients and decide the first mistake.
    /// A job in progress only takes what a mistake destroyed.
    fn open_work<'r>(
        &mut self,
        recipes: &'r RecipeCatalog,
        id: &str,
        batch: u16,
    ) -> Result<Work<'r>> {
        let recipe = recipes
            .get(id)
            .with_context(|| format!("unknown recipe {id}"))?;
        let job = self.open_job(recipe, batch)?;
        // Light and morale do not depend on the ingredients. Name them first.
        let bare = self.speed_of_work(recipe, self.bulk(std::iter::empty()));
        if let Some(stop) = bare.stop() {
            bail!(stop.reason());
        }
        let (held, spent) = match self.items.unfinished.take() {
            Some(held) => self.refill(recipes, recipe, batch, held)?,
            None => self.take_ingredients(recipes, recipe, batch, &job)?,
        };
        self.check_parts(recipes, recipe, batch, &held)?;
        self.items.craft = None;
        let work = Work {
            recipe,
            batch,
            job,
            held,
            spent,
        };
        if let Some(stop) = self.work_speed(&work).stop() {
            bail!(stop.reason());
        }
        Ok(work)
    }

    /// Every charge of the tools is paid here if that is possible. Else the
    /// start pays a twentieth and the work the rest, as BN does.
    fn take_ingredients(
        &mut self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
        job: &CraftActivity,
    ) -> Result<(Unfinished, Consumption)> {
        let (spent, owing, tools) = self.start_payment(recipes, recipe, batch)?;
        let groups = self
            .chosen_parts(recipe, batch, &spent)?
            .into_iter()
            .map(|(choice, parts)| Group { choice, parts })
            .collect();
        self.apply_consumption(&spent);
        let mut held = Unfinished {
            groups,
            carry: 0,
            steps: 0,
            failure: None,
            rolls: Random(self.combat.0 ^ STREAM ^ job.started.rotate_left(17)),
            spent_tools: BTreeSet::new(),
            owing,
            tools,
        };
        self.roll_failure(recipe, job, &mut held);
        Ok((held, spent))
    }

    /// What a start takes, whether the work owes the rest and, if it does,
    /// the tools that it selected.
    fn start_payment(
        &self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
    ) -> Result<(Consumption, bool, Vec<String>)> {
        let needs = &recipe.requirements;
        let full = self.check_requirements(recipes, needs, batch);
        let parts =
            self.in_wave(gates::ITEMS_FURNITURE_TOOLS) && instalments::divisible(needs, batch);
        match full {
            Err(_) if parts => {}
            full => return Ok((full?, false, Vec::new())),
        }
        let components = needs
            .components
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|c| {
                        let count = c
                            .count
                            .checked_mul(i32::from(batch))
                            .context("crafting count overflow")?;
                        Ok(Component { count, ..c.clone() })
                    })
                    .collect::<Result<_>>()
            })
            .collect::<Result<_>>()?;
        let qualities = needs.qualities.iter().map(|group| group.to_vec()).collect();
        let start = Requirements {
            components,
            tools: instalments::tools(needs, batch, instalments::at_start)?,
            qualities,
        };
        let (spent, tools) = self.plan_choosing(recipes, &start, 1, &Reach::Near)?;
        Ok((spent, true, tools))
    }

    /// Whether a start of this work pays its tools in parts, or the work at
    /// hand still does. For a preview.
    pub fn craft_instalments(&self, recipes: &RecipeCatalog, id: &str, batch: u16) -> bool {
        if let Some(job) = self.current_craft().filter(|job| job.recipe == id) {
            return job.batch == batch && self.items.unfinished.as_ref().is_some_and(|h| h.owing);
        }
        recipes.get(id).is_some_and(|recipe| {
            self.start_payment(recipes, recipe, batch)
                .is_ok_and(|(_, owing, _)| owing)
        })
    }

    /// craft_consume_tools for the twentieths that the work just passed. False
    /// if it could not pay: they are not asked again, and the work stops.
    fn pay_steps(
        &mut self,
        recipes: &RecipeCatalog,
        work: &Work<'_>,
        steps: u32,
        report: &mut CraftReport,
        outcome: &mut CraftOutcome,
    ) -> Result<bool> {
        if !work.held.owing || steps == 0 {
            return Ok(true);
        }
        let needs = &work.recipe.requirements;
        let only = |tools| Requirements {
            components: Vec::new(),
            tools,
            qualities: Vec::new(),
        };
        // Only the selected tools pay. Another one is selected when the work
        // is resumed.
        let share = |full| instalments::per_step(full).saturating_mul(steps);
        let selected = |groups: Vec<Vec<Component>>| {
            groups
                .into_iter()
                .zip(&work.held.tools)
                .map(|(mut group, id)| {
                    group.retain(|tool| tool.id == *id);
                    group
                })
                .collect()
        };
        let due = only(selected(instalments::tools(needs, work.batch, share)?));
        match self.check_requirements(recipes, &due, 1) {
            Ok(paid) => {
                self.apply_consumption(&paid);
                report.consumption.add_tools(paid);
                Ok(true)
            }
            Err(_) => {
                let there = only(selected(instalments::tools(needs, work.batch, |_| 0)?));
                outcome.stop = Some(if self.check_requirements(recipes, &there, 1).is_ok() {
                    CraftStop::Charges
                } else {
                    CraftStop::Tool
                });
                Ok(false)
            }
        }
    }

    /// Character::can_continue_craft: replace lost components with the same
    /// alternative and look for the tools. Their charges are already paid.
    fn refill(
        &mut self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
        mut held: Unfinished,
    ) -> Result<(Unfinished, Consumption)> {
        let missing = held.missing(recipe, batch);
        let needs = Requirements {
            components: missing
                .iter()
                .map(|&(_, component, count)| {
                    Ok(vec![Component {
                        count: i32::try_from(count)?,
                        ..component.clone()
                    }])
                })
                .collect::<Result<_>>()?,
            tools: recipe
                .requirements
                .tools
                .iter()
                .enumerate()
                .filter(|(i, _)| !held.spent_tools.contains(i))
                .map(|(_, group)| {
                    group
                        .iter()
                        .map(|tool| Component {
                            count: tool.count.min(-1),
                            ..tool.clone()
                        })
                        .collect()
                })
                .collect(),
            qualities: recipe.requirements.qualities.clone(),
        };
        let spent = self.check_requirements(recipes, &needs, 1)?;
        if held.owing {
            // BN only looks for the charges of the next twentieth.
            let next = Requirements {
                components: Vec::new(),
                tools: instalments::reselect(&recipe.requirements, batch, &held.tools)?,
                qualities: Vec::new(),
            };
            held.tools = self.plan_choosing(recipes, &next, 1, &Reach::Near)?.1;
        }
        let mut inputs = spent.components.iter();
        for (group, _, mut count) in missing {
            while count > 0 {
                let used = inputs.next().context("missing physical component")?;
                count = count
                    .checked_sub(used.count)
                    .context("excess physical component")?;
                held.groups[group].parts.push(self.spent_part(used)?);
            }
        }
        self.apply_consumption(&spent);
        Ok((held, spent))
    }

    fn work_speed(&self, work: &Work<'_>) -> crate::crafting::CraftSpeed {
        let parts = work.held.parts().map(|p| (p.kind.as_str(), p.count));
        self.speed_of_work(work.recipe, self.bulk(parts))
    }

    fn is_stack(&self, kind: &str) -> bool {
        self.map()
            .catalog()
            .item_definition(kind)
            .is_some_and(|d| d.count_by_charges)
    }

    fn is_liquid(&self, kind: &str) -> bool {
        self.map()
            .catalog()
            .item_definition(kind)
            .is_some_and(|d| d.liquid)
    }

    /// Character::crafting_success_roll. One or more is a success. CRT keeps
    /// no skills of companions, so nobody lends a hand here.
    fn success_roll(&self, recipe: &Recipe, held: &mut Unfinished) -> f64 {
        let primary = recipe.skill_used.as_deref();
        let level = i32::from(primary.map_or(0, |id| self.skill(id)));
        let (mut skill, mut difficulty) = (0, 0);
        for (id, &needed) in &recipe.required_skills {
            skill += i32::from(self.skill(id));
            difficulty += i32::from(needed);
        }
        let weight = if difficulty > 0 { 3 } else { 4 };
        if difficulty == 0 {
            skill = 0;
        }
        skill += level * weight + primary.map_or(0, |id| i32::from(self.craft_dice(id)));
        difficulty += i32::from(recipe.difficulty) * weight;
        if self.farsighted() {
            skill -= match primary {
                Some("electronics") => 8,
                Some("tailor") => 4,
                _ => 0,
            };
        }
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        let sides = 16 + u64::from(self.effective_intelligence(base));
        let skill = held.dice(skill, sides);
        match held.dice(difficulty, 24) {
            0 => 2.,
            challenge => skill as f64 / challenge as f64,
        }
    }

    /// item::set_next_failure_point: the roll is the share of the remaining
    /// work that goes well.
    fn roll_failure(&self, recipe: &Recipe, job: &CraftActivity, held: &mut Unfinished) {
        let roll = self.success_roll(recipe, held);
        let done = held.progress(job);
        let left = (u64::from(job.total) * MOVE).saturating_sub(done);
        held.failure = (roll < 1.).then_some(done + (roll * left as f64) as u64);
    }

    /// item::handle_craft_failure
    fn botch(&self, work: &mut Work<'_>, outcome: &mut CraftOutcome) {
        let roll = self.success_roll(work.recipe, &mut work.held);
        let before = work.held.component_count(self);
        for _ in 0..(before * 3 / 4).max(1) {
            if work.held.rolls.uniform() <= roll {
                continue;
            }
            if let Some((kind, count)) = work.held.destroy_one(self) {
                *outcome.lost.entry(kind).or_default() += count;
                outcome.stop = Some(CraftStop::Materials);
            }
        }
        if before > 0 && work.held.component_count(self) == 0 {
            outcome.stop = Some(CraftStop::Ruined);
            return;
        }
        // At least a quarter of the progress, 35 percent on average.
        let share = 0.25 - 0.1 * (1. - work.held.rolls.uniform()).ln();
        let done = work.held.progress(&work.job);
        let lost = (done as f64 * share * (1. - roll.min(1.))) as u64;
        let done = done - lost.min(done);
        let total = u64::from(work.job.total) * MOVE;
        outcome.setback += (lost * 10_000 / total) as u32;
        work.held.set_progress(&mut work.job, done);
        work.held.steps = (done * STEPS / total) as u8;
        self.roll_failure(work.recipe, &work.job, &mut work.held);
    }

    /// Character::craft_skill_gain
    fn practise_craft(&mut self, work: &mut Work<'_>) -> Result<u32> {
        let (recipe, held) = (work.recipe, &mut work.held);
        let total = u64::from(work.job.total) * MOVE;
        let reached = (held.progress(&work.job) * STEPS / total) as u8;
        let steps = u32::from(reached.saturating_sub(held.steps));
        held.steps = reached;
        let Some(primary) = recipe.skill_used.as_deref().filter(|_| steps > 0) else {
            return Ok(steps);
        };
        let time = f64::from(recipe.batch_time(work.batch)?);
        let scale = (f64::from(work.batch) + time / 30_000.) / STEPS as f64;
        let cap = |level: u8| (f64::from(level) * 1.25) as u8;
        let points = held.round(f64::from(u32::from(recipe.difficulty) * 15 + 10) * scale);
        self.practice(
            primary,
            points.saturating_mul(steps),
            cap(recipe.difficulty),
        );
        for (id, &needed) in &recipe.required_skills {
            if id != primary && !COMBAT.contains(&id.as_str()) {
                let level = u32::from(self.skill(id));
                let points = held.round(f64::from(level * 15 + 10) * scale);
                self.practice(id, points.saturating_mul(steps) / 2, cap(needed));
            }
        }
        Ok(steps)
    }

    fn finish_work(
        &mut self,
        recipes: &RecipeCatalog,
        work: &Work<'_>,
        report: &mut CraftReport,
    ) -> Result<()> {
        let parts: Vec<_> = work.held.groups.iter().map(|g| g.parts.clone()).collect();
        let data = self.map.catalog();
        let taint = inherited(work.held.parts().map(|part| part.taint(data)));
        self.deliver(
            Delivery {
                recipe: work.recipe,
                batch: work.batch,
                destination: self.product_square()?,
                rot: self.oldest_part(work.held.parts()),
                fitted: self.craft_fits(
                    work.recipe,
                    work.held
                        .parts()
                        .map(|part| (part.kind.as_str(), part.alterations)),
                ),
                history: self.divide_parts(recipes, work.recipe, work.batch, &parts)?,
            },
            report,
        )?;
        self.taint_products(work.recipe, taint, report)
    }

    /// BN `inherit_flags` for the food that a craft makes. A recipe can
    /// remove a flag from its result again, not from byproducts.
    fn taint_products(
        &mut self,
        recipe: &Recipe,
        (poison, marks): (i32, Marks),
        report: &CraftReport,
    ) -> Result<()> {
        let mut main = marks;
        main.hidden_poison &= !recipe.delete_flags.contains("HIDDEN_POISON");
        main.hidden_hallu &= !recipe.delete_flags.contains("HIDDEN_HALLU");
        let products = report.produced.iter().map(|&id| (id, main));
        for (id, marks) in products.chain(report.byproducts.iter().map(|&id| (id, marks))) {
            self.taint_food(id, poison, marks)?;
        }
        Ok(())
    }

    /// Give the taint of its ingredients to a product. BN eats only food.
    pub(super) fn taint_food(&mut self, id: u64, poison: i32, marks: Marks) -> Result<()> {
        let kind = self.kind_anywhere(id).or_else(|| {
            self.items
                .batches()
                .find_map(|(_, b)| b.contents.filter(|s| s.id == id).map(|s| s.kind))
        });
        if kind.is_some_and(|kind| self.map.catalog().food_stats(kind).is_some()) {
            self.set_taint(id, poison, marks)?;
        }
        Ok(())
    }

    /// Take the work apart. Solid ingredients stay at its place, even in
    /// another zone, or land beside the survivor when that place has no room.
    /// Liquids are gone.
    pub(super) fn release_parts(&mut self, job: &CraftActivity, held: Unfinished) -> Result<()> {
        let site = self.drop_square(&job.zone, job.origin);
        let place = match site {
            Some(place) => place,
            None => self.product_square()?,
        };
        let mut ids = Vec::new();
        for part in held.groups.into_iter().flat_map(|g| g.parts) {
            if !self.is_liquid(&part.kind) {
                part.drop_part(self, place, &mut ids)?;
            }
        }
        if site.is_some() && job.zone != self.active_zone() {
            self.send_to_zone(&job.zone, ids);
        }
        Ok(())
    }

    fn drop_square(&self, zone: &str, origin: Point) -> Option<Point> {
        let map = self.zone_map(zone)?;
        std::iter::once(origin)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| origin.neighbor(d)),
            )
            .find(|&p| {
                map.at(p).is_some_and(|cell| {
                    map.supported(cell)
                        && !super::super::has_flag(cell, "NOITEM")
                        && !super::super::has_flag(cell, "SEALED")
                })
            })
    }

    pub(in crate::world) fn unfinished_craft(&self) -> Option<Unfinished> {
        self.items.unfinished.clone()
    }

    /// Accept only a job that this recipe can really be in.
    pub(in crate::world) fn restore_unfinished(
        &mut self,
        saved: Option<&Unfinished>,
    ) -> Result<()> {
        let job = self.current_craft().filter(|_| self.in_wave(2));
        ensure!(
            job.is_some() == saved.is_some(),
            "unexpected or missing ingredients of a craft"
        );
        let Some((job, held)) = job.zip(saved) else {
            return Ok(());
        };
        let recipes = self.map().catalog().recipe_catalog()?;
        let recipe = recipes.get(&job.recipe).context("missing saved recipe")?;
        let options = &recipe.requirements.components;
        let total = u64::from(job.total) * MOVE;
        ensure!(
            total > 0
                && held.carry < 100
                && held.progress(job) <= total
                && u64::from(held.steps) <= held.progress(job) * STEPS / total
                && held.failure.map_or(true, |at| at <= total)
                && held.groups.len() == options.len()
                && (options.is_empty() || held.parts().next().is_some())
                && (!held.owing
                    || self.in_wave(gates::ITEMS_FURNITURE_TOOLS)
                        && instalments::divisible(&recipe.requirements, job.batch))
                && held.tools.len()
                    == if held.owing {
                        recipe.requirements.tools.len()
                    } else {
                        0
                    }
                && held
                    .tools
                    .iter()
                    .zip(&recipe.requirements.tools)
                    .all(|(id, group)| group.iter().any(|tool| tool.id == *id)),
            "invalid progress of a craft"
        );
        let tools = &recipe.requirements.tools;
        ensure!(
            held.spent_tools.iter().all(|&i| {
                job.imported.is_some()
                    && tools
                        .get(i)
                        .is_some_and(|group| group.iter().any(|t| self.is_stack(&t.id)))
            }),
            "invalid paid tools of a craft"
        );
        self.check_parts(recipes, recipe, job.batch, held)?;
        ensure!(
            held.parts().all(|part| part.sound_media(self)),
            "invalid medium of an ingredient"
        );
        self.items.unfinished = Some(held.clone());
        Ok(())
    }

    /// The parts that a job of this recipe can hold. A start and a load use
    /// the same check, so a job that began can always be loaded again.
    fn check_parts(
        &self,
        recipes: &RecipeCatalog,
        recipe: &Recipe,
        batch: u16,
        held: &Unfinished,
    ) -> Result<()> {
        for (group, options) in held.groups.iter().zip(&recipe.requirements.components) {
            let choice = options.get(group.choice).context("unknown component")?;
            let needed = u64::from(choice.count.unsigned_abs()) * u64::from(batch);
            let count: u64 = group.parts.iter().map(|p| u64::from(p.count)).sum();
            ensure!(
                count <= needed
                    && group
                        .parts
                        .iter()
                        .all(|p| p.kind == choice.id && p.recoverable == choice.recoverable),
                "invalid ingredients of a craft"
            );
            if !group.parts.is_empty() {
                Part::validate_group(&group.parts, self, recipes, 0)?;
            }
        }
        Ok(())
    }
}

fn report(work: &Work<'_>, moves: u32) -> CraftReport {
    CraftReport {
        recipe: work.recipe.id.clone(),
        moves,
        produced: Vec::new(),
        byproducts: Vec::new(),
        consumption: work.spent.clone(),
        completed: false,
        outcome: None,
        recall: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Point, Wave};
    use serde_json::json;

    /// A craft that owes stops with `Tool` when its selected tool is no
    /// longer in reach as a twentieth ends. The survivor is moved by hand,
    /// as nothing else takes a tool away within one request.
    #[test]
    fn a_tool_that_is_gone_stops_the_payment() {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
            {"type":"furniture","id":"f_bench","name":"bench","symbol":"G",
                "move_cost_mod":0,"required_str":5,"crafting_pseudo_item":"fake_heat"},
            {"type":"TOOL","id":"fake_heat","name":"heat","flags":[],
                "ammo":["charcoal"]},
            {"type":"ammunition_type","id":"charcoal","name":"charcoal",
                "default":"charcoal"},
            {"type":"AMMO","id":"charcoal","name":"charcoal","ammo_type":"charcoal",
                "stack_size":10,"count":30},
            {"type":"GENERIC","id":"plank","name":"plank"},
            {"type":"GENERIC","id":"box","name":"box"},
            {"type":"recipe","result":"box","time":"1 m",
                "tools":[[["fake_heat",40]]],"components":[[["plank",1]]]}
        ]);
        let dir = std::env::temp_dir().join(format!("crt-owing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("owing.json");
        std::fs::write(&file, rows.to_string()).unwrap();
        let data = Box::leak(Box::new(Catalog::load_for_mission(&dir).unwrap()));
        data.recipe_catalog().unwrap();
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".G......"],"fill_ter":"t_floor","furniture":{"G":"f_bench"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
        w.place_item_by_id(Point { x: 1, y: 0 }, "plank", 1)
            .unwrap();
        w.place_single_by_id(Point { x: 1, y: 0 }, "charcoal")
            .unwrap();
        let recipes = data.recipe_catalog().unwrap();
        let recipe = recipes.get("box").unwrap();
        let work = w.open_work(recipes, &recipe.id, 1).unwrap();
        assert!(work.held.owing);
        w.player = Point { x: 7, y: 0 };
        let mut report = CraftReport {
            recipe: recipe.id.clone(),
            byproducts: Vec::new(),
            moves: 0,
            produced: Vec::new(),
            consumption: Consumption::default(),
            completed: false,
            outcome: None,
            recall: None,
        };
        let mut outcome = CraftOutcome::default();
        assert!(!w
            .pay_steps(recipes, &work, 1, &mut report, &mut outcome)
            .unwrap());
        assert_eq!(outcome.stop, Some(CraftStop::Tool));
    }
}
