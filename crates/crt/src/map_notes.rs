//! Overmap notes: per-region symbol and free-form UTF-8 text saved with the
//! campaign checkpoint (omitted when empty, `deny_unknown_fields`).
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use crt_core::overmap::RegionCoord;
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthChar;

use crate::{controls::panels::TEXT_LIMIT, view::Language};

pub(crate) mod auto;
mod search;
pub(crate) use search::MapSearch;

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
    Search {
        term: String,
    },
    SearchNext {
        term: String,
        index: usize,
    },
    SearchPrev {
        term: String,
        index: usize,
    },
    SearchConfirm {
        term: String,
        index: usize,
    },
    SearchCancel {
        term: String,
        index: usize,
    },
    ToggleExplored {},
    TogglePath {},
    ToggleWaypoint {},
    Travel {
        serial: u32,
    },
    TravelAnswer {
        serial: u32,
        yes: bool,
    },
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

impl NoteAction {
    pub(crate) fn is_travel(&self) -> bool {
        matches!(self, Self::Travel { .. } | Self::TravelAnswer { .. })
    }

    pub(crate) fn is_search(&self) -> bool {
        matches!(
            self,
            Self::Search { .. }
                | Self::SearchNext { .. }
                | Self::SearchPrev { .. }
                | Self::SearchConfirm { .. }
                | Self::SearchCancel { .. }
        )
    }
}

/// The owner's temporary W preview. A confirmation names this precise
/// preview, so a delayed answer cannot start a different journey.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct MapTravel {
    pub path: Vec<[i32; 3]>,
    pub confirm: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub overburdened: bool,
    pub serial: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<TravelError>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TravelError {
    /// The player marked the destination as dangerous. The mark can be hidden.
    Dangerous,
    Unreachable,
    Blocked,
}

impl MapTravel {
    pub(crate) fn dismiss(&mut self) {
        self.confirm = false;
        self.overburdened = false;
        self.serial = self.serial.wrapping_add(1);
    }

    /// The map closes. BN keeps `omt_path`, so the first W of the next visit
    /// asks at once if it finds the same route. No question stays open.
    pub(crate) fn put_away(&mut self) {
        if !self.path.is_empty() || self.confirm || self.error.is_some() {
            self.dismiss();
            self.error = None;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.put_away();
        self.path.clear();
    }
}

/// Private web data for the notes manager. Only the note at the cursor needs
/// its entire text. Keep the other titles short even at the 512-note limit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct NoteSheet {
    center: [i32; 3],
    player: [i32; 3],
    travel: MapTravel,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<search::SearchStatus>,
    dangerous: bool,
    limit: usize,
    full: bool,
    entries: Vec<NoteEntry>,
    explored: Vec<[i32; 3]>,
    path: Vec<[i32; 3]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mark_cells: Vec<MarkCell>,
    #[serde(skip_serializing_if = "VehicleMarks::is_empty")]
    pub vehicles: VehicleMarks,
    #[serde(skip_serializing_if = "Option::is_none")]
    waypoint: Option<[i32; 3]>,
}

/// Several tracked vehicles can share a tile. Only the selected square
/// needs names, and no vehicle id or exact local square leaves the server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct VehicleMarks {
    pub at: std::collections::BTreeSet<[i32; 3]>,
    pub names: Vec<String>,
}

impl VehicleMarks {
    fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
}

/// Terrain glyphs are not unique. Only the marked squares in this view need
/// extra visibility and mission information for the owner's overlays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct MarkCell {
    at: [i32; 3],
    known: bool,
    target: bool,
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

impl NoteSheet {
    pub(crate) fn with_travel(mut self: Box<Self>, travel: &MapTravel) -> Box<Self> {
        self.travel = travel.clone();
        self
    }

    /// A missing tile means fog. A known tile can be a mission target.
    pub(crate) fn with_mark_cells(
        mut self: Box<Self>,
        [width, height]: [u16; 2],
        mut target: impl FnMut([i32; 3]) -> Option<bool>,
    ) -> Box<Self> {
        let [x, y, z] = self.center;
        let mut marked = self.explored.clone();
        marked.extend_from_slice(&self.path);
        marked.extend(&self.vehicles.at);
        // BN draws an up/down arrow on other floors, but only where the
        // survivor knows the terrain on the floor currently in view.
        marked.extend(self.travel.path.iter().filter_map(|&[px, py, _]| {
            (px.abs_diff(x) <= u32::from(width / 2) && py.abs_diff(y) <= u32::from(height / 2))
                .then_some([px, py, z])
        }));
        marked.extend(
            self.entries
                .iter()
                .map(|entry| entry.note.position())
                .filter(|&[nx, ny, nz]| {
                    nz == z
                        && nx.abs_diff(x) <= u32::from(width / 2)
                        && ny.abs_diff(y) <= u32::from(height / 2)
                }),
        );
        marked.sort_unstable_by_key(mark_key);
        marked.dedup();
        self.mark_cells = marked
            .into_iter()
            .map(|at| {
                let status = target(at);
                MarkCell {
                    at,
                    known: status.is_some(),
                    target: status == Some(true),
                }
            })
            .collect();
        self
    }

