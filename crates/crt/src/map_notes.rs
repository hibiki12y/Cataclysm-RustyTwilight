//! Overmap notes: per-region symbol and free-form UTF-8 text saved with the
//! campaign checkpoint (omitted when empty, `deny_unknown_fields`).
use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use crt_core::overmap::RegionCoord;
use serde::{Deserialize, Serialize};

use crate::controls::panels::TEXT_LIMIT;

/// Maximum number of saved overmap notes in one campaign.
const MAX_NOTES: usize = 512;

/// One player-written note pinned to an overmap region.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNote {
    pub coord: RegionCoord,
    pub symbol: char,
    pub text: String,
}

impl MapNote {
    pub(crate) fn valid(&self) -> bool {
        !self.symbol.is_control()
            && self.text.len() <= TEXT_LIMIT
            && !self.text.trim().is_empty()
            && !self.text.chars().any(char::is_control)
    }
}

/// Deterministic collection of overmap notes keyed by `(x, y)`.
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
        self.entries.iter().find(|n| n.coord == coord)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &MapNote> {
        self.entries.iter()
    }

    /// Add or replace the note for `coord`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set(&mut self, coord: RegionCoord, symbol: char, text: String) -> Result<()> {
        ensure!(!symbol.is_control(), "invalid map note symbol");
        ensure!(!text.trim().is_empty(), "empty map note text");
        ensure!(
            !text.chars().any(char::is_control),
            "invalid control character in map note"
        );
        ensure!(text.len() <= TEXT_LIMIT, "map note text too long");
        if let Some(existing) = self.entries.iter_mut().find(|n| n.coord == coord) {
            existing.symbol = symbol;
            existing.text = text;
            return Ok(());
        }
        ensure!(self.entries.len() < MAX_NOTES, "too many map notes");
        let pos = self
            .entries
            .partition_point(|n| (n.coord.y, n.coord.x) < (coord.y, coord.x));
        self.entries.insert(
            pos,
            MapNote {
                coord,
                symbol,
                text,
            },
        );
        Ok(())
    }

    /// Delete the note on `coord`. Returns `true` if one was removed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn remove(&mut self, coord: RegionCoord) -> bool {
        let Some(pos) = self.entries.iter().position(|n| n.coord == coord) else {
            return false;
        };
        self.entries.remove(pos);
        true
    }

    /// Validate restored notes for uniqueness, order, and bounds.
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(self.entries.len() <= MAX_NOTES, "too many map notes");
        let mut last: Option<(i32, i32)> = None;
        for note in &self.entries {
            ensure!(note.valid(), "invalid map note");
            let key = (note.coord.y, note.coord.x);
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
            .map(|n| ((n.coord.x, n.coord.y), n))
            .collect()
    }
}
