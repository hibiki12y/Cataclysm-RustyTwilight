//! Coordinate painting in BN's setmap, terrain and furniture phases.

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::spawn::{defaulted, Range};
use crate::{random::Random, Catalog, Cell, Definition, Point};

pub(super) type Size = (u16, u16);

/// The setmap phase supports an additional layer which cannot be used
/// as a terrain or furniture palette parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Layer {
    Terrain,
    Furniture,
    Trap,
}

/// BN orders each axis before drawing a line or square.
pub(super) fn order_endpoints(first: &mut Point, last: &mut Point) {
    if first.x > last.x {
        std::mem::swap(&mut first.x, &mut last.x);
    }
    if first.y > last.y {
        std::mem::swap(&mut first.y, &mut last.y);
    }
}

pub(super) fn index(at: Point, width: u16) -> usize {
    usize::from(at.y) * usize::from(width) + usize::from(at.x)
}

pub(super) fn points((width, height): Size) -> impl Iterator<Item = Point> {
    (0..height).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
}

/// Clockwise quarter turns, relative to the original rectangular footprint.
pub(super) fn rotate(Point { x, y }: Point, (w, h): Size, turns: u16) -> Point {
    match turns % 4 {
        1 => Point { x: h - 1 - y, y: x },
        2 => Point {
            x: w - 1 - x,
            y: h - 1 - y,
        },
        3 => Point { x: y, y: w - 1 - x },
        _ => Point { x, y },
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Shape {
    Point {
        point: Layer,
        id: String,
    },
    Line {
        line: Layer,
        id: String,
        x2: Range,
        y2: Range,
    },
    Square {
        square: Layer,
        id: String,
        x2: Range,
        y2: Range,
    },
    Terrain {
        ter: String,
    },
    Furniture {
        furn: String,
    },
}

#[derive(Debug, Deserialize)]
struct Stroke {
    #[serde(flatten)]
    shape: Shape,
    x: Range,
    y: Range,
    #[serde(default, deserialize_with = "defaulted::<_, 1>")]
    repeat: Option<Range>,
    chance: Option<u16>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub(super) struct Paint {
    set: Vec<Stroke>,
    place_terrain: Vec<Stroke>,
    place_furniture: Vec<Stroke>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Tile<'a> {
    pub(super) radiation: u32,
    pub(super) blood: u8,
    pub(super) terrain: Option<&'a Definition>,
    pub(super) furniture: Option<&'a Definition>,
    pub(super) trap: Option<&'a str>,
}

impl<'a> Tile<'a> {
    pub(super) fn cell(self) -> Result<Cell<'a>> {
        Ok(Cell {
            terrain: self.terrain.context("undefined terrain in extended map")?,
            furniture: self.furniture,
        })
    }
}

impl Stroke {
    fn target(&self, phase: Option<Layer>) -> Result<(Layer, &str)> {
        match (&self.shape, phase) {
            (
                Shape::Point { point: layer, id }
                | Shape::Line {
                    line: layer, id, ..
                }
                | Shape::Square {
                    square: layer, id, ..
                },
                None,
            ) => Ok((*layer, id)),
            (Shape::Terrain { ter }, Some(Layer::Terrain)) => Ok((Layer::Terrain, ter)),
            (Shape::Furniture { furn }, Some(Layer::Furniture)) => Ok((Layer::Furniture, furn)),
            _ => anyhow::bail!("invalid terrain or furniture placement"),
        }
    }

    fn end(&self) -> Option<(Range, Range)> {
        match self.shape {
            Shape::Line { x2, y2, .. } | Shape::Square { x2, y2, .. } => Some((x2, y2)),
            _ => None,
        }
    }

    fn check(&self, phase: Option<Layer>, size: Size, catalog: &Catalog) -> Result<()> {
        let (layer, id) = self.target(phase)?;
        ensure!(
            phase.is_none() || self.chance.is_none(),
            "chance requires set"
        );
        ensure!(self.chance != Some(0), "invalid set chance");
        match layer {
            Layer::Trap => ensure!(
                id == "tr_null" || catalog.trap(id).is_some(),
                "unknown trap {id}"
            ),
            Layer::Terrain => ensure!(
                catalog.terrain(id).is_some() || (phase.is_some() && id == "t_null"),
                "unknown terrain {id}"
            ),
            Layer::Furniture => ensure!(
                id == "f_null" || catalog.furniture(id).is_some(),
                "unknown furniture {id}"
            ),
        }
        for (axis, start, end, limit) in [
            ("x", self.x, self.end().map(|end| end.0), size.0),
            ("y", self.y, self.end().map(|end| end.1), size.1),
        ] {
            start.check_axis(axis, limit)?;
            if let Some(end) = end {
                end.check_axis(axis, limit)?;
                ensure!(
                    start.bounds().0 / crate::overmap::SECTOR_SIZE
                        == end.bounds().0 / crate::overmap::SECTOR_SIZE,
                    "set crosses a section boundary"
                );
            }
        }
        Ok(())
    }

    fn apply(
        &self,
        phase: Option<Layer>,
        canvas: &mut Canvas<'_>,
        rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        let (layer, id) = self.target(phase)?;
        let chance = self.chance.unwrap_or(1);
        if chance > 1 && rng.below(u64::from(chance)) != 0 {
            return Ok(());
        }
        let count = self.repeat.unwrap_or(Range::Fixed(1)).pick(rng);
        // Object pieces carry their own default repeat of one. Setmap uses the
        // requested count directly, including zero.
        let count = if phase.is_some() { count.max(1) } else { count };
        let mut draw = |at: Point| -> Result<()> {
            *budget = budget
                .checked_sub(1)
                .context("mapgen painting limit exceeded")?;
            let tile = &mut canvas.tiles[index(at, canvas.size.0)];
            match layer {
                Layer::Trap => {
                    tile.trap = canvas
                        .catalog
                        .trap(id)
                        .filter(|t| t.id != "tr_null")
                        .map(|t| t.id.as_str());
                }
                Layer::Terrain => {
                    if let Some(terrain) = canvas.catalog.terrain(id) {
                        tile.terrain = Some(terrain);
                        if phase.is_some() && terrain.flags.contains("WALL") {
                            tile.furniture = None;
                        }
                    }
                }
                Layer::Furniture => {
                    if phase.is_none() || id != "f_null" {
                        tile.furniture = canvas.catalog.furniture(id);
                    }
                }
            }
            Ok(())
        };
        for _ in 0..count {
            let mut first = Point {
                x: self.x.pick(rng),
                y: self.y.pick(rng),
            };
            if let Some((x2, y2)) = self.end() {
                let mut last = Point {
                    x: x2.pick(rng),
                    y: y2.pick(rng),
                };
                order_endpoints(&mut first, &mut last);
                if matches!(self.shape, Shape::Line { .. }) {
                    // JMAPGEN_SETMAP_LINE_TRAP uses line_to directly. Only
                    // a zero-length line includes the sorted start point.
                    if layer != Layer::Trap {
                        draw(first)?;
                    }
                    for at in first.line_to(last) {
                        draw(at)?;
                    }
                } else {
                    for y in first.y..=last.y {
                        for x in first.x..=last.x {
                            draw(Point { x, y })?;
                        }
                    }
                }
            } else {
                draw(first)?;
            }
        }
        Ok(())
    }
}

pub(super) struct Canvas<'a> {
    pub(super) catalog: &'a Catalog,
    pub(super) size: Size,
    pub(super) tiles: Vec<Tile<'a>>,
}

impl Paint {
    pub(super) fn is_empty(&self) -> bool {
        self.set.is_empty() && self.place_terrain.is_empty() && self.place_furniture.is_empty()
    }

    pub(super) fn check(&self, size: Size, catalog: &Catalog) -> Result<()> {
        for (phase, rules) in [
            (None, &self.set),
            (Some(Layer::Terrain), &self.place_terrain),
            (Some(Layer::Furniture), &self.place_furniture),
        ] {
            for rule in rules {
                rule.check(phase, size, catalog)?;
            }
        }
        Ok(())
    }

    pub(super) fn has_traps(&self) -> bool {
        self.set
            .iter()
            .any(|r| matches!(r.target(None), Ok((Layer::Trap, _))))
    }

    pub(super) fn background(
        &self,
        canvas: &mut Canvas,
        rng: &mut Random,
        trap_rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        for rule in &self.set {
            let stream = if rule.target(None)?.0 == Layer::Trap {
                &mut *trap_rng
            } else {
                &mut *rng
            };
            rule.apply(None, canvas, stream, budget)?;
        }
        Ok(())
    }

    pub(super) fn terrain(
        &self,
        canvas: &mut Canvas,
        rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        for rule in &self.place_terrain {
            rule.apply(Some(Layer::Terrain), canvas, rng, budget)?;
        }
        Ok(())
    }

    pub(super) fn furniture(
        &self,
        canvas: &mut Canvas,
        rng: &mut Random,
        budget: &mut usize,
    ) -> Result<()> {
        for rule in &self.place_furniture {
            rule.apply(Some(Layer::Furniture), canvas, rng, budget)?;
        }
        Ok(())
    }
}
