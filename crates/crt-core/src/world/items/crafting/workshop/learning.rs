//! Which recipes the survivor can take from books in reach, from a chapter,
//! and from the parts of a dismantled item.
use super::super::super::World;
use crate::{
    crafting::{Guide, Lesson, Recall, RecipeCatalog},
    random::Random,
    world::gates,
};
use anyhow::Result;
use std::collections::BTreeSet;

impl World<'_> {
    /// Whether this game teaches recipes from parts and from a book in use.
    pub fn recipe_learning(&self) -> bool {
        self.in_wave(gates::ITEMS_RECIPE_LEARNING) && self.items.workshop.is_some()
    }

    /// Ids of the books that crafting can reach, in the order of BN: each copy
    /// on the ground by row and column, then the kinds that are only carried,
    /// wielded or worn. Empty in earlier games.
    pub fn books_in_reach(&self, recipes: &RecipeCatalog) -> Vec<&str> {
        if !self.recipe_learning() {
            return Vec::new();
        }
        let mut ground = Vec::new();
        let mut own = Vec::new();
        for (first, placed) in self.items.batches() {
            let kind = self.item_id(placed.kind);
            // A digital book counts only on a reader.
            let digital = self.device_recipes()
                && self
                    .item_definition(placed.kind)
                    .is_some_and(|d| d.flags.contains("DIGITAL"));
            if !recipes.is_book(kind) || digital || !self.within_reach(placed.position, false) {
                continue;
            }
            match placed.position {
                Some(p) => ground.push((p.y, p.x, first, kind)),
                None => {
                    let place = if self.items.weapon == Some(first) {
                        1
                    } else if self.items.worn.ids().any(|id| id == first) {
                        2
                    } else {
                        0
                    };
                    own.push((place, first, kind));
                }
            }
        }
        ground.sort_unstable();
        own.sort_unstable();
        let mut books: Vec<_> = ground.into_iter().map(|(.., kind)| kind).collect();
        for (.., kind) in own {
            if !books.contains(&kind) {
                books.push(kind);
            }
        }
        books
    }

    /// The book or digital reader in reach that offers the recipe now.
    pub fn recipe_guide(&self, recipes: &RecipeCatalog, id: &str) -> Option<Guide> {
        let recipe = recipes.get(id)?;
        let books = self.books_in_reach(recipes);
        self.guide_from(recipes, recipe, &books, &self.recipe_devices(recipes))
    }

    /// Roll once for a finished craft of a recipe that is not known. A recipe
    /// of no book cannot have been started that way.
    pub fn recall_recipe(&mut self, recipes: &RecipeCatalog, id: &str) -> Result<Option<Recall>> {
        let Some(recipe) = recipes.get(id).filter(|r| self.startable_from_source(r)) else {
            return Ok(None);
        };
        let guide = self.recipe_guide(recipes, id);
        let skill = recipe.skill_used.as_ref().map_or(0, |s| self.skill(s));
        let intelligence =
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence));
        let chance = recipe.recall_chance(guide.as_ref().map(|g| g.level), skill, intelligence);
        let mut learned = false;
        if chance > 0. {
            let workshop = self.items.workshop.as_mut().expect("recipe learning");
            let drawn = workshop.begin_attempt()?.uniform() < chance;
            learned = drawn && !recipe.never_learn;
            // A load accepts a recipe of no book only with this record.
            if learned && recipe.book_learn.is_empty() {
                workshop.recalled.insert(recipe.id.clone());
            }
        }
        Ok(Some(Recall { guide, learned }))
    }

    /// What one chapter of `kind` teaches at the present levels. BN does not
    /// ask for the secondary skills here.
    pub(in crate::world::items::crafting) fn chapter_recipes(
        &self,
        recipes: &RecipeCatalog,
        kind: &str,
        required: u8,
        known: &BTreeSet<String>,
    ) -> BTreeSet<String> {
        recipes
            .recipes
            .values()
            .filter(|r| {
                let skill = r.skill_used.as_ref().map_or(0, |s| self.skill(s));
                !r.never_learn
                    && !known.contains(&r.id)
                    && r.book_level(kind, required).is_some_and(|n| n <= skill)
            })
            .map(|r| r.id.clone())
            .collect()
    }

    /// The last step of a dismantle, after practice, with the stream of that
    /// attempt. `None` if the item cannot teach anything new.
    pub(super) fn parts_lesson(
        &self,
        recipes: &RecipeCatalog,
        kind: &str,
        known: &BTreeSet<String>,
        rng: &mut Random,
    ) -> Option<(String, Lesson)> {
        if !self.recipe_learning() {
            return None;
        }
        let entry = recipes.disassembly(kind)?;
        let recipe = recipes.get(&entry.id)?;
        if entry.decomp_learn.is_empty()
            || recipe.never_learn
            || known.contains(&entry.id)
            || recipe.grown_into(|s| self.skill(s))
        {
            return None;
        }
        let lesson = if !entry.can_study_parts(|s| self.skill(s)) {
            Lesson::Unskilled
        } else {
            let base = self.training().map_or(8, |t| t.stats.intelligence);
            let chance = entry.parts_chance(|s| self.skill(s), self.current_intelligence(base));
            if rng.uniform() < chance {
                Lesson::Learned
            } else {
                Lesson::Another
            }
        };
        Some((entry.id.clone(), lesson))
    }

    /// BN int_cur: like effective_intelligence, but without the permanent
    /// bonus of mutations.
    fn current_intelligence(&self, base: u8) -> u8 {
        #[cfg(feature = "lua")]
        let base = self.rpg_attribute(base, 2);
        (i32::from(base)
            + self.implant_stat("INT")
            + self.radiation_stat_mods().intelligence
            + self.relic_stat("INTELLIGENCE", base)
            + self.native_bonus(|e| e.intelligence)
            + self.addiction_stat_penalties()[3]
            + i32::from(self.stat_growth_bonus(crate::character::GrowableStat::Intelligence))
            + self.skill_boost_bonus(crate::character::GrowableStat::Intelligence)
            + self.spell_bonus(|r| r.intelligence))
        .clamp(1, self.stat_limit(20).into()) as u8
    }
}
