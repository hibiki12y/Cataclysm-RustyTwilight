//! Imported ACT_TRAIN has no quest slot. Construct the initial lesson once
//! from the original resident and student. Event replay starts from this
//! same point, without replaying a report, payment or previous study time.
use super::{Enrollment, SkillLesson, World};
use crate::{community::CommunityCatalog, BnSave, Catalog};
use anyhow::{ensure, Context, Result};

impl CommunityCatalog {
    pub(in crate::world) fn supports_lesson(&self, data: &Catalog, id: &str) -> bool {
        self.0.skills.contains_key(id) || data.martial_style(id).is_some()
    }
}

impl World<'_> {
    /// Link an imported lesson after all native residents and their skills
    /// have been registered. The teacher may be on a different map.
    pub fn enable_native_training(&mut self, save: &BnSave) -> Result<()> {
        let Some(native) = save.native_lesson() else {
            return Ok(());
        };
        ensure!(
            self.elapsed_moves == 0 && self.style_training_enabled(),
            "missing BN lesson rules"
        );
        let id = save
            .native_lesson_teacher(self)
            .context("missing BN teacher")?;
        let npc = self.npc(id).context("invalid BN teacher")?;
        let c = self.community.as_ref().context("missing community")?;
        let key = &native.subject;
        let subject = if let Some((_, _, teacher)) = c
            .teacher_levels(npc)
            .and_then(|mut rows| rows.find(|(skill, _, _)| *skill == key))
        {
            Enrollment::Skill {
                skill: key.clone(),
                student: self.skill(key),
                teacher,
            }
        } else {
            ensure!(
                self.map.catalog().martial_style(key).is_some()
                    && !self.knows_style(key)
                    && c.teacher_styles(npc)
                        .is_some_and(|styles| styles.contains(key)),
                "unavailable BN style lesson"
            );
            Enrollment::Style { style: key.clone() }
        };
        ensure!(
            subject.required() == Some(native.total)
                && (1..=native.total).contains(&native.remaining),
            "BN lesson duration mismatch"
        );
        let state = &mut self.community.as_mut().expect("instructors enabled").state;
        let events = state.events.as_mut().context("missing mission events")?;
        let lessons = events.lessons.as_mut().context("missing lesson rules")?;
        ensure!(
            events.history.is_empty() && lessons.is_empty(),
            "BN lesson already initialized"
        );
        lessons.insert(
            id,
            SkillLesson {
                mission: None,
                subject,
                required: native.total,
                worked: native.total - native.remaining,
                xp: 0,
                started_at: 0,
                last_session: None,
                finished_at: None,
                last_rate: None,
            },
        );
        Ok(())
    }
}
