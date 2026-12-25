//! Which constructions with a BN handler a game offers, what their
//! `pre_special` asks at the start, and what their `post_special` does.

use anyhow::{ensure, Context, Result};

use super::{Stage, StairKind, World};
use crate::{overmap::Vertical, world::gates, BuildSpecial, Cell, Construction, Point};

fn gate(special: BuildSpecial) -> u16 {
    use BuildSpecial::*;
    match special {
        Support | Ceiling => gates::ITEMS_CONSTRUCTION_LEVELS_SUPPORT,
        HalfStairs | Stairs(_) => gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS,
        Ramp(..) => gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS,
        Firewood | PracticeTarget | Curtains | ExtractDirt | TrunkPlank | Grave => {
            gates::ITEMS_CONSTRUCTION_SPECIAL
        }
    }
}

impl<'a> World<'a> {
    pub(in crate::world) fn special_builds_open(&self) -> bool {
        [
            gates::ITEMS_CONSTRUCTION_LEVELS_SUPPORT,
            gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS,
            gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS,
            gates::ITEMS_CONSTRUCTION_SPECIAL,
        ]
        .into_iter()
        .any(|wave| self.in_wave(wave))
    }

    /// The constructions with a handler that this game offers.
    pub fn special_builds(&self) -> impl Iterator<Item = &'a Construction> + '_ {
        let data = self.map.catalog();
        data.special_builds().filter(|plan| {
            plan.rules
                .special
                .is_some_and(|special| self.in_wave(gate(special)))
        })
    }

    /// The construction of a build order.
    pub(in crate::world) fn build_order_plan(&self, id: &str) -> Option<&'a Construction> {
        let data = self.map.catalog();
        data.construction(id).or_else(|| {
            data.special_build(id).filter(|plan| {
                plan.rules
                    .special
                    .is_some_and(|special| self.in_wave(gate(special)))
            })
        })
    }

    /// BN `pre_special`, asked when a job starts. CRT makes no floor during
    /// work, so stairs and ramps also ask for a floor that has been visited.
    pub(super) fn build_special_ready(
        &self,
        p: Point,
        special: BuildSpecial,
        cell: Cell<'_>,
    ) -> Result<()> {
        use BuildSpecial::*;
        match special {
            Support => self.check_support(p),
            Ceiling => self.check_ceiling(p, cell, Stage::Start),
            HalfStairs => {
                ensure!(
                    self.level_coord()
                        .and_then(|c| c.neighbor(Vertical::Up))
                        .is_some(),
                    "cannot build stairs past the map height limit"
                );
                Ok(())
            }
            Stairs(kind) => self.stairs_ready(p, kind),
            Ramp(kind, _) => self.ramp_ready(p, kind),
            Firewood | PracticeTarget => {
                ensure!(
                    self.traps_enabled() && self.check_no_trap(p),
                    "trap on the construction site"
                );
                Ok(())
            }
            Curtains | ExtractDirt | TrunkPlank | Grave => Ok(()),
        }
    }

    /// BN `post_special`, after the tile and the by-products of a finished
    /// construction.
    pub(in crate::world::settlement) fn run_build_special(
        &mut self,
        p: Point,
        special: BuildSpecial,
    ) -> Result<()> {
        use BuildSpecial::*;
        match special {
            Support | Ceiling | HalfStairs => {}
            Stairs(kind) => {
                self.build_stairs(p, kind)?;
            }
            Ramp(kind, _) => {
                self.build_ramp(p, kind)?;
            }
            Firewood => self.done_mark_firewood(p)?,
            PracticeTarget => self.done_mark_practice_target(p)?,
            Curtains => self.done_window_curtains()?,
            ExtractDirt => {
                self.done_extract_maybe_revert_to_dirt(p)?;
            }
            TrunkPlank => {
                self.done_trunk_plank()?;
            }
            Grave => {
                self.done_grave(p)?;
            }
        }
        Ok(())
    }

    /// The square of the next floor keeps every stair that it has, or a save
    /// could lose the way to that floor.
    pub(super) fn keeps_stairs(&self, p: Point, zone: &str, terrain: &str) -> Result<()> {
        let old = self
            .zone_map(zone)
            .and_then(|m| m.at(p))
            .context("square is outside the next floor")?;
        let new = Cell {
            terrain: self
                .map
                .catalog()
                .terrain(terrain)
                .with_context(|| format!("unknown terrain {terrain}"))?,
            furniture: old.furniture,
        };
        ensure!(
            new.move_cost().is_some(),
            "impassable furniture blocks the landing"
        );
        ensure!(
            [Vertical::Up, Vertical::Down]
                .into_iter()
                .all(|dir| !dir.available(old) || dir.available(new)),
            "work would block the stairs"
        );
        Ok(())
    }

    /// What a finished stair job takes out of the body, BN `mod_stored_nutr`,
    /// `mod_thirst` and `mod_fatigue` of `done_digormine_stair` and
    /// `done_mine_upstair`.
    pub(super) fn tire_from_stairs(&mut self, kind: StairKind) {
        let troglo = self.has_mutation("PAINRESIST_TROGLO") || self.has_mutation("STOCKY_TROGLO");
        let (nutr, thirst, fatigue, extra) = match kind {
            StairKind::WoodUp => return,
            StairKind::DigDown => (5, 5, 10, 10),
            StairKind::MineDown => (15, 15, 20, 10),
            StairKind::MineUp => (20, 20, 25, 15),
        };
        let extra = if troglo { extra } else { 0 };
        let kcal = ((nutr + extra) as f32 * 2500.0 / (12.0 * 24.0)).round() as i32;
        if let Some(needs) = &mut self.needs {
            needs.charge_needs(kcal, thirst + extra, fatigue + extra);
            if needs.death.is_some() {
                self.die_from_needs();
            }
        }
    }
}
