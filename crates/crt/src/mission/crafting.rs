//! The workbench uses ordinary nearby items and the current survivor's skills.
use super::{Mission, Phase};
use anyhow::{ensure, Context, Result};
use crt_core::{
    crafting::{CraftReport, ItemWork, RecipeCatalog, WorkReport},
    Direction, Point, World, MOVES_PER_TURN,
};
use std::collections::BTreeSet;

pub(super) fn stock_workshop(world: &mut World, shelter: Point) -> Result<()> {
    let shelf = shelter.neighbor(Direction::North).context("no workbench")?;
    // The shelter is mirrored on both axes. Keep bulk materials on its
    // bench, so collecting the north shelf does not also pick up the lumber.
    let bench = Direction::ALL
        .into_iter()
        .filter_map(|dir| shelter.neighbor(dir))
        .find(|&p| {
            world
                .map()
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == "f_bench")
        })
        .context("missing shelter bench")?;
    for (name, count) in [
        ("pockknife", 1),
        ("stick", 13),
        ("pan", 1),
        ("hotplate", 1),
        ("meat", 2),
        ("rag", 6),
        ("duct_tape", 1),
        ("disinfectant", 1),
        ("sewing_kit", 1),
        ("thread", 1),
        ("hammer", 1),
        ("scrap", 4),
        ("2x4", 4),
        ("nail", 1),
        ("cookbook", 1),
    ] {
        let pos = match name {
            "stick" | "scrap" | "2x4" => bench,
            _ => shelf,
        };
        world.place_item_by_id(pos, name, count)?;
    }
    let cell = world.place_single_by_id(shelf, "medium_battery_cell")?;
    world.set_initial_charge(cell, 100)?;
    let bottle = world.place_single_by_id(shelf, "bottle_plastic")?;
    let water = world
        .map()
        .catalog()
        .item_kind("water")
        .context("missing raw water")?;
    world.place_liquid(bottle, water, 2)?;
    world.place_item_by_id(shelf, "splinter", 6)?;
    let kit = world.place_single_by_id(shelf, "misc_repairkit")?;
    world.set_initial_charge(kit, 50)?;
    world.place_single_by_id(shelf, "pillow")?;
    Ok(())
}

