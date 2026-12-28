//! Overmap notes: per-region symbol and free-form UTF-8 text saved with the
//! campaign checkpoint (omitted when empty, `deny_unknown_fields`).
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use crt_core::overmap::RegionCoord;
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use crate::controls::panels::TEXT_LIMIT;

fn on_surface(z: &i32) -> bool {
    *z == 0
}

/// Note changes name the cursor and the text the player actually saw. A late
/// edit after moving, reconnecting, or another edit cannot overwrite a note.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum NoteAction {
    /// BN's SELECT moves the cursor by the clicked offset, even on an
    /// unmarked tile. Reject stale clicks after a pan, floor change or zoom.
    Inspect {
        center: [i32; 3],
        size: [u16; 2],
    },
    Locate {},
    Set {
        previous: Option<String>,
        text: String,
    },
    Remove {
        previous: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_radius: Option<u8>,
    },
    Danger {
        previous: String,
        // An explicit null means "no mark". Missing fields are not a clear request.
        #[serde(deserialize_with = "Deserialize::deserialize")]
        previous_radius: Option<u8>,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        radius: Option<u8>,
    },
}

/// Private web data for the notes manager. Only the note at the cursor needs
/// its entire text. Keep the other titles short even at the 512-note limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NoteSheet {
    center: [i32; 3],
    player: [i32; 3],
    dangerous: bool,
    limit: usize,
    full: bool,
    entries: Vec<NoteEntry>,
}

/// Keep the input verbatim for editing. The presentation is derived from it,
/// so legacy notes and the live editor use the same prefix rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct NoteEntry {
    #[serde(flatten)]
    note: MapNote,
    display: String,
    color: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sprite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    dangerous: bool,
}

/// Maximum number of saved overmap notes in one campaign.
const MAX_NOTES: usize = 512;
/// The BN notes manager accepts 0 (the marked tile alone) through 20.
const MAX_DANGER_RADIUS: u8 = 20;

/// Short codes in BN's color manager are case-sensitive.
fn note_color(code: &str) -> &'static str {
    match code {
        "br" => "brown",
        "lg" => "light_gray",
        "dg" => "dark_gray",
        "r" => "light_red",
        "R" => "red",
        "g" => "light_green",
        "G" => "green",
        "b" => "light_blue",
        "B" => "blue",
        "W" => "white",
        "C" => "cyan",
        "c" => "light_cyan",
        "P" => "pink",
        "m" => "magenta",
        _ => "yellow",
    }
}

struct NoteDisplay<'a> {
    symbol: Option<char>,
    color: &'static str,
    sprite: Option<&'a str>,
    text: &'a str,
}

fn fits_cell(glyph: char) -> bool {
    !glyph.is_whitespace() && glyph.width() == Some(1)
}

/// BN accepts one glyph, color and sprite in any order. Read whole Unicode
/// scalars so an unrelated colon in CJK prose can never split a character.
fn parse_note(raw: &str) -> NoteDisplay<'_> {
    let mut symbol = None;
    let mut color = None;
    let mut sprite = None;
    let mut text = raw;
    let separators = [' ', ':', ';'];
    for _ in 0..3 {
        let token = text.trim_start_matches(separators);
        let Some(end) = token.find(separators) else {
            break;
        };
        let (key, rest) = token.split_at(end);
        let value = &rest[1..];
        match rest.as_bytes()[0] {
            b':' if key == "SPRITE" && sprite.is_none() => {
                let end = value.find(separators).unwrap_or(value.len());
                if end == 0 {
                    break;
                }
                sprite = Some(&value[..end]);
                text = value[end..].trim_start_matches(separators);
            }
            b':' if symbol.is_none() => {
                let Ok(glyph) = key.parse::<char>() else {
                    break;
                };
                if !fits_cell(glyph) {
                    break;
                }
                symbol = Some(glyph);
                text = value;
            }
            b';' if color.is_none() => {
                color = Some(note_color(key));
                text = value;
            }
            _ => break,
        }
    }
    NoteDisplay {
        symbol,
        color: color.unwrap_or("yellow"),
        sprite,
        text: text.trim_start_matches(' '),
    }
}

