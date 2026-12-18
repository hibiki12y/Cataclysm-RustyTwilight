use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use crate::{Catalog, Definition, Direction, Point};

/// The fixed, single-level subset of a BN JSON mapgen `object`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSpec {
    pub rows: Vec<String>,
    pub fill_ter: Option<String>,
    #[serde(default)]
    pub terrain: BTreeMap<char, String>,
    #[serde(default)]
    pub furniture: BTreeMap<char, String>,
}

#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    pub terrain: &'a Definition,
    pub furniture: Option<&'a Definition>,
}

impl Cell<'_> {
    /// Equivalent to map::move_cost_ter_furn. None means impassable.
    pub fn move_cost(self) -> Option<u16> {
        let base = u16::try_from(self.terrain.cost).ok()?;
        let extra = u16::try_from(self.furniture.map_or(0, |f| f.cost)).ok()?;
        (base != 0).then_some(base + extra)
    }

    pub fn transparent(self) -> bool {
        self.terrain.flags.contains("TRANSPARENT")
            && self
                .furniture
                .map_or(true, |f| f.flags.contains("TRANSPARENT"))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Distance {
    /// BN's default CIRCLEDIST option.
    #[default]
    Circular,
    Square,
}

#[derive(Clone, Debug)]
pub struct Map<'a> {
    catalog: &'a Catalog,
    width: u16,
    height: u16,
    cells: Vec<Cell<'a>>,
}

impl MapSpec {
    pub fn build<'a>(&self, catalog: &'a Catalog) -> Result<Map<'a>> {
        let height = u16::try_from(self.rows.len()).context("map too tall")?;
        let width = u16::try_from(
            self.rows
                .first()
                .context("map has no rows")?
                .chars()
                .count(),
        )
        .context("map too wide")?;
        ensure!(width > 0, "empty map row");
        let lookup = |id: &str| {
            catalog
                .terrain(id)
                .with_context(|| format!("unknown terrain {id}"))
        };
        let fill = self.fill_ter.as_deref().map(lookup).transpose()?;
        let mut terrain = BTreeMap::new();
        let mut furniture = BTreeMap::new();
        for (&key, id) in &self.terrain {
            terrain.insert(key, lookup(id)?);
        }
        for (&key, id) in &self.furniture {
            let def = catalog
                .furniture(id)
                .with_context(|| format!("unknown furniture {id}"))?;
            furniture.insert(key, def);
        }
        let mut cells = Vec::new();
        for (y, row) in self.rows.iter().enumerate() {
            ensure!(
                row.chars().count() == usize::from(width),
                "uneven map row at y={y}"
            );
            for (x, key) in row.chars().enumerate() {
                let ground = terrain
                    .get(&key)
                    .copied()
                    .or(fill)
                    .with_context(|| format!("undefined terrain for {key:?} at ({x}, {y})"))?;
                cells.push(Cell {
                    terrain: ground,
                    furniture: furniture.get(&key).copied(),
                });
            }
        }
        Ok(Map {
            catalog,
            width,
            height,
            cells,
        })
    }
}

impl<'a> Map<'a> {
    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    fn index(&self, point: Point) -> Option<usize> {
        if point.x >= self.width || point.y >= self.height {
            return None;
        }
        Some(usize::from(point.y) * usize::from(self.width) + usize::from(point.x))
    }

    pub fn at(&self, point: Point) -> Option<Cell<'a>> {
        self.index(point).map(|i| self.cells[i])
    }

    /// True for adjacent terrain in the same nonempty connection group.
    pub fn connects(&self, at: Point, direction: Direction) -> bool {
        let Some(group) = self.at(at).and_then(|c| c.terrain.connect_group.as_deref()) else {
            return false;
        };
        at.neighbor(direction)
            .and_then(|pos| self.at(pos))
            .is_some_and(|c| c.terrain.connect_group.as_deref() == Some(group))
    }

    /// BN's determine_wall_corner for a fully known map, including windows and doors.
    pub fn terrain_symbol(&self, at: Point) -> Option<char> {
        let terrain = self.at(at)?.terrain;
        if !terrain.flags.contains("AUTO_WALL_SYMBOL") {
            return Some(terrain.symbol);
        }
        use Direction::*;
        // The four bits represent south, east, west and north, from low to high.
        let mask = [South, East, West, North]
            .into_iter()
            .enumerate()
            .fold(0, |mask, (bit, dir)| {
                mask | (usize::from(self.connects(at, dir)) << bit)
            });
        let glyphs = [
            terrain.symbol,
            '│',
            '─',
            '┌',
            '─',
            '┐',
            '─',
            '┬',
            '│',
            '│',
            '└',
            '├',
            '┘',
            '┤',
            '┴',
            '┼',
        ];
        Some(glyphs[mask])
    }

    /// The opaque endpoint itself is visible. Only intervening cells can obscure it.
    pub fn sees(&self, from: Point, to: Point) -> bool {
        self.index(from).is_some()
            && self.index(to).is_some()
            && from
                .line_to(to)
                .all(|p| p == to || self.at(p).is_some_and(Cell::transparent))
    }

    /// Base moves for one legal step before character-specific adjustments.
    pub fn step_cost(&self, from: Point, to: Point, distance: Distance) -> Option<u32> {
        let (dx, dy) = (to.x.abs_diff(from.x), to.y.abs_diff(from.y));
        if dx.max(dy) != 1 {
            return None;
        }
        let start = u32::from(self.at(from)?.move_cost()?);
        let end = u32::from(self.at(to)?.move_cost()?);
        // map::combined_movecost multiplies before dividing, including on odd sums.
        let factor = if dx == 1 && dy == 1 && distance == Distance::Circular {
            71
        } else {
            50
        };
        Some((start + end) * factor / 2)
    }

    /// Regular door transitions on the current floor. Terrain has priority over furniture.
    pub(crate) fn change_door(&mut self, point: Point, open: bool) -> bool {
        let Some(index) = self.index(point) else {
            return false;
        };
        let cell = &mut self.cells[index];
        let target = if open {
            cell.terrain.open.as_deref()
        } else if cell.furniture.is_none() {
            cell.terrain.close.as_deref()
        } else {
            None
        };
        if let Some(def) = target.and_then(|id| self.catalog.terrain(id)) {
            cell.terrain = def;
            return true;
        }
        let target = cell.furniture.and_then(|f| {
            if open {
                f.open.as_deref()
            } else {
                f.close.as_deref()
            }
        });
        if let Some(def) = target.and_then(|id| self.catalog.furniture(id)) {
            cell.furniture = Some(def);
            return true;
        }
        false
    }
}
