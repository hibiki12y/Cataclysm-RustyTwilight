//! Building on an adjacent tile from a data-defined blueprint. The work spends
//! the same physical components and tool charges as crafting.

mod deconstruct;
pub use deconstruct::{Piece, TakedownBlock, TakedownChange, TakedownFailure, Takedowned};
mod levels;
mod ramps;
mod special;
mod support;

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};

use super::{Tile, World};
use crate::{
    crafting::{Consumption, RecipeCatalog},
    world::items::has_flag,
    Cell, Construction, Point,
};

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub moves: u32,
    pub consumed: Consumption,
    pub completed: bool,
    /// What a completed take-apart job did. `None` for a building.
    pub takedown: Option<Takedowned>,
}

impl<'a> World<'a> {
    pub(super) fn blueprint(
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
        if let Some(plan) = self.takedown_plan(id) {
            return self.takedown_preview(p, plan, skills, recipes);
        }
        let (plan, _) = self.blueprint(p, id, skills)?;
        let needs = recipes.resolve(&plan.requirements)?;
        Ok(BuildReport {
            moves: self.building_time(p, id, plan.duration_moves)?,
            consumed: self.check_requirements(recipes, &needs, 1)?,
            completed: false,
            takedown: None,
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
        if let Some(plan) = self.takedown_plan(id) {
            return self.take_apart_at_once(p, plan, skills, recipes);
        }
        let (plan, cell) = self.blueprint(p, id, skills)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        self.work(self.construction_time(plan.duration_moves))?;
        let completed = self.hp > 0 && self.work_site_clear(p);
        if completed {
            self.finish_build(p, plan, cell);
        }
        Ok(BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed,
            completed,
            takedown: None,
        })
    }
}
