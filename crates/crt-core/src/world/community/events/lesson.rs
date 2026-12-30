//! A reward lesson uses a subject the giver knows, completes the selected
//! assignment once and consumes activity time. A later study period only
//! advances that lesson. It never reports the replacement quest.
mod native;
mod spells;
use super::{EventState, MissionDefinition, Phase, Step, World};
use crate::world::gates;
use crate::{
    character::Training,
    world::{disturbed::Disturbed, STATS},
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
pub(super) use spells::SpellTraining;
use spells::{SpellCourse, SpellFinish};
use std::collections::{BTreeMap, BTreeSet};

const SESSION: u32 = 30 * MOVES_PER_TURN;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub(in crate::world::community) enum Enrollment {
    Skill {
        skill: String,
        student: u8,
        teacher: u8,
    },
    Style {
        style: String,
    },
    Spell(SpellCourse),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Study {
    elapsed: u32,
    speed: u32,
    intelligence: u8,
    level: u8,
    melee: u8,
    interrupted: bool,
    /// The student saw something and learned on. Its second counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    learned_on: bool,
    pub(super) after_report: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) after_private: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    spell: Option<SpellFinish>,
}

/// Work is measured in activity moves. Wall time is charged separately
/// according to the survivor's speed, intelligence and melee skill.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct SkillLesson {
    /// Only a class taken as a mission reward can repeat its success reply.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub mission: Option<String>,
    #[serde(flatten, serialize_with = "Enrollment::write_progress")]
    subject: Enrollment,
    pub required: u32,
    pub worked: u32,
    pub xp: u32,
    pub started_at: u64,
    pub last_session: Option<u64>,
    pub finished_at: Option<u64>,
    pub last_rate: Option<u32>,
    /// Only an untouched BN backlog entry may be requested again in dialogue.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    new_spell: bool,
}

impl Enrollment {
    // The event and progress records in v0.146 wrote the two levels in
    // opposite orders. Preserve both byte sequences for save checksums.
    fn write_progress<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Self::Skill {
                skill,
                teacher,
                student,
            } => {
                let mut map = serializer.serialize_map(Some(3))?;
                map.serialize_entry("skill", skill)?;
                map.serialize_entry("teacher", teacher)?;
                map.serialize_entry("student", student)?;
                map.end()
            }
            Self::Style { .. } | Self::Spell(_) => self.serialize(serializer),
        }
    }

    fn required(&self) -> Option<u32> {
        if let Self::Spell(course) = self {
            return course.duration();
        }
        let Self::Skill {
            student, teacher, ..
        } = *self
        else {
            return Some(30 * 60 * MOVES_PER_TURN);
        };
        if student >= teacher || student >= 10 {
            return None;
        }
        (60 + 30 * u32::from(student))
            .checked_sub(u32::from(teacher))
            .filter(|&s| s > 0)
            .map(|s| s * MOVES_PER_TURN)
    }

    /// The intelligence that set the length of a spell course.
    pub(super) fn intelligence(&self) -> Option<u8> {
        match self {
            Self::Spell(course) => Some(course.intelligence),
            Self::Skill { .. } | Self::Style { .. } => None,
        }
    }

    pub(super) fn matches_student(&self, training: Option<&Training>) -> bool {
        training.is_some_and(|t| match self {
            Self::Skill { student, skill, .. } => *student <= t.level(skill),
            Self::Spell(course) => course.proficiency <= t.level(&course.practice_skill),
            Self::Style { .. } => true,
        })
    }

    pub(super) fn matches_teacher(
        &self,
        c: &super::super::Community,
        npc: &super::Npc,
        data: &crate::Catalog,
    ) -> bool {
        match self {
            Self::Skill { teacher, skill, .. } => c.teacher_levels(npc).is_some_and(|mut rows| {
                rows.any(|(id, _, level)| id == skill && level == *teacher)
            }),
            Self::Spell(course) => course.matches_teacher(data, c, npc),
            Self::Style { style } => c
                .teacher_styles(npc)
                .is_some_and(|list| list.contains(style)),
        }
    }
}

impl Study {
    pub(super) fn abilities(self) -> impl Iterator<Item = u8> {
        [Some(self.intelligence), self.spell.map(|s| s.intelligence)]
            .into_iter()
            .flatten()
    }

