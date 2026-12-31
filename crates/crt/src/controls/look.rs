//! The look screen: the list of what is in view, the squares, the comparison
//! and the peek. Only the peek takes time and is recorded.
mod interaction;
mod priority;
pub(crate) use interaction::{
    dispose::{Disposal, Next, POUR_OUT},
    nearby_with_edges, NearbyTab, DROP, EXAMINE, JUMP, LIST_ITEMS, PEEK, PICKUP, SMASH,
};
pub(crate) use priority::{item_expression, Priority};

#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{Point, World};

use super::{
    panels::{Deed, PanelDef, Step},
    Session,
};
use crate::{messages::Message, view::marks::Tone};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "look",
    key: Some('`'),
    label: ("둘러보기", "Look around"),
    // Looking is free, so campaigns of every release may use it. Only the
    // peek asks for its rule.
    available: |game| !game.mission.phase.finished(),
    open: |game| Step::Square {
        from: game.mission.world.player(),
    },
    content: crate::view::look::list,
    choose,
};

/// What a row or a page stands for. The id holds the value in the high bits
/// and the kind in the low four, so it is never 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Square(Point),
    /// One thing on a square: terrain 0, furniture 1, sign 2, trap 3,
    /// paint 4, graffiti 5, unknown things 6, own writing 7, and 16 and up
    /// for the fields.
    Line(Point, u8),
    Item(u64),
    Monster(u64),
    Npc(u32),
    /// Read-only locations outside the active map. Their spawn indices and
    /// local coordinates can coincide with a different creature nearby.
    EdgeMonster([i16; 2]),
    EdgeNpc([i16; 2]),
    /// The visible object at these signed coordinates, never an active-area id.
    EdgeItem([i16; 2]),
    EdgeBody([i16; 2]),
    EdgeVehicle([i16; 2]),
    /// Coordinates relative to the active map, never a local interaction.
    EdgeSquare([i16; 2]),
    /// A vehicle with the square of the part that the row shows. A choice has
    /// ended a peek, so the square cannot be found again.
    Vehicle(u32, Point),
    Body(usize),
    /// The squares of the group of an item.
    Places(u64),
    /// The choice of the first item of a comparison of the carried ones.
    First,
    Compare(u64),
    Figure(u16),
    Text(u16),
}

fn square(at: Point) -> u64 {
    u64::from(at.y) << 16 | u64::from(at.x)
}

fn point(value: u64) -> Point {
    Point {
        x: value as u16,
        y: (value >> 16) as u16,
    }
}

fn signed_square([x, y]: [i16; 2]) -> u64 {
    u64::from(y as u16) << 16 | u64::from(x as u16)
}

fn signed_point(value: u64) -> [i16; 2] {
    [value as i16, (value >> 16) as i16]
}

impl Key {
    pub(crate) fn id(self) -> u64 {
        let (kind, value) = match self {
            Key::Square(at) => (1, square(at)),
            Key::Line(at, line) => (2, square(at) << 8 | u64::from(line)),
            Key::Item(id) => (3, id),
            Key::Monster(id) => (4, id),
            Key::Npc(id) => (5, u64::from(id)),
            // 14 bits for each coordinate, far beyond the largest map.
            Key::Vehicle(id, at) => (
                6,
                u64::from(id) | u64::from(at.x) << 32 | u64::from(at.y) << 46,
            ),
            Key::Body(slot) => (7, slot as u64),
            Key::Places(id) => (8, id),
            Key::First => (9, 0),
            Key::Compare(id) => (10, id),
            Key::Figure(n) => (11, u64::from(n)),
            Key::Text(n) => (12, u64::from(n)),
            Key::EdgeMonster(at) => (13, signed_square(at)),
            Key::EdgeNpc(at) => (14, signed_square(at)),
            // Preserve the original square id. The next two bits distinguish
            // objects that can share its position in the nearby list.
            Key::EdgeSquare(at) => (15, signed_square(at)),
            Key::EdgeItem(at) => (15, 1 << 32 | signed_square(at)),
            Key::EdgeBody(at) => (15, 2 << 32 | signed_square(at)),
            Key::EdgeVehicle(at) => (15, 3 << 32 | signed_square(at)),
        };
        value << 4 | kind
    }

