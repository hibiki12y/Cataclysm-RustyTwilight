//! Work that something disturbed, where the world keeps no paused work. BN
//! holds its activity while it asks, so an answer comes before any time
//! passes. Work that goes on therefore ends at the same clock as work that
//! nothing disturbed.
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

use super::{gates, vehicles::VehicleJob, World};
use crate::Point;

/// Work that takes a fixed time.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkSpan {
    at: u64,
    moves: u32,
    /// How much of `moves` had passed when something disturbed it.
    spent: u32,
}

impl WorkSpan {
    pub(super) fn new(at: u64, moves: u32) -> Self {
        Self {
            at,
            moves,
            spent: 0,
        }
    }

    /// When the work began.
    pub fn began(&self) -> u64 {
        self.at
    }

    /// The time from its start to its end.
    pub(super) fn moves(&self) -> u32 {
        self.moves
    }

    pub(super) fn left(&self) -> u32 {
        self.moves.saturating_sub(self.spent)
    }

    /// The same work, taken up again later.
    pub(super) fn resumed(self, now: u64) -> Self {
        Self {
            at: now.saturating_sub(self.spent.into()),
            ..self
        }
    }

    pub(super) fn valid(&self) -> bool {
        self.spent <= self.moves
    }

    /// Whether it stopped at this moment.
    fn paused(&self, now: u64) -> bool {
        self.spent <= self.moves && self.at.checked_add(self.spent.into()) == Some(now)
    }
}

/// Work that can go on, and what its end needs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Disturbed {
    /// The chapter of a martial arts manual.
    Manual { book: u64, span: WorkSpan },
    /// A spell that is new, or practice in a game without a journal of it.
    Spell {
        book: u64,
        spell: String,
        span: WorkSpan,
    },
    /// The last session in the journal of spell practice, which has the rest.
    Practice { book: u64, spell: String },
    /// The winch of the garage door on a ranch.
    Winch { control: Point, span: WorkSpan },
    /// The starter of the vehicle that the survivor drives.
    Engine { vehicle: u32, span: WorkSpan },
    /// Work on a part of a vehicle.
    Vehicle(VehicleJob),
    /// A lesson, which has a record of its progress.
    Lesson { teacher: u32 },
}

/// How far a reading has come since its first turn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StudyReport {
    pub complete: bool,
    pub moves: u64,
    /// What practice has brought. None for something new.
    pub experience: Option<u32>,
}

impl World<'_> {
    /// Keep work that something disturbed for [`World::take_disturbed`].
    pub(super) fn pause_work(&mut self, work: Disturbed) {
        let asks = self.in_wave(gates::LOST_WORK_ASKS) && self.hp > 0;
        self.disturbed = Some(work).filter(|work| asks && self.can_go_on(work));
    }

    /// The work that the last action did not finish. [`World::read_on`],
    /// [`World::winch_on`], [`World::start_on`], [`World::vehicle_work_on`] or
    /// [`NpcAction::ResumeLesson`] goes on with it.
    ///
    /// [`NpcAction::ResumeLesson`]: crate::world::community::NpcAction::ResumeLesson
    pub fn take_disturbed(&mut self) -> Option<Disturbed> {
        self.disturbed.take()
    }

    /// Whether [`World::take_disturbed`] has something.
    pub fn disturbed(&self) -> bool {
        self.disturbed.is_some()
    }

    /// Whether something disturbed this work just now and it can go on.
    pub fn can_go_on(&self, work: &Disturbed) -> bool {
        let now = self.elapsed_moves;
        let teaches = |book: u64, spell: &str| {
            self.instance(book)
                .filter(|it| it.position.is_none())
                .and_then(|it| self.map.catalog().definition_for_item(it.kind))
                .is_some_and(|def| def.teaches_spells.iter().any(|id| id == spell))
        };
        match work {
            Disturbed::Manual { book, span } => {
                span.paused(now)
                    && self.martial_manual(*book).is_some_and(|style| {
                        !self.knows_style(&style.id) && !self.studying_style(&style.id)
                    })
            }
            Disturbed::Spell { book, spell, span } => {
                span.paused(now) && teaches(*book, spell) && self.can_study_spell(spell)
            }
            Disturbed::Practice { book, spell } => {
                teaches(*book, spell) && self.disturbed_practice(spell).is_some()
            }
            Disturbed::Winch { control, span } => span.paused(now) && self.at_winch(*control),
            Disturbed::Engine { vehicle, span } => {
                span.paused(now) && self.can_start_engine(*vehicle)
            }
            Disturbed::Vehicle(job) => job.span().paused(now) && self.at_vehicle_job(job),
            Disturbed::Lesson { teacher } => {
                self.pending_lesson(*teacher).is_some() && self.can_talk(*teacher).is_ok()
            }
        }
    }

    pub(super) fn ensure_can_go_on(&self, work: &Disturbed) -> Result<()> {
        ensure!(
            self.hp > 0 && self.can_go_on(work),
            "this work cannot go on"
        );
        Ok(())
    }

    /// Go on with a reading at the moment when something disturbed it.
    pub fn read_on(&mut self, reading: &Disturbed) -> Result<StudyReport> {
        self.ensure_can_go_on(reading)?;
        match reading {
            Disturbed::Manual { book, span } => Ok(StudyReport {
                complete: self.read_manual_chapter(*book, *span)?,
                moves: self.elapsed_moves - span.at,
                experience: None,
            }),
            Disturbed::Spell { book, spell, span } => {
                let before = self.spell_progress(spell).map(|p| p.xp);
                let complete = self.read_spell_chapter(*book, spell, *span)?;
                let after = self.spell_progress(spell).map(|p| p.xp);
                Ok(StudyReport {
                    complete,
                    moves: self.elapsed_moves - span.at,
                    experience: before.zip(after).map(|(before, after)| after - before),
                })
            }
            Disturbed::Practice { book, spell } => self.practice_on(*book, spell),
            _ => bail!("not a book"),
        }
    }

    /// Let the rest of the work pass with `advance`. False if it is not done,
    /// or if damage spoiled this part of it. An answer to the question has
    /// accepted all damage before.
    pub(super) fn pass_span(
        &mut self,
        span: &mut WorkSpan,
        advance: impl FnOnce(&mut Self, u32) -> Result<()>,
    ) -> Result<bool> {
        let left = span.left();
        if left == 0 {
            return Ok(self.hp > 0);
        }
        let start = self.elapsed_moves;
        self.reset_aim();
        self.running = false;
        advance(self, left)?;
        span.spent += u32::try_from(self.elapsed_moves - start)?;
        Ok(self.hp > 0 && self.damage_taken == 0 && span.left() == 0)
    }

    pub(super) fn read_chapter(&mut self, span: &mut WorkSpan) -> Result<bool> {
        let accepted = span.left() == 0;
        let done = self.pass_span(span, |world, left| {
            world.restful(|w| w.advance_tending_activity(left))
        })?;
        Ok(done && (accepted || self.blocked_damage == 0))
    }
}
