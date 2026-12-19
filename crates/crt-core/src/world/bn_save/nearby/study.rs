//! ACT_STUDY_SPELL records a spell and work units, but no item reference.
//! BN marks it non-suspendable. Only the current activity can still run.
use super::{BnSave, World};
use crate::world::magic::learning_moves;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Initial progress in the source world. Later CRT turns are tracked separately.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSpellStudy {
    pub spell: String,
    pub required: u32,
    pub remaining: u32,
    pub turns: u32,
}

impl NativeSpellStudy {
    fn read(row: &Value) -> Result<Self> {
        ensure!(
            row["actor"].is_null()
                && row.get("index").map_or(true, |v| v == -1)
                && row.get("position").map_or(true, |v| v == i32::MIN)
                && row.get("auto_resume").map_or(true, |v| v == false)
                && row
                    .get("placement")
                    .map_or(true, |v| v == &json!([i32::MIN, i32::MIN, i32::MIN]))
                && [
                    "targets",
                    "coords",
                    "coord_set",
                    "monsters",
                    "tools",
                    "assistants_ids"
                ]
                .iter()
                .all(|k| row
                    .get(*k)
                    .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty)))
                && row["str_values"] == json!(["", "learn"]),
            "unsupported BN spell study"
        );
        // The first do_turn adds the tick counter. XP, gained levels and
        // the darkness flag must all be zero throughout a new acquisition.
        let values = row["values"]
            .as_array()
            .context("missing BN study counters")?;
        ensure!(
            matches!(values.len(), 3 | 4) && values[..3].iter().all(|v| v == 0),
            "invalid BN spell study counters"
        );
        let turns = match values.get(3) {
            None => 0,
            Some(counter) => {
                let n = u32::deserialize(counter)?;
                ensure!(n > 0, "invalid BN spell study turn count");
                n
            }
        };
        Ok(Self {
            spell: String::deserialize(&row["name"])?,
            required: u32::deserialize(&row["moves_total"])?,
            remaining: u32::deserialize(&row["moves_left"])?,
            turns,
        })
    }

    fn valid_progress(&self) -> bool {
        // Activity speed can change. Every completed tick spends at least
        // one work unit, but the current speed cannot explain earlier ticks.
        (learning_moves(0, 1, 0)..=i32::MAX as u32).contains(&self.required)
            && (1..=self.required).contains(&self.remaining)
            && (self.remaining == self.required) == (self.turns == 0)
            && self.turns <= self.required - self.remaining
    }

    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        ensure!(
            save.native_records
                && save.native_lesson().map_or(true, |lesson| lesson.paused)
                && save
                    .progress
                    .as_ref()
                    .is_some_and(|p| !p.spells.contains_key(&self.spell))
                && !self.spell.trim().is_empty()
                && self.spell.len() <= 256
                && !self.spell.chars().any(char::is_control)
                && self.valid_progress(),
            "invalid imported BN spell study"
        );
        Ok(())
    }

    fn valid_duration(&self, world: &World<'_>, rules: &crate::SpellRules) -> bool {
        let matches = |intelligence, skill| {
            self.required == learning_moves(rules.difficulty, intelligence, skill)
        };
        // BN locks in the initial learning cost. After the first tick,
        // neither the original intelligence nor the skill is in the save.
        matches(world.spell_intelligence(), world.skill(&rules.skill))
            || self.turns > 0 && (1..=20).any(|int| (0..=10).any(|level| matches(int, level)))
    }

    /// Use the same checks when importing BN and reopening a CRT checkpoint.
    /// Darkness is checked when the next turn is actually spent.
    pub(in crate::world) fn check(&self, world: &World<'_>) -> Result<()> {
        let data = world.map().catalog();
        let spell = data
            .spell(&self.spell)
            .filter(|s| s.supported())
            .context("unknown study spell")?;
        let rules = spell.rules.as_ref().context("missing study rules")?;
        ensure!(
            self.valid_progress()
                && data.spell_teachers_enabled()
                && world.spell_progression()
                && world.learned_spell_level(&self.spell).is_none()
                && spell
                    .lesson_class()
                    .map_or(true, |id| world.can_study_spell_class(id, false))
                && self.valid_duration(world, rules)
                && data
                    .item_ids()
                    .filter_map(|id| data.item_definition(id))
                    .any(|item| item.teaches_spells.contains(&self.spell)),
            "unavailable imported spell study"
        );
        Ok(())
    }
}

impl BnSave {
    pub fn spell_study(&self) -> Option<&NativeSpellStudy> {
        self.spell_study.as_ref()
    }

    pub(super) fn read_spell_study(&mut self, current: &Value, preview: &World<'_>) {
        match NativeSpellStudy::read(current).and_then(|study| {
            study.validate(self)?;
            study.check(preview)?;
            Ok(study)
        }) {
            Ok(study) => self.spell_study = Some(study),
            Err(_) => {
                self.warnings
                    .insert("An unsupported BN spell study activity was omitted.".into());
            }
        }
    }
}
