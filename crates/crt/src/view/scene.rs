//! The map as data. It holds what the survivor sees or remembers and
//! nothing else: every value comes from `Seen`, which filters it.
mod flashes;
mod floor;
mod memory;
mod window;

pub(crate) use flashes::Flashes;
#[cfg(test)]
pub(crate) use flashes::TextKind;
pub(super) use memory::Past;
use std::collections::{BTreeMap, HashMap};
pub(crate) use window::MapWindow;

use crt_core::{Direction, Point};
use serde::Serialize;

use super::{
    marks::{Mark, Tone},
    sight::Seen,
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Scene {
    /// Monotonic generation assigned by the snapshot cache when a scene is built.
    /// Zero indicates an uncached scene (never eligible for the O(1) delta fast path).
    #[serde(skip)]
    pub gen: u64,
    pub zone: String,
    pub floor: i8,
    pub width: u16,
    pub height: u16,
    /// Web coordinates cover the active map and the visible part of its neighbors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<MapWindow>,
    /// Each BN id once. `Id` is an index into this list.
    pub ids: Vec<String>,
    /// How a tileset without one of these ids draws it, as far as BN says so.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub looks: BTreeMap<String, TileStyle>,
    /// Row by row. A square that was never seen is absent.
    pub cells: Vec<Cell>,
    pub bodies: Vec<Body>,
    pub npcs: Vec<Resident>,
    /// The squares of a lower floor seen through the air, row by row.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub below: Vec<Below>,
    pub monsters: Vec<Creature>,
    pub player: Avatar,
    /// In drawing order. The first `guided` marks are the suggested route.
    /// A client that shows a route of its own leaves these out.
    pub marks: Vec<Mark>,
    pub guided: usize,
    /// The aiming cursor, which the camera follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<Point>,
    /// Played once for a new number of `Snapshot::action`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flashes: Option<Flashes>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Id(u16);

/// Collects the ids of one scene in the order of their first use.
#[derive(Default)]
pub(super) struct Ids {
    list: Vec<String>,
    index: HashMap<String, Id>,
}

impl Ids {
    pub fn id(&mut self, name: &str) -> Id {
        if let Some(&id) = self.index.get(name) {
            return id;
        }
        let id = Id(u16::try_from(self.list.len()).expect("ids of one map"));
        self.list.push(name.into());
        self.index.insert(name.into(), id);
        id
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "seen", rename_all = "snake_case")]
pub(crate) enum Cell {
    Memory {
        at: Point,
        glyph: char,
        /// Missing if only the letter is known.
        #[serde(skip_serializing_if = "Option::is_none")]
        terrain: Option<Sprite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<Sprite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        vehicle: Option<VehicleTile>,
    },
    Shown {
        at: Point,
        terrain: Sprite,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<Sprite>,
        /// Missing if the terrain is known but the square is out of sight.
        #[serde(skip_serializing_if = "Option::is_none")]
        contents: Option<Contents>,
        /// Visible, but too dark for colors. Never set out of sight.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        dim: bool,
    },
}

impl Cell {
    pub fn at(&self) -> Point {
        match *self {
            Self::Memory { at, .. } | Self::Shown { at, .. } => at,
        }
    }
}

/// BN `looks_like`, and the letter and color of the text map.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct TileStyle {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyph: Option<char>,
    /// In the xterm palette.
    pub color: u8,
    /// A step onto it succeeds, so the browser may draw it at once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub walk: bool,
    /// Terrain with a roof or a floor over it, where no rain falls.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub roof: bool,
    /// The types and flags of a mutation, for the colors of the tileset.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Contents {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<VehicleTile>,
    /// The item on top of the pile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Id>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more_items: bool,
    /// Missing if a vehicle stands on the trap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trap: Option<Trap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<Field>,
}

fn unlinked(links: &u8) -> bool {
    *links == 0
}

/// `links` has one bit each for an equal neighbour in the north, east, south
/// and west, starting with the lowest. A hidden neighbour never counts. The
/// two bits above them turn furniture without such a neighbour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Sprite {
    pub id: Id,
    pub glyph: char,
    #[serde(skip_serializing_if = "unlinked")]
    pub links: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct VehicleTile {
    pub facing: Direction,
    /// The one part that BN draws on this square.
    pub part: Id,
    /// The tiles for a tileset without the part, the best one first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<Id>,
    /// The letter for a tileset without any of these tiles.
    pub glyph: char,
    /// The color of the letter in the xterm palette.
    pub color: u8,
    /// Picks one of several equal tiles.
    pub seed: u32,
    /// A cargo part of this square holds something.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub laden: bool,
    /// A vehicle under way leaves no picture in the memory.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub moving: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
    /// A door or curtain that stands open.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Trap {
    pub id: Id,
    pub glyph: char,
    pub dangerous: bool,
}

/// The strongest field of the square. `fallback` is an id for tilesets that
/// lack the first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Field {
    pub id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<Id>,
    pub glyph: char,
    pub tone: Tone,
    pub level: u8,
    #[serde(skip_serializing_if = "unlinked")]
    pub links: u8,
    /// The items of the square do not show through it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covers: bool,
}

