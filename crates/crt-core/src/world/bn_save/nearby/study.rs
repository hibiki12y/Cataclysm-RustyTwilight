//! ACT_STUDY_SPELL records a spell and work units, but no item reference.
//! BN marks it non-suspendable. Only the current activity can still run.
use super::{BnSave, World};
use crate::world::magic::{
    experience_for_level, experience_limit, learning_moves, level_for_experience,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// BN applies study XP on every turn. The skill award is deferred
/// until the session ends, so it still needs the whole running total.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSpellPractice {
    pub until_level: bool,
    pub earned: u32,
    pub levels: u8,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_report: Option<u32>,
    /// Timed practice keeps awarding XP after reaching the spell cap.
    /// Preserve the native total only if the ordinary imported book lost it.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub uncapped_xp: Option<u32>,
}

impl NativeSpellPractice {
    /// Even at the maximum supported stats and difficulty, BN's
    /// roll_remainder(exp_modifier / 6) awards at most one XP per tick.
    fn valid_counters(self, turns: u32) -> bool {
        if self.earned > turns || turns > i32::MAX as u32 {
            return false;
        }
        let since = turns % 600;
        match self.last_report {
            None => turns < 600,
            Some(total) => {
                turns >= 600
                    && total <= turns - since
                    && total <= self.earned
                    && self.earned - total <= since
            }
        }
    }

    /// The native spell book already includes this session's XP.
    fn starting_level(self, current: u32) -> Option<u8> {
        let raw = self.uncapped_xp.unwrap_or(current);
        let initial = level_for_experience(raw.checked_sub(self.earned)?);
        if self.uncapped_xp.is_some() {
            let cap = level_for_experience(current);
            if self.until_level
                || raw <= current
                || raw > i32::MAX as u32
                || experience_for_level(cap) != current
                || initial >= cap
            {
                return None;
            }
        }
        (level_for_experience(raw) - initial == self.levels).then_some(initial)
    }
}

/// Initial progress in the source world. Later CRT turns are tracked separately.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeSpellStudy {
    pub spell: String,
    pub required: u32,
    pub remaining: u32,
    pub turns: u32,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub practice: Option<NativeSpellPractice>,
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
                    .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty))),
            "unsupported BN spell study"
        );
        // The first do_turn adds the tick counter. Interrupted readings
        // have a nonzero darkness flag and no resumable activity.
        let values = row["values"]
            .as_array()
            .context("missing BN study counters")?;
        ensure!(
            matches!(values.len(), 3..=5) && values[2] == 0,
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
        let [mode, action] = <[String; 2]>::deserialize(&row["str_values"])?;
        let practice = match (mode.as_str(), action.as_str()) {
            ("", "learn") if values[0] == 0 && values[1] == 0 && values.len() <= 4 => None,
            ("" | "gain_level", "study") => Some(NativeSpellPractice {
                until_level: mode == "gain_level",
                earned: u32::deserialize(&values[0])?,
                levels: u8::deserialize(&values[1])?,
                last_report: values.get(4).map(u32::deserialize).transpose()?,
                uncapped_xp: None,
            }),
            _ => anyhow::bail!("invalid BN spell study mode"),
        };
        Ok(Self {
            practice,
            spell: String::deserialize(&row["name"])?,
            required: u32::deserialize(&row["moves_total"])?,
            remaining: u32::deserialize(&row["moves_left"])?,
            turns,
        })
    }

    fn valid_progress(&self) -> bool {
        if let Some(practice) = self.practice {
            if !practice.valid_counters(self.turns) {
                return false;
            }
            if practice.until_level {
                // BN sets a sentinel on entry and resets the remaining
                // work after every tick that failed to reach a new level.
                return practice.levels == 0
                    && self.required == 10_100
                    && self.remaining == if self.turns == 0 { 10_100 } else { 1_000_000 };
            }
            if !matches!(
                self.required,
                180_000 | 360_000 | 720_000 | 1_440_000 | 2_880_000
            ) {
                return false;
            }
        }
        // Activity speed can change. Every completed tick spends at least
        // one work unit, but the current speed cannot explain earlier ticks.
        (learning_moves(0, 1, 0)..=i32::MAX as u32).contains(&self.required)
            && (1..=self.required).contains(&self.remaining)
            && (self.remaining == self.required) == (self.turns == 0)
            && self.turns <= self.required - self.remaining
    }

    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        let progress = save.progress.as_ref().context("missing BN spell book")?;
        let xp = progress.spells.get(&self.spell).copied();
        let valid_book = match (self.practice, xp) {
            (None, None) => true,
            (Some(p), Some(current)) => p.starting_level(current).is_some(),
            _ => false,
        };
        ensure!(
            save.native_records
                && save.native_lesson().map_or(true, |lesson| lesson.paused)
                && valid_book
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
            || self.turns > 0
                && world
                    .stat_range()
                    .any(|int| (0..=10).any(|level| matches(int, level)))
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
        let eligible = match self.practice {
            Some(p) => world
                .spell_progress(&self.spell)
                .filter(|current| p.uncapped_xp.is_none() || current.xp == experience_limit(spell))
                .and_then(|current| p.starting_level(current.xp))
                .is_some_and(|start| start < spell.level_cap),
            None => {
                world.learned_spell_level(&self.spell).is_none()
                    && spell
                        .lesson_class()
                        .map_or(true, |id| world.can_study_spell_class(id, false))
                    && self.valid_duration(world, rules)
            }
        };
        ensure!(
            self.valid_progress()
                && data.spell_teachers_enabled()
                && world.spell_progression()
                && eligible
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

    /// A clipped spell other than the one being practised still needs a
    /// warning. Resident books are checked separately when loading areas.
    pub(super) fn retained_practice_xp(&self, player: &Value) -> bool {
        let Some(study) = self
            .spell_study()
            .filter(|s| s.practice.is_some_and(|p| p.uncapped_xp.is_some()))
        else {
            return false;
        };
        let progress = self.progress.as_ref().expect("validated study");
        player["magic"]["spellbook"].as_array().is_some_and(|rows| {
            rows.iter().all(|row| {
                let Some(id) = row["id"].as_str() else {
                    return false;
                };
                id == study.spell || progress.spells.get(id).map_or(true, |&xp| row["xp"] == xp)
            })
        })
    }

    pub(super) fn read_spell_study(&mut self, player: &Value, preview: &World<'_>) {
        match NativeSpellStudy::read(&player["activity"]).and_then(|mut study| {
            if let Some(practice) = &mut study.practice {
                let raw = player["magic"]["spellbook"]
                    .as_array()
                    .and_then(|book| book.iter().find(|row| row["id"] == study.spell))
                    .context("missing BN practice XP")?;
                let xp = u32::deserialize(&raw["xp"])?;
                let current = preview
                    .spell_progress(&study.spell)
                    .context("unknown BN practice spell")?;
                practice.uncapped_xp = (xp > current.xp).then_some(xp);
            }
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