    /// No supported action reduces a learned skill. A completed lesson must
    /// still be represented by exercise or a promotion, even if the teacher
    /// has since offered another job.
    pub(super) fn check_student(
        self,
        lesson: &SkillLesson,
        training: Option<&Training>,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<()> {
        let student = training.context("lesson without training")?;
        if let Enrollment::Spell(course) = &lesson.subject {
            ensure!(
                self.melee <= student.level("melee")
                    && self.level <= student.level(&course.practice_skill),
                "invalid spell lesson skills"
            );
            return Ok(());
        }
        let Enrollment::Skill { skill, .. } = &lesson.subject else {
            ensure!(
                self.level == 0 && self.melee <= student.level("melee") && lesson.xp == 0,
                "invalid martial arts lesson"
            );
            return Ok(());
        };
        let level = student.level(skill);
        ensure!(
            self.level <= level && self.melee <= student.level("melee"),
            "lesson exceeds current skills"
        );
        if lesson.xp > 0 {
            // Earlier levels already contributed to a promotion. At the
            // current level, exercise from every lesson must still be present.
            let awarded = awards.entry((skill.clone(), self.level)).or_default();
            *awarded = awarded
                .checked_add(u64::from(lesson.xp))
                .context("lesson XP overflow")?;
            if self.level == level {
                ensure!(
                    student
                        .practice
                        .get(skill)
                        .is_some_and(|&xp| u64::from(xp) >= *awarded),
                    "missing lesson exercise"
                );
            }
        }
        Ok(())
    }
}

impl SkillLesson {
    // As in recruitment events, an empty key means there is no assignment.
    fn event_mission(&self) -> &str {
        self.mission.as_deref().unwrap_or_default()
    }

    pub fn subject_id(&self) -> &str {
        match &self.subject {
            Enrollment::Skill { skill, .. } => skill,
            Enrollment::Style { style } => style,
            Enrollment::Spell(course) => &course.spell,
        }
    }

    pub fn is_style(&self) -> bool {
        matches!(self.subject, Enrollment::Style { .. })
    }

    fn session_limit(&self) -> u32 {
        if self.is_spell() {
            return 300 * MOVES_PER_TURN;
        }
        if self.is_style() {
            60 * MOVES_PER_TURN
        } else {
            SESSION
        }
    }

    pub fn remaining(&self) -> u32 {
        self.required.saturating_sub(self.worked)
    }

    // ACT_TRAIN has one skill modifier (melee) and one stat modifier
    // (INT). BN rolls no dice for either factor.
    fn rate(speed: u32, intelligence: u8, melee: u8) -> u32 {
        let level = f32::from(melee);
        let skill = if melee == 0 {
            1.0
        } else {
            let bonus = 0.02 * level.powi(3) - 0.5 * level.powi(2) + 6.0 * level + 1.0;
            1.0 + bonus.clamp(-75.0, 100.0) / 100.0
        };
        let stat = 1.0 + (f32::from(intelligence) - 8.0).clamp(-75.0, 100.0) / 100.0;
        ((speed as f32 / 100.0 * stat * skill * 100.0).round() as u32).max(1)
    }

    fn duration(&self, rate: u32) -> u32 {
        // BN calls do_turn once per second, including the last partial tick.
        self.remaining().div_ceil(rate) * MOVES_PER_TURN
    }