    pub(crate) fn with_search(mut self: Box<Self>, search: Option<&MapSearch>) -> Box<Self> {
        self.search = search.map(MapSearch::status);
        self
    }
}

/// Maximum number of saved overmap notes in one campaign.
const MAX_NOTES: usize = 512;
/// The BN notes manager accepts 0 (the marked tile alone) through 20.
pub(crate) const MAX_DANGER_RADIUS: u8 = 20;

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
    /// Written by the game, so a screen may translate the text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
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

    pub(crate) fn position(&self) -> [i32; 3] {
        [self.coord.x, self.coord.y, self.z]
    }

    /// The note without the codes for its glyph, colour and picture.
    pub(crate) fn shown(&self, language: Language) -> ShownNote {
        let display = parse_note(&self.text);
        ShownNote {
            glyph: display
                .symbol
                .or_else(|| fits_cell(self.symbol).then_some(self.symbol))
                .unwrap_or('N'),
            color: display.color,
            text: if self.auto {
                auto::words(display.text, language)
            } else {
                display.text.to_owned()
            },
        }
    }
}

/// What a screen writes of a note.
pub(crate) struct ShownNote {
    pub glyph: char,
    pub color: &'static str,
    pub text: String,
}

/// Deterministic collection of overmap notes keyed by `(x, y, z)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapNotes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    entries: Vec<MapNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    explored: Vec<[i32; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    path: Vec<[i32; 3]>,
}

// Match the checkpoint's note order. A viewport only needs a contiguous
// run of rows on a single floor, even when the survivor has many marks.
fn mark_key(&[x, y, z]: &[i32; 3]) -> (i32, i32, i32) {
    (z, y, x)
}

fn toggle_mark(marks: &mut Vec<[i32; 3]>, at: [i32; 3]) {
    match marks.binary_search_by_key(&mark_key(&at), mark_key) {
        Ok(index) => {
            marks.remove(index);
        }
        Err(index) => marks.insert(index, at),
    }
}

fn visible_marks(
    marks: &[[i32; 3]],
    [x, y, z]: [i32; 3],
    [width, height]: [u16; 2],
) -> impl Iterator<Item = [i32; 3]> + '_ {
    let half = i32::from(height / 2);
    let start = marks.partition_point(|&[_, my, mz]| (mz, my) < (z, y.saturating_sub(half)));
    marks[start..]
        .iter()
        .copied()
        .take_while(move |&[_, my, mz]| mz == z && my <= y.saturating_add(half))
        .filter(move |&[mx, _, _]| mx.abs_diff(x) <= u32::from(width / 2))
}

