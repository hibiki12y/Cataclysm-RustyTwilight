//! Commit a checked allocation by physical id. The same planner supports
//! construction, recipe previews and actual fabrication.
mod cooker;
mod fixtures;
mod freshness;
mod history;
mod imported;
mod outcome;
mod own_state;
pub(super) mod salvage;
mod speed;
mod workshop;
pub use cooker::{CookerChoice, CookerNote, CookerState, CookerVision};
pub(in crate::world) use fixtures::Reach;
pub(super) use history::History;
pub use imported::{ResumeDenial, UnfinishedItem};
pub(in crate::world) use outcome::Unfinished;
pub(in crate::world) use service::BookChapters;
pub(in crate::world) use workshop::ItemProgress;
pub(super) use workshop::Workshop;
pub use workshop::{Breakage, BrokenPart, PartFate};
mod planner;
mod service;

use super::{Item, LiquidStack, World};
use crate::{
    crafting::{Consumption, CraftActivity, CraftReport, Recipe, RecipeCatalog, Requirements},
    fingerprint::Fingerprint,
    Direction, Point,
};
use anyhow::{ensure, Context, Result};

/// Where a finished batch goes and what it inherits from its ingredients.
struct Delivery<'r> {
    recipe: &'r Recipe,
    batch: u16,
    destination: Point,
    rot: freshness::Rot,
    fitted: bool,
    history: Option<Vec<History>>,
}