    fn apply(&mut self, at: u64, work: Study, peak: u8) -> Result<()> {
        let rate = Self::rate(work.speed, work.intelligence, work.melee);
        let limit = self.duration(rate).min(self.session_limit());
        let valid_level = match self.subject {
            Enrollment::Skill { student, .. } => (student..=10).contains(&work.level),
            Enrollment::Style { .. } => work.level == 0,
            Enrollment::Spell(ref course) => (course.proficiency..=10).contains(&work.level),
        };
        ensure!(
            self.finished_at.is_none()
                && (at > self.started_at
                    || (at == 0 && self.mission.is_none() && self.last_session.is_none()))
                && (!work.after_report || self.mission.is_some())
                && valid_level
                && work.speed > 0
                && work.speed <= 100_000
                && STATS.contains(&work.intelligence)
                && work.melee <= 10
                && (!work.after_private || self.mission.is_none())
                && (!(work.after_report || work.after_private) || self.last_session.is_none())
                && work.elapsed > 0
                && work.elapsed <= limit
                && (work.interrupted || work.elapsed == limit)
                && (work.interrupted || !work.learned_on),
            "invalid training session"
        );
        // A blow, hazard or departing teacher cancels that tick. Keep
        // completed ticks and never grant XP when the last one was cut short.
        let cut_short = work.interrupted && !work.learned_on;
        let ticks = (work.elapsed - u32::from(cut_short)) / MOVES_PER_TURN;
        self.worked = (self.worked + ticks * rate).min(self.required);
        self.paused = false;
        self.last_session = Some(at);
        self.last_rate = Some(rate);
        if self.remaining() == 0 {
            self.finished_at = Some(
                at.checked_add(u64::from(work.elapsed))
                    .context("invalid training time")?,
            );
            if matches!(self.subject, Enrollment::Skill { .. }) && work.level < 10 {
                self.xp = Training::lesson_award(work.level, peak);
            }
        }
        Ok(())
    }
}

impl EventState {
    pub(super) fn enroll(&mut self, step: &Step, def: &MissionDefinition) -> Result<()> {
        let Some(choice) = &step.lesson else {
            return Ok(());
        };
        ensure!(
            step.phase == Phase::Report && !step.unpaid && def.generic_rewards,
            "no training reward"
        );
        self.begin_lesson(step, choice, Some(def.id.clone()))
    }

    pub(super) fn begin_lesson(
        &mut self,
        step: &Step,
        choice: &Enrollment,
        mission: Option<String>,
    ) -> Result<()> {
        let lessons = self.lessons.as_mut().context("lessons disabled")?;
        ensure!(
            lessons
                .get(&step.giver)
                .map_or(true, |l| l.finished_at.is_some()),
            "unfinished lesson"
        );
        if let Enrollment::Spell(course) = choice {
            let book = self
                .spell_training
                .as_ref()
                .context("spell training disabled")?;
            ensure!(
                book.admits(course)
                    && !lessons.values().any(|l| l.is_spell()
                        && l.finished_at.is_none()
                        && l.subject_id() == course.spell),
                "unavailable or duplicate spell lesson"
            );
        }
        if let Enrollment::Style { style } = choice {
            let learned = self
                .taught_styles
                .as_ref()
                .context("style training disabled")?;
            ensure!(
                !learned.contains(style)
                    && !lessons
                        .values()
                        .any(|l| l.is_style() && l.subject_id() == style),
                "duplicate martial art lesson"
            );
        }
        let lesson = SkillLesson {
            mission,
            subject: choice.clone(),
            required: choice.required().context("invalid lesson")?,
            worked: 0,
            xp: 0,
            started_at: step.at,
            last_session: None,
            finished_at: None,
            last_rate: None,
            paused: false,
            new_spell: false,
        };
        lessons.insert(step.giver, lesson);
        self.training_cooldown(step.giver, step.at)
    }

    pub(super) fn study_step(
        &mut self,
        event: &Step,
        work: Study,
        training: Option<&Training>,
        data: &crate::Catalog,
    ) -> Result<u64> {
        let lesson = self
            .lessons
            .as_mut()
            .and_then(|l| l.get_mut(&event.giver))
            .context("missing lesson")?;
        ensure!(
            event.uid.is_none()
                && event.mission == lesson.event_mission()
                && !event.unpaid
                && event.lesson.is_none()
                && event.pet_zone.is_none(),
            "invalid lesson owner"
        );
        // Replay uses the original training state, even after promotion
        // has removed this bonus from the student's live skill list.
        let peak = if lesson.is_style() || lesson.is_spell() {
            0
        } else {
            let student = training.context("skill lesson without training")?;
            let skill = lesson.subject_id();
            ensure!(
                work.level >= student.level(skill),
                "lesson below starting level"
            );
            student.recovery_target(skill)
        };
        lesson.apply(event.at, work, peak)?;
        ensure!(
            work.spell.is_some() == (lesson.is_spell() && lesson.finished_at.is_some()),
            "unexpected spell result"
        );
        if let Some(result) = work.spell {
            self.spell_training
                .as_mut()
                .context("spell training disabled")?
                .complete(data, lesson, result, work.level, event.giver)?;
        }
        if lesson.is_style() && lesson.finished_at.is_some() {
            ensure!(
                self.taught_styles
                    .as_mut()
                    .context("style training disabled")?
                    .insert(lesson.subject_id().to_owned()),
                "duplicate martial art"
            );
        }
        event
            .at
            .checked_add(u64::from(work.elapsed))
            .context("invalid study time")
    }
}

impl World<'_> {
    /// Enable only on a new campaign, after teacher levels and quest rules.
    pub fn enable_mission_training(&mut self) -> Result<()> {
        ensure!(
            self.teacher_skills_enabled() && self.elapsed_moves == 0,
            "missing instructors"
        );
        let c = self.community.as_mut().context("missing community")?;
        let events = c.state.events.as_mut().context("missing mission events")?;
        ensure!(
            events.history.is_empty() && events.lessons.is_none() && events.payments.is_some(),
            "invalid lesson setup"
        );
        events.lessons = c.data.0.training_reward.then(BTreeMap::new);
        Ok(())
    }

