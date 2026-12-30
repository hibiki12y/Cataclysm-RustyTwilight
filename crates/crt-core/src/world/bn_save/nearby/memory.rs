//! What the survivor remembered in BN: the squares he had seen, his notes on
//! the overmap and the traps that he knew.
//!
//! BN keeps the squares in `<player>.mm1/<x>.<y>.<z>.mmr`, regions of 8×8
//! submaps, and the notes in `<player>.seen.<x>.<y>`, one file for each
//! overmap. A database world has both in `<player>.sqlite3`. The traps are in
//! the record of the character. A missing file is a survivor who never saw
//! that region. A damaged one is left out with a warning.
use super::{
    source::Source, travel::name, valid_id, Abs, BnSave, Budget, ImportLimit, Nearby, SIDE,
};
use crate::world::{
    gates,
    senses::{Imported, Kind, Kinds},
    OvermapNote, World,
};
use crate::{Catalog, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use unicode_width::UnicodeWidthChar;

/// Squares in a side of a submap, and submaps in a side of a region.
const SUBMAP: i32 = 12;
const REGION: i32 = 8;
/// Squares in an overmap terrain square, and these in a side of an overmap.
const OMT: i32 = 24;
const OVERMAP: i32 = 180;
/// BN keeps ten floors below the ground and ten above it.
const FLOORS: usize = 21;
const DEPTH: i32 = 10;
/// More notes than this are not a survivor's notes.
const MAX_NOTES: usize = 1 << 16;

/// Consecutive remembered squares of one row, west to east.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Run {
    at: Abs,
    glyphs: String,
    /// A place in the kinds for each square.
    #[serde(default, skip_serializing_if = "Kinds::is_empty")]
    kinds: Kinds,
}

/// A trap that the survivor knew, where it was.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Known {
    at: Abs,
    id: String,
}

/// The memory of one import. Only what lies on the imported floors is kept.
/// An empty memory stays out of the save.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::bn_save) struct Memory {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kinds: Vec<Kind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<OvermapNote>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    traps: Vec<Known>,
}

/// The order in which a floor is read: by floor, then row, then column.
fn order([x, y, z]: Abs) -> (i32, i32, i32) {
    (z, y, x)
}

/// A glyph that a map can show in one cell.
fn usable(c: char) -> bool {
    !c.is_control() && c != ' ' && c.width() == Some(1)
}

/// The text that BN memorizes for the square. Walls drawn with lines carry
/// the code of the curses library, not a character.
fn decode(symbol: i64) -> Option<char> {
    let glyph = match symbol {
        4_194_424 => '│',
        4_194_417 => '─',
        4_194_413 => '└',
        4_194_412 => '┌',
        4_194_411 => '┐',
        4_194_410 => '┘',
        4_194_420 => '├',
        4_194_422 => '┴',
        4_194_421 => '┤',
        4_194_423 => '┬',
        4_194_414 => '┼',
        _ => char::from_u32(u32::try_from(symbol).ok()?)?,
    };
    usable(glyph).then_some(glyph)
}

/// A world of tiles has no symbol. Its names say what stood there.
fn glyph(symbol: i64, overlay: &str, terrain: &str, data: &Catalog) -> Option<char> {
    decode(symbol).or_else(|| {
        let ground = if terrain.is_empty() { overlay } else { terrain };
        data.furniture(overlay)
            .or_else(|| data.terrain(ground))
            .map(|d| d.symbol)
            .filter(|&c| usable(c))
    })
}

/// The names say what stood there, too. An overlay can also be a vehicle part,
/// a trap or a field, and these are not remembered here.
fn kind(overlay: &str, terrain: &str, data: &Catalog) -> Option<Kind> {
    let ground = if terrain.is_empty() { overlay } else { terrain };
    let furniture = data.furniture(overlay).map(|_| overlay.to_owned());
    data.terrain(ground).map(|_| (ground.to_owned(), furniture))
}

/// One run of a submap: the name of the overlay, two numbers for its picture,
/// the symbol, perhaps the terrain with two more numbers, and perhaps how many
/// squares have the same.
fn read_run(run: &[Value], data: &Catalog) -> Result<(Option<Square>, usize)> {
    let whole = |n: usize| run.get(n).is_some_and(|v| v.as_i64().is_some());
    let overlay = run
        .first()
        .and_then(Value::as_str)
        .context("invalid remembered tile")?;
    let symbol = run
        .get(3)
        .and_then(Value::as_i64)
        .context("invalid remembered symbol")?;
    ensure!(whole(1) && whole(2), "invalid remembered picture");
    let (terrain, next) = match run.get(4) {
        Some(Value::String(terrain)) => {
            ensure!(whole(5) && whole(6), "invalid remembered picture");
            (terrain.as_str(), 7)
        }
        _ => ("", 4),
    };
    let count = match run.get(next) {
        None => 1,
        Some(n) => n
            .as_u64()
            .filter(|&n| n >= 1)
            .and_then(|n| usize::try_from(n).ok())
            .context("invalid remembered count")?,
    };
    ensure!(run.len() <= next + 1, "invalid remembered tile");
    let glyph = glyph(symbol, overlay, terrain, data);
    let kind = kind(overlay, terrain, data);
    Ok((glyph.map(|glyph| Square { glyph, kind }), count))
}

