//! Manual and imported sessions share the same per-turn work, experience
//! rolls, interruption rules and replay checks. The clock is relative to
//! the start of the session, which can be later than the import.
use super::World;
use crate::{
    character::Training,
    random::Random,
    world::{
        magic::{experience_for_level, experience_modifier, spell_level},
        STATS,
    },
    Spell, MOVES_PER_TURN,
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
    pub(super) skill: u8,
    pub(super) exercise: u32,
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

pub(super) struct Practice {
    goal: Goal,
    rolls: Random,
    initial: u32,
    prior: u32,
    pub(super) xp: u32,
    difficulty: u8,
    skill: u8,
}

impl Practice {
    pub(super) fn begin(
        work: Option<u32>,
        spell: &Spell,
        xp: u32,
        skill: u8,
        seed: u64,
        prior: u32,
    ) -> Result<Self> {
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let goal = if let Some(units) = work {
            ensure!(units > 0, "empty spell practice");
            Goal::Work(units)
        } else {
            let level = spell_level(spell, xp);
            ensure!(level < spell.level_cap, "cannot advance this spell");
            Goal::Promotion(experience_for_level(level + 1))
        };
        ensure!(skill <= 10, "invalid practice skill");
        Ok(Self {
            goal,
            // A separate stream lets the journal reproduce each roll without
            // simulating intervening combat or any pre-import BN randomness.
            rolls: Random(seed ^ 0x7374_7564_795f_7870),
            initial: xp,
            prior,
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
            !self.done() && STATS.contains(&intelligence),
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

    fn total(&self) -> Result<u32> {
        self.prior
            .checked_add(self.xp - self.initial)
            .context("session XP overflow")
    }

    pub(super) fn replay(&mut self, record: &Record, available: u64) -> Result<()> {
        ensure!(
            record.elapsed > 0 && record.elapsed <= available,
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
                self.tick(period.units, period.intelligence)?;
            }
            previous = Some(period);
        }
        let trailing = record.elapsed - spent;
        ensure!(
            match record.end {
                End::Finished => self.done() && trailing == 0,
                End::Dark => !self.done() && trailing == u64::from(MOVES_PER_TURN),
                End::Interrupted =>
                    !self.done()
                        && record.exercise == 0
                        && (1..=u64::from(MOVES_PER_TURN)).contains(&trailing),
            },
            "invalid practice ending"
        );
        // The largest possible focus modifier is 475%, followed by at
        // most one recovery bonus. A zero-XP session grants no exercise.
        let amount = self.total()?;
        let limit = if record.skill > self.difficulty || record.skill >= 10 {
            0
        } else {
            (u64::from(amount) * 475).div_ceil(100) * 2
        };
        ensure!(u64::from(record.exercise) <= limit, "excess skill exercise");
        Ok(())
    }
}

impl Record {
    pub(super) fn abilities(&self) -> impl Iterator<Item = u8> + '_ {
        self.periods.iter().map(|p| p.intelligence)
    }

    pub(super) fn disturbed(&self) -> bool {
        self.end == End::Interrupted
    }

    pub(super) fn complete(&self) -> bool {
        self.end == End::Finished
    }

    pub(super) fn check_exercise(
        &self,
        skill: &str,
        start: &Training,
        student: &Training,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<()> {
        ensure!(
            (start.level(skill)..=student.level(skill)).contains(&self.skill)
                && (start.is_training(skill) || self.exercise == 0),
            "changed practice skill"
        );
        let total = awards.entry((skill.into(), self.skill)).or_default();
        *total = total
            .checked_add(u64::from(self.exercise))
            .context("practice XP overflow")?;
        if student.level(skill) == self.skill {
            ensure!(
                u64::from(student.practice.get(skill).copied().unwrap_or(0)) >= *total,
                "missing practice exercise"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn run_spell_practice(
        &mut self,
        practice: &mut Practice,
        skill_id: &str,
    ) -> Result<Record> {
        let record = Record {
            elapsed: 0,
            periods: Vec::new(),
            end: End::Interrupted,
            skill: practice.skill,
            exercise: 0,
        };
        self.go_on_practicing(practice, skill_id, record)
    }

    /// Go on with a record that something disturbed, or that is still empty.
    /// The rest of the turn in which it stopped comes first.
    pub(super) fn go_on_practicing(
        &mut self,
        practice: &mut Practice,
        skill_id: &str,
        mut record: Record,
    ) -> Result<Record> {
        let at = self.elapsed_moves - record.elapsed;
        let read: u64 = record.periods.iter().map(|p| u64::from(p.turns)).sum();
        let spent = u32::try_from(record.elapsed - read * u64::from(MOVES_PER_TURN))?;
        let mut turn = MOVES_PER_TURN.saturating_sub(spent);
        self.reset_aim();
        self.running = false;
        loop {
            let light = self.can_read_spellbook();
            let units = practice.work(self.speed());
            let intelligence = self.spell_intelligence();
            let uninterrupted = self.restful(|w| w.advance_tending(turn, |_| true))?;
            turn = MOVES_PER_TURN;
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
        record.elapsed = self.elapsed_moves - at;
        if record.end != End::Interrupted {
            record.exercise = self.practice(skill_id, practice.total()?, practice.difficulty);
        }
        Ok(record)
    }
}