    pub fn enable_style_training(&mut self) -> Result<()> {
        ensure!(
            self.arts.is_some() && self.elapsed_moves == 0 && self.teacher_skills_enabled(),
            "missing martial arts instructors"
        );
        let state = &mut self.community.as_mut().expect("instructors enabled").state;
        let events = state.events.as_mut().context("missing mission events")?;
        ensure!(
            events.history.is_empty() && events.taught_styles.is_none(),
            "invalid style lesson setup"
        );
        events.taught_styles = events.lessons.is_some().then(BTreeSet::new);
        Ok(())
    }

    pub(in crate::world::community) fn style_training_enabled(&self) -> bool {
        self.community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .is_some_and(|e| e.taught_styles.is_some())
    }

    pub(in crate::world) fn studying_style(&self, style: &str) -> bool {
        self.lessons().is_some_and(|lessons| {
            lessons
                .values()
                .any(|l| l.finished_at.is_none() && l.is_style() && l.subject_id() == style)
        })
    }

    pub(in crate::world::community) fn enroll_style(
        &self,
        id: u32,
        style: &str,
    ) -> Result<Enrollment> {
        ensure!(self.offers_lesson(id, 0), "no reward lesson");
        self.style_subject(id, style)
    }

    pub(in crate::world::community) fn style_subject(
        &self,
        id: u32,
        style: &str,
    ) -> Result<Enrollment> {
        ensure!(
            self.teachable_styles(id)
                .is_some_and(|rows| rows.iter().any(|s| s.id == style))
                || self.pending_lesson(id).is_some_and(|l| {
                    l.paused && l.is_style() && l.subject_id() == style && !self.knows_style(style)
                }),
            "unavailable style lesson"
        );
        Ok(Enrollment::Style {
            style: style.to_owned(),
        })
    }

    fn lessons(&self) -> Option<&BTreeMap<u32, SkillLesson>> {
        self.community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .lessons
            .as_ref()
    }

    pub fn mission_lessons(&self) -> Option<&BTreeMap<u32, SkillLesson>> {
        self.lessons().filter(|l| !l.is_empty())
    }

    pub fn pending_lesson(&self, id: u32) -> Option<&SkillLesson> {
        self.lessons()?.get(&id).filter(|l| l.finished_at.is_none())
    }

