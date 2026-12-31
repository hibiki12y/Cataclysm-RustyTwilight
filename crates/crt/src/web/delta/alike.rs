//! Squares that look alike, named together.
//!
//! In an open field one step shows and hides hundreds of squares of grass.
//! One JSON object for each made such a frame ten times as long as the rest
//! of the reply, and a distant browser then waits for more round trips.

use std::collections::BTreeMap;

use crt_core::Point;
use serde::Serialize;

use super::{WireBelow, WireCell, WireContents, WireSprite};

/// One entry of `cells`: a square of its own, or all squares of one look.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Shown {
    One(WireCell),
    Alike {
        terrain: WireSprite,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<WireSprite>,
        /// Empty or with a trap, for squares whose contents are in sight.
        #[serde(skip_serializing_if = "Option::is_none")]
        contents: Option<Box<WireContents>>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        dim: bool,
        squares: Vec<i64>,
    },
}

/// One entry of `below`: a square of its own, or all bare squares of one look.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Lower {
    One(WireBelow),
    Alike {
        depth: u8,
        terrain: WireSprite,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<WireSprite>,
        squares: Vec<i64>,
    },
}

/// What the survivor remembers of a square besides its letter. It ends the
/// entry: nothing, `0` or `terrain, furniture`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Was {
    Unknown,
    /// The ground and the furniture that the browser has for this square.
    Kept,
    Kind(WireSprite, Option<WireSprite>),
}

/// One entry of `mem`: `[x, y, glyph]` or `[glyph, squares]`, then `Was`.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Remembered {
    One(u16, u16, char),
    Alike(char, Vec<i64>),
    OneKept(u16, u16, char, u8),
    AlikeKept(char, Vec<i64>, u8),
    OneKind(u16, u16, char, WireSprite, Option<WireSprite>),
    AlikeKind(char, Vec<i64>, WireSprite, Option<WireSprite>),
    OneVehicle(
        u16,
        u16,
        char,
        Option<WireSprite>,
        Option<WireSprite>,
        Box<super::WireVehicleTile>,
    ),
}

/// Squares are counted along the rows of the map. A number from zero up goes
/// that many squares on from the last one and names the square there. A
/// negative number names that many squares next to it too.
pub(super) fn squares(at: &mut [Point], width: u16) -> Vec<i64> {
    at.sort_unstable_by_key(|p| (p.y, p.x));
    let mut out = Vec::new();
    let mut last = 0;
    for p in at {
        let index = i64::from(p.y) * i64::from(width) + i64::from(p.x);
        match out.last_mut() {
            Some(run) if index == last + 1 && *run < 0 => *run -= 1,
            Some(_) if index == last + 1 => out.push(-1),
            _ => out.push(index - last),
        }
        last = index;
    }
    out
}

/// Nothing, or only a trap: above the ground all of the air is a ledge.
fn is_plain(contents: &WireContents) -> bool {
    let WireContents {
        vehicle,
        item,
        more_items,
        trap: _,
        field,
    } = contents;
    vehicle.is_none() && item.is_none() && !more_items && field.is_none()
}

/// Squares with something other than a trap on them stay on their own.
pub(super) fn group_shown(cells: Vec<WireCell>, width: u16) -> Vec<Shown> {
    let mut alike: BTreeMap<_, Vec<Point>> = BTreeMap::new();
    let mut out = Vec::new();
    for cell in cells {
        match cell {
            WireCell::Shown {
                at,
                terrain,
                furniture,
                contents,
                dim,
            } if contents.as_deref().map_or(true, is_plain) => alike
                .entry((terrain, furniture, contents.map(|c| c.trap), dim))
                .or_default()
                .push(at),
            other => out.push(Shown::One(other)),
        }
    }
    out.extend(
        alike
            .into_iter()
            .map(|((terrain, furniture, in_sight, dim), mut at)| {
                let contents = in_sight.map(|trap| {
                    Box::new(WireContents {
                        trap,
                        ..WireContents::default()
                    })
                });
                if let [at] = at[..] {
                    Shown::One(WireCell::Shown {
                        at,
                        terrain,
                        furniture,
                        contents,
                        dim,
                    })
                } else {
                    Shown::Alike {
                        terrain,
                        furniture,
                        contents,
                        dim,
                        squares: squares(&mut at, width),
                    }
                }
            }),
    );
    out
}

pub(super) fn group_lower(below: Vec<WireBelow>, width: u16) -> Vec<Lower> {
    let mut alike: BTreeMap<_, Vec<Point>> = BTreeMap::new();
    let mut out = Vec::new();
    for square in below {
        let bare = square.vehicle.is_none()
            && square.item.is_none()
            && square.body.is_none()
            && square.npc.is_none()
            && square.monster.is_none();
        if bare {
            alike
                .entry((square.depth, square.terrain, square.furniture))
                .or_default()
                .push(square.at);
        } else {
            out.push(Lower::One(square));
        }
    }
    out.extend(
        alike
            .into_iter()
            .map(|((depth, terrain, furniture), mut at)| Lower::Alike {
                depth,
                terrain,
                furniture,
                squares: squares(&mut at, width),
            }),
    );
    out
}

