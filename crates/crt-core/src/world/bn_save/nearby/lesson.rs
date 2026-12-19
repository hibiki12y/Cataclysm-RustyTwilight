//! BN stores a lesson on the student. The teacher's current dialogue and
//! mission selection can already refer to a different job when it is saved.
use super::{BnSave, World};
use crate::{world::magic::level_for_experience, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Original BN work units, before CRT starts its own clock. The source does
/// not retain a payment, a start time or the rates used on previous turns.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeLesson {
    pub teacher: i32,
    pub subject: String,
    pub total: u32,
    pub remaining: u32,
    pub paused: bool,
    /// `ACT_TRAIN.values[0]` stores the original difference in spell levels.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expert: Option<u8>,
}

impl NativeLesson {
    fn read(row: &Value, paused: bool, save: &BnSave) -> Result<Self> {
        // ACT_TRAIN uses the old activity layout. Automatic interruptions
        // and actor-specific payloads need their own resumption semantics.
        ensure!(
            row["actor"].is_null()
                && row.get("position").map_or(true, |v| v == 0)
                && row.get("auto_resume").map_or(true, |v| v == false)
                && row
                    .get("targets")
                    .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty)),
            "unsupported BN training activity"
        );
        let subject = row["name"].as_str().context("missing BN lesson subject")?;
        ensure!(subject.len() <= 128, "invalid BN lesson subject");
        let teacher = i32::deserialize(&row["index"])?;
        let resident = save
            .native_areas()
            .flat_map(|a| &a.actors.residents)
            .find(|npc| npc.id == teacher)
            .and_then(|n| n.state.as_ref())
            .context("missing BN instructor")?;
        let spell = !resident.skills.contains_key(subject)
            && !resident.styles.iter().any(|s| s == subject)
            && resident
                .instructor
                .as_ref()
                .is_some_and(|r| r.spells.contains_key(subject));
        let values = row
            .get("values")
            .map(Vec::<u8>::deserialize)
            .transpose()?
            .unwrap_or_default();
        let expert = match (spell, values.as_slice()) {
            (true, [n]) if *n > 0 => Some(*n),
            (false, [] | [1]) => None,
            _ => anyhow::bail!("invalid lesson expertise"),
        };
        Ok(Self {
            teacher,
            expert,
            subject: subject.into(),
            total: u32::deserialize(&row["moves_total"])?,
            remaining: u32::deserialize(&row["moves_left"])?,
            paused,
        })
    }

    /// ACT_TRAIN keeps its original duration and multiplier even if a book
    /// or another activity has advanced the student since enrollment.
    pub(in crate::world) fn starting_spell_level(
        &self,
        teacher: u8,
        current: Option<u8>,
    ) -> Result<Option<u8>> {
        let expert = self
            .expert
            .filter(|&n| n > 0)
            .context("missing spell multiplier")?;
        if self.total == 3600 * MOVES_PER_TURN {
            let level = teacher
                .checked_sub(expert)
                .context("invalid spell multiplier")?;
            ensure!(Some(level) <= current, "student lost a known spell level");
            Ok(Some(level))
        } else {
            ensure!(
                expert == 1
                    && self.total % MOVES_PER_TURN == 0
                    && (7200 * MOVES_PER_TURN..=21600 * MOVES_PER_TURN).contains(&self.total),
                "invalid introductory spell lesson"
            );
            Ok(None)
        }
    }

    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        ensure!(
            save.native_records
                && save.includes_missions()
                && save.includes_actors()
                && self.teacher > 0
                && !self.subject.trim().is_empty()
                && self.subject.len() <= 128
                && !self.subject.chars().any(char::is_control)
                && (1..=self.total).contains(&self.remaining),
            "invalid BN lesson"
        );
        let teacher = save
            .native_areas()
            .flat_map(|area| &area.actors.residents)
            .find(|npc| npc.id == self.teacher)
            .and_then(|npc| npc.state.as_ref())
            .context("BN teacher outside the imported areas")?;
        // train_finish resolves a skill before a martial art. Spells also
        // use ACT_TRAIN but have a different payload and completion action.
        if self.expert.is_some() {
            let xp = teacher
                .instructor
                .as_ref()
                .and_then(|r| r.spells.get(&self.subject))
                .context("BN spell missing from teacher")?;
            let student = save
                .progress
                .as_ref()
                .and_then(|p| p.spells.get(&self.subject));
            ensure!(
                !teacher.skills.contains_key(&self.subject)
                    && !teacher.styles.contains(&self.subject),
                "ambiguous BN spell lesson"
            );
            self.starting_spell_level(
                level_for_experience(*xp),
                student.copied().map(level_for_experience),
            )?;
            return Ok(());
        }
        let seconds = if let Some(&level) = teacher.skills.get(&self.subject) {
            let student = save.profile.skills.get(&self.subject).copied().unwrap_or(0);
            ensure!(
                student < level && student < 10,
                "unavailable BN skill lesson"
            );
            (60 + 30 * u32::from(student))
                .checked_sub(u32::from(level))
                .context("invalid BN lesson duration")?
        } else {
            ensure!(
                teacher.styles.contains(&self.subject) && !save.styles.contains(&self.subject),
                "unavailable BN martial art lesson"
            );
            30 * 60
        };
        ensure!(
            self.total == seconds * MOVES_PER_TURN,
            "invalid BN lesson duration"
        );
        Ok(())
    }
}