    pub fn lesson_duration(&self, lesson: &SkillLesson) -> u32 {
        lesson.duration(SkillLesson::rate(
            self.speed(),
            self.effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence)),
            self.skill("melee"),
        ))
    }

    pub fn offers_lesson(&self, id: u32, index: usize) -> bool {
        if self.mission_claim_exposed(id, index) {
            return false;
        }
        self.lessons().is_some()
            && self.pending_lesson(id).is_none()
            && self
                .npc(id)
                .and_then(|n| n.quests().nth(index))
                .is_some_and(|q| q.status == super::QuestStatus::Active)
            && self
                .npc_quest_at(id, index)
                .is_some_and(|d| d.generic_rewards)
            && self.has_teachable_subject(id)
    }

    pub(super) fn has_teachable_subject(&self, id: u32) -> bool {
        self.teachable_spells(id)
            .is_some_and(|rows| !rows.is_empty())
            || self
                .teachable_styles(id)
                .is_some_and(|rows| !rows.is_empty())
            || self.teachable_skills(id).is_some_and(|rows| {
                rows.iter().any(|r| {
                    r.student < 10 && 60 + 30 * u32::from(r.student) > u32::from(r.teacher)
                })
            })
    }

    pub(in crate::world::community) fn enroll_for(
        &self,
        id: u32,
        skill: &str,
    ) -> Result<Enrollment> {
        ensure!(self.offers_lesson(id, 0), "no reward lesson");
        self.skill_subject(id, skill)
    }

    pub(in crate::world::community) fn skill_subject(
        &self,
        id: u32,
        skill: &str,
    ) -> Result<Enrollment> {
        let row = self
            .teachable_skills(id)
            .and_then(|rows| rows.into_iter().find(|r| r.id == skill))
            .context("unknown teacher skill")?;
        let choice = Enrollment::Skill {
            skill: skill.to_owned(),
            student: row.student,
            teacher: row.teacher,
        };
        ensure!(choice.required().is_some(), "unavailable lesson");
        Ok(choice)
    }

    // A completed task and work on its reward have separate records. Keeping
    // them separate permits a save after an attack, even at a follow-up offer.
    pub(in crate::world::community) fn study_with(
        &mut self,
        id: u32,
        enrolling: bool,
    ) -> Result<()> {
        self.can_talk(id)?;
        let lesson = self.pending_lesson(id).context("no unfinished lesson")?;
        let subject = lesson.subject.clone();
        let mission = lesson.event_mission().to_owned();
        let speed = self.speed();
        let intelligence = self.effective_intelligence(
            self.training()
                .context("training disabled")?
                .stats
                .intelligence,
        );
        // Each confirmation starts a fresh activity, so a change in the
        // student's melee skill between lessons affects this session too.
        let melee = self.skill("melee");
        let remaining = lesson.duration(SkillLesson::rate(speed, intelligence, melee));
        let moves = remaining.min(lesson.session_limit());
        let at = self.elapsed_moves;
        self.reset_aim();
        self.running = false;
        let finished = self.advance_guided_activity(moves, |w| w.can_talk(id).is_ok())?;
        // BN's activity loses nothing while it asks.
        let learned_on = !finished
            && self.in_wave(gates::LOST_WORK_ASKS)
            && self.hp > 0
            && self.can_talk(id).is_ok();
        let passed = u64::from(moves) == self.elapsed_moves - at;
        let finished = finished || learned_on && passed;
        let work = Study {
            elapsed: u32::try_from(self.elapsed_moves - at)?,
            speed,
            intelligence,
            level: match &subject {
                Enrollment::Skill { skill, .. } => self.skill(skill),
                Enrollment::Style { .. } => 0,
                Enrollment::Spell(course) => self.skill(&course.practice_skill),
            },
            melee,
            interrupted: !finished,
            learned_on: learned_on && !finished,
            after_report: enrolling && !mission.is_empty(),
            after_private: enrolling && mission.is_empty(),
            spell: match &subject {
                Enrollment::Spell(course) if finished && remaining == moves => {
                    Some(self.spell_finish(course))
                }
                _ => None,
            },
        };
        let step = Step {
            at,
            giver: id,
            mission,
            uid: None,
            unpaid: false,
            pet_zone: None,
            lesson: None,
            phase: Phase::Study(work),
            claim: None,
        };
        let events = self
            .community
            .as_mut()
            .expect("community")
            .state
            .events
            .as_mut()
            .expect("lesson");
        events.study_step(&step, work, self.training.as_ref(), self.map.catalog())?;
        events.history.push(step);
        if !finished {
            self.pause_work(Disturbed::Lesson { teacher: id });
        }
        if self.pending_lesson(id).is_none() {
            match subject {
                Enrollment::Style { style } => self.finish_style_lesson(&style)?,
                Enrollment::Spell(_) => self.finish_spell_lesson()?,
                Enrollment::Skill { skill, .. } if work.level < 10 => {
                    self.finish_skill_lesson(&skill, work.level)?;
                }
                Enrollment::Skill { .. } => {}
            }
        }
        Ok(())
    }

    /// A later conversation takes time, so it cannot share the last tick
    /// of a study interval. A report for that tick must identify the lesson.
    pub fn just_studied(&self) -> bool {
        self.community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .and_then(|events| events.history.last())
            .is_some_and(|event| {
                matches!(event.phase, Phase::Study(work)
                if event.at.checked_add(u64::from(work.elapsed)) == Some(self.elapsed_moves))
            })
    }

    pub fn confirms_lesson(&self, id: u32, at: u64, reporting: bool) -> bool {
        let Some(lesson) = self.lessons().and_then(|l| l.get(&id)) else {
            return false;
        };
        let Some(event) = self
            .community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .and_then(|e| e.history.last())
            .filter(|e| e.giver == id && e.mission == lesson.event_mission())
        else {
            return false;
        };
        match event.phase {
            // Damage during the hand-in can prevent the first study tick.
            Phase::Report => {
                reporting
                    && lesson.started_at == at
                    && lesson.last_session.is_none()
                    && event.lesson.is_some()
            }
            Phase::Study(work) => {
                !work.after_private
                    && work.after_report == reporting
                    && event.at.checked_add(u64::from(work.elapsed)) == Some(self.elapsed_moves)
                    && if reporting {
                        lesson.started_at == at
                    } else {
                        event.at == at
                    }
            }
            _ => false,
        }
    }
}