/// The entries of the remembered squares, alike ones together if `group` is on.
/// A square comes with whether the browser has its ground and furniture.
pub(super) fn group_memory(mem: Vec<(WireCell, bool)>, width: u16, group: bool) -> Vec<Remembered> {
    let one = |Point { x, y }, glyph, was| match was {
        Was::Unknown => Remembered::One(x, y, glyph),
        Was::Kept => Remembered::OneKept(x, y, glyph, 0),
        Was::Kind(terrain, furniture) => Remembered::OneKind(x, y, glyph, terrain, furniture),
    };
    let mut alike: BTreeMap<(char, Was), Vec<Point>> = BTreeMap::new();
    let mut out = Vec::new();
    for (cell, kept) in mem {
        let WireCell::Memory {
            at,
            glyph,
            terrain,
            furniture,
            vehicle,
        } = cell
        else {
            continue;
        };
        if let Some(vehicle) = vehicle {
            out.push(Remembered::OneVehicle(
                at.x, at.y, glyph, terrain, furniture, vehicle,
            ));
            continue;
        }
        let was = match terrain {
            None => Was::Unknown,
            Some(_) if kept => Was::Kept,
            Some(terrain) => Was::Kind(terrain, furniture),
        };
        if group {
            alike.entry((glyph, was)).or_default().push(at);
        } else {
            out.push(one(at, glyph, was));
        }
    }
    out.extend(
        alike
            .into_iter()
            .map(|((glyph, was), mut at)| match (&at[..], was) {
                (&[at], was) => one(at, glyph, was),
                (_, Was::Unknown) => Remembered::Alike(glyph, squares(&mut at, width)),
                (_, Was::Kept) => Remembered::AlikeKept(glyph, squares(&mut at, width), 0),
                (_, Was::Kind(terrain, furniture)) => {
                    Remembered::AlikeKind(glyph, squares(&mut at, width), terrain, furniture)
                }
            }),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The browser counts the squares back from these numbers, so their
    /// meaning must not change. Name a run that wraps into the next row, a
    /// lone square and square zero, in any order, and compare the numbers.
    #[test]
    fn squares_are_counted_along_the_rows() {
        let at = |x, y| Point { x, y };
        let mut run = [at(0, 1), at(8, 0), at(9, 0), at(5, 1)];
        assert_eq!(squares(&mut run, 10), [8, -2, 5]);
        assert_eq!(squares(&mut [at(1, 0), at(0, 0)], 10), [0, -1]);
        assert_eq!(squares(&mut [at(0, 0), at(3, 0)], 10), [0, 3]);
    }

    /// Only squares that look the same may share an entry. Mix two squares
    /// with one trap, one with an item, a dim one and an unlit one without
    /// contents among equal floor. Only the equal ones go together.
    #[test]
    fn only_equal_looks_share_an_entry() {
        let floor = WireSprite {
            id: 3,
            glyph: '.',
            links: 0,
        };
        let cell = |x, contents: Option<WireContents>, dim| WireCell::Shown {
            at: Point { x, y: 0 },
            terrain: floor,
            furniture: None,
            contents: contents.map(Box::new),
            dim,
        };
        let empty = || Some(WireContents::default());
        let trap = Some(super::super::WireTrap {
            id: 4,
            glyph: '^',
            dangerous: true,
        });
        let trapped = WireContents {
            trap,
            ..WireContents::default()
        };
        let laden = WireContents {
            item: Some(5),
            ..trapped.clone()
        };
        let out = serde_json::to_value(group_shown(
            vec![
                cell(0, empty(), false),
                cell(1, Some(trapped.clone()), false),
                cell(2, empty(), false),
                cell(3, empty(), true),
                cell(4, None, false),
                cell(5, Some(trapped), false),
                cell(6, Some(laden), false),
            ],
            10,
        ))
        .unwrap();
        let at: Vec<_> = out
            .as_array()
            .unwrap()
            .iter()
            .map(|c| &c["at"]["x"])
            .collect();
        assert_eq!(
            at,
            [&json!(6), &json!(4), &json!(null), &json!(3), &json!(null)]
        );
        assert_eq!(
            out[2],
            json!({"terrain": {"id": 3, "glyph": "."}, "contents": {}, "squares": [0, 2]})
        );
        assert_eq!(
            out[4],
            json!({"terrain": {"id": 3, "glyph": "."}, "squares": [1, 4],
                "contents": {"trap": {"id": 4, "glyph": "^", "dangerous": true}}})
        );
    }

    /// Bare ground of one look and one depth shares an entry. Mix in ground
    /// one floor higher and a square with an item, and expect three entries.
    #[test]
    fn bare_ground_below_shares_an_entry() {
        let square = |x, depth, item| WireBelow {
            at: Point { x, y: 0 },
            depth,
            terrain: WireSprite {
                id: 3,
                glyph: '.',
                links: 0,
            },
            furniture: None,
            vehicle: None,
            item,
            more_items: false,
            body: None,
            npc: None,
            monster: None,
        };
        let out = serde_json::to_value(group_lower(
            vec![
                square(0, 2, None),
                square(1, 2, None),
                square(2, 1, None),
                square(3, 2, Some(7)),
                square(4, 2, None),
            ],
            10,
        ))
        .unwrap();
        assert_eq!(out[0]["item"], 7);
        assert_eq!(out[1]["squares"], json!([2]));
        assert_eq!(out[2]["squares"], json!([0, -1, 3]));
        assert_eq!(out.as_array().unwrap().len(), 3);
    }
}
