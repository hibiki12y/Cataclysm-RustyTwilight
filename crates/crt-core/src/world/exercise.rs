//! Training with exercise equipment (`train_skill_actor` / `use_furn_fake_item`)
//! and optional skill rust (`SKILL_RUST`). Uses typed `SkillPractice` values
//! from `catalog::items::actions::practice`.

use anyhow::{ensure, Context, Result};

use super::{gates, World, MOVES_PER_TURN};
use crate::{
    catalog::{ItemDefinition, SkillPractice, UseRule},
    character::SkillRust,
    Point,
};

/// Moves in one hour of BN exercise (`hours * 360000`).
pub(in crate::world) const MOVES_PER_HOUR: u64 = 3600 * MOVES_PER_TURN as u64;
const MOVES_PER_MINUTE: u64 = 60 * MOVES_PER_TURN as u64;

/// Planned parameters for an exercise session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExercisePlan {
    pub skill: String,
    pub total_moves: u64,
    pub interval_moves: u64,
    pub max_level: u8,
    pub fatigue_per_interval: i32,
}

/// Summary of a completed exercise session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExerciseReport {
    pub skill: String,
    pub start_level: u8,
    pub end_level: u8,
    pub intervals: u32,
    pub gained_xp: u32,
    pub fatigue_added: i32,
    pub moves: u64,
}

