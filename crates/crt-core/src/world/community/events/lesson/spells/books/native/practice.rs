//! BN writes spell XP each turn. The skill uses the entire session's
//! earnings once, when study_spell_finish runs, including a dark finish.
use super::{EventState, NativeReading, SpellTraining, World};
use crate::{
    character::Training,
    random::Random,
    world::magic::{experience_for_level, experience_modifier, spell_level},
    Catalog, NativeSpellStudy, Spell, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
enum End {
    Finished,
    Dark,
    Interrupted,
}

/// Store runs of identical work. The skill is constant until the end, but
/// effects can change intelligence or speed while the survivor is reading.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Period {
    units: u32,
    intelligence: u8,
    turns: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub(super) elapsed: u64,
    periods: Vec<Period>,
    end: End,
    skill: u8,
    exercise: u32,
}

impl Record {
    fn push(&mut self, units: u32, intelligence: u8) {
        if let Some(last) = self
            .periods
            .last_mut()
            .filter(|p| p.units == units && p.intelligence == intelligence && p.turns < u16::MAX)
        {
            last.turns += 1;
        } else {
            self.periods.push(Period {
                units,
                intelligence,
                turns: 1,
            });
        }
    }
}

enum Goal {
    Work(u32),
    Promotion(u32),
}

struct Practice {
    goal: Goal,
    rolls: Random,
    initial: u32,
    xp: u32,
    difficulty: u8,
    skill: u8,
}

impl Practice {
    fn begin(
        source: &NativeSpellStudy,
        spell: &Spell,
        xp: u32,
        skill: u8,
        seed: u64,
    ) -> Result<Self> {
        let practice = source.practice.context("missing practice counters")?;
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let goal = if practice.until_level {
            let level = spell_level(spell, xp);
            ensure!(level < spell.level_cap, "cannot advance this spell");
            Goal::Promotion(experience_for_level(level + 1))
        } else {
            Goal::Work(source.remaining)
        };
        ensure!(skill <= 10, "invalid practice skill");
        Ok(Self {
            goal,
            // A separate stream lets the journal reproduce each roll without
            // simulating intervening combat or any pre-import BN randomness.
            rolls: Random(seed ^ 0x7374_7564_795f_7870 ^ u64::from(source.turns).rotate_left(23)),
            initial: xp,
            xp,
            difficulty: rules.difficulty,
            skill,
        })
    }

    fn done(&self) -> bool {
        match self.goal {
            Goal::Work(left) => left == 0,
            Goal::Promotion(target) => self.xp >= target,
        }
    }

    fn work(&self, speed: u32) -> u32 {
        match self.goal {
            Goal::Work(left) => left.min(speed),
            // BN writes a sentinel to moves_left. Only a level gain ends it.
            Goal::Promotion(_) => 0,
        }
    }

    fn tick(&mut self, units: u32, intelligence: u8) -> Result<()> {
        ensure!(
            !self.done() && (1..=20).contains(&intelligence),
            "invalid practice tick"
        );
        match &mut self.goal {
            Goal::Work(left) => {
                ensure!(units != 0 && units <= *left, "excess practice work");
                *left -= units;
            }
            Goal::Promotion(_) => ensure!(units == 0, "timed work during a promotion"),
        }
        let chance = experience_modifier(intelligence, self.difficulty, self.skill) / 6.0;
        let amount = u32::from(self.rolls.uniform() < f64::from(chance));
        self.xp = self
            .xp
            .checked_add(amount)
            .context("practice XP overflow")?;
        Ok(())
    }

    fn total(&self, source: &NativeSpellStudy) -> Result<u32> {
        source
            .practice
            .context("missing practice counters")?
            .earned
            .checked_add(self.xp - self.initial)
            .context("session XP overflow")
    }
}

impl SpellTraining {
    fn active_practice(&self) -> Option<&NativeReading> {
        self.books
            .as_ref()?
            .native
            .as_ref()
            .filter(|r| r.source.practice.is_some())
    }