/// What BN remembered of one square.
#[derive(Clone)]
struct Square {
    glyph: char,
    kind: Option<Kind>,
}

type Cells = BTreeMap<(i32, i32, i32), Square>;

fn read_submap_runs(
    runs: &[Vec<Value>],
    [x0, y0, z]: Abs,
    data: &Catalog,
    wanted: impl Fn(Abs) -> bool,
    found: &mut Cells,
) -> Result<()> {
    let side = SUBMAP as usize;
    let mut tile: usize = 0;
    for run in runs {
        let (square, count) = read_run(run, data)?;
        let end = tile
            .checked_add(count)
            .filter(|&end| end <= side * side)
            .context("invalid remembered tile count")?;
        for at in tile..end {
            let at = [x0 + (at % side) as i32, y0 + (at / side) as i32, z];
            if let Some(square) = square.as_ref().filter(|_| wanted(at)) {
                found.insert(order(at), square.clone());
            }
        }
        tile = end;
    }
    ensure!(tile == side * side, "invalid remembered tile count");
    Ok(())
}

/// One region file. The squares outside the imported floors are not kept.
fn read_region(
    bytes: &[u8],
    [rx, ry, z]: Abs,
    areas: &[&Nearby],
    data: &Catalog,
    out: &mut Cells,
) -> Result<()> {
    let rows: Vec<Option<Vec<Vec<Value>>>> = serde_json::from_slice(bytes)?;
    ensure!(
        rows.len() == (REGION * REGION) as usize,
        "invalid memory region"
    );
    let wanted = |at: Abs| areas.iter().any(|area| area.local(at).is_some());
    let mut found = Cells::new();
    for (n, submap) in rows.into_iter().enumerate() {
        let Some(runs) = submap else { continue };
        let x0 = (rx * REGION + n as i32 % REGION) * SUBMAP;
        let y0 = (ry * REGION + n as i32 / REGION) * SUBMAP;
        let touches = areas.iter().any(|area| {
            let [x, y, floor] = area.origin;
            let span = i32::from(SIDE);
            floor == z && x0 < x + span && x < x0 + SUBMAP && y0 < y + span && y < y0 + SUBMAP
        });
        if !touches {
            continue;
        }
        read_submap_runs(&runs, [x0, y0, z], data, wanted, &mut found)?;
    }
    out.extend(found);
    Ok(())
}

/// The floors' reach in units of `edge` squares, by position.
fn reach(areas: &[&Nearby], edge: i32) -> BTreeSet<(i32, i32, i32)> {
    let last = i32::from(SIDE) - 1;
    let mut found = BTreeSet::new();
    for area in areas {
        let [x, y, z] = area.origin;
        for ry in y.div_euclid(edge)..=y.saturating_add(last).div_euclid(edge) {
            for rx in x.div_euclid(edge)..=x.saturating_add(last).div_euclid(edge) {
                found.insert((rx, ry, z));
            }
        }
    }
    found
}

/// One note entry as BN writes it in `.seen`: `(x, y, text, dangerous, radius)`.
type RawNote = (i32, i32, String, bool, i32);

#[derive(Deserialize)]
struct Seen {
    #[serde(default)]
    notes: Vec<Vec<RawNote>>,
}

fn parse_seen(bytes: &[u8]) -> Result<Seen> {
    let text = std::str::from_utf8(bytes)?;
    let body = match text.strip_prefix('#') {
        Some(rest) => rest.split_once('\n').map_or("", |(_, body)| body),
        None => text,
    };
    Ok(serde_json::from_str(body)?)
}

