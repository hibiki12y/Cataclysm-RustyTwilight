//! A second reading needs the actual manual. It starts a fresh XP stream
//! and its own exercise award, even if the previous session used this book.
use super::{
    practice::{Practice, Record},
    Readings, SpellTraining, World,
};
use crate::{
    world::disturbed::{Disturbed, StudyReport},
    Catalog, Spell, SpellPracticeDuration, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    pub(super) at: u64,
    manual: String,
    spell: String,
    previous: u32,
    duration: SpellPracticeDuration,
    pub(super) record: Record,
}

fn begin(
    seed: u64,
    at: u64,
    spell: &Spell,
    previous: u32,
    skill: u8,
    duration: SpellPracticeDuration,
) -> Result<Practice> {
    ensure!(
        spell.supported() && previous < crate::world::magic::experience_limit(spell),
        "cannot practice a spell at its maximum level"
    );
    Practice::begin(
        duration.work(),
        spell,
        previous,
        skill,
        seed ^ at.rotate_left(29) ^ 0x626f_6f6b_5f78_7073,
        0,
    )
}

fn taught_by<'a>(data: &'a Catalog, manual: &str, id: &str) -> Result<&'a Spell> {
    ensure!(
        data.item_definition(manual)
            .is_some_and(|d| d.teaches_spells.iter().any(|s| s == id)),
        "the manual does not teach this spell"
    );
    data.spell(id).context("unknown practice spell")
}

impl SpellTraining {
    pub(super) fn replay_manual(
        &mut self,
        session: &Session,
        readings: &Readings<'_>,
        until: u64,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<u64> {
        let id = &session.spell;
        let floor = self
            .minimum
            .get(id)
            .context("practice before learning a spell")?;
        ensure!(
            session.previous >= *floor && (session.at > 0 || session.previous == *floor),
            "invalid experience before spell practice"
        );
        let spell = taught_by(readings.data, &session.manual, id)?;
        let record = &session.record;
        let mut practice = begin(
            self.seed,
            session.at,
            spell,
            session.previous,
            record.skill,
            session.duration,
        )?;
        practice.replay(
            record,
            until
                .checked_sub(session.at)
                .context("practice after the current turn")?,
        )?;
        let skill = &spell
            .rules
            .as_ref()
            .context("missing practice rules")?
            .skill;
        let start = readings.student.context("missing initial training")?;
        ensure!(
            session.at != 0 || record.skill == start.level(skill),
            "changed starting skill"
        );
        record.check_exercise(
            skill,
            start,
            readings.current.context("missing student")?,
            awards,
        )?;
        self.minimum.insert(id.clone(), practice.xp);
        self.sessions_mut()?.push(session.clone());
        Ok(session.at + record.elapsed)
    }

    fn sessions_mut(&mut self) -> Result<&mut Vec<Session>> {
        self.books
            .as_mut()
            .and_then(|b| b.sessions.as_mut())
            .context("spellbook practice disabled")
    }

    pub(super) fn check_last_session(&self, now: u64, xp: &BTreeMap<String, u32>) -> Result<()> {
        if let Some(entry) = self
            .books
            .as_ref()
            .and_then(|b| b.sessions.as_ref())
            .and_then(|sessions| sessions.last())
        {
            if entry.at.checked_add(entry.record.elapsed) == Some(now) {
                ensure!(
                    xp.get(&entry.spell) == self.minimum.get(&entry.spell),
                    "changed final practice experience"
                );
            }
        }
        Ok(())
    }
}

impl World<'_> {
    /// Enable the duration selector and journal for a newly created campaign.
    pub fn enable_book_practice(&mut self) -> Result<()> {
        let books = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .and_then(|s| s.books.as_mut())
            .context("missing spellbook rules")?;
        ensure!(
            self.elapsed_moves == 0 && self.training.is_some() && books.sessions.is_none(),
            "invalid spellbook practice setup"
        );
        books.sessions = Some(Vec::new());
        Ok(())
    }

    pub fn book_practice_enabled(&self) -> bool {
        self.spell_lessons()
            .and_then(|s| s.books.as_ref())
            .is_some_and(|b| b.sessions.is_some())
    }

