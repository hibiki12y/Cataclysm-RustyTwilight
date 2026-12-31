//! What BN's mapgen leaves on a square besides tiles, loot and monsters: the text of signs and
//! graffiti, the commands of a terminal, the fuel of a pump and the vehicles to place.
//!
//! Nothing here changes a map. The notes draw from a stream of their own, and a record that
//! cannot be read is left out, so an older game keeps every tile and every roll. No save holds
//! them: the seed of the map gives them again.

use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

use serde::Deserialize;
use serde_json::{Map as Object, Value};

use super::paint::{rotate, Size};
use crate::{random::Random, Cell, Map, Point, World};

/// More notes than this on one map come from a runaway record. The rest is dropped.
const LIMIT: usize = 1 << 13;

/// BN's text for a square where no city is known.
const NO_CITY: &str = "illegible city name";

/// Text on a sign or a wall, before its tags are filled in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Writing {
    /// BN's English text with its tags. It is also the key of a translation. Empty for a snippet
    /// category that BN names but never defines, which leaves a sign that nobody can read.
    pub source: String,
    seed: u64,
}

impl Writing {
    pub(crate) fn new(source: impl Into<String>, seed: u64) -> Self {
        Self {
            source: source.into(),
            seed,
        }
    }

    /// The English text as a reader sees it, without BN's color tags.
    pub fn read(&self, city: Option<&str>) -> String {
        self.fill(&self.source, city)
    }

    /// Fill in the tags of a translation of `source`. Every language shows the same names.
    pub fn fill(&self, text: &str, city: Option<&str>) -> String {
        let mut text = without_colors(text).replace("<city>", city.unwrap_or(NO_CITY));
        for (stream, (tag, names)) in (1..).zip(Names::get().tags()) {
            let mut rng = Random(self.seed ^ (stream << 56));
            while !names.is_empty() && text.contains(tag) {
                let name = &names[rng.below(names.len() as u64) as usize];
                text = text.replacen(tag, name, 1);
            }
        }
        text
    }
}

pub(crate) fn without_colors(text: &str) -> String {
    let mut parts = text.split("<color_");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        plain.push_str(part.split_once('>').map_or(part, |(_, rest)| rest));
    }
    plain.replace("</color>", "")
}

/// The name of a town in English and in Korean, from the same roll.
pub(crate) fn town_names(roll: u64) -> [&'static str; 2] {
    static KOREAN: OnceLock<Vec<String>> = OnceLock::new();
    let korean = KOREAN.get_or_init(|| {
        let source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/names/ko.json"
        ));
        let rows: Vec<NameRow> = serde_json::from_str(source).expect("BN name records");
        let towns = rows.into_iter().filter(|row| row.usage == "city");
        towns.map(|row| row.name).collect()
    });
    [&Names::get().town, korean].map(|list| list[(roll % list.len() as u64) as usize].as_str())
}

#[derive(Deserialize)]
struct NameRow {
    usage: String,
    name: String,
}

/// The name lists behind the tags of a text, always the English ones.
#[derive(Default)]
struct Names {
    full: Vec<String>,
    family: Vec<String>,
    given: Vec<String>,
    town: Vec<String>,
}

impl Names {
    fn get() -> &'static Self {
        static NAMES: OnceLock<Names> = OnceLock::new();
        NAMES.get_or_init(|| {
            let source = include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../data/names/en.json"
            ));
            let rows: Vec<NameRow> = serde_json::from_str(source).expect("BN name records");
            let mut names = Self::default();
            for NameRow { usage, name } in rows {
                match usage.as_str() {
                    "backer" => names.full.push(name),
                    "family" => names.family.push(name),
                    "given" => names.given.push(name),
                    "city" => names.town.push(name),
                    "universal" => {
                        names.family.push(name.clone());
                        names.given.push(name);
                    }
                    _ => {}
                }
            }
            names
        })
    }

    fn tags(&self) -> [(&'static str, &[String]); 4] {
        [
            ("<full_name>", &self.full),
            ("<family_name>", &self.family),
            ("<given_name>", &self.given),
            ("<town_name>", &self.town),
        ]
    }
}