impl World<'_> {
    /// Consume ingredients and charges without advancing time or creating
    /// products. Other activities, such as construction, supply their own cost.
    pub fn consume_requirements(
        &mut self,
        recipes: &RecipeCatalog,
        requirements: &Requirements,
        batch: u16,
    ) -> Result<Consumption> {
        let usage = self.check_requirements(recipes, requirements, batch)?;
        self.apply_consumption(&usage);
        Ok(usage)
    }

    pub(in crate::world) fn consume_material(&mut self, id: u64, count: u16) {
        let kind = self.instance(id).expect("reserved item").kind;
        let remaining = self.pack_charges(id).unwrap_or(1) - count;
        self.items.isolate(id);
        if kind == Item::Bandage {
            for _ in 0..count {
                self.items.consume_one(id);
            }
        } else if remaining == 0 {
            self.items.consume_one(id);
        } else {
            self.items.portions.insert(id, remaining);
        }
    }

    pub(in crate::world) fn apply_consumption(&mut self, usage: &Consumption) {
        self.apply_fixtures(usage);
        if usage.implant_j > 0 {
            self.change_implant_power(-(usage.implant_j as i64));
        }
        let mut undressed = false;
        for spent in &usage.components {
            if let Some(container) = spent.holder {
                if self.is_nested(container) {
                    self.remove_nested_liquid(container, spent.count as u16);
                } else {
                    self.remove_liquid_portions(container, spent.count as u16);
                }
                continue;
            }
            if self.is_nested(spent.id) {
                self.consume_nested_material(spent.id, spent.count as u16);
                continue;
            }
            if self.items.worn.ids().any(|worn| worn == spent.id) {
                self.items.worn.remove(spent.id);
                undressed = true;
            }
            self.spend_carried(spent.id, spent.count as u16);
        }
        if undressed {
            self.let_tumble();
        }
        for spent in &usage.tools {
            if self.is_nested(spent.id) {
                let paid = self.drain_nested_tool(spent.id, spent.count);
                debug_assert!(paid, "reserved cell or nested tool");
                continue;
            }
            let current = self
                .tool_charges(spent.id)
                .or_else(|| self.battery(spent.id).map(|b| b.charges))
                .expect("reserved tool");
            self.items.isolate(spent.id).stored_charges = Some(current - spent.count);
        }
    }

    /// Check all ingredients, space for liquids and the output limits without
    /// advancing the clock, mutating the world or drawing from the combat RNG.
    pub fn craft_preview(
        &self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
    ) -> Result<CraftReport> {
        if self.in_wave(2) {
            return self.clone().preview_work(recipes, id, batch);
        }
        self.clone().fabricate(recipes, id, batch, None)
    }

    /// Failed validation is free. From wave 2 a job takes its inputs when it
    /// starts. Before that, interruptible jobs spend them on completion and
    /// still older campaigns before the final work interval.
    pub fn craft(&mut self, recipes: &RecipeCatalog, id: &str, batch: u16) -> Result<CraftReport> {
        self.craft_for(recipes, id, batch, u32::MAX)
    }

    fn craft_rate(&self) -> u32 {
        self.world_options().crafting_speed(self.trait_craft_rate())
    }

    fn trait_craft_rate(&self) -> u32 {
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            let rate: f32 = self
                .rpg_mutations()
                .filter_map(|m| m.perks.crafting_speed_modifier)
                .product();
            return ((rate * 100.).round() as u32).max(1);
        }
        100
    }

    pub fn craft_time(&self, base: u32) -> u32 {
        (u64::from(base) * 100)
            .div_ceil(u64::from(self.craft_rate()))
            .min(u64::from(u32::MAX)) as u32
    }

    pub fn craft_remaining(&self, job: &CraftActivity) -> u32 {
        self.craft_time_left(job)
            .unwrap_or_else(|| job.remaining_at(self.craft_rate()))
    }

    pub(super) fn valid_craft_work(&self, job: &CraftActivity) -> bool {
        if self.in_wave(2) {
            let done = (i64::from(job.worked) * 100).checked_add(job.adjustment);
            return (job.worked > 0 || job.imported.is_some())
                && done.is_some_and(|n| (0..=i64::from(job.total) * 100).contains(&n));
        }
        if job.worked == 0 || job.remaining() == 0 {
            return false;
        }
        if job.adjustment == 0 {
            return true;
        }
        // An interrupted job can outlive the original class and even a
        // purified mutation. Bound past rates by the loaded rules.
        #[cfg(feature = "lua")]
        if self.rpg_traits_enabled() {
            let (low, high) = self
                .map
                .catalog()
                .mutations()
                .filter(|m| !m.debug || self.has_mutation(&m.id))
                .filter_map(|m| m.perks.crafting_speed_modifier)
                .fold((100_f32, 100_f32), |(lo, hi), rate| {
                    (lo * rate.min(1.), hi * rate.max(1.))
                });
            let delta = |n: f32| {
                (i64::from((n.round() as u32).max(1)) - 100).saturating_mul(i64::from(job.worked))
            };
            return (delta(low)..=delta(high)).contains(&job.adjustment);
        }
        false
    }

    pub fn current_craft(&self) -> Option<&CraftActivity> {
        self.items.craft.as_ref()
    }

    /// A job can be parked while visiting another zone. It must still name
    /// a real workplace and exactly the rules used when work began.
    pub fn validate_craft(&self, recipes: &RecipeCatalog) -> Result<()> {
        if let Some(job) = self.current_craft() {
            let recipe = recipes.get(&job.recipe).context("missing saved recipe")?;
            ensure!(
                self.zone_map(&job.zone)
                    .and_then(|map| map.at(job.origin))
                    .is_some()
                    && recipe.batch_time(job.batch)? == job.total
                    && self.job_rules(recipe)? == job.rules,
                "invalid saved work site or recipe rules"
            );
            recipe.output(self.map.catalog(), job.batch)?;
        }
        Ok(())
    }

    /// Discard partial progress. Before wave 2 no inputs were spent yet.
    /// From wave 2 the solid ingredients come back out of the work. Without
    /// room for all of them the request fails and the work stays as it is.
    pub fn cancel_craft(&mut self) -> Result<Option<CraftActivity>> {
        let mut next = self.clone();
        let Some(job) = next.items.craft.take() else {
            return Ok(None);
        };
        if let Some(held) = next.items.unfinished.take() {
            next.release_parts(&job, held)?;
        }
        *self = next;
        Ok(Some(job))
    }

    /// Work for at most budget moves. On a partial step, leave the original
    /// materials in place and report only the time that actually passed.
    pub fn craft_for(
        &mut self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
        budget: u32,
    ) -> Result<CraftReport> {
        ensure!(budget > 0, "empty crafting interval");
        let mut next = self.clone();
        let result = if self.in_wave(2) {
            next.work_for(recipes, id, batch, budget)?
        } else {
            next.fabricate(recipes, id, batch, Some(budget))?
        };
        *self = next;
        Ok(result)
    }

    fn fabricate(
        &mut self,
        recipes: &RecipeCatalog,
        id: &str,
        batch: u16,
        budget: Option<u32>,
    ) -> Result<CraftReport> {
        let recipe = recipes
            .get(id)
            .with_context(|| format!("unknown recipe {id}"))?;
        let mut job = self.open_job(recipe, batch)?;
        let rate = self.craft_rate();
        let moves = job.remaining_at(rate);
        let interruptible = self.mobility_enabled();
        if let Some(step) =
            budget.filter(|&n| n < moves || interruptible || self.ingredient_age_enabled())
        {
            self.craft_availability(recipes, id, batch)?;
            let before = self.elapsed_moves;
            if interruptible {
                self.advance_tending_activity(step.min(moves))?;
            } else {
                self.advance_fed_time(step.min(moves))?;
            }
            let elapsed = (self.elapsed_moves - before) as u32;
            job.worked = job
                .worked
                .checked_add(elapsed)
                .context("craft time overflow")?;
            job.adjustment = job
                .adjustment
                .checked_add((i64::from(rate) - 100) * i64::from(elapsed))
                .context("craft progress overflow")?;
            if job.remaining() == 0 && self.hp > 0 {
                let mut report = self.fabricate(recipes, id, batch, None)?;
                report.moves = elapsed;
                self.items.craft = None;
                return Ok(report);
            }
            self.items.craft = (self.hp > 0 && job.worked > 0).then_some(job);
            return Ok(CraftReport {
                recipe: id.to_owned(),
                moves: elapsed,
                produced: Vec::new(),
                byproducts: Vec::new(),
                consumption: Consumption::default(),
                completed: false,
                outcome: None,
                recall: None,
            });
        }
        let destination = self.product_square()?;
        let consumption = self.check_requirements(recipes, &recipe.requirements, batch)?;
        let history = self.component_history(recipes, recipe, batch, &consumption)?;
        let rot = self.oldest_ingredient(&consumption);
        let fitted = self.craft_fits(
            recipe,
            consumption.components.iter().map(|used| {
                let altered = self.items.alterations.get(&used.id).copied();
                (used.kind.as_str(), altered)
            }),
        );
        self.apply_consumption(&consumption);
        let mut report = CraftReport {
            recipe: id.to_owned(),
            moves,
            produced: vec![],
            byproducts: vec![],
            consumption,
            completed: false,
            outcome: None,
            recall: None,
        };
        if budget.is_some() {
            self.items.craft = None;
            let start = self.elapsed_moves;
            self.advance_fed_time(moves)?;
            report.moves = (self.elapsed_moves - start) as u32;
            if self.hp == 0 || report.moves != moves {
                return Ok(report);
            }
        }
        let goods = Delivery {
            recipe,
            batch,
            destination,
            rot,
            fitted,
            history,
        };
        self.deliver(goods, &mut report)?;
        Ok(report)
    }

    /// The recipe and, from wave 2 on, the data that decides how fast and how
    /// well the work goes. A job cannot go on with other rules.
    fn job_rules(&self, recipe: &Recipe) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(recipe)?;
        if self.in_wave(2) {
            let data = self.map.catalog();
            data.check_mutation_traits()?;
            hash.record(data.benches())?;
            if self.in_wave(crate::gates::ITEMS_FURNITURE_TOOLS) {
                hash.record(data.furniture_tools())?;
            }
            for m in data.mutations() {
                let (speed, dice) = (
                    m.traits.values.crafting_speed_modifier,
                    &m.traits.craft_skill_bonus,
                );
                if speed != 1. || !dice.is_empty() {
                    hash.record(&(&m.id, speed, dice))?;
                }
            }
        }
        Ok(hash.finish())
    }

    /// The job at hand, or a new one at this place. It must still be the same
    /// recipe, batch and square.
    fn open_job(&self, recipe: &Recipe, batch: u16) -> Result<CraftActivity> {
        recipe.output(self.map.catalog(), batch)?;
        let total = recipe.batch_time(batch)?;
        let rules = self.job_rules(recipe)?;
        let Some(job) = self.current_craft() else {
            return Ok(CraftActivity {
                recipe: recipe.id.clone(),
                batch,
                worked: 0,
                adjustment: 0,
                total,
                origin: self.player,
                zone: self.active_zone().to_owned(),
                started: self.elapsed_moves,
                rules,
                imported: None,
            });
        };
        ensure!(
            job.recipe == recipe.id
                && job.batch == batch
                && job.total == total
                && job.rules == rules,
            "crafting job changed"
        );
        ensure!(
            job.origin == self.player && job.zone == self.active_zone(),
            "return to the crafting site"
        );
        Ok(job.clone())
    }

    fn product_square(&self) -> Result<Point> {
        std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .find(|&p| self.can_drop_at(p))
            .context("no place for products")
    }

    /// Create the products and byproducts of a finished batch.
    fn deliver(&mut self, goods: Delivery<'_>, report: &mut CraftReport) -> Result<()> {
        let Delivery {
            recipe,
            batch,
            destination,
            rot,
            fitted,
            history,
        } = goods;
        let total = recipe.output(self.map.catalog(), batch)?;
        let container = if recipe.contained {
            Some(
                recipe
                    .container
                    .as_deref()
                    .or_else(|| {
                        self.map
                            .catalog()
                            .item_definition(&recipe.result)?
                            .default_container
                            .as_deref()
                    })
                    .context("missing recipe packaging")?
                    .to_owned(),
            )
        } else {
            None
        };
        // Each contained craft has its own package, even when several
        // products could fit in the first container of the batch.
        let packages = if container.is_some() {
            u32::from(batch)
        } else {
            1
        };
        let result_age = rot.age_for(self.map().catalog(), &recipe.result);
        for _ in 0..packages {
            self.make_aged_product(
                &recipe.result,
                total / packages,
                destination,
                container.as_deref(),
                result_age,
                &mut report.produced,
            )?;
        }
        if let Some(history) = history {
            ensure!(
                history.len() == report.produced.len(),
                "unexpected reversible product count"
            );
            for (&id, entry) in report.produced.iter().zip(history) {
                self.items.isolate(id);
                self.items.provenance.insert(id, entry);
            }
        }
        if self.in_wave(crate::world::gates::LUA_CORE_EVENTS_COOKING) {
            for &id in &report.produced {
                self.apply_cooking_taste_bonus(id);
            }
        }
        for (id, &n) in &recipe.byproducts {
            let def = self
                .map
                .catalog()
                .item_definition(id)
                .with_context(|| format!("unknown byproduct {id}"))?;
            let n = n
                .checked_mul(u32::from(batch))
                .and_then(|n| n.checked_mul(u32::from(def.default_charges.max(1))))
                .context("byproduct overflow")?;
            let age = rot.age_for(self.map().catalog(), id);
            self.make_aged_product(id, n, destination, None, age, &mut report.byproducts)?;
        }
        if fitted {
            self.fit_products(&report.produced);
            self.fit_products(&report.byproducts);
        }
        if self.in_wave(crate::world::gates::ITEMS_RECIPE_LEARNING) {
            if container.is_none() {
                self.stow_products(&report.produced);
            }
            self.stow_products(&report.byproducts);
        }
        report.completed = true;
        #[cfg(feature = "lua")]
        {
            let item_name = self
                .map
                .catalog()
                .item_definition(&recipe.result)
                .map_or(recipe.result.as_str(), |def| def.name.as_str())
                .to_owned();
            let hot_result = recipe.flags.contains("HOT_RESULT");
            self.lua_on_craft_result(
                &recipe.result,
                &item_name,
                &recipe.id,
                batch,
                hot_result,
                false,
            );
        }
        Ok(())
    }

    /// Stow newly crafted or purchased solids without a pickup action.
    /// Keep each pack that exceeds weight or volume on its original square.
    pub(in crate::world) fn stow_products(&mut self, ids: &[u64]) {
        if self.survivor.is_none() {
            return;
        }
        for &id in ids {
            let Some(item) = self.instance(id).filter(|it| it.position.is_some()) else {
                continue;
            };
            if self.item_definition(item.kind).is_some_and(|d| d.liquid) {
                continue;
            }
            let (weight, volume) = self.dimensions(item);
            if self.load().can_store(weight, volume, false) {
                self.collect(item);
            }
        }
    }

    /// BN `npc_trading::transfer_items` hands goods over with `i_add`, whatever
    /// they weigh.
    pub(in crate::world) fn receive_goods(&mut self, ids: &[u64]) {
        for &id in ids {
            let on_floor = self.instance(id).filter(|it| it.position.is_some());
            if let Some(item) = on_floor.filter(|it| !self.needs_container(it.kind)) {
                self.collect(item);
            }
        }
        self.let_tumble();
    }

    /// BN `drop_invalid_inventory`: while the pack is too full, random loose
    /// things fall, the large ones more often.
    pub(in crate::world) fn let_tumble(&mut self) {
        if !self.limited_inventory() || !self.can_drop_at(self.player) {
            return;
        }
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rolls = crate::world::suffer::stream(seed, "tumble", self.elapsed_moves);
        let mut fell = false;
        loop {
            let load = self.load();
            if load.volume_ml <= load.storage_ml {
                break;
            }
            let loose: Vec<_> = self
                .instances()
                .filter(|it| !it.equipped && self.drop_cost(it.id, it.count).is_ok())
                .map(|it| (it.id, self.dimensions(it).1))
                .collect();
            let total: u64 = loose.iter().map(|&(_, ml)| ml).sum();
            if total == 0 {
                break;
            }
            let mut left = rolls.below(total);
            let next = loose.into_iter().find(|&(_, ml)| {
                let here = left < ml;
                left = left.saturating_sub(ml);
                here
            });
            let (id, _) = next.expect("a roll below the total");
            let item = self.instance(id).expect("loose item");
            self.items.isolate(id);
            self.items.move_batch_to(id, Some(self.player));
            let quantities = self.items.quantities.get_mut(&item.kind);
            quantities.expect("loose item").carried -= u32::from(item.count);
            fell = true;
        }
        if fell {
            self.tell_news(crate::WorldNews::Tumbled);
        }
    }

    pub(in crate::world) fn make_product(
        &mut self,
        name: &str,
        amount: u32,
        pos: Point,
        container: Option<&str>,
        out: &mut Vec<u64>,
    ) -> Result<()> {
        self.make_aged_product(name, amount, pos, container, 0, out)
    }

    pub(in crate::world) fn make_aged_product(
        &mut self,
        name: &str,
        amount: u32,
        pos: Point,
        container: Option<&str>,
        age_seconds: impl Into<i128>,
        out: &mut Vec<u64>,
    ) -> Result<()> {
        let data = self.map.catalog();
        let kind = data
            .item_kind(name)
            .with_context(|| format!("unknown item {name}"))?;
        let def = data.definition_for_item(kind).context("missing product")?;
        ensure!(
            !self.needs_container(kind),
            "product needs a supported container"
        );
        let mut left = u16::try_from(amount).context("product quantity overflow")?;
        ensure!(left > 0, "empty product");
        let age = age_seconds.into() * i128::from(crate::MOVES_PER_TURN);
        if def.liquid {
            if let Some(name) = container {
                let vessel = data.item_kind(name).context("unknown recipe container")?;
                while left > 0 {
                    let id = self.insert_items(vessel, 1, Some(pos))?;
                    let n = left.min(self.remaining_charges(id, kind));
                    ensure!(n > 0, "incompatible recipe container");
                    out.push(self.place_liquid(id, kind, n)?);
                    if self.ingredient_age_enabled() {
                        let host = self.items.batch(id).unwrap().1;
                        let clock = if host.preserved(self) {
                            0
                        } else {
                            self.elapsed_moves
                        };
                        self.items.isolate(id).born_at = i128::from(clock) - age;
                    }
                    left -= n;
                }
                return Ok(());
            }
            return self.fill_product(kind, left, age, out);
        }
        if let Some(name) = container {
            let vessel = data.item_kind(name).context("unknown recipe container")?;
            self.insert_items(vessel, 1, Some(pos))?;
        }
        // A tray or starter begins waiting when the craft finishes. Its
        // ingredients' rot and the time spent crafting do not count.
        let finished = self
            .tracks_transform_age(kind)
            .then_some(i128::from(self.elapsed_moves));
        let date = |batch: &mut super::Batch| {
            batch.born_at = finished.unwrap_or(batch.born_at - age);
        };
        if kind == Item::Bandage || !def.count_by_charges {
            let first = self.insert_items(kind, left, Some(pos))?;
            date(self.items.batches.get_mut(&first).unwrap());
            // Factory gun modifications have their own IDs after the product.
            let copies = if kind == Item::Bandage { 1 } else { left };
            out.extend(first..=first + (u64::from(copies) - 1));
        } else {
            while left > 0 {
                let id = self.insert_items(kind, 1, Some(pos))?;
                date(self.items.batches.get_mut(&id).unwrap());
                let n = left.min(def.default_charges);
                if n != def.default_charges {
                    self.items.portions.insert(id, n);
                }
                out.push(id);
                left -= n;
            }
        }
        Ok(())
    }

    fn carried_product_room(
        &self,
        vessel: crate::ItemInstance,
        kind: Item,
        limit: u16,
        before: crate::Load,
    ) -> u16 {
        if limit == 0 || vessel.position.is_some() || !self.limited_inventory() {
            return limit;
        }
        let cur_load = self.load();
        let current = self.contents(vessel.id).map_or(0, |s| s.charges);
        let (cur_w, cur_v) = self.dimensions(vessel);
        let fits = |n| {
            let prospective = LiquidStack {
                id: 0,
                kind,
                charges: current + n,
                poison: 0,
                marks: Default::default(),
            };
            let (new_w, new_v) =
                self.physical_dimensions(vessel.id, vessel.kind, vessel.count, Some(prospective));
            let after_w = cur_load
                .weight_mg
                .saturating_sub(cur_w)
                .saturating_add(new_w);
            let after_v = if vessel.equipped {
                cur_load.volume_ml
            } else {
                cur_load
                    .volume_ml
                    .saturating_sub(cur_v)
                    .saturating_add(new_v)
            };
            (after_w <= before.weight_mg
                || self.in_wave(crate::gates::ITEMS_UNWEIGHED)
                || before.can_lift(after_w - before.weight_mg, self.dangerous_pickups))
                && after_v <= before.volume_ml.max(cur_load.storage_ml)
        };
        if fits(limit) {
            return limit;
        }
        let (mut low, mut high) = (0u16, limit);
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if fits(mid) {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low
    }

    pub(super) fn fill_product(
        &mut self,
        kind: Item,
        mut left: u16,
        age: i128,
        out: &mut Vec<u64>,
    ) -> Result<()> {
        let before = self.load();
        let prefer_carried = self.in_wave(crate::world::gates::ITEMS_RECIPE_LEARNING);
        let mut candidates: Vec<_> = self
            .instances()
            .filter(|it| {
                self.usable_here(it.id, it.position) && self.remaining_charges(it.id, kind) > 0
            })
            .collect();
        if prefer_carried {
            candidates
                .sort_by_key(|it| (self.contents(it.id).is_none(), it.position.is_some(), it.id));
        } else {
            candidates
                .sort_by_key(|it| (it.position.is_none(), self.contents(it.id).is_none(), it.id));
        }
        for vessel in candidates {
            let id = vessel.id;
            let room = left.min(self.remaining_charges(id, kind));
            let n = if prefer_carried {
                self.carried_product_room(vessel, kind, room, before)
            } else {
                room
            };
            if n == 0 {
                continue;
            }
            out.push(self.add_aged_liquid(id, kind, n, age)?);
            left -= n;
            if left == 0 {
                break;
            }
        }
        ensure!(left == 0, "not enough liquid storage");
        self.validate_liquid_load(before)
    }

    /// Reuse the same stack identity and age calculation for cooking and
    /// collection from a fixed source. Callers check capacity first.
    pub(in crate::world) fn add_liquid(&mut self, id: u64, kind: Item, n: u16) -> Result<u64> {
        self.add_aged_liquid(id, kind, n, 0)
    }

    pub(in crate::world) fn add_aged_liquid(
        &mut self,
        id: u64,
        kind: Item,
        n: u16,
        age: i128,
    ) -> Result<u64> {
        ensure!(
            n > 0 && n <= self.remaining_charges(id, kind),
            "invalid liquid quantity"
        );
        let old = self.contents(id);
        let liquid = match old {
            Some(mut existing) => {
                existing.charges += n;
                existing
            }
            None => {
                self.items.last_id = self
                    .items
                    .last_id
                    .checked_add(1)
                    .context("item ids exhausted")?;
                LiquidStack {
                    id: self.items.last_id,
                    kind,
                    charges: n,
                    poison: 0,
                    marks: Default::default(),
                }
            }
        };
        let host = self.items.isolate(id);
        if self.needs.is_some() {
            host.mix_age(i128::from(self.elapsed_moves) - age, 0, n, liquid.charges);
        }
        host.contents = Some(liquid);
        Ok(liquid.id)
    }

    pub(in crate::world) fn validate_liquid_load(&self, before: crate::Load) -> Result<()> {
        if self.limited_inventory() {
            let after = self.load();
            ensure!(
                (after.weight_mg <= before.weight_mg
                    || self.in_wave(crate::gates::ITEMS_UNWEIGHED)
                    || before.can_lift(after.weight_mg - before.weight_mg, self.dangerous_pickups))
                    && after.volume_ml <= before.volume_ml.max(after.storage_ml),
                "cannot carry liquid product"
            );
        }
        ensure!(
            !self.hands_restricted()
                || !self
                    .weapon_instance()
                    .is_some_and(|id| self.is_two_handed(id)),
            "liquid product requires two hands"
        );
        Ok(())
    }
}