    /// Timed study spends whole turns, including the last partial work unit.
    /// A promotion depends on future rolls and has no fixed estimate.
    pub fn book_practice_moves(&self, duration: SpellPracticeDuration) -> Option<u32> {
        Some(
            duration
                .work()?
                .div_ceil(self.speed())
                .saturating_mul(MOVES_PER_TURN),
        )
    }

    /// Start a fresh session. It cannot resume BN's activity or earn a
    /// second class grant. Damage stops the session but keeps previous XP.
    pub fn practice_from_book(
        &mut self,
        book_id: u64,
        id: &str,
        duration: SpellPracticeDuration,
    ) -> Result<bool> {
        ensure!(
            self.hp > 0
                && self.book_practice_enabled()
                && self.can_read_spellbook()
                && self.can_study_spell(id),
            "cannot practice this spell"
        );
        self.ensure_focus()?;
        let item = self
            .instance(book_id)
            .filter(|i| i.position.is_none())
            .context("carry the spellbook")?;
        let manual = self.item_id(item.kind).to_owned();
        let spell = taught_by(self.map.catalog(), &manual, id)?;
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let previous = self
            .spell_progress(id)
            .context("learn this spell first")?
            .xp;
        let at = self.elapsed_moves;
        let seed = self.spell_lessons().context("missing spell training")?.seed;
        let mut practice = begin(
            seed,
            at,
            spell,
            previous,
            self.skill(&rules.skill),
            duration,
        )?;
        let record = self.run_spell_practice(&mut practice, &rules.skill)?;
        let session = Session {
            at,
            manual,
            spell: id.into(),
            previous,
            duration,
            record,
        };
        self.end_book_practice(book_id, session, practice.xp)
    }

    /// Write a session down. True if its work is done.
    fn end_book_practice(&mut self, book: u64, session: Session, xp: u32) -> Result<bool> {
        let (complete, disturbed) = (session.record.complete(), session.record.disturbed());
        let spell = session.spell.clone();
        let journal = self.spell_journal()?;
        journal.minimum.insert(spell.clone(), xp);
        journal.sessions_mut()?.push(session);
        self.finish_spell_lesson()?;
        if disturbed {
            self.pause_work(Disturbed::Practice { book, spell });
        }
        Ok(complete)
    }

    fn spell_journal(&mut self) -> Result<&mut SpellTraining> {
        self.community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")
    }

    /// The last session, if something disturbed it just now.
    pub(in crate::world) fn disturbed_practice(&self, spell: &str) -> Option<u64> {
        let books = self.spell_lessons()?.books.as_ref()?;
        let last = books.sessions.as_ref()?.last()?;
        let now = last.at.checked_add(last.record.elapsed)?;
        (last.record.disturbed() && last.spell == spell && now == self.elapsed_moves)
            .then_some(last.at)
    }

    /// Go on with the last session as if nothing had disturbed it. The journal
    /// then shows one session, with the same dice as without the pause.
    pub(in crate::world) fn practice_on(&mut self, book: u64, id: &str) -> Result<StudyReport> {
        let at = self.disturbed_practice(id).context("no paused practice")?;
        let seed = self.spell_lessons().context("missing spell training")?.seed;
        let mut session = self
            .spell_journal()?
            .sessions_mut()?
            .last()
            .cloned()
            .context("no paused practice")?;
        let spell = taught_by(self.map.catalog(), &session.manual, id)?;
        let rules = spell.rules.as_ref().context("missing practice rules")?;
        let record = session.record.clone();
        let mut practice = begin(
            seed,
            at,
            spell,
            session.previous,
            record.skill,
            session.duration,
        )?;
        practice.replay(&record, record.elapsed)?;
        session.record = self.go_on_practicing(&mut practice, &rules.skill, record)?;
        let experience = practice.xp - session.previous;
        self.spell_journal()?.sessions_mut()?.pop();
        let complete = self.end_book_practice(book, session, practice.xp)?;
        Ok(StudyReport {
            complete,
            moves: self.elapsed_moves - at,
            experience: Some(experience),
        })
    }
}
