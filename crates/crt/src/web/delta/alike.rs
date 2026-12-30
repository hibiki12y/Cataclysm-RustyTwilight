//! Squares that look alike, named together.
//!
//! In an open field one step shows and hides hundreds of squares of grass.
//! One JSON object for each made such a frame ten times as long as the rest
//! of the reply, and a distant browser then waits for more round trips.

use std::collections::BTreeMap;

use crt_core::Point;
use serde::Serialize;

use super::{WireCell, WireContents, WireSprite};

/// One entry of `cells`: a square of its own, or all squares of one look.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Shown {
    One(WireCell),
    Alike {
        terrain: WireSprite,
        #[serde(skip_serializing_if = "Option::is_none")]
        furniture: Option<WireSprite>,
        /// Empty, for squares whose contents are in sight.
        #[serde(skip_serializing_if = "Option::is_none")]
        contents: Option<Box<WireContents>>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        dim: bool,
        squares: Vec<i64>,
    },
}

/// One entry of `mem`: `[x, y, glyph]` or `[glyph, squares]`.
#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Remembered {
    One(u16, u16, char),
    Alike(char, Vec<i64>),
}

/// Squares are counted along the rows of the map. A number from zero up goes
/// that many squares on from the last one and names the square there. A
/// negative number names that many squares next to it too.
fn squares(at: &mut [Point], width: u16) -> Vec<i64> {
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

fn is_empty(contents: &WireContents) -> bool {
    *contents == WireContents::default()
}

/// Squares with something on them stay on their own.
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
            } if contents.as_deref().map_or(true, is_empty) => alike
                .entry((terrain, furniture, contents.is_some(), dim))
                .or_default()
                .push(at),
            other => out.push(Shown::One(other)),
        }
    }
    out.extend(
        alike
            .into_iter()
            .map(|((terrain, furniture, in_sight, dim), mut at)| {
                let contents = in_sight.then(Box::default);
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

pub(super) fn group_memory(mem: Vec<(u16, u16, char)>, width: u16) -> Vec<Remembered> {
    let mut alike: BTreeMap<char, Vec<Point>> = BTreeMap::new();
    for (x, y, glyph) in mem {
        alike.entry(glyph).or_default().push(Point { x, y });
    }
    alike
        .into_iter()
        .map(|(glyph, mut at)| match at[..] {
            [Point { x, y }] => Remembered::One(x, y, glyph),
            _ => Remembered::Alike(glyph, squares(&mut at, width)),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Only squares that look the same may share an entry. Mix a plain
    /// square, a dim one, an unlit one without contents and one with a field
    /// among equal floor, and expect each of them on its own.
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
        let out = serde_json::to_value(group_shown(
            vec![
                cell(0, empty(), false),
                cell(1, Some(trapped), false),
                cell(2, empty(), false),
                cell(3, empty(), true),
                cell(4, None, false),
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
        assert_eq!(serde_json::json!(at), serde_json::json!([1, 4, null, 3]));
        assert_eq!(
            out[2],
            serde_json::json!({"terrain": {"id": 3, "glyph": "."}, "contents": {}, "squares": [0, 2]})
        );
    }
}
