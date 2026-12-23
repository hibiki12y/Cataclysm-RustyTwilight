//! Building on an adjacent tile from a data-defined blueprint. The work spends
//! the same physical components and tool charges as crafting.

mod deconstruct;
mod levels;
mod ramps;
mod special;
mod support;

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};

use super::{Tile, World};
use crate::{
    crafting::{Consumption, RecipeCatalog},
    world::{gates, items::has_flag, items::ItemDrop},
    Cell, Construction, Point,
};

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub moves: u32,
    pub consumed: Consumption,
    pub completed: bool,
    /// Pieces and charges of by-products that were placed.
    pub leftovers: u32,
}

/// When in a job the conditions of BN are asked.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    Start,
    Resume,
    Finish,
}

impl<'a> World<'a> {
    pub(super) fn blueprint(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        stage: Stage,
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
        let gated = self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS);
        if gated {
            self.site_conditions(p, plan, cell, stage)?;
        } else {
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
        }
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
            gated || Tile::from(cell) != Tile::from(self.map.at(p).expect("site")),
            "already built"
        );
        Ok((plan, cell))
    }

    /// BN `can_construct` and `check_empty`. A resume asks only for the tile
    /// that the work needs, and so does the end, for BN asks nothing there.
    fn site_conditions(
        &self,
        p: Point,
        plan: &Construction,
        cell: Cell<'_>,
        stage: Stage,
    ) -> Result<()> {
        let start = stage == Stage::Start;
        ensure!(
            plan.pre_terrain
                .as_ref()
                .map_or(true, |t| t == &cell.terrain.id)
                && plan
                    .pre_furniture
                    .as_ref()
                    .map_or(true, |f| cell.furniture.is_some_and(|c| &c.id == f)),
            "wrong construction starting tile"
        );
        if start && plan.check_empty {
            let open = cell.move_cost().is_some() || has_flag(cell, "LIQUID");
            ensure!(
                has_flag(cell, "FLAT") && cell.furniture.is_none() && open,
                "construction requires a flat surface"
            );
            ensure!(
                self.items_at(p).is_empty() && !self.corpses().any(|c| c.position == p),
                "site occupied"
            );
            ensure!(
                self.traps_on(p).next().is_none(),
                "trap on the construction site"
            );
        }
        ensure!(self.crop_at(p).is_none(), "site occupied");
        if start {
            // BN reads the furniture alone where there is some.
            let flags = &cell.furniture.unwrap_or(cell.terrain).flags;
            if let Some(flag) = plan.rules.deny_flags.iter().find(|f| flags.contains(*f)) {
                ensure!(
                    !flag.starts_with("FLAMMABLE"),
                    "flammable construction site"
                );
                bail!("denied construction flag");
            }
            ensure!(
                plan.flags.iter().all(|f| flags.contains(f)),
                "terrain flags do not match"
            );
            ensure!(
                !plan.rules.needs_diggable || cell.terrain.diggable,
                "construction requires diggable ground"
            );
            self.map.catalog().byproducts(plan)?;
        }
        // Each layer on its own, as BN compares them.
        let furniture = cell.furniture.map_or("f_null", |f| f.id.as_str());
        ensure!(
            plan.post_terrain
                .as_ref()
                .map_or(true, |t| t != &cell.terrain.id)
                && plan.post_furniture.as_ref().map_or(true, |f| f != furniture),
            "already built"
        );
        Ok(())
    }

    /// The stage of a build order for this square: the job that goes on there,
    /// or a new one.
    pub(super) fn build_stage(&self, p: Point, id: &str) -> Stage {
        let total = self
            .map
            .catalog()
            .construction(id)
            .map(|plan| plan.duration_moves);
        match total {
            Some(total)
                if self.current_build().is_some()
                    && self.building_time(p, id, total).is_ok() =>
            {
                Stage::Resume
            }
            _ => Stage::Start,
        }
    }

    /// BN `player_can_see_to_build` and the light test of a resumed job.
    pub(super) fn check_build_light(&self, plan: &Construction, stage: Stage) -> Result<()> {
        if !self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            return Ok(());
        }
        let dark = match stage {
            Stage::Start => plan.rules.dark_group,
            Stage::Resume => plan.rules.dark_craftable,
            Stage::Finish => true,
        };
        ensure!(
            dark || self.can_see_fine_details(),
            "too dark for construction"
        );
        Ok(())
    }

    /// BN `complete_construction`: the items leave the site, the tile changes
    /// and the by-products fall on the survivor's square. Returns how many
    /// pieces and charges were placed. BN spends other dice.
    pub(super) fn finish_with_leftovers(
        &mut self,
        p: Point,
        plan: &Construction,
        cell: Cell<'a>,
    ) -> Result<u32> {
        let mut rolls = self.settlement.as_ref().context("no settlement")?.rolls;
        let mut ends = Vec::new();
        if !plan.rules.keep_items {
            let spots = self.dump_spots(p);
            // BN draws the spot also for a site without items.
            if !spots.is_empty() {
                let spot = spots[rolls.below(spots.len() as u64) as usize];
                ends = self.shift_pile(p, spot);
                if self.shift_bodies(p, spot) {
                    ends.push(spot);
                }
            }
        }
        self.place_tile(p, plan, cell);
        let data = self.map.catalog();
        let mut leftovers = 0;
        if let Some(source) = data.byproducts(plan)? {
            let pieces = source.pieces(data, &mut rolls)?;
            let drops = self.place_overflowing(self.player, &pieces, true)?;
            for (piece, drop) in pieces.iter().zip(drops) {
                if let ItemDrop::Placed { at, .. } | ItemDrop::Merged { at, .. } = drop {
                    ends.push(at);
                    let stack = data.item_definition(&piece.id).filter(|d| d.count_by_charges);
                    leftovers += stack.map_or(1, |d| {
                        piece.charges.unwrap_or(u32::from(d.default_charges.max(1)))
                    });
                }
            }
        }
        self.settlement.as_mut().context("no settlement")?.rolls = rolls;
        ends.sort_unstable_by_key(|at| (at.y, at.x));
        ends.dedup();
        for at in ends {
            if self.map.at(at).is_some_and(|c| !self.map.supported(c)) {
                self.drop_through(at);
            }
        }
        Ok(leftovers)
    }

    /// The neighbours that BN can put the items of a finished site on, in its
    /// order. A hole is one of them, and so is the survivor's square.
    fn dump_spots(&self, p: Point) -> Vec<Point> {
        let around = |n: u16| n.saturating_sub(1)..=n.saturating_add(1);
        around(p.y)
            .flat_map(|y| around(p.x).map(move |x| Point { x, y }))
            .filter(|&at| at != p)
            .filter(|&at| {
                self.map.resident(at).is_some_and(|c| {
                    !has_flag(c, "NOITEM") && !has_flag(c, "SEALED")
                })
            })
            .collect()
    }

    pub fn construction_preview(
        &self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let stage = self.build_stage(p, id);
        let (plan, _) = self.blueprint(p, id, skills, stage)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let moves = self.building_time(p, id, plan.duration_moves)?;
        let consumed = self.check_requirements(recipes, &needs, 1)?;
        self.check_build_light(plan, stage)?;
        Ok(BuildReport {
            moves,
            consumed,
            completed: false,
            leftovers: 0,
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
        if self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            // The same order as with mobility: nothing is spent before the
            // work ends, and an error changes nothing.
            let mut next = self.clone();
            let report = next.construct_whole(p, id, skills, recipes)?;
            *self = next;
            return Ok(report);
        }
        let (plan, cell) = self.blueprint(p, id, skills, Stage::Start)?;
        let needs = recipes.resolve(&plan.requirements)?;
        let consumed = self.consume_requirements(recipes, &needs, 1)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        self.work(self.construction_time(plan.duration_moves))?;
        let completed = self.hp > 0 && self.work_site_clear(p);
        let mut leftovers = 0;
        if completed {
            leftovers = self.finish_build(p, plan, cell)?;
        }
        Ok(BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed,
            completed,
            leftovers,
        })
    }

    fn construct_whole(
        &mut self,
        p: Point,
        id: &str,
        skills: &BTreeMap<String, u8>,
        recipes: &RecipeCatalog,
    ) -> Result<BuildReport> {
        let (plan, _) = self.blueprint(p, id, skills, Stage::Start)?;
        let needs = recipes.resolve(&plan.requirements)?;
        self.check_requirements(recipes, &needs, 1)?;
        self.check_build_light(plan, Stage::Start)?;
        let start = self.elapsed_moves;
        self.noise(p, 72, start);
        self.work(self.construction_time(plan.duration_moves))?;
        let mut report = BuildReport {
            moves: (self.elapsed_moves - start) as u32,
            consumed: Consumption::default(),
            completed: false,
            leftovers: 0,
        };
        if self.hp > 0 && self.work_site_clear(p) {
            let (_, cell) = self.blueprint(p, id, skills, Stage::Finish)?;
            report.consumed = self.consume_requirements(recipes, &needs, 1)?;
            report.leftovers = self.finish_build(p, plan, cell)?;
            report.completed = true;
        }
        Ok(report)
    }
}