/// A terminal as mapgen sets it up. Alerts and spent commands belong to the game.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Console {
    pub name: String,
    /// BN shows its general message when this is absent.
    pub access_denied: Option<String>,
    /// Difficulty of logging in. Zero asks for no hacking.
    pub security: i32,
    /// The mission that made this map uses the terminal.
    pub target: bool,
    pub options: Vec<ConsoleOption>,
    /// BN ids of what a failed hack can cause, in the order of the record.
    pub failures: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConsoleOption {
    pub name: String,
    /// BN id of the command, for example `unlock`.
    pub action: String,
    pub security: i32,
}

/// Fuel in a pump at BN's default spawn rate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pump {
    pub fuel: String,
    pub amount: u32,
}

/// Which part of a record asked for a vehicle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VehicleSource {
    /// `place_vehicles` of the whole map, which `World::populate_vehicles` places by itself.
    Section,
    /// `place_vehicles` of a nested map. The mission convoy, which the zone places by itself, is
    /// one of these.
    Nested,
    /// A symbol of the `vehicles` layer, in a palette or in a map.
    Symbol,
}

/// How a crashed hull hit the ground. Whole percents keep notes comparable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Crash {
    pub damage: [u8; 2],
    /// Map squares from the vehicle origin, -4..=3.
    pub centre: [i8; 2],
    /// Radius of the impact, 7..=16.
    pub radius: u8,
    /// Mounts whose crew member left the wreck (cargo removed before smash).
    pub emptied: Vec<[i16; 2]>,
}

/// A vehicle that mapgen wants on this square. Whether it appears, and what else is in its way,
/// is still open.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VehicleNote {
    /// A vehicle group or a single prototype.
    pub vehicle: String,
    pub source: VehicleSource,
    /// Percent, one by default as in BN.
    pub chance: u32,
    /// Clockwise degrees from east on this map. As in BN, turning a nested map moves its
    /// vehicles but leaves their heading, and only a turn of the whole section changes it.
    pub rotation: i32,
    /// Percent of the tank, or -1 for a random amount.
    pub fuel: i32,
    /// BN's damage code, -1 for light damage.
    pub status: i32,
    pub locked: Option<bool>,
    pub beyond_bounds: bool,
    /// The repetition of its record that made it, from zero. BN repeats no symbol.
    pub round: u32,
    /// Made inside a nested map, also by a symbol of one.
    pub nested: bool,
    /// Not among the notes of earlier rules, so it does not count against their limit.
    pub(super) extra: bool,
    /// For the rolls that are left, so that one vehicle cannot shift those of another.
    pub seed: u64,
    /// Impact damage and emptied crew mounts for a crashed aircraft or helicopter.
    pub crash: Option<Crash>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Note {
    Sign(Writing),
    Graffiti(Writing),
    Console(Arc<Console>),
    Pump(Pump),
    Vehicle(VehicleNote),
    /// A resident spawned by a map extra on the first visit.
    Resident {
        template: &'static str,
    },
}

impl Note {
    /// A later room can build over a terminal, and an explosion can take a sign away.
    fn fits(&self, cell: Cell<'_>) -> bool {
        match self {
            Self::Sign(_) => cell.furniture.is_some_and(|f| f.flags.contains("SIGN")),
            Self::Console(_) => cell.terrain.id == "t_console",
            Self::Pump(pump) => cell.terrain.id == pump_terrain(pump.fuel == "diesel"),
            Self::Graffiti(_) | Self::Vehicle(_) | Self::Resident { .. } => true,
        }
    }

