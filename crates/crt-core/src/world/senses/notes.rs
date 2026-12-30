//! What the survivor wrote on the overmap, and what an import hands to the
//! senses once the campaign has switched them on.

use std::sync::Arc;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{index, Kind};
use crate::{world::gates, Cell, Point, World};

/// The most that one note may say. BN lets the survivor type any length.
pub const MAX_NOTE_CHARS: usize = 4096;
/// The farthest that a note may warn of, in overmap terrain squares.
pub const MAX_NOTE_RADIUS: u16 = 1024;

/// A note that the survivor left on one overmap square. The position is the
/// absolute one of BN: the overmap terrain square, then its floor.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OvermapNote {
    pub at: [i32; 3],
    pub text: String,
    /// BN draws a danger radius around the square for such a note.
    pub dangerous: bool,
    pub radius: u16,
}

impl OvermapNote {
    /// The check of a note that is not trusted: a save, or a file of BN.
    pub fn sound(&self) -> bool {
        !self.text.is_empty()
            && self.text.chars().count() <= MAX_NOTE_CHARS
            && !self
                .text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
            && self.radius <= MAX_NOTE_RADIUS
    }

    fn order(&self) -> (i32, i32, i32) {
        let [x, y, z] = self.at;
        (z, y, x)
    }
}

/// The remembered squares of one zone: the letter, and a kind from the list.
type Squares = Vec<(Point, char, u16)>;

/// What an import knows of the survivor's memory. The senses apply it once
/// the first observation is done, and traps when they come into being.
#[derive(Clone, Debug, Default)]
pub(in crate::world) struct Imported {
    /// The squares that BN remembered, for each zone.
    pub(in crate::world) cells: Vec<(String, Squares)>,
    /// The kinds that these squares name, counted from one.
    pub(in crate::world) kinds: Vec<Kind>,
    /// The traps that he knew, which must still be there.
    pub(in crate::world) traps: Vec<(String, Point, String)>,
}

impl World<'_> {
    /// The notes of the survivor on the overmap, from north-west to
    /// south-east on each floor. Empty without the rules that keep them.
    pub fn overmap_notes(&self) -> &[OvermapNote] {
        self.senses.as_ref().map_or(&[], |s| &s.notes)
    }

    /// The note on an overmap terrain square, as BN shows it.
    pub fn overmap_note(&self, at: [i32; 3]) -> Option<&OvermapNote> {
        self.overmap_notes().iter().find(|note| note.at == at)
    }

    /// Hand the memory of an import to the senses. Only a new world takes it.
    pub(in crate::world) fn stage_memory(
        &mut self,
        notes: Vec<OvermapNote>,
        imported: Imported,
    ) -> Result<()> {
        if self.senses.is_none() || !self.in_wave(gates::B_MAP_MEMORY) {
            return Ok(());
        }
        ensure!(self.elapsed_moves == 0, "map memory needs a new world");
        ensure!(
            notes.iter().all(OvermapNote::sound)
                && notes.windows(2).all(|n| n[0].order() <= n[1].order()),
            "invalid overmap notes"
        );
        self.check_kinds(&imported.kinds)?;
        if let Some(s) = &mut self.senses {
            s.notes = notes;
            s.imported = imported;
        }
        Ok(())
    }

    /// The traps of an import that wait for the traps of the world. Each is
    /// handed out once.
    pub(in crate::world) fn take_imported_traps(&mut self) -> Vec<(String, Point, String)> {
        self.senses
            .as_mut()
            .map_or_else(Vec::new, |s| std::mem::take(&mut s.imported.traps))
    }

    /// Put the squares that BN remembered under what the survivor sees now.
    /// A square in sight keeps what it shows. The rest stay as BN left them.
    pub(in crate::world) fn settle_imported_memory(&mut self) {
        let Some(s) = &mut self.senses else { return };
        let cells = std::mem::take(&mut s.imported.cells);
        let rows = cells
            .into_iter()
            .filter_map(|(zone, list)| {
                let map = self.zone_map(&zone)?;
                let list = list
                    .into_iter()
                    .filter(|&(p, ..)| map.at(p).is_some())
                    .map(|(p, glyph, kind)| (index(map, p), glyph, kind))
                    .collect::<Vec<_>>();
                Some((zone, list))
            })
            .collect::<Vec<_>>();
        let active = self.active_zone().to_owned();
        let data = self.map.catalog();
        let Some(s) = &mut self.senses else { return };
        let kinds = std::mem::take(&mut s.imported.kinds);
        let kinds: Vec<_> = kinds
            .iter()
            .map(|(terrain, furniture)| {
                let terrain = data.terrain(terrain)?;
                let furniture = furniture.as_deref().and_then(|id| data.furniture(id));
                Some(s.kind(Cell { terrain, furniture }, 0))
            })
            .collect();
        for (zone, list) in rows {
            let trace = if zone == active {
                &mut s.here
            } else {
                Arc::make_mut(s.parked.entry(zone).or_default())
            };
            for (i, glyph, kind) in list {
                if !trace.memory.contains_key(&i) {
                    let kind = usize::from(kind).checked_sub(1).and_then(|k| kinds[k]);
                    trace.learn(i, glyph, kind.unwrap_or(0));
                }
            }
        }
    }

    /// The notes of a save must belong to the rules that wrote them.
    pub(super) fn check_notes(&self, notes: &[OvermapNote]) -> Result<()> {
        ensure!(
            notes.is_empty() || self.in_wave(gates::B_MAP_MEMORY),
            "overmap notes need newer rules"
        );
        ensure!(
            notes.iter().all(OvermapNote::sound)
                && notes.windows(2).all(|n| n[0].order() <= n[1].order()),
            "invalid overmap notes"
        );
        Ok(())
    }
}
