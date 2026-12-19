//! A reward lesson uses the giver's live skill, completes the selected
//! assignment once and consumes activity time. A later study period only
//! advances that lesson. It never reports the replacement quest.
use super::{EventState, MissionDefinition, Phase, Step, World};
use crate::{character::Training, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SESSION: u32 = 30 * MOVES_PER_TURN;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Enrollment {
    skill: String,
    student: u8,
    teacher: u8,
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
    pub(super) after_report: bool,
}

/// Work is measured in activity moves. Wall time is charged separately
/// according to the survivor's speed, intelligence and melee skill.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SkillLesson {
    pub mission: String,
    pub skill: String,
    pub teacher: u8,
    pub student: u8,
    pub required: u32,
    pub worked: u32,
    pub xp: u32,
    pub started_at: u64,
    pub last_session: Option<u64>,
    pub finished_at: Option<u64>,
    pub last_rate: Option<u32>,
}

impl Enrollment {
    fn required(&self) -> Option<u32> {
        if self.student >= self.teacher || self.student >= 10 {
            return None;
        }
        (60 + 30 * u32::from(self.student))
            .checked_sub(u32::from(self.teacher))
            .filter(|&s| s > 0)
            .map(|s| s * MOVES_PER_TURN)
    }

    pub(super) fn matches_student(&self, training: Option<&Training>) -> bool {
        training.is_some_and(|t| self.student <= t.level(&self.skill))
    }

    pub(super) fn matches_teacher(&self, c: &super::super::Community, npc: &super::Npc) -> bool {
        c.teacher_levels(npc).is_some_and(|mut rows| {
            rows.any(|(id, _, level)| id == self.skill && level == self.teacher)
        })
    }
}

impl Study {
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
        let level = student.level(&lesson.skill);
        ensure!(
            self.level <= level && self.melee <= student.level("melee"),
            "lesson exceeds current skills"
        );
        if lesson.xp > 0 {
            // Earlier levels already contributed to a promotion. At the
            // current level, exercise from every lesson must still be present.
            let awarded = awards
                .entry((lesson.skill.clone(), self.level))
                .or_default();
            *awarded = awarded
                .checked_add(u64::from(lesson.xp))
                .context("lesson XP overflow")?;
            if self.level == level {
                ensure!(
                    student
                        .practice
                        .get(&lesson.skill)
                        .is_some_and(|&xp| u64::from(xp) >= *awarded),
                    "missing lesson exercise"
                );
            }
        }
        Ok(())
    }
}

impl SkillLesson {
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