    /// Two notes of one kind share a square only when both are vehicles or residents.
    fn replaces(&self, other: &Self) -> bool {
        !matches!(self, Self::Vehicle(_) | Self::Resident { .. })
            && std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

pub(super) fn pump_terrain(diesel: bool) -> &'static str {
    if diesel {
        "t_diesel_pump"
    } else {
        "t_gas_pump"
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Annotation {
    pub position: Point,
    pub note: Note,
}

/// The notes of one map in the order in which mapgen made them. Copies of a map share them.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Annotations(Arc<Vec<Annotation>>);

impl Annotations {
    #[cfg(test)]
    pub(crate) fn push_for_test(&mut self, position: Point, note: Note) {
        Arc::make_mut(&mut self.0).push(Annotation { position, note });
    }

    /// Move every note, or drop it where `to` gives no square.
    pub(crate) fn relocate(mut self, to: impl Fn(Point) -> Option<Point>) -> Self {
        if !self.0.is_empty() {
            relocate(Arc::make_mut(&mut self.0), 0, to);
        }
        self
    }

    /// Keep only notes matching `keep`.
    pub(crate) fn retain(mut self, keep: impl Fn(&Annotation) -> bool) -> Self {
        if !self.0.is_empty() {
            Arc::make_mut(&mut self.0).retain(keep);
        }
        self
    }

    /// Turn a whole section clockwise. Its vehicles turn with it.
    pub(super) fn turn(self, size: Size, turns: u16) -> Self {
        let mut turned = self.relocate(|p| Some(rotate(p, size, turns)));
        if !turned.0.is_empty() {
            for entry in Arc::make_mut(&mut turned.0) {
                if let Note::Vehicle(vehicle) = &mut entry.note {
                    vehicle.rotation = (vehicle.rotation + 90 * i32::from(turns)).rem_euclid(360);
                }
            }
        }
        turned
    }
}

fn relocate(notes: &mut Vec<Annotation>, start: usize, to: impl Fn(Point) -> Option<Point>) {
    let mut index = 0;
    notes.retain_mut(|entry| {
        index += 1;
        index <= start || to(entry.position).map(|p| entry.position = p).is_some()
    });
}

impl Map<'_> {
    /// Add a single note to this map (used by map extras).
    pub(crate) fn add_annotation(&mut self, position: Point, note: Note) {
        let notes = Arc::make_mut(&mut self.annotations.0);
        notes.retain(|old| old.position != position || !note.replaces(&old.note));
        notes.push(Annotation { position, note });
    }

    /// Everything that mapgen noted on the squares of this map, as far as it still applies.
    /// A game asks through [`World::annotated_map`].
    pub fn annotations(&self) -> impl Iterator<Item = &Annotation> {
        self.annotations
            .0
            .iter()
            .filter(|entry| self.at(entry.position).is_some_and(|c| entry.note.fits(c)))
    }

    fn notes_at(&self, at: Point) -> impl Iterator<Item = &Note> {
        self.annotations()
            .filter(move |entry| entry.position == at)
            .map(|entry| &entry.note)
    }

    /// Remove and return every vehicle placement noted on this map, preserving
    /// the original order of both taken and remaining entries.
    pub(crate) fn take_vehicles(&mut self) -> Vec<Annotation> {
        let is_vehicle = |a: &Annotation| matches!(a.note, Note::Vehicle(_));
        if !self.annotations.0.iter().any(is_vehicle) {
            return Vec::new();
        }
        let all = Arc::make_mut(&mut self.annotations.0);
        let mut kept = Vec::with_capacity(all.len());
        let mut taken = Vec::new();
        for entry in std::mem::take(all) {
            if is_vehicle(&entry) {
                taken.push(entry);
            } else {
                kept.push(entry);
            }
        }
        *all = kept;
        taken
    }

    /// Forget the sign of a square, whether its furniture still shows it or
    /// not, and tell whether there was one.
    pub(crate) fn erase_sign(&mut self, at: Point) -> bool {
        let sign = |a: &Annotation| a.position == at && matches!(a.note, Note::Sign(_));
        let found = self.annotations.0.iter().any(sign);
        if found {
            Arc::make_mut(&mut self.annotations.0).retain(|a| !sign(a));
        }
        found
    }

    #[cfg(test)]
    pub(crate) fn note_sign(&mut self, position: Point, text: &str) {
        let note = Note::Sign(Writing {
            source: text.into(),
            seed: 0,
        });
        Arc::make_mut(&mut self.annotations.0).push(Annotation { position, note });
    }

    pub fn sign_at(&self, at: Point) -> Option<&Writing> {
        self.notes_at(at).find_map(|note| match note {
            Note::Sign(text) => Some(text),
            _ => None,
        })
    }

    pub fn graffiti_at(&self, at: Point) -> Option<&Writing> {
        self.notes_at(at).find_map(|note| match note {
            Note::Graffiti(text) => Some(text),
            _ => None,
        })
    }

    pub fn console_at(&self, at: Point) -> Option<&Console> {
        self.notes_at(at).find_map(|note| match note {
            Note::Console(console) => Some(console.as_ref()),
            _ => None,
        })
    }

    /// The terminal that mapgen placed here, also when its tile is gone since.
    pub(crate) fn placed_console(&self, at: Point) -> Option<&Console> {
        let here = self.annotations.0.iter().filter(|e| e.position == at);
        here.map(|e| &e.note).find_map(|note| match note {
            Note::Console(console) => Some(console.as_ref()),
            _ => None,
        })
    }

    pub fn pump_at(&self, at: Point) -> Option<&Pump> {
        self.notes_at(at).find_map(|note| match note {
            Note::Pump(pump) => Some(pump),
            _ => None,
        })
    }

    /// Add the notes of a room whose tiles are already here. They win over older ones, and
    /// notes that the room has built over go away.
    pub(crate) fn annotate(&mut self, origin: Point, room: Annotations) {
        if room.0.is_empty() && self.annotations.0.is_empty() {
            return;
        }
        let mut notes = std::mem::take(Arc::make_mut(&mut self.annotations.0));
        for entry in room.0.iter() {
            let position = Point {
                x: origin.x + entry.position.x,
                y: origin.y + entry.position.y,
            };
            notes.retain(|old| old.position != position || !entry.note.replaces(&old.note));
            notes.push(Annotation {
                position,
                note: entry.note.clone(),
            });
        }
        notes.retain(|entry| self.at(entry.position).is_some_and(|c| entry.note.fits(c)));
        self.annotations = Annotations(Arc::new(notes));
    }

    /// The notes of a finished site replace those on the ground below it.
    pub(crate) fn install_annotations(&mut self, origin: Point, site: &Self) {
        let outside = |p: Point| {
            p.x < origin.x
                || p.y < origin.y
                || p.x - origin.x >= site.width()
                || p.y - origin.y >= site.height()
        };
        self.annotations =
            std::mem::take(&mut self.annotations).relocate(|p| outside(p).then_some(p));
        self.annotate(origin, site.annotations.clone());
    }
}

impl<'a> World<'a> {
    /// The current map for reading what mapgen wrote on it. Games from before rule wave 2 have
    /// no signs to read, no terminals to use and no counted fuel, and never get any.
    pub fn annotated_map(&self) -> Option<&Map<'a>> {
        self.in_wave(2).then(|| self.map())
    }
}

/// The texts that signs, graffiti and terminals take from a category.
#[derive(Debug, Default)]
pub(crate) struct Snippets(pub(crate) BTreeMap<String, Vec<String>>);

impl Snippets {
    pub(crate) fn get(&self, category: &str) -> &[String] {
        self.0.get(category).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn add(&mut self, row: &Value) {
        let Some(category) = row["category"].as_str() else {
            return;
        };
        let texts = match &row["text"] {
            Value::Array(entries) => entries.iter().filter_map(text).collect::<Vec<_>>(),
            single => text(single).into_iter().collect(),
        };
        self.0.entry(category.to_owned()).or_default().extend(texts);
    }
}

/// A plain string, a translation object or an entry of a snippet list.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Object(row) => text(row.get("text").or_else(|| row.get("str"))?),
        _ => None,
    }
}

