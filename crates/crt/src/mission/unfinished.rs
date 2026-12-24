//! Go on with an unfinished item. The rules are in the core.
use super::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{crafting::CraftReport, gates, MOVES_PER_TURN};

impl Mission<'_> {
    /// Character::has_recipe: a known recipe, and from the gate on also one
    /// without a primary skill or from a book in reach. The list and a load
    /// ask the same question.
    pub(crate) fn may_continue(&self, id: &str) -> bool {
        self.knows_recipe(id)
            || self.world.in_wave(gates::B_CRAFT_IN_PROGRESS_RESUME)
                && self.recipes().is_some_and(|recipes| {
                    recipes.get(id).is_some_and(|r| r.skill_used.is_none())
                        || self.world.recipe_guide(recipes, id).is_some()
                })
    }

    /// Turn an unfinished item into the current craft and work on it.
    pub(crate) fn resume_item(&mut self, id: u64) -> Result<CraftReport> {
        let recipes = self.recipes().context("crafting is unavailable")?;
        ensure!(!self.phase.finished(), "work is unavailable");
        // The core answers first: it names a recipe that the game lacks.
        let recipe = self.world.item_state(id).and_then(|s| s.craft.as_deref());
        if let Some(recipe) = recipe.map(|c| c.recipe.as_str()) {
            ensure!(
                recipes.get(recipe).is_none() || self.may_continue(recipe),
                "unknown recipe {recipe}"
            );
        }
        let report = self.world.resume_item(recipes, id, 600 * MOVES_PER_TURN)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = Some(report.clone());
        Ok(report)
    }
}
