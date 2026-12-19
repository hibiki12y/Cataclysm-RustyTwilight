//! BN stores a lesson on the student. The teacher's current dialogue and
//! mission selection can already refer to a different job when it is saved.
use super::{BnSave, World};
use crate::MOVES_PER_TURN;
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
}

impl NativeLesson {
    fn read(row: &Value, paused: bool) -> Result<Self> {
        // ACT_TRAIN uses the old activity layout. Automatic interruptions
        // and actor-specific payloads need their own resumption semantics.
        ensure!(
            row["actor"].is_null()
                && row.get("position").map_or(true, |v| v == 0)
                && row.get("auto_resume").map_or(true, |v| v == false)
                && row
                    .get("targets")
                    .map_or(true, |v| v.as_array().is_some_and(Vec::is_empty))
                && row
                    .get("values")
                    .map_or(true, |v| v.as_array().is_some_and(|values| values
                        .is_empty()
                        || (values.len() == 1 && values[0] == 1))),
            "unsupported BN training activity"
        );
        let subject = row["name"].as_str().context("missing BN lesson subject")?;
        ensure!(subject.len() <= 128, "invalid BN lesson subject");
        Ok(Self {
            teacher: i32::deserialize(&row["index"])?,
            subject: subject.into(),
            total: u32::deserialize(&row["moves_total"])?,
            remaining: u32::deserialize(&row["moves_left"])?,
            paused,
        })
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
        match NativeLesson::read(row, paused).and_then(|lesson| {
            lesson.validate(self)?;
            Ok(lesson)
        }) {
            Ok(lesson) => self.native_lesson = Some(lesson),
            Err(_) => {
                self.warnings.insert(
                    "An unsupported BN lesson or a lesson without an imported teacher was omitted."
                        .into(),
                );
            }
        }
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