impl World<'_> {
    /// Current `SKILL_RUST` option for this campaign (defaults to `Off`).
    pub fn skill_rust_mode(&self) -> SkillRust {
        self.training().map_or(SkillRust::Off, |t| t.rust_mode())
    }

    /// Enable or disable optional `SKILL_RUST` for this campaign.
    pub fn set_skill_rust(&mut self, mode: SkillRust) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_EXERCISE),
            "skill rust requires newer rules"
        );
        let training = self.training.as_mut().context("training disabled")?;
        training.set_rust_mode(mode);
        Ok(())
    }

    /// Apply `hours` of BN skill rust directly (no-op when `SKILL_RUST` is off).
    pub fn apply_skill_rust_hours(&mut self, hours: u32) -> Result<()> {
        ensure!(
            self.in_wave(gates::SM_EXERCISE),
            "skill rust requires newer rules"
        );
        let intel = self.training().map_or(8, |t| t.stats.intelligence);
        let Some(training) = self.training.as_mut() else {
            return Ok(());
        };
        for _ in 0..hours {
            training.rust_hour(intel);
        }
        let melee = training.level("melee");
        if let Some(survivor) = self.survivor.as_mut() {
            survivor.melee = melee;
        }
        Ok(())
    }

    /// Find the typed `train_skill` rule on an item or pseudo-tool definition.
    pub(in crate::world) fn train_skill_rule<'a>(
        &self,
        def: &'a ItemDefinition,
    ) -> Option<&'a SkillPractice> {
        def.uses.values().find_map(|action| match &action.rule {
            UseRule::Practice(rule) => Some(rule.as_ref()),
            _ => None,
        })
    }

    /// Validate a `train_skill` session without mutating the world.
    pub fn exercise_plan(&self, rule: &SkillPractice, hours: u32) -> Result<ExercisePlan> {
        ensure!(
            self.in_wave(gates::SM_EXERCISE),
            "exercise requires newer rules"
        );
        ensure!(self.hp > 0, "only the living exercise");
        ensure!(hours > 0, "exercise requires at least one hour");
        ensure!(!self.is_riding(), "dismount before exercising");
        ensure!(self.training.is_some(), "training disabled");
        let level = i32::from(self.skill(&rule.skill));
        ensure!(
            level >= rule.min_level,
            "skill too low to train with this equipment"
        );
        ensure!(
            level < rule.max_level,
            "skill already at maximum for this equipment"
        );
        let interval_moves = u64::from(rule.interval_minutes.max(1) as u32) * MOVES_PER_MINUTE;
        let total_moves = u64::from(hours) * MOVES_PER_HOUR;
        Ok(ExercisePlan {
            skill: rule.skill.clone(),
            total_moves,
            interval_moves,
            max_level: rule.max_level.clamp(0, 10) as u8,
            fatigue_per_interval: rule.fatigue,
        })
    }

    /// Execute a `train_skill` session using a carried item for `hours`.
    pub fn exercise_with_item(&mut self, item: u64, hours: u32) -> Result<ExerciseReport> {
        let copy = self.instance(item).context("missing training item")?;
        ensure!(copy.position.is_none(), "pick the training item up first");
        let def = self
            .item_definition(copy.kind)
            .context("unknown training item")?;
        let rule = self
            .train_skill_rule(def)
            .context("item cannot train a skill")?
            .clone();
        let charge_cost = def.charges_per_use;
        if charge_cost > 0 {
            let have = self.power(item).map_or(0, |(_, level)| level);
            ensure!(have >= charge_cost, "not enough charges to train");
        }
        let mut next = self.clone();
        if charge_cost > 0 {
            if let Some((holder, _)) = next.power(item) {
                next.drain(holder, charge_cost);
            }
        }
        let report = next.run_exercise(&rule, hours, true)?;
        *self = next;
        Ok(report)
    }

    /// Check adjacency, charges, and `train_skill` rule for furniture at `at`.
    pub(in crate::world) fn furniture_train_tool(
        &self,
        at: Point,
    ) -> Result<(String, u32, SkillPractice)> {
        ensure!(
            self.in_wave(gates::SM_EXERCISE),
            "exercise requires newer rules"
        );
        ensure!(!self.is_riding(), "dismount before exercising");
        ensure!(
            at.x.abs_diff(self.player.x) <= 1 && at.y.abs_diff(self.player.y) <= 1,
            "training equipment is out of reach"
        );
        let tool = self
            .furniture_tools_for(at, "train_skill")
            .pop()
            .context("no training equipment here")?;
        let id = self.item_id(tool.item).to_owned();
        let def = self.pseudo_tool(&id).context("missing training tool")?;
        let rule = self
            .train_skill_rule(def)
            .context("furniture tool cannot train a skill")?
            .clone();
        let charge_cost = def.charges_per_use;
        ensure!(
            tool.charges >= charge_cost,
            "not enough charges on this equipment"
        );
        Ok((id, charge_cost, rule))
    }

    /// Execute a `train_skill` session using furniture fake tool at `at`
    /// (`use_furn_fake_item`).
    pub fn exercise_with_furniture(&mut self, at: Point, hours: u32) -> Result<ExerciseReport> {
        self.run_furniture_exercise(at, hours, true)
    }

    /// Finish a `train_skill` furniture job whose duration was already
    /// advanced by the work engine.
    pub(in crate::world) fn finish_furniture_exercise(
        &mut self,
        at: Point,
        hours: u32,
    ) -> Result<ExerciseReport> {
        self.run_furniture_exercise(at, hours, false)
    }

    fn run_furniture_exercise(
        &mut self,
        at: Point,
        hours: u32,
        advance_clock: bool,
    ) -> Result<ExerciseReport> {
        let (id, charge_cost, rule) = self.furniture_train_tool(at)?;
        let mut next = self.clone();
        if charge_cost > 0 {
            next.pay_furniture(at, &id, charge_cost)?;
        }
        let report = next.run_exercise(&rule, hours, advance_clock)?;
        *self = next;
        Ok(report)
    }

    fn run_exercise(
        &mut self,
        rule: &SkillPractice,
        hours: u32,
        advance_clock: bool,
    ) -> Result<ExerciseReport> {
        let plan = self.exercise_plan(rule, hours)?;
        let start_level = self.skill(&rule.skill);
        let start_moves = self.elapsed_moves;
        let mut remaining = plan.total_moves;
        let mut intervals = 0_u32;
        let mut gained_xp = 0_u32;
        let mut fatigue_added = 0_i32;
        let cap = plan.max_level.saturating_sub(1);
        while remaining >= plan.interval_moves {
            if self.hp == 0 || self.skill(&rule.skill) >= plan.max_level {
                break;
            }
            if advance_clock {
                let step = u32::try_from(plan.interval_moves).unwrap_or(u32::MAX);
                self.advance_fed_time(step)?;
            }
            remaining -= plan.interval_moves;
            intervals += 1;
            if plan.fatigue_per_interval > 0 {
                if let Some(needs) = self.needs.as_mut() {
                    needs.fatigue = needs.fatigue.saturating_add(plan.fatigue_per_interval);
                }
                fatigue_added = fatigue_added.saturating_add(plan.fatigue_per_interval);
            }
            let chance = rule.xp_chance.clamp(0, 100) as u32;
            let hit = chance >= 100
                || (chance > 0
                    && self
                        .training
                        .as_mut()
                        .is_some_and(|t| t.roll(0, 99) < chance));
            if hit && rule.xp > 0 {
                gained_xp =
                    gained_xp.saturating_add(self.practice(&rule.skill, rule.xp as u32, cap));
            }
        }
        Ok(ExerciseReport {
            skill: plan.skill,
            start_level,
            end_level: self.skill(&rule.skill),
            intervals,
            gained_xp,
            fatigue_added,
            moves: self.elapsed_moves - start_moves,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::{Catalog, UseRule};

    /// Acceptance 1: verify all 17 shipped `train_skill` items parse via the
    /// typed `SkillPractice` rule from `catalog/items/actions/practice.rs`.
    #[test]
    fn all_shipped_train_skill_items_load_typed_rules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let mut count = 0usize;
        for (_, def) in data.item_entries() {
            for action in def.uses.values() {
                if let UseRule::Practice(rule) = &action.rule {
                    assert!(!rule.skill.is_empty(), "{}", def.id);
                    assert!(rule.max_level > rule.min_level, "{}", def.id);
                    assert!(rule.interval_minutes > 0, "{}", def.id);
                    count += 1;
                }
            }
        }
        assert!(
            count >= 17,
            "expected at least 17 BN train_skill rules, got {count}"
        );
    }
}