    /// Reserve the occupied interval before replaying any later paid lesson.
    /// Recompute XP from the original spell book and the recorded working
    /// conditions. The BN counters are already included in the opening XP.
    pub(super) fn replay_practice(
        &mut self,
        data: &Catalog,
        record: &Record,
        now: u64,
    ) -> Result<()> {
        let reading = self.active_practice().context("missing practice source")?;
        let source = &reading.source;
        let id = &source.spell;
        let spell = data.spell(id).context("unknown practice spell")?;
        let xp = self
            .minimum
            .get(id)
            .copied()
            .context("practice of an unknown spell")?;
        let mut practice = Practice::begin(source, spell, xp, record.skill, self.seed)?;
        ensure!(
            record.elapsed > 0 && record.elapsed <= now,
            "unfinished practice"
        );
        let mut spent = 0_u64;
        let mut previous: Option<Period> = None;
        for &period in &record.periods {
            ensure!(
                period.turns > 0
                    && !previous.is_some_and(|p| {
                        p.turns != u16::MAX
                            && p.units == period.units
                            && p.intelligence == period.intelligence
                    }),
                "invalid practice interval"
            );
            spent += u64::from(period.turns) * u64::from(MOVES_PER_TURN);
            ensure!(spent <= record.elapsed, "excess practice turns");
            for _ in 0..period.turns {
                practice.tick(period.units, period.intelligence)?;
            }
            previous = Some(period);
        }
        let trailing = record.elapsed - spent;
        ensure!(
            match record.end {
                End::Finished => practice.done() && trailing == 0,
                End::Dark => !practice.done() && trailing == u64::from(MOVES_PER_TURN),
                End::Interrupted =>
                    !practice.done()
                        && record.exercise == 0
                        && (1..=u64::from(MOVES_PER_TURN)).contains(&trailing),
            },
            "invalid practice ending"
        );
        // The largest possible focus modifier is 475%, followed by at
        // most one recovery bonus. A zero-XP session grants no exercise.
        let amount = practice.total(source)?;
        let limit = if record.skill > practice.difficulty || record.skill >= 10 {
            0
        } else {
            (u64::from(amount) * 475).div_ceil(100) * 2
        };
        ensure!(u64::from(record.exercise) <= limit, "excess skill exercise");
        let id = id.clone();
        self.minimum.insert(id, practice.xp);
        self.books
            .as_mut()
            .and_then(|b| b.native.as_mut())
            .context("missing practice source")?
            .practice = Some(record.clone());
        Ok(())
    }
}

impl EventState {
    pub(in crate::world::community::events) fn check_practice_exercise(
        &self,
        data: &Catalog,
        initial: Option<&Training>,
        current: Option<&Training>,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<()> {
        let Some(reading) = self
            .spell_training
            .as_ref()
            .and_then(SpellTraining::active_practice)
        else {
            return Ok(());
        };
        let Some(record) = &reading.practice else {
            return Ok(());
        };
        let rules = data
            .spell(&reading.source.spell)
            .and_then(|s| s.rules.as_ref())
            .context("unknown practice skill")?;
        let skill = &rules.skill;
        let start = initial.context("missing initial practice skills")?;
        let student = current.context("missing practice skills")?;
        ensure!(
            record.skill == start.level(skill)
                && (start.is_training(skill) || record.exercise == 0),
            "changed practice skill"
        );
        let total = awards.entry((skill.clone(), record.skill)).or_default();
        *total += u64::from(record.exercise);
        if student.level(skill) == record.skill {
            ensure!(
                u64::from(student.practice.get(skill).copied().unwrap_or(0)) >= *total,
                "missing practice exercise"
            );
        }
        ensure!(
            student.experience >= start.experience.saturating_add(u64::from(record.exercise)),
            "missing practice experience"
        );
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn resume_spell_practice(&mut self) -> Result<bool> {
        let lessons = self.spell_lessons().context("missing spell training")?;
        let source = lessons
            .active_practice()
            .context("no active spell practice")?
            .source
            .clone();
        let data = self.map.catalog();
        let spell = data
            .spell(&source.spell)
            .context("unknown practice spell")?;
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let skill = self.skill(&rules.skill);
        let xp = self
            .spell_progress(&source.spell)
            .context("unknown spell")?
            .xp;
        let mut practice = Practice::begin(&source, spell, xp, skill, lessons.seed)?;
        let mut record = Record {
            elapsed: 0,
            periods: Vec::new(),
            end: End::Interrupted,
            skill,
            exercise: 0,
        };
        self.reset_aim();
        self.running = false;
        loop {
            let light = self.can_read_spellbook();
            let units = practice.work(self.speed());
            let intelligence = self.spell_intelligence();
            let uninterrupted = self.advance_guided_activity(MOVES_PER_TURN, |_| true)?;
            if !uninterrupted {
                break;
            }
            if !light || !self.can_read_spellbook() {
                record.end = End::Dark;
                break;
            }
            practice.tick(units, intelligence)?;
            record.push(units, intelligence);
            if practice.done() {
                record.end = End::Finished;
                break;
            }
        }
        let complete = record.end == End::Finished;
        record.elapsed = self.elapsed_moves;
        if record.end != End::Interrupted {
            record.exercise =
                self.practice(&rules.skill, practice.total(&source)?, rules.difficulty);
        }
        let ledger = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")?;
        ledger.minimum.insert(source.spell, practice.xp);
        ledger
            .books
            .as_mut()
            .and_then(|b| b.native.as_mut())
            .context("missing practice source")?
            .practice = Some(record);
        self.finish_spell_lesson()?;
        Ok(complete)
    }
}