/// An inclusive range. A list with one entry keeps the default of an optional field as its end.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span(u32, u32);

impl Span {
    fn read(value: &Value, end: Option<u32>) -> Option<Self> {
        let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let (a, b) = match value.as_array().map(Vec::as_slice) {
            None => (number(value)?, number(value)?),
            Some([a]) => (number(a)?, end.map_or_else(|| number(a), Some)?),
            Some([a, b]) => (number(a)?, number(b)?),
            Some(_) => return None,
        };
        Some(Self(a.min(b), a.max(b)))
    }

    fn optional(row: &Value, key: &str, default: u32) -> Option<Self> {
        match row.get(key) {
            None => Some(Self(default, default)),
            Some(value) => Self::read(value, Some(default)),
        }
    }

    fn roll(self, rng: &mut Random) -> u32 {
        if self.0 == self.1 {
            self.0
        } else {
            self.0 + rng.below(u64::from(self.1 - self.0) + 1) as u32
        }
    }
}

#[derive(Debug)]
pub(super) enum Text {
    Fixed(String),
    Snippet(String),
}

impl Text {
    /// BN prefers the snippet when a record names both.
    fn read(row: &Value, key: &str) -> Option<Self> {
        let given = |key: &str| {
            row[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        given("snippet")
            .map(Self::Snippet)
            .or_else(|| given(key).map(Self::Fixed))
    }
}

#[derive(Debug)]
pub(super) struct VehicleRule {
    vehicle: String,
    chance: Span,
    rotations: Vec<i32>,
    fuel: i32,
    status: i32,
    locked: Option<bool>,
    beyond_bounds: bool,
}

fn extra(note: &Note) -> bool {
    matches!(note, Note::Vehicle(vehicle) if vehicle.extra)
}

/// How one mapgen object fills its note.
#[derive(Debug)]
pub(super) enum Rule {
    Sign(Text),
    Graffiti(Text),
    Console(Arc<Console>),
    Pump(Span),
    Vehicle(VehicleRule),
}

fn integer(value: &Value) -> Option<i32> {
    value.as_i64().and_then(|n| i32::try_from(n).ok())
}

impl Rule {
    /// None for a layer without a note and for a record that BN would refuse.
    pub(super) fn read(layer: &str, row: &Value) -> Option<Self> {
        Some(match layer {
            "signs" => Self::Sign(Text::read(row, "signage")?),
            "graffiti" => Self::Graffiti(Text::read(row, "text")?),
            "computers" => Self::Console(Arc::new(console(row))),
            "gaspumps" => Self::Pump(Span::optional(row, "amount", 0)?),
            "vehicles" => Self::Vehicle(VehicleRule {
                vehicle: row["vehicle"].as_str()?.to_owned(),
                chance: Span::optional(row, "chance", 1)?,
                rotations: match &row["rotation"] {
                    Value::Null => vec![0],
                    Value::Array(turns) if turns.is_empty() => return None,
                    Value::Array(turns) => turns.iter().map(integer).collect::<Option<_>>()?,
                    turn => vec![integer(turn)?],
                },
                fuel: integer(&row["fuel"]).unwrap_or(-1),
                status: integer(&row["status"]).unwrap_or(-1),
                locked: row["locked"].as_bool(),
                beyond_bounds: row["place_beyond_bounds"] == true,
            }),
            _ => return None,
        })
    }
}

fn console(row: &Value) -> Console {
    let list = |key: &str| row[key].as_array().map_or(&[][..], Vec::as_slice);
    let action = |entry: &Value| Some(entry["action"].as_str()?.to_owned());
    Console {
        name: text(&row["name"]).unwrap_or_default(),
        access_denied: text(&row["access_denied"]).filter(|s| !s.is_empty()),
        security: integer(&row["security"]).unwrap_or(0),
        target: row["target"] == true,
        options: list("options")
            .iter()
            .filter_map(|entry| {
                Some(ConsoleOption {
                    name: text(&entry["name"]).unwrap_or_default(),
                    action: action(entry)?,
                    security: integer(&entry["security"]).unwrap_or(0),
                })
            })
            .collect(),
        failures: list("failures").iter().filter_map(action).collect(),
    }
}

/// A note without a tile of its own: graffiti and vehicles.
#[derive(Debug)]
pub(super) struct Placed {
    /// Absent for a symbol, which has its square already.
    square: Option<(Span, Span)>,
    repeat: Span,
    rule: Rule,
}

impl Placed {
    fn read(layer: &str, row: &Value, symbol: bool) -> Option<Self> {
        Some(Self {
            square: if symbol {
                None
            } else {
                Some((Span::read(&row["x"], None)?, Span::read(&row["y"], None)?))
            },
            repeat: Span::optional(row, "repeat", 1)?,
            rule: Rule::read(layer, row)?,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct PlacedRules {
    pub(super) symbols: BTreeMap<String, Vec<Placed>>,
    pub(super) coordinates: Vec<Placed>,
}

impl PlacedRules {
    /// Take the layers out of a mapgen object or a palette. Whatever they hold, the map itself
    /// is read as if they were not there.
    pub(super) fn take(object: &mut Object<String, Value>) -> Self {
        let mut rules = Self::default();
        for (key, layer) in [
            ("place_graffiti", "graffiti"),
            ("place_vehicles", "vehicles"),
        ] {
            let rows = object.remove(key);
            for row in rows.iter().filter_map(Value::as_array).flatten() {
                rules.coordinates.extend(Placed::read(layer, row, false));
            }
        }
        for (key, layer) in [("vehicles", "vehicles"), ("\0codex_graffiti", "graffiti")] {
            if let Some(Value::Object(symbols)) = object.remove(key) {
                for (sym, value) in symbols {
                    let rows = match &value {
                        Value::Array(rows) => rows.as_slice(),
                        row => std::slice::from_ref(row),
                    };
                    rules
                        .symbols
                        .entry(sym)
                        .or_default()
                        .extend(rows.iter().filter_map(|row| Placed::read(layer, row, true)));
                }
            }
        }
        rules
    }
}

/// Collects the notes of one map while its rooms are drawn.
pub(super) struct Rolls<'a> {
    rng: Random,
    snippets: &'a Snippets,
    notes: Vec<Annotation>,
    /// The notes of `notes` that earlier rules did not have.
    extra: usize,
    /// For the vehicles that come after the limit of earlier rules.
    extra_rng: Random,
}

impl<'a> Rolls<'a> {
    pub(super) fn new(seed: u64, snippets: &'a Snippets) -> Self {
        Self {
            rng: Random(seed ^ 0x6e6f_7465_7300_0001),
            snippets,
            notes: Vec::new(),
            extra: 0,
            extra_rng: Random(seed ^ 0x6e6f_7465_7300_0002),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.notes.len()
    }

    pub(super) fn finish(self) -> Annotations {
        Annotations(Arc::new(self.notes))
    }

    /// Turn the notes of a nested chunk into the squares of its parent. A vehicle can lie below
    /// its chunk, because BN checks it against the whole 24x24 tile. So only `root`, the canvas
    /// of the outermost map, drops it outside of the tile where the chunk was called.
    pub(super) fn relocate_chunk(
        &mut self,
        start: usize,
        size: Size,
        turns: u16,
        origin: Point,
        canvas: Size,
        root: bool,
    ) {
        let mut index = 0;
        self.notes.retain_mut(|entry| {
            index += 1;
            if index <= start {
                return true;
            }
            let (x, y) = (i32::from(entry.position.x), i32::from(entry.position.y));
            let (w, h) = (i32::from(size.0), i32::from(size.1));
            let (x, y) = match turns % 4 {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                3 => (y, w - 1 - x),
                _ => (x, y),
            };
            let (x, y) = (x + i32::from(origin.x), y + i32::from(origin.y));
            let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                return false;
            };
            entry.position = Point { x, y };
            let inside = x < canvas.0 && y < canvas.1;
            match &mut entry.note {
                Note::Vehicle(vehicle) => {
                    vehicle.extra |= !inside;
                    !root || inside && (x / 24, y / 24) == (origin.x / 24, origin.y / 24)
                }
                _ => inside,
            }
        });
        self.extra = self.notes.iter().filter(|e| extra(&e.note)).count();
    }

    fn write(&mut self, text: &Text) -> Writing {
        let source = match text {
            Text::Fixed(text) => text.clone(),
            Text::Snippet(category) => match self.snippets.0.get(category) {
                Some(texts) if !texts.is_empty() => {
                    texts[self.rng.below(texts.len() as u64) as usize].clone()
                }
                _ => String::new(),
            },
        };
        Writing {
            source,
            seed: self.rng.next(),
        }
    }

    /// Note what a fixture has just put on `position`. `fuel` is the choice of a pump.
    pub(super) fn fixture(&mut self, rule: &Rule, position: Point, fuel: &str) {
        let note = match rule {
            Rule::Sign(text) => Note::Sign(self.write(text)),
            Rule::Console(console) => Note::Console(console.clone()),
            Rule::Pump(amount) => Note::Pump(Pump {
                fuel: fuel.to_owned(),
                amount: match amount.roll(&mut self.rng) {
                    0 => Span(10_000, 50_000).roll(&mut self.rng),
                    amount => amount,
                },
            }),
            Rule::Graffiti(_) | Rule::Vehicle(_) => return,
        };
        self.push(position, note);
    }

    /// Note graffiti or a vehicle, on the square `at` of a symbol or on its own coordinates.
    pub(super) fn place(&mut self, placed: &Placed, at: Option<Point>, size: Size, nested: bool) {
        let full = |rolls: &Self| rolls.notes.len() - rolls.extra >= LIMIT;
        // Earlier rules stop here without another roll. A vehicle still needs its request, once
        // for a symbol, which BN does not repeat.
        let rounds = if full(self) {
            if !matches!(placed.rule, Rule::Vehicle(_)) {
                return;
            }
            std::mem::swap(&mut self.rng, &mut self.extra_rng);
            let rounds = match at {
                Some(_) => 1,
                None => placed.repeat.roll(&mut self.rng).max(1),
            };
            std::mem::swap(&mut self.rng, &mut self.extra_rng);
            rounds
        } else {
            placed.repeat.roll(&mut self.rng).max(1)
        };
        for round in 0..rounds {
            let over = full(self);
            let wanted = matches!(placed.rule, Rule::Vehicle(_)) && (at.is_none() || round == 0);
            if over && (!wanted || self.extra >= LIMIT) {
                return;
            }
            if over {
                std::mem::swap(&mut self.rng, &mut self.extra_rng);
            }
            self.place_one(placed, at, size, nested, round, over);
            if over {
                std::mem::swap(&mut self.rng, &mut self.extra_rng);
            }
        }
    }

    fn place_one(
        &mut self,
        placed: &Placed,
        at: Option<Point>,
        size: Size,
        nested: bool,
        round: u32,
        over: bool,
    ) {
        let square = match (at, placed.square) {
            (Some(p), _) => Some(p),
            (None, Some((x, y))) => {
                let (x, y) = (x.roll(&mut self.rng), y.roll(&mut self.rng));
                u16::try_from(x)
                    .ok()
                    .zip(u16::try_from(y).ok())
                    .map(|(x, y)| Point { x, y })
            }
            (None, None) => None,
        };
        let mut note = match &placed.rule {
            Rule::Graffiti(text) => Note::Graffiti(self.write(text)),
            Rule::Vehicle(rule) => Note::Vehicle(VehicleNote {
                vehicle: rule.vehicle.clone(),
                source: match (at, nested) {
                    (Some(_), _) => VehicleSource::Symbol,
                    (None, true) => VehicleSource::Nested,
                    (None, false) => VehicleSource::Section,
                },
                chance: rule.chance.roll(&mut self.rng),
                rotation: rule.rotations[self.rng.below(rule.rotations.len() as u64) as usize]
                    .rem_euclid(360),
                fuel: rule.fuel,
                status: rule.status,
                locked: rule.locked,
                beyond_bounds: rule.beyond_bounds,
                round,
                nested,
                extra: over,
                seed: self.rng.next(),
                crash: None,
            }),
            _ => return,
        };
        // Writing without a word is no writing.
        let blank = matches!(&note, Note::Graffiti(text) if text.source.is_empty());
        let Some(p) = square.filter(|_| !blank) else {
            return;
        };
        if p.x >= size.0 || p.y >= size.1 {
            // BN checks a vehicle of a nested map against the whole tile, not against its
            // chunk. Earlier rules had no note there.
            match &mut note {
                Note::Vehicle(vehicle) if nested && at.is_none() && p.x < 24 && p.y < 24 => {
                    vehicle.extra = true;
                }
                _ => return,
            }
        }
        if extra(&note) {
            if self.extra < LIMIT {
                self.extra += 1;
                self.notes.push(Annotation { position: p, note });
            }
        } else {
            self.push(p, note);
        }
    }

    fn push(&mut self, position: Point, note: Note) {
        if self.notes.len() - self.extra < LIMIT {
            self.notes.push(Annotation { position, note });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec};
    use serde_json::json;

    const fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn data() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"terrain","id":"t_console","name":"console","symbol":"6","move_cost":0},
            {"type":"terrain","id":"t_gas_pump","name":"pump","symbol":"&","move_cost":0},
            {"type":"furniture","id":"f_sign","name":"sign","symbol":"P","move_cost_mod":1,
                "required_str":-1,"flags":["SIGN"]}
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn sketch<'a>(data: &'a Catalog, rows: &[&str]) -> Map<'a> {
        let spec = json!({"rows":rows,"fill_ter":"floor",
            "terrain":{"6":"t_console","&":"t_gas_pump"},"furniture":{"P":"f_sign"}});
        serde_json::from_value::<MapSpec>(spec)
            .unwrap()
            .build(data)
            .unwrap()
    }

    fn sign(text: &str) -> Note {
        Note::Sign(Writing {
            source: text.into(),
            seed: 1,
        })
    }

    fn console(name: &str) -> Note {
        Note::Console(Arc::new(Console {
            name: name.into(),
            ..Console::default()
        }))
    }

    fn notes(rows: impl IntoIterator<Item = (Point, Note)>) -> Annotations {
        let entries = rows
            .into_iter()
            .map(|(position, note)| Annotation { position, note });
        Annotations(Arc::new(entries.collect()))
    }

    /// Breaking a sign takes its text away and putting the same tile back shows it again, as
    /// after a reload. Graffiti stays on any tile.
    #[test]
    fn a_note_needs_its_tile() {
        let data = data();
        let mut map = sketch(&data, &["P6."]);
        let wall = Note::Graffiti(Writing {
            source: "hi".into(),
            seed: 1,
        });
        map.annotate(
            p(0, 0),
            notes([
                (p(0, 0), sign("in")),
                (p(0, 0), wall),
                (p(1, 0), console("a")),
            ]),
        );
        let whole = map.at(p(0, 0)).unwrap();
        map.rebuild_furniture(p(0, 0), None);
        assert!(map.sign_at(p(0, 0)).is_none());
        assert_eq!(map.graffiti_at(p(0, 0)).unwrap().read(None), "hi");
        map.rebuild_tile(p(0, 0), whole);
        assert_eq!(map.sign_at(p(0, 0)).unwrap().read(None), "in");
        let floor = map.at(p(2, 0)).unwrap();
        map.rebuild_tile(p(1, 0), floor);
        assert!(map.console_at(p(1, 0)).is_none());
    }

    /// The last of two notes of one kind wins on a square, but a square can ask for two vehicles.
    #[test]
    fn a_later_note_replaces_only_its_own_kind() {
        let data = data();
        let mut map = sketch(&data, &["6."]);
        let row = json!({"vehicle":"cart"});
        let snippets = Snippets::default();
        let mut rolls = Rolls::new(1, &snippets);
        let cart = Placed::read("vehicles", &row, true).unwrap();
        rolls.fixture(&Rule::Console(Arc::default()), p(0, 0), "");
        rolls.place(&cart, Some(p(0, 0)), (2, 1), false);
        rolls.place(&cart, Some(p(0, 0)), (2, 1), false);
        rolls.fixture(&Rule::Sign(Text::Fixed("lost".into())), p(1, 0), "");
        map.annotate(p(0, 0), rolls.finish());
        map.annotate(p(0, 0), notes([(p(0, 0), console("later"))]));
        assert_eq!(map.console_at(p(0, 0)).unwrap().name, "later");
        // The sign had no tile, so three notes are left.
        assert_eq!(map.annotations.0.len(), 3);
    }

    /// A site laid into open ground clears the notes below it and brings its own.
    #[test]
    fn a_site_replaces_the_notes_of_its_ground() {
        let data = data();
        let mut ground = sketch(&data, &["P.P", "...", "..."]);
        ground.annotate(
            p(0, 0),
            notes([(p(0, 0), sign("covered")), (p(2, 0), sign("beside"))]),
        );
        let mut site = sketch(&data, &["P.", ".6"]);
        site.annotate(p(0, 0), notes([(p(1, 1), console("site"))]));
        ground.install_site(p(0, 0), &site);
        assert!(ground.sign_at(p(0, 0)).is_none());
        assert_eq!(ground.sign_at(p(2, 0)).unwrap().source, "beside");
        assert_eq!(ground.console_at(p(1, 1)).unwrap().name, "site");
        let mut lower = sketch(&data, &["...", "...", "..."]);
        lower.install_site(p(1, 1), &site);
        assert_eq!(lower.console_at(p(2, 2)).unwrap().name, "site");
    }

    /// Ranges follow BN: a missing end of an optional range is its default, and a pump whose
    /// amount is zero gets a random fill.
    #[test]
    fn amounts_follow_the_record() {
        let snippets = Snippets::default();
        let fill = |row: Value| {
            let rule = Rule::read("gaspumps", &row).unwrap();
            let mut rolls = Rolls::new(7, &snippets);
            rolls.fixture(&rule, p(0, 0), "gasoline");
            let Note::Pump(pump) = &rolls.notes[0].note else {
                panic!("no pump")
            };
            pump.amount
        };
        assert_eq!(fill(json!({"amount":100_000})), 100_000);
        assert!((10_000..=50_000).contains(&fill(json!({"amount":0}))));
        assert!((10_000..=50_000).contains(&fill(json!({}))));
        assert!(Rule::read("gaspumps", &json!({"amount":[1,2,3]})).is_none());
        let single = Span::optional(&json!({"chance":[30]}), "chance", 1).unwrap();
        assert_eq!((single.0, single.1), (1, 30));
    }
}