impl<'a> Mission<'a> {
    pub fn recipes(&self) -> Option<&'a RecipeCatalog> {
        self.campaign.as_ref()?.recipes
    }

    pub fn knows_recipe(&self, id: &str) -> bool {
        let Some(recipe) = self.recipes().and_then(|r| r.get(id)) else {
            return false;
        };
        let Some(training) = self.training() else {
            return false;
        };
        self.campaign
            .as_ref()
            .is_some_and(|c| c.learned.contains(id))
            || self.world.learned_from_npcs(id)
            || self
                .character()
                .is_some_and(|profile| recipe.can_learn(&profile.skills))
            || recipe.autolearn.as_ref().is_some_and(|requirements| {
                !recipe.never_learn
                    && requirements
                        .iter()
                        .all(|(skill, &level)| training.level(skill) >= level)
            })
    }

    pub(crate) fn clear_work_reports(&mut self) {
        if let Some(c) = self.campaign.as_mut() {
            c.craft_report = None;
            c.work_report = None;
            c.homestead_report = None;
            c.community_report = None;
            c.vehicle_report = None;
            c.tactics_report = None;
            c.powers_report = None;
        }
    }

    pub fn work_report(&self) -> Option<&WorkReport> {
        self.campaign.as_ref()?.work_report.as_ref()
    }

    pub fn learned_recipes(&self) -> Option<&BTreeSet<String>> {
        self.campaign.as_ref().map(|c| &c.learned)
    }

    pub fn purify_water(&mut self, id: u64) -> Result<()> {
        ensure!(!self.phase.finished(), "work is unavailable");
        self.world.purify_water(id)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        Ok(())
    }

    pub fn item_work(&mut self, id: u64, action: ItemWork) -> Result<()> {
        ensure!(!self.phase.finished(), "work is unavailable");
        let recipes = self.recipes().context("crafting is unavailable")?;
        let mut report = self.world.item_work(recipes, id, action)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        }
        self.last = None;
        self.clear_work_reports();
        report.learned.retain(|id| !self.knows_recipe(id));
        let campaign = self.campaign.as_mut().expect("crafting campaign");
        campaign.learned.extend(report.learned.iter().cloned());
        campaign.work_report = Some(report);
        Ok(())
    }

    pub(crate) fn restore_work(
        &mut self,
        report: Option<WorkReport>,
        learned: &BTreeSet<String>,
    ) -> Result<()> {
        let initial = self.learned_recipes();
        ensure!(
            initial.map_or(true, |ids| ids.is_subset(learned)),
            "lost imported recipe"
        );
        if report.is_none() && learned.is_empty() {
            return Ok(());
        }
        let recipes = self.recipes().context("unexpected item work")?;
        ensure!(
            learned
                .iter()
                .all(|id| initial.is_some_and(|ids| ids.contains(id))
                    || recipes
                        .get(id)
                        .is_some_and(|r| !r.never_learn && !r.book_learn.is_empty())),
            "invalid book knowledge"
        );
        if let Some(r) = &report {
            ensure!(
                r.item > 0
                    && self.world.map().catalog().has_item(&r.kind)
                    && u64::from(r.moves) <= self.world.elapsed_moves()
                    && r.learned.is_subset(learned)
                    && initial.map_or(true, |ids| r.learned.is_disjoint(ids))
                    && (r.learned.is_empty() || r.action == ItemWork::Study),
                "invalid item work report"
            );
        }
        let campaign = self.campaign.as_mut().expect("crafting campaign");
        campaign.work_report = report;
        campaign.learned.clone_from(learned);
        Ok(())
    }

    pub fn craft_report(&self) -> Option<&CraftReport> {
        self.campaign.as_ref()?.craft_report.as_ref()
    }

    pub fn craft(&mut self, id: &str, batch: u16) -> Result<CraftReport> {
        let recipes = self.recipes().context("crafting is unavailable")?;
        ensure!(
            !self.phase.finished() && self.knows_recipe(id),
            "unknown recipe {id}"
        );
        let recipe = recipes.get(id).context("missing recipe")?;
        let report = self
            .world
            .craft_for(recipes, id, batch, 600 * MOVES_PER_TURN)?;
        if self.world.hp() == 0 {
            self.phase = Phase::Dead;
        } else if report.completed {
            if let Some(skill) = &recipe.skill_used {
                let points = recipe.batch_time(batch)?.div_ceil(600).clamp(1, 300);
                self.world
                    .practice(skill, points, recipe.difficulty.saturating_add(1));
            }
        }
        self.last = None;
        self.clear_work_reports();
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = Some(report.clone());
        Ok(report)
    }

    pub(crate) fn restore_craft(&mut self, report: Option<CraftReport>) -> Result<()> {
        if self.world.current_craft().is_none() && report.is_none() {
            return Ok(());
        }
        let recipes = self.recipes().context("unexpected crafting data")?;
        self.world.validate_craft(recipes)?;
        if let Some(job) = self.world.current_craft() {
            ensure!(self.knows_recipe(&job.recipe), "unknown saved craft");
        }
        if let Some(r) = &report {
            ensure!(
                self.knows_recipe(&r.recipe)
                    && u64::from(r.moves) <= self.world.elapsed_moves()
                    && r.moves <= 600 * MOVES_PER_TURN
                    && (r.completed
                        || self.world.hp() == 0
                        || self
                            .world
                            .current_craft()
                            .is_some_and(|job| job.recipe == r.recipe && r.moves <= job.worked)),
                "invalid crafting report"
            );
        }
        self.campaign
            .as_mut()
            .expect("crafting campaign")
            .craft_report = report;
        Ok(())
    }
}