/// A LABEL may also follow ordinary prose. It ends at the next semicolon.
fn note_label(raw: &str) -> Option<&str> {
    raw.match_indices("LABEL:").find_map(|(i, prefix)| {
        if i > 0 && !raw[..i].ends_with([' ', ':', ';']) {
            return None;
        }
        let label = raw[i + prefix.len()..].split(';').next()?.trim_matches(' ');
        (!label.is_empty()).then_some(label)
    })
}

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub danger_radius: Option<u8>,
}

impl MapNote {
    pub(crate) fn valid(&self) -> bool {
        (-10..=10).contains(&self.z)
            && !self.symbol.is_control()
            && self.danger_radius.map_or(true, |r| r <= MAX_DANGER_RADIUS)
            && self.text.len() <= TEXT_LIMIT
            && !self.text.trim().is_empty()
            && !self.text.chars().any(char::is_control)
    }

    fn position(&self) -> [i32; 3] {
        [self.coord.x, self.coord.y, self.z]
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

    /// Danger covers a square, including the corners, on just one floor.
    pub(crate) fn is_dangerous(&self, [x, y, z]: [i32; 3]) -> bool {
        self.iter().any(|note| {
            note.z == z
                && note.danger_radius.is_some_and(|radius| {
                    note.coord.x.abs_diff(x).max(note.coord.y.abs_diff(y)) <= u32::from(radius)
                })
        })
    }

    pub(crate) fn mark_danger(&mut self, at: [i32; 3], radius: Option<u8>) -> Result<()> {
        ensure!(
            radius.map_or(true, |r| r <= MAX_DANGER_RADIUS),
            "invalid danger radius"
        );
        let note = self
            .entries
            .iter_mut()
            .find(|n| n.position() == at)
            .context("no note at this position")?;
        note.danger_radius = radius;
        Ok(())
    }

    pub(crate) fn sheet(&self, center: [i32; 3], player: [i32; 3]) -> Box<NoteSheet> {
        let entries = self
            .iter()
            .map(|n| {
                let title = |value: &str| {
                    if n.position() != center {
                        if let Some((end, _)) = value.char_indices().nth(80) {
                            return format!("{}…", &value[..end]);
                        }
                    }
                    value.to_owned()
                };
                let display = parse_note(&n.text);
                NoteEntry {
                    note: MapNote {
                        text: title(&n.text),
                        symbol: display
                            .symbol
                            .or_else(|| fits_cell(n.symbol).then_some(n.symbol))
                            .unwrap_or('N'),
                        ..*n
                    },
                    display: title(display.text),
                    color: display.color,
                    sprite: display.sprite.map(title),
                    label: note_label(&n.text).map(title),
                    dangerous: self.is_dangerous(n.position()),
                }
            })
            .collect();
        Box::new(NoteSheet {
            center,
            player,
            dangerous: self.is_dangerous(center),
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

    pub(crate) fn write(&mut self, at: [i32; 3], text: String) -> Result<()> {
        let symbol = parse_note(&text).symbol.unwrap_or('N');
        self.set_at(at, symbol, text)
    }

    fn set_at(&mut self, [x, y, z]: [i32; 3], symbol: char, text: String) -> Result<()> {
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
                danger_radius: None,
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Read the same color codes in either prefix order, preserving the UTF-8
    /// body and treating a label or a full-width character as ordinary text.
    #[test]
    fn note_prefixes_keep_glyphs_colors_and_labels_separate() {
        for (code, color) in [
            ("br", "brown"),
            ("lg", "light_gray"),
            ("dg", "dark_gray"),
            ("r", "light_red"),
            ("R", "red"),
            ("g", "light_green"),
            ("G", "green"),
            ("b", "light_blue"),
            ("B", "blue"),
            ("W", "white"),
            ("C", "cyan"),
            ("c", "light_cyan"),
            ("P", "pink"),
            ("m", "magenta"),
            ("?", "yellow"),
        ] {
            for raw in [
                format!("{code};!:SPRITE:toolbox; 보급품"),
                format!("SPRITE:toolbox !:{code};보급품"),
                format!("!:{code};SPRITE:toolbox 보급품"),
            ] {
                let display = parse_note(&raw);
                assert_eq!(display.symbol, Some('!'));
                assert_eq!(display.color, color);
                assert_eq!(display.sprite, Some("toolbox"));
                assert_eq!(display.text, "보급품");
            }
        }
        for raw in ["LABEL:Survivor City", "표: 상점", "12:30", "SPRITE:"] {
            assert_eq!(parse_note(raw).symbol, None);
            assert_eq!(parse_note(raw).text, raw);
        }
        assert_eq!(parse_note("♣:숲").symbol, Some('♣'));
        assert_eq!(note_label("X:LABEL:  마을  ; 은행"), Some("마을"));
        assert_eq!(note_label("MYLABEL:city"), None);
        assert_eq!(note_label("LABEL: ;LABEL: city"), Some("city"));
    }

    /// Older saves need no new field and unsafe glyph widths must not displace
    /// adjacent tiles. Only the selected text may exceed the title limit.
    #[test]
    fn legacy_notes_remain_editable_with_bounded_private_titles() {
        let label = "가".repeat(200);
        let raw = format!("R;!:LABEL:{label}");
        let original = json!({"entries":[
            {"coord":{"x":-1,"y":0},"symbol":"N","text":raw},
            {"coord":{"x":0,"y":0},"symbol":"한","text":"legacy"}
        ]});
        let notes: MapNotes = serde_json::from_value(original.clone()).unwrap();
        notes.validate().unwrap();
        assert_eq!(serde_json::to_value(&notes).unwrap(), original);
        let nearby = notes.sheet([0; 3], [0; 3]);
        assert_eq!(nearby.entries[0].note.symbol, '!');
        assert_eq!(nearby.entries[0].note.text.chars().count(), 81);
        assert_eq!(
            nearby.entries[0].label.as_ref().unwrap().chars().count(),
            81
        );
        assert_eq!(nearby.entries[1].note.symbol, 'N');
        let selected = notes.sheet([-1, 0, 0], [0; 3]);
        assert_eq!(selected.entries[0].note.text, raw);
        assert_eq!(selected.entries[0].label.as_ref().unwrap(), &label);
    }

    /// Radius zero marks one tile. Check opposite coordinate limits, a shared
    /// corner and overlapping areas so clearing one mark cannot erase another.
    #[test]
    fn danger_is_floor_local_and_safe_at_coordinate_limits() {
        let mut notes = MapNotes::default();
        let at = [i32::MAX, i32::MIN, -2];
        let corner = [i32::MAX - 20, i32::MIN + 20, -2];
        assert!(notes.mark_danger(at, Some(0)).is_err());
        for pos in [at, corner] {
            notes.write(pos, "note".into()).unwrap();
        }
        notes.mark_danger(at, Some(0)).unwrap();
        assert!(notes.is_dangerous(at));
        assert!(!notes.is_dangerous([i32::MAX - 1, i32::MIN, -2]));
        assert!(!notes.is_dangerous([i32::MIN, i32::MAX, -2]));
        notes.mark_danger(at, Some(20)).unwrap();
        assert!(notes.is_dangerous(corner));
        assert!(!notes.is_dangerous([corner[0] - 1, corner[1], -2]));
        assert!(!notes.is_dangerous([corner[0], corner[1], -1]));
        let sheet = notes.sheet(corner, at);
        assert!(sheet.dangerous);
        assert!(sheet.entries[1].dangerous);
        assert_eq!(sheet.entries[1].note.danger_radius, None);
        notes.mark_danger(corner, Some(0)).unwrap();
        notes.mark_danger(at, None).unwrap();
        assert!(notes.is_dangerous(corner));
        assert!(!notes.is_dangerous(at));
        assert!(notes.remove_at(corner));
        assert!(!notes.is_dangerous(corner));
    }

    /// A truncated or malformed danger command must never clear a valid mark.
    #[test]
    fn danger_action_requires_explicit_nullable_radii() {
        let valid = json!({"op":"danger","previous":"bank","previous_radius":0,"radius":null});
        let action: NoteAction = serde_json::from_value(valid.clone()).unwrap();
        assert_eq!(serde_json::to_value(action).unwrap(), valid);
        for key in ["radius", "previous_radius"] {
            let mut bad = valid.clone();
            bad.as_object_mut().unwrap().remove(key);
            assert!(serde_json::from_value::<NoteAction>(bad).is_err());
            for invalid in [json!(-1), json!(1.5), json!(256), json!("1")] {
                let mut bad = valid.clone();
                bad[key] = invalid;
                assert!(serde_json::from_value::<NoteAction>(bad).is_err());
            }
        }
    }
}