impl BnSave {
    pub(super) fn read_lesson(&mut self, player: &Value) {
        // Only the front of the backlog can be resumed by talking to an
        // instructor. Never search deeper or turn a paused class into a live one.
        let current = &player["activity"];
        let pending = &player["backlog"][0];
        let (row, paused) = if current["type"] == "ACT_TRAIN" {
            (current, false)
        } else if pending["type"] == "ACT_TRAIN" {
            (pending, true)
        } else {
            return;
        };
        // An invalid or out-of-area optional activity should not make the
        // rest of a BN world unreadable. A CRT checkpoint is validated strictly.
        match NativeLesson::read(row, paused, self).and_then(|lesson| {
            lesson.validate(self)?;
            Ok(lesson)
        }) {
            Ok(lesson) => self.native_lesson = Some(lesson),
            Err(_) => self.omit_lesson(),
        }
    }

    fn omit_lesson(&mut self) {
        self.native_lesson = None;
        self.warnings.insert(
            "An unsupported BN lesson or a lesson without an imported teacher was omitted.".into(),
        );
    }

    /// Only the original BN import can discard a bad activity. Normalized
    /// saves still have to pass the strict checks in enable_native_training.
    pub(super) fn check_spell_lesson(&mut self, preview: &mut World<'_>) -> Result<()> {
        let Some(lesson) = self.native_lesson().filter(|l| l.expert.is_some()) else {
            return Ok(());
        };
        preview.import_bn_save(self)?;
        let offer = self
            .native_areas()
            .flat_map(|area| &area.actors.residents)
            .find(|npc| npc.id == lesson.teacher)
            .and_then(|npc| npc.state.as_ref()?.instructor.as_ref())
            .and_then(|record| record.spells.get(&lesson.subject))
            .and_then(|&xp| preview.teacher_spell(&lesson.subject, xp, Some(lesson)));
        if !offer
            .is_some_and(|row| row.required == lesson.total && Some(row.expert) == lesson.expert)
        {
            self.omit_lesson();
        }
        Ok(())
    }

    pub fn native_lesson(&self) -> Option<&NativeLesson> {
        self.native_lesson.as_ref()
    }

    /// Resolve after populating every imported floor. CRT assigns its own
    /// resident numbers, and a distant teacher can still have a pending lesson.
    pub fn native_lesson_teacher(&self, world: &World<'_>) -> Option<u32> {
        let template = format!("bn_resident_{}", self.native_lesson()?.teacher);
        world
            .npcs()
            .find(|n| n.native_contact.is_some() && n.template == template)
            .map(|n| n.id)
    }
}

#[cfg(test)]
mod tests;
