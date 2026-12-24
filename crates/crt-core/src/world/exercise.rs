//! Training with exercise equipment (`train_skill_actor` / `use_furn_fake_item`),
//! as jobs of the work engine in [`jobs`], and optional skill rust
//! (`SKILL_RUST`). Uses typed `SkillPractice` values from
//! `catalog::items::actions::practice`.

use anyhow::{ensure, Context, Result};

use super::{gates, World, MOVES_PER_TURN};
use crate::{
    catalog::{ItemDefinition, SkillPractice, UseRule},
    character::SkillRust,
    work::Target,
    Point,
};

pub(in crate::world) mod jobs;

/// Moves in one hour of BN exercise (`hours * 360000`).
pub(in crate::world) const MOVES_PER_HOUR: u64 = 3600 * MOVES_PER_TURN as u64;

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

    /// The typed `train_skill` rule of an item or pseudo-tool definition.
    fn train_skill_rule(def: &ItemDefinition) -> Option<&SkillPractice> {
        def.uses.values().find_map(|action| match &action.rule {
            UseRule::Practice(rule) => Some(rule.as_ref()),
            _ => None,
        })
    }

    /// The rule of a carried training tool, its charges and their cost.
    fn practice_item(&self, id: u64) -> Option<(SkillPractice, u32, u32)> {
        let copy = self.instance(id).filter(|i| i.position.is_none())?;
        let def = self.item_definition(copy.kind)?;
        let rule = Self::train_skill_rule(def)?.clone();
        let charges = self.power(id).map_or(0, |(_, level)| level);
        Some((rule, charges, def.charges_per_use))
    }

    /// The same for the tool of the furniture on `at`.
    fn practice_furniture(&self, at: Point) -> Option<(SkillPractice, u32, u32)> {
        let tool = self.furniture_tools_for(at, "train_skill").pop()?;
        let def = self.pseudo_tool(self.item_id(tool.item))?;
        let rule = Self::train_skill_rule(def)?.clone();
        Some((rule, tool.charges, def.charges_per_use))
    }

    /// BN takes one charge for each interval, whatever a use costs.
    fn spend_practice_charge(&mut self, target: &Target) -> Result<()> {
        match *target {
            Target::Item(id) => {
                if let Some((holder, _)) = self.power(id) {
                    self.drain(holder, 1);
                }
            }
            Target::Square(at) => {
                let tool = self.furniture_tools_for(at, "train_skill").pop();
                if let Some(tool) = tool {
                    let id = self.item_id(tool.item).to_owned();
                    self.pay_furniture(at, &id, 1)?;
                }
            }
            _ => {}
        }
        Ok(())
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