/// Every note of the overmaps that touch the floors, where BN keeps it.
fn read_notes(
    source: &mut Source,
    areas: &[&Nearby],
    warnings: &mut BTreeSet<String>,
) -> Result<Vec<OvermapNote>> {
    let overmaps = reach(areas, OMT * OVERMAP)
        .into_iter()
        .map(|(x, y, _)| (x, y))
        .collect::<BTreeSet<_>>();
    let mut notes = Vec::new();
    for (ox, oy) in overmaps {
        let name = format!(".seen.{ox}.{oy}");
        let Some(bytes) = source.read_player(&name, &name)? else {
            continue;
        };
        let seen = match parse_seen(&bytes) {
            Ok(seen) if seen.notes.len() <= FLOORS => seen,
            _ => {
                warnings.insert("A file of overmap notes was damaged and left out.".into());
                continue;
            }
        };
        for (layer, floor) in seen.notes.into_iter().enumerate() {
            for (x, y, text, dangerous, radius) in floor {
                let inside = (0..OVERMAP).contains(&x) && (0..OVERMAP).contains(&y);
                let note = OvermapNote {
                    at: [
                        ox.saturating_mul(OVERMAP).saturating_add(x),
                        oy.saturating_mul(OVERMAP).saturating_add(y),
                        layer as i32 - DEPTH,
                    ],
                    text,
                    dangerous,
                    radius: u16::try_from(radius).unwrap_or(u16::MAX),
                };
                if inside && note.sound() {
                    notes.push(note);
                } else {
                    warnings.insert("An overmap note that cannot be kept was left out.".into());
                }
            }
        }
    }
    ensure!(notes.len() <= MAX_NOTES, "too many overmap notes");
    notes.sort_by_key(|note| order(note.at));
    Ok(notes)
}

/// The traps of the character record that are on the floors.
fn read_traps(
    body: &Value,
    areas: &[&Nearby],
    data: &Catalog,
    warnings: &mut BTreeSet<String>,
) -> Vec<Known> {
    #[derive(Deserialize)]
    struct Row {
        x: i32,
        y: i32,
        z: i32,
        trap: String,
    }
    let Some(rows) = body["player"].get("known_traps") else {
        return Vec::new();
    };
    let Ok(rows) = serde_json::from_value::<Vec<Row>>(rows.clone()) else {
        warnings.insert("The traps that the survivor knew were left out.".into());
        return Vec::new();
    };
    // BN keeps the first of two entries for a square.
    let mut found = BTreeMap::new();
    for Row { x, y, z, trap } in rows {
        let at = [x, y, z];
        if !valid_id(&trap) || !areas.iter().any(|area| area.local(at).is_some()) {
            continue;
        }
        // Traps that are always in sight are not known, they are seen.
        match data.trap(&trap) {
            Some(kind) if kind.visibility < 0 || kind.always_invisible => {}
            Some(_) => {
                found.entry(order(at)).or_insert(Known { at, id: trap });
            }
            None => {
                warnings.insert("A trap of an unknown kind was forgotten.".into());
            }
        }
    }
    found.into_values().collect()
}

/// Consecutive squares of one row make one run.
fn runs(cells: Cells) -> (Vec<Run>, Vec<Kind>) {
    let mut runs: Vec<Run> = Vec::new();
    let mut kinds = BTreeMap::new();
    let mut next = None;
    let mut width = 0;
    for ((z, y, x), Square { glyph, kind }) in cells {
        if next != Some((z, y, x)) {
            width = 0;
            runs.push(Run {
                at: [x, y, z],
                glyphs: String::new(),
                kinds: Kinds::default(),
            });
        }
        if let Some(run) = runs.last_mut() {
            run.glyphs.push(glyph);
            let place = kind.map(|kind| {
                let next = kinds.len() + 1;
                *kinds.entry(kind).or_insert(next)
            });
            let place = place.and_then(|n| u16::try_from(n).ok());
            run.kinds.set(width, place.unwrap_or(0));
            width += 1;
        }
        next = Some((z, y, x.saturating_add(1)));
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|&(_, place)| place);
    (runs, kinds.into_iter().map(|(kind, _)| kind).collect())
}

impl Memory {
    pub(in crate::world::bn_save) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Read what BN kept of the survivor for the floors that the import has.
    pub(super) fn read(
        source: &mut Source,
        areas: &[&Nearby],
        body: &Value,
        data: &Catalog,
        warnings: &mut BTreeSet<String>,
    ) -> Result<Self> {
        let mut cells = Cells::new();
        for (rx, ry, z) in reach(areas, REGION * SUBMAP) {
            let name = format!("{rx}.{ry}.{z}.mmr");
            let Some(bytes) = source.read_player(&name, &format!(".mm1/{name}"))? else {
                continue;
            };
            if read_region(&bytes, [rx, ry, z], areas, data, &mut cells).is_err() {
                warnings.insert("A file of remembered squares was damaged and left out.".into());
            }
        }
        let (runs, kinds) = runs(cells);
        let memory = Self {
            runs,
            kinds,
            notes: read_notes(source, areas, warnings)?,
            traps: read_traps(body, areas, data, warnings),
        };
        Budget::new(ImportLimit::TileText).take(serde_json::to_string(&memory)?.len())?;
        Ok(memory)
    }