    fn apply(&mut self, at: u64, work: Study) -> Result<()> {
        let rate = Self::rate(work.speed, work.intelligence, work.melee);
        let limit = self.duration(rate).min(SESSION);
        ensure!(
            self.finished_at.is_none()
                && at > self.started_at
                && work.level >= self.student
                && work.level <= 10
                && work.speed > 0
                && work.speed <= 100_000
                && (1..=20).contains(&work.intelligence)
                && work.melee <= 10
                && (!work.after_report || self.last_session.is_none())
                && work.elapsed > 0
                && work.elapsed <= limit
                && (work.interrupted || work.elapsed == limit),
            "invalid training session"
        );
        // A blow, hazard or departing teacher cancels that tick. Keep
        // completed ticks and never grant XP when the last one was cut short.
        let ticks = (work.elapsed - u32::from(work.interrupted)) / MOVES_PER_TURN;
        self.worked = (self.worked + ticks * rate).min(self.required);
        self.last_session = Some(at);
        self.last_rate = Some(rate);
        if self.remaining() == 0 {
            self.finished_at = Some(
                at.checked_add(u64::from(work.elapsed))
                    .context("invalid training time")?,
            );
            if work.level < 10 {
                self.xp = 100 * (u32::from(work.level) + 1);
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
        let lessons = self.lessons.as_mut().context("reward lessons disabled")?;
        ensure!(
            step.phase == Phase::Report
                && !step.unpaid
                && def.generic_rewards
                && lessons
                    .get(&step.giver)
                    .map_or(true, |l| l.finished_at.is_some()),
            "no training reward"
        );
        let lesson = SkillLesson {
            mission: def.id.clone(),
            skill: choice.skill.clone(),
            teacher: choice.teacher,
            student: choice.student,
            required: choice.required().context("invalid lesson")?,
            worked: 0,
            xp: 0,
            started_at: step.at,
            last_session: None,
            finished_at: None,
            last_rate: None,
        };
        lessons.insert(step.giver, lesson);
        Ok(())
    }

    pub(super) fn study_step(&mut self, event: &Step, work: Study) -> Result<u64> {
        let lesson = self
            .lessons
            .as_mut()
            .and_then(|l| l.get_mut(&event.giver))
            .context("missing lesson")?;
        ensure!(
            event.uid.is_none()
                && event.mission == lesson.mission
                && !event.unpaid
                && event.lesson.is_none()
                && event.pet_zone.is_none(),
            "invalid lesson owner"
        );
        lesson.apply(event.at, work)?;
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
        self.lessons().is_some()
            && self.pending_lesson(id).is_none()
            && self
                .npc(id)
                .and_then(|n| n.quests().nth(index))
                .is_some_and(|q| q.status == super::QuestStatus::Active)
            && self
                .npc_quest_at(id, index)
                .is_some_and(|d| d.generic_rewards)
            && self.teachable_skills(id).is_some_and(|rows| {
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
        let row = self
            .teachable_skills(id)
            .and_then(|rows| rows.into_iter().find(|r| r.id == skill))
            .context("unknown teacher skill")?;
        let choice = Enrollment {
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
        after_report: bool,
    ) -> Result<()> {
        self.can_talk(id)?;
        let lesson = self.pending_lesson(id).context("no unfinished lesson")?;
        let skill = lesson.skill.clone();
        let mission = lesson.mission.clone();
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
        let moves = lesson
            .duration(SkillLesson::rate(speed, intelligence, melee))
            .min(SESSION);
        let at = self.elapsed_moves;
        self.reset_aim();
        self.running = false;
        let finished = self.advance_guided_activity(moves, |w| w.can_talk(id).is_ok())?;
        let work = Study {
            elapsed: u32::try_from(self.elapsed_moves - at)?,
            speed,
            intelligence,
            level: self.skill(&skill),
            melee,
            interrupted: !finished,
            after_report,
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
        };
        let events = self
            .community
            .as_mut()
            .expect("community")
            .state
            .events
            .as_mut()
            .expect("lesson");
        events.study_step(&step, work)?;
        events.history.push(step);
        if self.pending_lesson(id).is_none() && work.level < 10 {
            self.finish_skill_lesson(&skill, work.level)?;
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
            .filter(|e| e.giver == id && e.mission == lesson.mission)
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
                work.after_report == reporting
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(student: u8) -> SkillLesson {
        let enrollment = Enrollment {
            skill: "speech".into(),
            student,
            teacher: 5,
        };
        SkillLesson {
            mission: "job".into(),
            required: enrollment.required().unwrap(),
            skill: enrollment.skill,
            teacher: enrollment.teacher,
            student,
            worked: 0,
            xp: 0,
            started_at: 0,
            last_session: None,
            finished_at: None,
            last_rate: None,
        }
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
                    after_report: true,
                    elapsed: SESSION,
                };
                while l.remaining() > 0 {
                    assert_eq!(l.xp, 0);
                    assert_eq!(l.finished_at, None);
                    work.elapsed = l.duration(rate).min(SESSION);
                    l.apply(now, work).unwrap();
                    work.after_report = false;
                    now += u64::from(work.elapsed);
                }
                assert_eq!(l.xp, 100 * (1 + u32::from(level)));
                assert_eq!(now, 100 + u64::from(seconds * MOVES_PER_TURN));
                assert_eq!(l.finished_at, Some(now));
                let paid = l.clone();
                assert!(l.apply(now, work).is_err());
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
            after_report: true,
        };
        l.apply(100, work).unwrap();
        assert_eq!(l.remaining(), 2500);
        work.after_report = false;
        work.interrupted = true;
        work.elapsed = 2500;
        l.apply(3100, work).unwrap();
        assert_eq!((l.remaining(), l.xp, l.finished_at), (100, 0, None));
        work.interrupted = false;
        work.speed = 80;
        work.intelligence = 12;
        work.melee = 5;
        work.elapsed = MOVES_PER_TURN;
        assert_eq!(SkillLesson::rate(80, 12, 0), 83);
        assert_eq!(SkillLesson::rate(80, 12, 5), 101);
        l.apply(5600, work).unwrap();
        assert_eq!((l.remaining(), l.xp, l.finished_at), (0, 100, Some(5700)));
    }
}