/// A square of a lower floor, drawn at the place of the air above it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Below {
    pub at: Point,
    /// Floors down from the eyes.
    pub depth: u8,
    pub terrain: Sprite,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub furniture: Option<Sprite>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vehicle: Option<VehicleTile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<Id>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub more_items: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npc: Option<Resident>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monster: Option<Creature>,
}

/// What a person looks like, drawn in the order of these fields: the body,
/// `overlays`, clothes, weapon and `pace`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Figure<T> {
    pub female: bool,
    /// Effects, mutations and implants by the names of BN, as `effect_onfire`
    /// or `mutation_active_bio_blade`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<T>,
    pub worn: Vec<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wielded: Option<T>,
    /// `run`, `crouch` or `prone`. Nothing for somebody who walks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<&'static str>,
}

impl<T: Copy> Figure<T> {
    pub fn map<U>(&self, f: impl Fn(T) -> U) -> Figure<U> {
        Figure {
            female: self.female,
            overlays: self.overlays.iter().map(|&id| f(id)).collect(),
            worn: self.worn.iter().map(|&id| f(id)).collect(),
            wielded: self.wielded.map(f),
            pace: self.pace,
        }
    }
}

/// `rises` says that the corpse can come back, never when.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Body {
    pub at: Point,
    pub id: Id,
    pub rises: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Resident {
    pub at: Point,
    /// The same person always has the same seed.
    pub seed: u32,
    pub hostile: bool,
    #[serde(flatten)]
    pub figure: Figure<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Creature {
    pub at: Point,
    pub id: Id,
    /// Deterministic per-monster visual seed for stable sprites and facing.
    pub seed: u32,
    pub glyph: char,
    pub burning: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct Avatar {
    pub at: Point,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facing: Option<Direction>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub face_left: bool,
    #[serde(flatten)]
    pub figure: Figure<Id>,
}

impl Scene {
    pub(super) fn new(seen: &Seen) -> Self {
        Self::new_with_options(
            seen,
            crt_core::parallel::Options::new(crt_core::parallel::PoolKind::Turn),
        )
    }

    pub(super) fn new_with_options(seen: &Seen, opts: crt_core::parallel::Options) -> Self {
        let (width, height) = seen.size();
        let mut ids = Ids::default();
        let mut past = seen.past();
        let cells = seen
            .raw_cells(opts)
            .into_iter()
            .map(|raw| raw.intern(&mut ids, &mut past))
            .collect();
        let bodies = seen.bodies(&mut ids).collect();
        let npcs = seen.npcs(&mut ids).collect();
        let monsters = seen.monsters(&mut ids).collect();
        let below = seen.below(&mut ids);
        let player = seen.avatar(&mut ids);
        let mut marks = seen.route();
        let guided = marks.len();
        marks.extend(seen.marks());
        Self {
            gen: 0,
            looks: seen.tile_styles(&ids.list),
            zone: seen.zone().into(),
            floor: seen.floor(),
            width,
            height,
            window: None,
            cells,
            bodies,
            npcs,
            below,
            monsters,
            player,
            marks,
            guided,
            focus: seen.focus(),
            flashes: None,
            ids: ids.list,
        }
    }

    pub fn id(&self, id: Id) -> &str {
        &self.ids[usize::from(id.0)]
    }

    #[cfg(feature = "graphics")]
    pub fn below(&self, at: Point) -> Option<&Below> {
        let index = self
            .below
            .binary_search_by_key(&(at.y, at.x), |below| (below.at.y, below.at.x));
        index.ok().map(|i| &self.below[i])
    }

    pub fn cell(&self, at: Point) -> Option<&Cell> {
        let index = self
            .cells
            .binary_search_by_key(&(at.y, at.x), |cell| (cell.at().y, cell.at().x));
        index.ok().map(|i| &self.cells[i])
    }
}
