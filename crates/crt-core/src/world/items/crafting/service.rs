//! Paid work on a selected physical copy. Work on a clone until every
//! required tool, charge, ingredient and destination has been validated.
use super::World;
use crate::{
    character::{MoraleGain, MoraleSubject},
    crafting::{Chapter, Consumption, ItemWork, RecipeCatalog, Requirements, Usage, WorkReport},
    Direction, MOVES_PER_TURN,
};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Per-item completed chapter count (`src/item.cpp:8113-8127`), persisted only
/// when at least one chaptered book has been read in Wave `BOOK_CHAPTERS`.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct BookChapters {
    read: BTreeMap<u64, u32>,
}

impl crate::world::features::subsystem::Subsystem for BookChapters {
    fn wave() -> u16 {
        crate::world::gates::BOOK_CHAPTERS
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.read.is_empty(), "empty book chapter state");
        for (&id, &count) in &self.read {
            ensure!(
                (1..=world.items.last_id).contains(&id) && count > 0,
                "invalid read chapter record"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub fn item_work(
        &mut self,
        recipes: &RecipeCatalog,
        item: u64,
        action: ItemWork,
    ) -> Result<WorkReport> {
        self.item_work_for(recipes, item, action, u32::MAX, &Default::default())
    }

    /// A continuation rechecks the actual tool, material and physical copy.
    pub fn item_work_for(
        &mut self,
        recipes: &RecipeCatalog,
        item: u64,
        action: ItemWork,
        budget: u32,
        known: &std::collections::BTreeSet<String>,
    ) -> Result<WorkReport> {
        ensure!(
            self.hp > 0 && budget > 0,
            "work requires a living survivor and positive time"
        );
        // The workshop is bound to the recipes that this game began with.
        let recipes = recipes.of_wave(self.wave);
        let it = self.instance(item).context("missing work item")?;
        ensure!(
            !self.holds_animal(item),
            "release the cat before working on its cage"
        );
        ensure!(
            it.position.map_or(true, |p| self.can_access_items(p)),
            "work item is out of reach"
        );
        let mut result = WorkReport {
            action,
            item,
            kind: self.item_id(it.kind).to_owned(),
            moves: 0,
            produced: Vec::new(),
            consumption: Consumption::default(),
            completed: false,
            skill: None,
            practice: 0,
            learned: Default::default(),
            repair: None,
            recovery: None,
            remaining: None,
            lesson: None,
            gun_repair: None,
        };
        // BN asks before somebody else's thing is taken apart.
        let owner = (result.action == ItemWork::Dismantle && it.position.is_some())
            .then(|| self.foreign_item(item).map(str::to_owned))
            .flatten();
        ensure!(
            owner.is_none() || self.theft_allowed(),
            "that is not yours to take apart"
        );
        let mut next = self.clone();
        next.forget_consent();
        if let Some(owner) = &owner {
            next.witness_theft(owner);
        }
        match result.action {
            // A kit repairs or accurizes a firearm at once, as in BN.
            ItemWork::Repair if next.gun_upkeep() && next.firearm(item) => {
                next.repair_gun(&mut result)?
            }
            ItemWork::Dismantle | ItemWork::Repair | ItemWork::Maintain(_)
                if next.items.workshop.is_some() =>
            {
                next.work_interval(recipes, &mut result, budget, known)?
            }
            ItemWork::Study
                if next.items.workshop.is_some()
                    && next.in_wave(crate::world::gates::B_ACTIVITY_WORK) =>
            {
                next.work_interval(recipes, &mut result, budget, known)?
            }
            ItemWork::Dismantle => next.dismantle(recipes, &mut result)?,
            ItemWork::Maintain(_) => bail!("gun maintenance is unavailable"),
            ItemWork::Study => next.study(recipes, &mut result, known)?,
            ItemWork::Repair => next.repair(recipes, &mut result)?,
        }
        result.moves = u32::try_from(next.elapsed_moves - self.elapsed_moves)?;
        *self = next;
        Ok(result)
    }

    /// The time of one chapter for this reader, before any interruption.
    pub fn chapter_moves(&self, book: &Chapter) -> Option<u32> {
        self.reading_time(book).ok()
    }

    /// The joy of reading a book of this kind, `get_book_fun_for`. Older games
    /// read without any.
    pub fn book_fun(&self, recipes: &RecipeCatalog, kind: &str) -> i32 {
        let data = self.map.catalog();
        let book = recipes.chapter(kind).zip(data.item_definition(kind));
        let Some((book, def)) = book.filter(|_| self.in_wave(crate::world::gates::BOOK_FUN)) else {
            return 0;
        };
        let about = |flag: &str| def.flags.contains(flag);
        // The traits that have the flags SPIRITUAL, CANNIBAL and PSYCHOPATH.
        let spiritual = self.knows_trait("SPIRITUAL") && about("INSPIRATIONAL");
        let eager = |ids: &[&str]| ids.iter().any(|id| self.knows_trait(id));
        let boosted = spiritual
            || about("BOOK_CANNIBAL") && eager(&["CANNIBAL", "PSYCHOPATH", "SAPIOVORE", "KILLER"])
            || about("MORBID") && eager(&["PSYCHOPATH", "KILLER"]);
        let fun = if boosted { book.fun.abs() } else { book.fun };
        fun + 2 * i32::from(spiritual) + i32::from(self.knows_trait("LOVES_BOOKS"))
    }

    /// Remaining unread chapters of `item` (`src/item.cpp:8113-8117`).
    pub fn remaining_chapters(&self, item: u64, book: &Chapter) -> u32 {
        let done = self
            .features
            .book_chapters
            .as_deref()
            .and_then(|s| s.read.get(&item))
            .copied()
            .unwrap_or(0);
        book.chapters.saturating_sub(done)
    }

    /// `get_book_fun_for` for a specific book copy, halving `fun` when > 1 and
    /// all `chapters` have been read (`src/character_functions.cpp:223-225`).
    pub fn book_fun_for(&self, recipes: &RecipeCatalog, item: u64, kind: &str) -> i32 {
        let fun = self.book_fun(recipes, kind);
        if fun > 1 && self.in_wave(crate::world::gates::BOOK_CHAPTERS) {
            if let Some(book) = recipes.chapter(kind) {
                if book.chapters > 0 && self.remaining_chapters(item, book) == 0 {
                    return fun / 2;
                }
            }
        }
        fun
    }

    fn mark_chapter_read(&mut self, recipes: &RecipeCatalog, item: u64, kind: &str) {
        if !self.in_wave(crate::world::gates::BOOK_CHAPTERS) {
            return;
        }
        let Some(total) = recipes.chapter(kind).map(|b| b.chapters).filter(|&n| n > 0) else {
            return;
        };
        let state = self
            .features
            .book_chapters
            .get_or_insert_with(Default::default);
        let entry = state.read.entry(item).or_insert(0);
        if *entry < total {
            *entry += 1;
        }
    }

    /// The mood of a chapter. `avatar::read` keeps what is left of earlier
    /// chapters for the `opened` moves of this one, and `avatar::do_read` adds
    /// to it at the end, up to three times as much.
    pub(super) fn enjoy_book(
        &mut self,
        recipes: &RecipeCatalog,
        item: u64,
        kind: &str,
        opened: Option<u32>,
    ) -> Result<()> {
        let fun = self.book_fun_for(recipes, item, kind);
        if fun == 0 || self.elapsed_moves == 0 {
            if opened.is_none() && self.elapsed_moves != 0 {
                self.mark_chapter_read(recipes, item, kind);
            }
            return Ok(());
        }
        let (bonus, fades) = match opened {
            Some(moves) => (0, i32::try_from(moves / 1000)?),
            None => (fun * 5, 30 * 60),
        };
        self.add_morale(&MoraleGain {
            kind: "morale_book",
            subject: MoraleSubject::Item(kind.to_owned()),
            bonus,
            max: fun * 15,
            lasts: fades + 30 * 60,
            fades,
            capped: opened.is_none(),
        })?;
        if opened.is_none() {
            self.mark_chapter_read(recipes, item, kind);
        }
        Ok(())
    }

    /// The first tool that is missing to take an item of this kind apart. The
    /// result has one group of alternatives, as a tool or as a quality.
    pub fn dismantling_lack(&self, recipes: &RecipeCatalog, kind: &str) -> Option<Requirements> {
        let needs = recipes.disassembly(kind)?.requirements.reverse_tools();
        let quality = |group| Requirements {
            qualities: vec![group],
            ..Default::default()
        };
        let tool = |group| Requirements {
            tools: vec![group],
            ..Default::default()
        };
        needs
            .qualities
            .into_iter()
            .map(quality)
            .chain(needs.tools.into_iter().map(tool))
            .find(|need| self.check_requirements(recipes, need, 1).is_err())
    }

    pub(super) fn reading_time(&self, book: &Chapter) -> Result<u32> {
        let student = self.training().context("reading requires a character")?;
        let deficit = if self.no_reading_complexity_penalty() {
            0
        } else {
            book.intelligence.saturating_sub(student.stats.intelligence)
        };
        if self.reads_at_own_pace() || self.memory_coprocessor().is_some() {
            Ok(u32::try_from(
                (u64::from(book.moves) * u64::from(self.lit_reading_minute(book.intelligence)))
                    .div_ceil(6000),
            )?)
        } else {
            book.moves
                .checked_add((book.moves / 10) * u32::from(deficit.min(10)))
                .context("reading time overflow")
        }
    }

    pub(super) fn learn(
        &mut self,
        book: &Chapter,
        recipes: &RecipeCatalog,
        report: &mut WorkReport,
        known: &std::collections::BTreeSet<String>,
    ) {
        // BN memorizes a chapter's recipes before the practice of it.
        let learning = self.recipe_learning();
        if learning {
            report.learned = self.chapter_recipes(recipes, &report.kind, book.required, known);
        }
        if let Some(skill) = &book.skill {
            report.skill = Some(skill.clone());
            if book.max_level > 0 {
                let base = (book.moves / (MOVES_PER_TURN * 15)).clamp(5, 200);
                // BN adds two points of chapter XP before adjusting for focus.
                let extra = if self.memory_coprocessor().is_some() {
                    2
                } else {
                    0
                };
                report.practice = self.practice(skill, base + extra, book.max_level - 1);
            }
        }
        for recipe in recipes.recipes.values().filter(|_| !learning) {
            let Some(&need) = recipe.book_learn.get(&report.kind) else {
                continue;
            };
            let threshold = u8::try_from(need).unwrap_or(recipe.difficulty);
            if !recipe.never_learn
                && recipe
                    .skill_used
                    .as_ref()
                    .map_or(true, |id| self.skill(id) >= threshold)
                && recipe
                    .required_skills
                    .iter()
                    .all(|(id, &level)| self.skill(id) >= level)
            {
                report.learned.insert(recipe.id.clone());
            }
        }
    }

    fn study(
        &mut self,
        recipes: &RecipeCatalog,
        report: &mut WorkReport,
        known: &std::collections::BTreeSet<String>,
    ) -> Result<()> {
        let book = recipes
            .chapter(&report.kind)
            .context("select a readable book")?;
        let student = self.training().context("reading requires a character")?;
        ensure!(!student.has_trait("ILLITERATE"), "cannot read this book");
        ensure!(!self.too_dark_to_read(), "too dark to read");
        self.ensure_focus()?;
        if let Some(skill) = &book.skill {
            ensure!(
                student.level(skill) >= book.required,
                "this book requires more experience"
            );
        }
        let time = self.reading_time(book)?;
        self.restful(|w| w.advance_fed_time(time))?;
        if self.hp == 0 {
            return Ok(());
        }
        self.learn(book, recipes, report, known);
        report.completed = true;
        Ok(())
    }

    fn repair(&mut self, recipes: &RecipeCatalog, report: &mut WorkReport) -> Result<()> {
        let id = report.item;
        let (_, batch) = self.items.batch(id).context("missing item")?;
        let def = self
            .map
            .catalog()
            .definition_for_item(batch.kind)
            .context("missing item definition")?;
        ensure!(
            batch.damage > 0
                && !def.count_by_charges
                && !def.flags.contains("NO_REPAIR")
                && def.kind != "GUN",
            "select a damaged, repairable weapon or garment"
        );
        let step = self.wear_step(batch.kind);
        for choice in recipes.repairs(def, false) {
            let (skill, moves, needs) = (
                choice.actor.skill.as_str(),
                choice.actor.moves,
                choice.needs,
            );
            let Ok(plan) = self.check_requirements(recipes, &needs, 1) else {
                continue;
            };
            if plan.reusable.contains(&id) || plan.components.iter().any(|c| c.id == id) {
                continue;
            }
            self.apply_consumption(&plan);
            report.consumption = plan;
            report.skill = Some(skill.to_owned());
            self.advance_fed_time(moves)?;
            if self.hp > 0 && self.instance(id).is_some() {
                let copy = self.items.isolate(id);
                let old = copy.damage;
                self.set_wear_units(id, old.saturating_sub(step));
                #[cfg(feature = "lua")]
                {
                    let copy = self.items.isolate(id);
                    let (kind, n) = (copy.kind, copy.damage);
                    self.lua_durability(id, kind, old, n);
                }
                report.practice = self.practice(skill, 10, 5);
                report.completed = true;
            }
            return Ok(());
        }
        bail!("no compatible repair tool, charges or spare material")
    }

    fn dismantle(&mut self, recipes: &RecipeCatalog, report: &mut WorkReport) -> Result<()> {
        let id = report.item;
        let it = self.instance(id).context("missing physical item")?;
        let data = self.map.catalog();
        let def = data
            .definition_for_item(it.kind)
            .context("unknown object")?;
        ensure!(
            (it.position.is_some() || self.in_bag_or_hand(&it))
                && !def.liquid
                && !self.holds_items(id)
                && !self.items.ammo.loads.contains_key(&id)
                && !self.items.ammo.has_attachments(id)
                && !self.tool_running(id)
                && !def.flags.contains("NO_DROP")
                && !def.flags.contains("NO_UNLOAD")
                && !def.flags.contains("NO_DISASSEMBLE"),
            "stow, empty and unload the item before taking it apart"
        );
        let pos = std::iter::once(self.player)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(|d| self.player.neighbor(d)),
            )
            .find(|&p| self.can_drop_at(p))
            .context("no space for parts")?;
        let mut results = Vec::new();
        let count;
        let time;
        let mut cap = 0;
        let mut needs = Default::default();
        if let Some(recipe) = recipes.disassembly(&def.id) {
            time = recipe.time_moves;
            count = recipe.disassembly_batch_size(def);
            report.skill = recipe.skill_used.clone();
            cap = recipe.difficulty;
            needs = recipe.requirements.reverse_tools();
            let imported = self
                .in_wave(crate::world::gates::ITEMS_IMPORT_STATE)
                .then(|| self.item_state(id))
                .flatten()
                .filter(|s| !s.components.is_empty());
            if let Some(state) = imported {
                for comp in &state.components {
                    if let Some(def) = data
                        .item_definition(&comp.id)
                        .filter(|d| !d.flags.contains("UNRECOVERABLE"))
                    {
                        results.push((def.id.as_str(), comp.count));
                    }
                }
            } else {
                for group in &recipe.requirements.components {
                    let Some(part) = group.iter().find(|part| {
                        part.recoverable
                            && data
                                .item_definition(&part.id)
                                .is_some_and(|d| !d.flags.contains("UNRECOVERABLE"))
                    }) else {
                        continue;
                    };
                    results.push((part.id.as_str(), u32::try_from(part.count)?));
                }
            }
        } else if let Some(pages) = recipes.paper_pages(def) {
            results.push(("paper", pages));
            time = pages
                .checked_mul(10)
                .context("book disassembly time overflow")?;
            count = 1;
        } else {
            bail!("item has no disassembly recipe");
        }
        ensure!(
            !results.is_empty()
                && count > 0
                && count <= u32::from(self.pack_charges(id).unwrap_or(1)),
            "insufficient material to dismantle"
        );
        let mut source = Consumption::default();
        source.components.push(Usage {
            id,
            kind: def.id.clone(),
            holder: None,
            count,
            recoverable: false,
        });
        self.release_toolmods(id, false, pos)?;
        self.apply_consumption(&source);
        report.consumption = self.consume_requirements(recipes, &needs, 1)?;
        report.consumption.components.extend(source.components);
        self.advance_fed_time(time)?;
        if self.hp == 0 {
            return Ok(());
        }
        for (name, amount) in results {
            self.make_product(name, amount, pos, None, &mut report.produced)?;
        }
        if let Some(skill) = &report.skill {
            report.practice = self.practice(skill, (time / 1200).clamp(1, 100), cap);
        }
        report.completed = true;
        Ok(())
    }
}
