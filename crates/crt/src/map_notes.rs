//! Overmap notes: per-region symbol and free-form UTF-8 text saved with the
//! campaign checkpoint (omitted when empty, `deny_unknown_fields`).
use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use crt_core::overmap::RegionCoord;
use serde::{Deserialize, Serialize};

use crate::controls::panels::TEXT_LIMIT;

fn on_surface(z: &i32) -> bool {
    *z == 0
}

/// Note changes name the cursor and the text the player actually saw. A late
/// edit after moving, reconnecting, or another edit cannot overwrite a note.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum NoteAction {
    Locate {},
    Set {
        previous: Option<String>,
        text: String,
    },
    Remove {
        previous: String,
    },
}

/// Private web data for the notes manager. Only the note at the cursor needs
/// its entire text. Keep the other titles short even at the 512-note limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NoteSheet {
    center: [i32; 3],
    limit: usize,
    full: bool,
    entries: Vec<MapNote>,
}

/// Maximum number of saved overmap notes in one campaign.
const MAX_NOTES: usize = 512;

/// One player-written note pinned to an overmap region.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNote {
    pub coord: RegionCoord,
    /// Existing two-dimensional notes keep their on-disk representation.
    #[serde(default, skip_serializing_if = "on_surface")]
    pub z: i32,
    pub symbol: char,
    pub text: String,
}

impl MapNote {
    pub(crate) fn valid(&self) -> bool {
        (-10..=10).contains(&self.z)
            && !self.symbol.is_control()
            && self.text.len() <= TEXT_LIMIT
            && !self.text.trim().is_empty()
            && !self.text.chars().any(char::is_control)
    }
}

/// Deterministic collection of overmap notes keyed by `(x, y, z)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNotes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entries: Vec<MapNote>,
}

impl MapNotes {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn get(&self, coord: RegionCoord) -> Option<&MapNote> {
        self.at([coord.x, coord.y, 0])
    }

    pub(crate) fn at(&self, [x, y, z]: [i32; 3]) -> Option<&MapNote> {
        self.entries
            .iter()
            .find(|n| n.coord == RegionCoord::new(x, y) && n.z == z)
    }

    pub(crate) fn sheet(&self, center: [i32; 3]) -> Box<NoteSheet> {
        let entries = self
            .iter()
            .map(|n| {
                let mut note = n.clone();
                if [n.coord.x, n.coord.y, n.z] != center {
                    if let Some((end, _)) = n.text.char_indices().nth(80) {
                        note.text.truncate(end);
                        note.text.push('…');
                    }
                }
                note
            })
            .collect();
        Box::new(NoteSheet {
            center,
            limit: TEXT_LIMIT,
            full: self.entries.len() >= MAX_NOTES,
            entries,
        })
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &MapNote> {
        self.entries.iter()
    }

    /// Add or replace the note for `coord`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set(&mut self, coord: RegionCoord, symbol: char, text: String) -> Result<()> {
        self.set_at([coord.x, coord.y, 0], symbol, text)
    }

    pub(crate) fn set_at(&mut self, [x, y, z]: [i32; 3], symbol: char, text: String) -> Result<()> {
        ensure!((-10..=10).contains(&z), "invalid map note level");
        let coord = RegionCoord::new(x, y);
        ensure!(!symbol.is_control(), "invalid map note symbol");
        ensure!(!text.trim().is_empty(), "empty map note text");
        ensure!(
            !text.chars().any(char::is_control),
            "invalid control character in map note"
        );
        ensure!(text.len() <= TEXT_LIMIT, "map note text too long");
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|n| n.coord == coord && n.z == z)
        {
            existing.symbol = symbol;
            existing.text = text;
            return Ok(());
        }
        ensure!(self.entries.len() < MAX_NOTES, "too many map notes");
        let pos = self
            .entries
            .partition_point(|n| (n.z, n.coord.y, n.coord.x) < (z, coord.y, coord.x));
        self.entries.insert(
            pos,
            MapNote {
                coord,
                z,
                symbol,
                text,
            },
        );
        Ok(())
    }

    /// Delete the note on `coord`. Returns `true` if one was removed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn remove(&mut self, coord: RegionCoord) -> bool {
        self.remove_at([coord.x, coord.y, 0])
    }

    pub(crate) fn remove_at(&mut self, [x, y, z]: [i32; 3]) -> bool {
        let Some(pos) = self
            .entries
            .iter()
            .position(|n| n.coord == RegionCoord::new(x, y) && n.z == z)
        else {
            return false;
        };
        self.entries.remove(pos);
        true
    }

    /// Validate restored notes for uniqueness, order, and bounds.
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(self.entries.len() <= MAX_NOTES, "too many map notes");
        let mut last = None;
        for note in &self.entries {
            ensure!(note.valid(), "invalid map note");
            let key = (note.z, note.coord.y, note.coord.x);
            ensure!(
                last.map_or(true, |prev| prev < key),
                "duplicate or unordered map notes"
            );
            last = Some(key);
        }
        Ok(())
    }

    /// Build a sorted map view for fast overmap glyph lookup.
    #[allow(dead_code)]
    pub(crate) fn by_coord(&self) -> BTreeMap<(i32, i32), &MapNote> {
        self.entries
            .iter()
            .filter(|n| n.z == 0)
            .map(|n| ((n.coord.x, n.coord.y), n))
            .collect()
    }
}
