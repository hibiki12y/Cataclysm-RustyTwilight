//! Imported ACT_TRAIN has no quest slot. Construct the initial lesson once
//! from the original resident and student. Event replay starts from this
//! same point, without replaying a report, payment or previous study time.
use super::{Enrollment, SkillLesson, World};
use crate::{community::CommunityCatalog, BnSave, Catalog};
use anyhow::{ensure, Context, Result};

impl CommunityCatalog {
    pub(in crate::world) fn supports_lesson(&self, data: &Catalog, id: &str) -> bool {
        self.0.skills.contains_key(id)
            || data.martial_style(id).is_some()
            || (data.spell_teachers_enabled()
                && data.spell(id).is_some_and(crate::Spell::supported))
    }
}

impl SkillLesson {
    /// The BN resumption check matches the same instructor and subject.
    /// Tuition uses the current student level, which may have increased.
    pub(in crate::world::community::events) fn resume_booking(
        &mut self,
        choice: &Enrollment,
    ) -> Result<()> {
        let matches = match (&self.subject, choice) {
            (
                Enrollment::Skill {
                    skill,
                    student,
                    teacher,
                },
                Enrollment::Skill {
                    skill: current,
                    student: now,
                    teacher: tutor,
                },
            ) => skill == current && teacher == tutor && student <= now && now < tutor && *now < 10,
            (Enrollment::Style { style }, Enrollment::Style { style: current }) => style == current,
            (Enrollment::Spell(saved), Enrollment::Spell(now)) => saved.same_lesson(now),
            _ => false,
        };
        ensure!(
            self.paused
                && matches
                && self.mission.is_none()
                && self.last_session.is_none()
                && self.finished_at.is_none(),
            "invalid suspended lesson"
        );
        self.paused = false;
        Ok(())
    }
}

impl World<'_> {
    /// Opt in after the native activity and the private lesson rules have
    /// been initialized. Old checkpoints keep their original free Z path.
    pub fn enable_resumed_tuition(&mut self, save: &BnSave) -> Result<()> {
        let Some(native) = save.native_lesson().filter(|l| l.paused) else {
            return Ok(());
        };
        let id = save
            .native_lesson_teacher(self)
            .context("missing suspended teacher")?;
        ensure!(
            self.elapsed_moves == 0 && self.private_training_enabled(),
            "missing private lessons"
        );
        let events = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .context("missing mission events")?;
        let lesson = events
            .lessons
            .as_mut()
            .and_then(|m| m.get_mut(&id))
            .context("missing suspended lesson")?;
        ensure!(
            events.history.is_empty()
                && !lesson.paused
                && lesson.mission.is_none()
                && lesson.subject_id() == native.subject
                && lesson.required == native.total
                && lesson.remaining() == native.remaining,
            "changed suspended lesson"
        );
        lesson.paused = true;
        Ok(())
    }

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
        } else if let Some(expert) = native.expert {
            let course = self.imported_spell_subject(id, native)?;
            ensure!(course.expert() == Some(expert), "changed BN spell teacher");
            Enrollment::Spell(course)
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
                paused: false,
                new_spell: false,
            },
        );
        Ok(())
    }
}
