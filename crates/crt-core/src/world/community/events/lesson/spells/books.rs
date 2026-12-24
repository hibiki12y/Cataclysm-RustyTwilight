//! Merge completed book readings with instructor events in time order.
//! Earlier campaigns only recorded which manual taught each spell.
mod manual;
mod native;
mod practice;
use super::{SpellTraining, State, World};
use crate::{character::Training, world::community::events::EventState, Catalog};
use anyhow::{ensure, Context, Result};
use manual::Session;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reading {
    at: u64,
    moves: u32,
    spell: String,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct BookLessons {
    read: Vec<Reading>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    native: Option<native::NativeReading>,
    /// Only campaigns with a practice duration selector keep this journal.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    sessions: Option<Vec<Session>>,
    /// Keep directly learned spells first in the selection menu.
    pub(super) bonus: BTreeSet<String>,
}

impl SpellTraining {
    /// The intelligence of every turn of spell practice.
    pub(in crate::world::community::events) fn abilities(&self) -> impl Iterator<Item = u8> + '_ {
        self.books.iter().flat_map(|books| {
            let native = books.native.iter().filter_map(|n| n.practice.as_ref());
            let manual = books.sessions.iter().flatten().map(|s| &s.record);
            native.chain(manual).flat_map(practice::Record::abilities)
        })
    }

    fn read_book(
        &mut self,
        data: &Catalog,
        entry: Reading,
        student: Option<&Training>,
    ) -> Result<()> {
        let spell = data
            .spell(&entry.spell)
            .filter(|s| s.supported())
            .context("unknown book spell")?;
        ensure!(
            !self.minimum.contains_key(&entry.spell)
                && spell.lesson_class().map_or(true, |class| {
                    data.spell_class_allowed(class, false, false, |id| {
                        self.classes.contains(id) || student.is_some_and(|t| t.has_trait(id))
                    })
                }),
            "invalid spellbook acquisition"
        );
        // The studied spell itself is already accounted for by Magic.studied.
        self.minimum.insert(entry.spell.clone(), 0);
        self.grant_spell_class(data, spell)?;
        self.books
            .as_mut()
            .context("spellbook classes disabled")?
            .read
            .push(entry);
        Ok(())
    }
}

impl World<'_> {
    /// New games with Magical Nights share one set of class grants between
    /// books and instructors. Preserve the old journal on saved campaigns.
    pub fn enable_spellbook_classes(&mut self) -> Result<()> {
        let training = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .context("missing spell training")?;
        ensure!(
            self.elapsed_moves == 0 && training.books.is_none(),
            "invalid spellbook setup"
        );
        training.books = Some(BookLessons::default());
        Ok(())
    }

    pub fn is_class_bonus_spell(&self, id: &str) -> bool {
        self.spell_lessons()
            .and_then(|t| t.books.as_ref())
            .is_some_and(|b| b.bonus.contains(id))
    }

    /// The menu and the actual reading use the same class and level rules.
    /// Illumination and access to the physical book are checked when reading.
    pub fn can_study_spell(&self, id: &str) -> bool {
        let Some(spell) = self.map.catalog().spell(id).filter(|s| s.supported()) else {
            return false;
        };
        if let Some(level) = self.learned_spell_level(id) {
            return self.spell_progression() && level < spell.level_cap;
        }
        self.magic_enabled()
            && (self
                .spell_lessons()
                .and_then(|s| s.books.as_ref())
                .is_none()
                || spell
                    .lesson_class()
                    .map_or(true, |class| self.can_study_spell_class(class, false)))
    }

    pub(in crate::world) fn finish_spellbook(
        &mut self,
        id: &str,
        at: u64,
        moves: u32,
    ) -> Result<()> {
        let Some(ledger) = self
            .community
            .as_mut()
            .and_then(|c| c.state.events.as_mut())
            .and_then(|e| e.spell_training.as_mut())
            .filter(|s| s.books.is_some())
        else {
            return Ok(());
        };
        ledger.read_book(
            self.map.catalog(),
            Reading {
                at,
                moves,
                spell: id.into(),
            },
            self.training.as_ref(),
        )?;
        self.finish_spell_lesson()
    }
}

impl State {
    pub(in crate::world) fn validate_spellbooks(
        &self,
        moves: Option<&BTreeMap<String, u32>>,
    ) -> Result<()> {
        let Some(books) = self
            .events
            .as_ref()
            .and_then(|e| e.spell_training.as_ref())
            .and_then(|s| s.books.as_ref())
        else {
            return Ok(());
        };
        let moves = moves.context("spellbooks without progression")?;
        ensure!(
            books.read.len() == moves.len()
                && books
                    .read
                    .iter()
                    .all(|r| moves.get(&r.spell) == Some(&r.moves)),
            "spellbook activity mismatch"
        );
        Ok(())
    }
}

pub(in crate::world::community::events) struct Readings<'a> {
    pending: &'a [Reading],
    sessions: &'a [Session],
    current: Option<&'a Training>,
    data: &'a Catalog,
    student: Option<&'a Training>,
}

impl EventState {
    pub(in crate::world::community::events) fn readings<'a>(
        &'a self,
        data: &'a Catalog,
        student: Option<&'a Training>,
        current: Option<&'a Training>,
    ) -> Readings<'a> {
        Readings {
            pending: self
                .spell_training
                .as_ref()
                .and_then(|s| s.books.as_ref())
                .map_or(&[], |books| books.read.as_slice()),
            sessions: self
                .spell_training
                .as_ref()
                .and_then(|s| s.books.as_ref())
                .and_then(|b| b.sessions.as_deref())
                .unwrap_or_default(),
            data,
            student,
            current,
        }
    }
}

impl Readings<'_> {
    /// A book must be finished before a conversation can use its class or
    /// price. An entry after the final tick will fail journal equality.
    pub(in crate::world::community::events) fn before(
        &mut self,
        replay: &mut EventState,
        last: &mut Option<u64>,
        until: u64,
        awards: &mut BTreeMap<(String, u8), u64>,
    ) -> Result<()> {
        loop {
            let reading = self.pending.first();
            if let Some((session, rest)) = self.sessions.split_first() {
                if session.at < until && reading.map_or(true, |r| session.at < r.at) {
                    ensure!(
                        last.map_or(true, |t| t < session.at),
                        "overlapping spell practice"
                    );
                    let training = replay
                        .spell_training
                        .as_mut()
                        .context("missing spell training")?;
                    let end = training.replay_manual(session, self, until, awards)?;
                    self.sessions = rest;
                    *last = Some(end - 1);
                    continue;
                }
            }
            let Some((entry, rest)) = self.pending.split_first().filter(|(r, _)| r.at < until)
            else {
                break;
            };
            let end = entry
                .at
                .checked_add(u64::from(entry.moves))
                .context("excessive reading time")?;
            ensure!(
                entry.moves > 0 && end <= until && last.map_or(true, |t| t < entry.at),
                "overlapping or unfinished spellbook activity"
            );
            replay
                .spell_training
                .as_mut()
                .context("missing spell training")?
                .read_book(self.data, entry.clone(), self.student)?;
            *last = Some(end - 1);
            self.pending = rest;
        }
        Ok(())
    }
}