    /// The counts for the world report. None without any memory.
    pub(super) fn info(&self) -> Option<Value> {
        (!self.is_empty()).then(|| {
            json!({
                "squares": self.runs.iter().map(|r| r.glyphs.chars().count()).sum::<usize>(),
                "notes": self.notes.len(),
                "traps": self.traps.len(),
            })
        })
    }

    /// A save that was edited must still hold only what an import can write.
    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        ensure!(
            save.in_wave(gates::B_MAP_MEMORY),
            "BN map memory needs newer rules"
        );
        let saved = |at: Abs| save.native_areas().any(|area| area.local(at).is_some());
        let mut end = None;
        for run in &self.runs {
            let [x, y, z] = run.at;
            ensure!(
                end.map_or(true, |end| order(run.at) > end),
                "unordered remembered squares"
            );
            let width = i32::try_from(run.glyphs.chars().count()).context("long run")?;
            ensure!(
                width > 0
                    && run.glyphs.chars().all(usable)
                    && (0..width).all(|i| saved([x.saturating_add(i), y, z])),
                "invalid remembered squares"
            );
            let kind = |(i, kind): (u32, u16)| {
                i < width.unsigned_abs() && usize::from(kind) <= self.kinds.len()
            };
            ensure!(run.kinds.known().all(kind), "invalid remembered kinds");
            // Runs of one row that touch are one run.
            end = Some((z, y, x.saturating_add(width)));
        }
        ensure!(
            self.notes.len() <= MAX_NOTES
                && self.notes.iter().all(OvermapNote::sound)
                && self
                    .notes
                    .windows(2)
                    .all(|n| order(n[0].at) <= order(n[1].at)),
            "invalid overmap notes"
        );
        ensure!(
            self.traps
                .windows(2)
                .all(|t| order(t[0].at) < order(t[1].at))
                && self.traps.iter().all(|t| valid_id(&t.id) && saved(t.at)),
            "invalid known traps"
        );
        Budget::new(ImportLimit::TileText).take(serde_json::to_string(self)?.len())?;
        Ok(())
    }
}

impl BnSave {
    /// The notes of the survivor and what he remembered of the squares and
    /// traps of every floor, ready for the senses of the new world.
    pub(super) fn stage_memory(&self, world: &mut World<'_>) -> Result<()> {
        let Some(start) = self.nearby.as_ref().filter(|_| !self.memory.is_empty()) else {
            return Ok(());
        };
        let zones = self
            .native_areas()
            .map(|area| (area, name(area.origin, start.origin)))
            .collect::<Vec<_>>();
        let place = |at: Abs| {
            zones
                .iter()
                .find_map(|(area, zone)| Some((zone, area.local(at)?)))
        };
        let mut cells: BTreeMap<&String, Vec<(Point, char, u16)>> = BTreeMap::new();
        for run in &self.memory.runs {
            let [x, y, z] = run.at;
            for (i, glyph) in (0..).zip(run.glyphs.chars()) {
                let kind = run.kinds.at(i);
                let x = x.saturating_add_unsigned(i);
                if let Some((zone, p)) = place([x, y, z]) {
                    cells.entry(zone).or_default().push((p, glyph, kind));
                }
            }
        }
        let traps = self
            .memory
            .traps
            .iter()
            .filter_map(|known| {
                let (zone, p) = place(known.at)?;
                Some((zone.clone(), p, known.id.clone()))
            })
            .collect();
        let imported = Imported {
            cells: cells
                .into_iter()
                .map(|(zone, list)| (zone.clone(), list))
                .collect(),
            kinds: self.memory.kinds.clone(),
            traps,
        };
        world.stage_memory(self.memory.notes.clone(), imported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: a remembered `.mmr` run whose count overflows `tile + count` is
    /// rejected with `Err`. Why: `usize::MAX` panicked in debug and wrapped in
    /// release. How: feed runs `[1, u64::MAX]` to `read_submap_runs`.
    #[test]
    fn memory_run_count_overflow_is_rejected() {
        let runs = vec![
            vec![json!("t"), json!(0), json!(0), json!(0), json!(1)],
            vec![json!("t"), json!(0), json!(0), json!(0), json!(u64::MAX)],
        ];
        let data = Catalog::from_json(
            r#"[{"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        let mut found = Cells::new();
        let err = read_submap_runs(&runs, [0, 0, 0], &data, |_| false, &mut found).unwrap_err();
        assert!(
            format!("{err:#}").contains("invalid remembered tile count"),
            "{err:#}"
        );
    }
}