impl MapNotes {
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && !self.has_marks()
    }

    pub(crate) fn has_marks(&self) -> bool {
        !self.explored.is_empty() || !self.path.is_empty()
    }

    pub(crate) fn toggle_explored(&mut self, at: [i32; 3]) {
        toggle_mark(&mut self.explored, at);
    }

    pub(crate) fn toggle_path(&mut self, at: [i32; 3]) {
        toggle_mark(&mut self.path, at);
    }

    pub(crate) fn is_path(&self, at: [i32; 3]) -> bool {
        self.path
            .binary_search_by_key(&mark_key(&at), mark_key)
            .is_ok()
    }

    pub(crate) fn has_explored_in(&self, center: [i32; 3], size: [u16; 2]) -> bool {
        visible_marks(&self.explored, center, size).next().is_some()
    }

    pub(crate) fn is_explored(&self, at: [i32; 3]) -> bool {
        self.explored
            .binary_search_by_key(&mark_key(&at), mark_key)
            .is_ok()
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

    pub(crate) fn sheet(
        &self,
        center: [i32; 3],
        player: [i32; 3],
        size: [u16; 2],
        waypoint: Option<[i32; 3]>,
        language: Language,
    ) -> Box<NoteSheet> {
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
                let shown = n.shown(language);
                NoteEntry {
                    note: MapNote {
                        text: title(&n.text),
                        symbol: shown.glyph,
                        ..*n
                    },
                    display: title(&shown.text),
                    color: shown.color,
                    sprite: parse_note(&n.text).sprite.map(title),
                    label: note_label(&n.text).map(title),
                    dangerous: self.is_dangerous(n.position()),
                }
            })
            .collect();
        Box::new(NoteSheet {
            center,
            player,
            travel: MapTravel::default(),
            search: None,
            dangerous: self.is_dangerous(center),
            limit: TEXT_LIMIT,
            full: self.entries.len() >= MAX_NOTES,
            entries,
            explored: visible_marks(&self.explored, center, size).collect(),
            path: visible_marks(&self.path, center, size).collect(),
            mark_cells: Vec::new(),
            vehicles: VehicleMarks::default(),
            waypoint,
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
            existing.auto = false;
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
                auto: false,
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
        for marks in [&self.explored, &self.path] {
            ensure!(
                marks.iter().all(|at| (-10..=10).contains(&at[2]))
                    && marks
                        .windows(2)
                        .all(|pair| mark_key(&pair[0]) < mark_key(&pair[1])),
                "invalid, duplicate or unordered overmap marks"
            );
        }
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

    /// A route drawn upstairs must not reveal a patch of fog downstairs.
    /// Query only projected cells in the viewport and keep the original path.
    #[test]
    fn travel_arrows_use_the_displayed_floors_visibility() {
        let travel = MapTravel {
            path: vec![[1, 0, 1], [2, 0, 1], [3, 0, 1]],
            ..Default::default()
        };
        let grid = [5, 5];
        let sheet = MapNotes::default()
            .sheet([0, 0, -1], [0, 0, 1], grid, None, Language::En)
            .with_travel(&travel)
            .with_mark_cells(grid, |[x, y, z]| {
                assert_eq!([y, z], [0, -1]);
                (x == 2).then_some(false)
            });
        assert_eq!(sheet.travel, travel);
        assert_eq!(sheet.mark_cells.len(), 2);
        assert!(!sheet.mark_cells[0].known);
        assert!(sheet.mark_cells[1].known);
        assert_eq!(sheet.mark_cells[1].at, [2, 0, -1]);
    }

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
        let nearby = notes.sheet([0; 3], [0; 3], [63, 29], None, Language::En);
        assert_eq!(nearby.entries[0].note.symbol, '!');
        assert_eq!(nearby.entries[0].note.text.chars().count(), 81);
        assert_eq!(
            nearby.entries[0].label.as_ref().unwrap().chars().count(),
            81
        );
        assert_eq!(nearby.entries[1].note.symbol, 'N');
        let selected = notes.sheet([-1, 0, 0], [0; 3], [63, 29], None, Language::En);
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
        let sheet = notes.sheet(corner, at, [63, 29], None, Language::En);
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

    /// Marks use strict floor/row/column order so duplicate cells and invalid
    /// floors cannot change which saved flag the next toggle removes.
    #[test]
    fn overmap_marks_reject_bad_checkpoints_and_clip_at_coordinate_limits() {
        for field in ["explored", "path"] {
            for bad in [
                json!([[0, 0, -11]]),
                json!([[0, 0, 11]]),
                json!([[0, 0, 0], [0, 0, 0]]),
                json!([[0, 0, 0], [1, 0, -1]]),
                json!([[0, 1, 0], [1, 0, 0]]),
                json!([[1, 0, 0], [0, 0, 0]]),
            ] {
                let notes: MapNotes = serde_json::from_value(json!({(field): bad})).unwrap();
                assert!(notes.validate().is_err());
            }
        }
        let mut notes = MapNotes::default();
        let center = [i32::MAX, i32::MIN, -10];
        let edge = [i32::MAX - 7, i32::MIN + 3, -10];
        for at in [
            edge,
            [i32::MIN, i32::MAX, -10],
            [i32::MAX, i32::MIN, 10],
            center,
        ] {
            notes.toggle_explored(at);
            notes.toggle_path(at);
        }
        notes.validate().unwrap();
        let sheet = notes.sheet(center, center, [15, 7], None, Language::En);
        assert_eq!(sheet.explored, [center, edge]);
        assert_eq!(sheet.path, [center, edge]);
        for op in ["toggle_explored", "toggle_path", "toggle_waypoint"] {
            assert!(serde_json::from_value::<NoteAction>(json!({"op":op,"radius":0})).is_err());
        }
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
