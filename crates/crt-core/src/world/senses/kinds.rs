//! The kinds of ground and furniture that the survivor remembers. A letter
//! names many of them, and a client that connects later knows only the letter.

use std::sync::Arc;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{index, Senses, Trace};
use crate::{world::gates, Cell, Definition, Point, World};

/// A kind of ground and what stood on it, by id.
pub(in crate::world) type Kind = (String, Option<String>);

/// More squares than any map has.
pub(super) const MAX_SQUARES: usize = 1 << 22;

/// For each square a place in the list of kinds, counted from one. Zero is an
/// unknown kind. A save holds runs of squares alike.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "Vec<(u32, u16)>", into = "Vec<(u32, u16)>")]
pub(in crate::world) struct Kinds(Arc<Vec<u16>>);

impl Kinds {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.0.iter().all(|&kind| kind == 0)
    }

    pub(in crate::world) fn at(&self, square: u32) -> u16 {
        self.0.get(square as usize).copied().unwrap_or(0)
    }

    pub(in crate::world) fn set(&mut self, square: u32, kind: u16) {
        if self.at(square) != kind {
            let squares = Arc::make_mut(&mut self.0);
            let len = squares.len().max(square as usize + 1);
            squares.resize(len, 0);
            squares[square as usize] = kind;
        }
    }

    /// Each square whose kind is known.
    pub(in crate::world) fn known(&self) -> impl Iterator<Item = (u32, u16)> + '_ {
        (0..).zip(self.0.iter().copied()).filter(|&(_, k)| k > 0)
    }

    pub(super) fn as_slice(&self) -> &[u16] {
        &self.0
    }

    pub(super) fn from_squares(squares: Vec<u16>) -> Self {
        Self(Arc::new(squares))
    }
}

impl From<Kinds> for Vec<(u32, u16)> {
    fn from(kinds: Kinds) -> Self {
        let mut runs: Self = Vec::new();
        for &kind in kinds.0.iter() {
            match runs.last_mut() {
                Some((count, last)) if *last == kind => *count += 1,
                _ => runs.push((1, kind)),
            }
        }
        if runs.last().is_some_and(|&(_, kind)| kind == 0) {
            runs.pop();
        }
        runs
    }
}

impl TryFrom<Vec<(u32, u16)>> for Kinds {
    type Error = anyhow::Error;

    fn try_from(runs: Vec<(u32, u16)>) -> Result<Self> {
        let mut squares = Vec::new();
        for (count, kind) in runs {
            let len = squares.len().saturating_add(count as usize);
            ensure!(count > 0 && len <= MAX_SQUARES, "invalid remembered kinds");
            squares.resize(len, kind);
        }
        Ok(Self(Arc::new(squares)))
    }
}

impl Trace {
    /// Take in what a square shows. The kind goes with the letter.
    pub(super) fn learn(&mut self, square: u32, glyph: char, kind: u16) {
        self.memory.insert(square, glyph);
        self.kinds.set(square, kind);
    }

    pub(super) fn forget(&mut self, square: u32) {
        self.memory.remove(&square);
        self.kinds.set(square, 0);
        self.vehicles.remove(&square);
    }
}

impl Senses {
    /// Whether `index` in `kinds` already names `cell`. True without the rules.
    pub(super) fn same_kind(&self, index: u16, cell: Cell<'_>) -> bool {
        let Some(kinds) = &self.kinds else {
            return true;
        };
        let furniture = cell.furniture.map(|f| f.id.as_str());
        index > 0
            && kinds
                .get(usize::from(index) - 1)
                .is_some_and(|(t, f)| *t == cell.terrain.id && f.as_deref() == furniture)
    }

    /// The place of a kind in the list. Squares alike lie side by side, so
    /// `near` is asked first. Zero without the rules, or with a full list.
    pub(super) fn kind(&mut self, cell: Cell<'_>, near: u16) -> u16 {
        let Some(kinds) = &mut self.kinds else {
            return 0;
        };
        let furniture = cell.furniture.map(|f| f.id.as_str());
        let same = |(t, f): &Kind| *t == cell.terrain.id && f.as_deref() == furniture;
        if near > 0 && kinds.get(usize::from(near) - 1).is_some_and(same) {
            return near;
        }
        let found = kinds.iter().position(same).unwrap_or_else(|| {
            let kind = (cell.terrain.id.clone(), furniture.map(str::to_owned));
            Arc::make_mut(kinds).push(kind);
            kinds.len() - 1
        });
        u16::try_from(found + 1).unwrap_or(0)
    }
}

impl<'a> World<'a> {
    pub(super) fn keep_kinds(&mut self) {
        let keep = self.in_wave(gates::SENSES_KINDS);
        if let Some(s) = &mut self.senses {
            s.kinds = keep.then(Arc::default);
        }
    }

    /// The kinds that the survivor remembers of any square. The places in this
    /// list, counted from one, are what the squares of the map name.
    pub fn remembered_kinds(&self) -> Vec<(&'a Definition, Option<&'a Definition>)> {
        let data = self.map.catalog();
        let kinds = self.senses.as_ref().and_then(|s| s.kinds.as_deref());
        let kinds = kinds.into_iter().flatten();
        kinds
            .map(|(terrain, furniture)| {
                let terrain = data.terrain(terrain).expect("checked terrain");
                let furniture = furniture.as_deref().and_then(|id| data.furniture(id));
                (terrain, furniture)
            })
            .collect()
    }

    /// The kind of a remembered square, a place in `remembered_kinds`.
    /// Zero if only its letter is known.
    pub fn remembered_kind(&self, p: Point) -> u16 {
        let senses = self.senses.as_ref().filter(|_| self.map.at(p).is_some());
        senses.map_or(0, |s| s.here.kinds.at(index(&self.map, p)))
    }

    /// Remembered squares in ascending row-major index order `(idx, glyph, kind)`.
    pub fn remembered_entries(&self) -> impl Iterator<Item = (u32, char, u16)> + '_ {
        self.senses.as_ref().into_iter().flat_map(|s| {
            s.here
                .memory
                .iter()
                .map(|(&i, &glyph)| (i, glyph, s.here.kinds.at(i)))
        })
    }

    /// Kinds that a save names must exist, once each.
    pub(super) fn check_kinds(&self, kinds: &[Kind]) -> Result<()> {
        let data = self.map.catalog();
        let known = |(terrain, furniture): &Kind| {
            data.terrain(terrain).is_some()
                && furniture
                    .as_deref()
                    .map_or(true, |id| data.furniture(id).is_some())
        };
        let distinct: std::collections::BTreeSet<_> = kinds.iter().collect();
        ensure!(
            kinds.is_empty() || self.in_wave(gates::SENSES_KINDS),
            "remembered kinds need newer rules"
        );
        ensure!(
            kinds.iter().all(known) && distinct.len() == kinds.len(),
            "invalid remembered kinds"
        );
        Ok(())
    }
}

/// Only a remembered square has a kind, and the kind is on the list.
pub(super) fn kinds_fit(trace: &Trace, kinds: usize) -> bool {
    trace
        .kinds
        .known()
        .all(|(i, kind)| usize::from(kind) <= kinds && trace.memory.contains_key(&i))
}

#[cfg(test)]
mod tests;