    /// A V row beyond the active map must keep its signed coordinates
    /// through selection, the preview reticle and a round trip through LOOK.
    pub(crate) fn nearby_edge(self) -> Option<[i16; 2]> {
        match self {
            Key::EdgeMonster(at)
            | Key::EdgeNpc(at)
            | Key::EdgeItem(at)
            | Key::EdgeBody(at)
            | Key::EdgeVehicle(at) => Some(at),
            _ => None,
        }
    }

    /// None for an unknown kind or a value that the kind cannot hold.
    pub(crate) fn read(id: u64) -> Option<Self> {
        let value = id >> 4;
        let key = match id & 15 {
            1 => Key::Square(point(value)),
            2 => Key::Line(point(value >> 8), value as u8),
            3 => Key::Item(value),
            4 => Key::Monster(value),
            5 => Key::Npc(u32::try_from(value).ok()?),
            6 => Key::Vehicle(
                value as u32,
                Point {
                    x: (value >> 32) as u16 & 0x3fff,
                    y: (value >> 46) as u16,
                },
            ),
            7 => Key::Body(usize::try_from(value).ok()?),
            8 => Key::Places(value),
            9 => Key::First,
            10 => Key::Compare(value),
            11 => Key::Figure(u16::try_from(value).ok()?),
            12 => Key::Text(u16::try_from(value).ok()?),
            13 => Key::EdgeMonster(signed_point(value)),
            14 => Key::EdgeNpc(signed_point(value)),
            15 => match value >> 32 {
                0 => Key::EdgeSquare(signed_point(value)),
                1 => Key::EdgeItem(signed_point(value)),
                2 => Key::EdgeBody(signed_point(value)),
                3 => Key::EdgeVehicle(signed_point(value)),
                _ => return None,
            },
            _ => return None,
        };
        Some(key).filter(|key| key.id() == id)
    }
}

/// The square of a row. None for a carried item or a thing that is gone. It
/// asks no visibility, because a choice has ended the peek that showed it.
pub(crate) fn place(world: &World, key: Key) -> Option<Point> {
    match key {
        Key::Square(at) | Key::Line(at, _) => Some(at),
        Key::Item(id) | Key::Compare(id) | Key::Places(id) => world.instance(id)?.position,
        Key::Monster(id) => world.monster_position(id),
        Key::Npc(id) => world.npcs().find(|n| n.id == id).map(|n| n.position),
        Key::Vehicle(id, at) => world.vehicle(id).map(|_| at),
        Key::Body(slot) => world.corpses().find(|c| c.slot == slot).map(|c| c.position),
        Key::EdgeMonster(_)
        | Key::EdgeNpc(_)
        | Key::EdgeItem(_)
        | Key::EdgeBody(_)
        | Key::EdgeVehicle(_)
        | Key::EdgeSquare(_)
        | Key::First
        | Key::Figure(_)
        | Key::Text(_) => None,
    }
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    let page = |key: Key| Ok(Step::Page(key.id()));
    let action = match *deed {
        Deed::Square(at) => return page(Key::Square(at)),
        Deed::Act(action) => action,
        _ => bail!("no such action"),
    };
    if row == 0 {
        ensure!(action == 'i', "no such action");
        return page(Key::First);
    }
    let key = Key::read(row).context("no such row")?;
    let world = &mut game.mission.world;
    match (action, key) {
        ('.', Key::Npc(_)) => page(Key::Square(place(world, key).context("it is gone")?)),
        ('.', Key::Square(_) | Key::Places(_) | Key::Figure(_) | Key::Text(_) | Key::First) => {
            bail!("nothing to show")
        }
        ('.', _) => page(key),
        ('i', _) => page(Key::First),
        ('c', Key::Item(id)) => page(Key::Compare(id)),
        ('n', Key::Item(id)) => page(Key::Places(id)),
        ('m', _) => Ok(Step::Square {
            from: place(world, key).context("it has no square")?,
        }),
        ('l', _) => Ok(Step::ResetSquare {
            from: place(world, key).context("it has no square")?,
        }),
        ('e', _) => {
            let at = place(world, key).context("it has no square")?;
            world.peek(at)?;
            let message = if world.peeked().is_some() {
                Message::new(
                    Tone::Plain,
                    "모퉁이 너머를 엿봤습니다.",
                    "You peek around the corner.",
                )
            } else {
                Message::new(
                    Tone::Warn,
                    "엿보다가 방해를 받았습니다.",
                    "Something interrupts your peek.",
                )
            };
            game.tell(message);
            Ok(Step::ChangedSquare { from: at })
        }
        _ => bail!("no such action"),
    }
}