impl super::super::State {
    /// Membership is checked again by replaying every report and study
    /// interval. Retain earlier awards when a teacher starts another class.
    pub(in crate::world) fn restore_taught_styles(
        &self,
        known: &mut BTreeSet<String>,
        data: &crate::Catalog,
    ) -> Result<u64> {
        let Some(events) = &self.events else {
            return Ok(0);
        };
        if let Some(styles) = &events.taught_styles {
            for style in styles {
                ensure!(
                    data.martial_style(style).is_some() && known.insert(style.clone()),
                    "unknown or duplicate taught style"
                );
            }
            if let Some(lessons) = &events.lessons {
                for pending in lessons
                    .values()
                    .filter(|l| l.is_style() && l.finished_at.is_none())
                {
                    ensure!(
                        !known.contains(pending.subject_id()),
                        "pending style already known"
                    );
                }
            }
        }
        // Manual study and an instructor's session cannot occupy the same time.
        events
            .history
            .iter()
            .try_fold(0u64, |total, event| match event.phase {
                Phase::Study(work) => total
                    .checked_add(u64::from(work.elapsed))
                    .context("excessive lesson time"),
                _ => Ok(total),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(student: u8) -> SkillLesson {
        let enrollment = Enrollment::Skill {
            skill: "speech".into(),
            student,
            teacher: 5,
        };
        SkillLesson {
            mission: Some("job".into()),
            required: enrollment.required().unwrap(),
            subject: enrollment,
            worked: 0,
            xp: 0,
            started_at: 0,
            last_session: None,
            finished_at: None,
            last_rate: None,
            paused: false,
            new_spell: false,
        }
    }

    /// A new reader must reserialize both legacy records in their original
    /// byte order. Mixing a style and a skill cannot stand for either one.
    #[test]
    fn style_training_preserves_legacy_lesson_checksums() {
        let original = lesson(1);
        let text = r#"{"mission":"job","skill":"speech","teacher":5,"student":1,"required":8500,"worked":0,"xp":0,"started_at":0,"last_session":null,"finished_at":null,"last_rate":null}"#;
        assert_eq!(serde_json::to_string(&original).unwrap(), text);
        assert_eq!(serde_json::from_str::<SkillLesson>(text).unwrap(), original);
        assert_eq!(
            serde_json::to_string(&original.subject).unwrap(),
            r#"{"skill":"speech","student":1,"teacher":5}"#
        );
        for extra in [r#""style":"style_judo","#, r#""bad":true,"#] {
            let mixed = text.replacen('{', &format!("{{{extra}"), 1);
            assert!(serde_json::from_str::<SkillLesson>(&mixed).is_err());
        }
        let mut style = original;
        style.subject = Enrollment::Style {
            style: "style_karate".into(),
        };
        style.required = style.subject.required().unwrap();
        assert_eq!(style.required, 180000);
        let row = serde_json::to_value(&style).unwrap();
        assert_eq!(row["style"], "style_karate");
        for field in ["skill", "teacher", "student"] {
            assert!(row.get(field).is_none());
        }
        assert_eq!(serde_json::from_value::<SkillLesson>(row).unwrap(), style);
    }

    /// The final interrupted tick gives neither a style nor skill XP.
    /// Repeating just that tick completes the thirty-minute activity.
    #[test]
    fn style_training_waits_for_the_last_native_tick() {
        let mut l = lesson(0);
        l.subject = Enrollment::Style {
            style: "style_wingchun".into(),
        };
        l.required = l.subject.required().unwrap();
        let mut work = Study {
            elapsed: 6000,
            speed: 100,
            intelligence: 8,
            level: 0,
            melee: 0,
            interrupted: false,
            learned_on: false,
            after_report: false,
            after_private: false,
            spell: None,
        };
        for period in 0..29 {
            l.apply(100 + period * 6000, work, 0).unwrap();
            assert_eq!(l.finished_at, None);
        }
        work.interrupted = true;
        l.apply(174100, work, 0).unwrap();
        assert_eq!((l.remaining(), l.finished_at, l.xp), (100, None, 0));
        work.elapsed = 100;
        work.interrupted = false;
        l.apply(180100, work, 0).unwrap();
        assert_eq!((l.remaining(), l.finished_at, l.xp), (0, Some(180200), 0));
        assert!(l.apply(180200, work, 0).is_err());
    }

    /// Replay the 16 do_turn measurements from BN ACT_TRAIN with a
    /// level-five tutor. Splitting at 30 s must not round every chunk up.
    #[test]
    fn mission_training_matches_native_ticks_and_finishes_once() {
        for (speed, melee, intelligence, rate, turns) in [
            (100, 0, 8, 100, [55, 85]),
            (100, 1, 8, 107, [52, 80]),
            (100, 5, 8, 121, [46, 71]),
            (100, 0, 12, 104, [53, 82]),
            (80, 0, 8, 80, [69, 107]),
            (120, 0, 8, 120, [46, 71]),
            (80, 3, 6, 90, [62, 95]),
            (120, 5, 14, 154, [36, 56]),
        ] {
            assert_eq!(SkillLesson::rate(speed, intelligence, melee), rate);
            for (level, seconds) in [0, 1].into_iter().zip(turns) {
                let mut l = lesson(level);
                assert_eq!(l.duration(rate), seconds * MOVES_PER_TURN);
                let mut now = 100;
                let mut work = Study {
                    speed,
                    intelligence,
                    melee,
                    level,
                    interrupted: false,
                    learned_on: false,
                    after_report: true,
                    after_private: false,
                    spell: None,
                    elapsed: SESSION,
                };
                while l.remaining() > 0 {
                    assert_eq!(l.xp, 0);
                    assert_eq!(l.finished_at, None);
                    work.elapsed = l.duration(rate).min(SESSION);
                    l.apply(now, work, 0).unwrap();
                    work.after_report = false;
                    now += u64::from(work.elapsed);
                }
                assert_eq!(l.xp, 100 * (1 + u32::from(level)));
                assert_eq!(now, 100 + u64::from(seconds * MOVES_PER_TURN));
                assert_eq!(l.finished_at, Some(now));
                let paid = l.clone();
                assert!(l.apply(now, work, 0).is_err());
                assert_eq!(paid, l);
            }
        }
    }

    /// Losing contact during the final tick leaves one tick to redo.
    /// A separately resumed activity reads the student's new melee level.
    #[test]
    fn mission_training_reprices_a_resumed_final_tick() {
        let mut l = lesson(0);
        let mut work = Study {
            elapsed: SESSION,
            speed: 100,
            intelligence: 8,
            melee: 0,
            level: 0,
            interrupted: false,
            learned_on: false,
            after_report: true,
            after_private: false,
            spell: None,
        };
        l.apply(100, work, 0).unwrap();
        assert_eq!(l.remaining(), 2500);
        work.after_report = false;
        work.interrupted = true;
        work.elapsed = 2500;
        l.apply(3100, work, 0).unwrap();
        assert_eq!((l.remaining(), l.xp, l.finished_at), (100, 0, None));
        work.interrupted = false;
        work.speed = 80;
        work.intelligence = 12;
        work.melee = 5;
        work.elapsed = MOVES_PER_TURN;
        assert_eq!(SkillLesson::rate(80, 12, 0), 83);
        assert_eq!(SkillLesson::rate(80, 12, 5), 101);
        l.apply(5600, work, 0).unwrap();
        assert_eq!((l.remaining(), l.xp, l.finished_at), (0, 100, Some(5700)));
    }
}
