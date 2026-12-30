//! What lies above the squares of a floor. Imported maps bring a mask of
//! their ceilings, and the storey above can be generated or left at any time.
//!
//! From rule wave 2 on two things change that: a broken support opens the
//! square above it, and a finished construction puts its roof there, as in BN
//! `complete_construction`. No other edit of a tile touches what is above, so
//! each floor remembers those squares by itself.

use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{index, point, smash, Site, World};
use crate::world::gates;
use crate::{overmap::Vertical, Cell, Construction, Definition, Map, Point};

const AIR: &str = "t_open_air";

/// The last thing that happened to the tile over a square.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Overhead {
    /// It fell with its support.
    Open,
    /// This terrain covers it if nothing else did.
    Roof(String),
}

/// The bits of a square in the two masks of an imported map: whether it is
/// outside, and whether nothing at all is above it, see `NativeFloor::bare`.
pub(super) type Ceiling = (bool, Option<bool>);

/// Change the ceiling of a square on an imported map, and return what it was.
/// `None` for a map without a mask.
fn expose(map: &mut Map<'_>, i: u32, (outside, bare): Ceiling) -> Option<Ceiling> {
    let p = point(map, i);
    let native = Arc::make_mut(map.native.as_mut()?);
    let (area, row, bit) = ((p.x / 12, p.y / 12), usize::from(p.y % 12), 1 << (p.x % 12));
    let set = |rows: &mut [u16; 12], open| {
        let was = rows[row] & bit != 0;
        rows[row] = if open {
            rows[row] | bit
        } else {
            rows[row] & !bit
        };
        was
    };
    let was = set(native.sky.get_mut(&area)?, outside);
    let above = native.bare.get_mut(&area);
    let above = above.zip(bare).map(|(rows, open)| set(rows, open));
    map.touch();
    Some((was, above))
}

impl Site {
    /// Generated maps read their ceilings from the terrain, so only the mask
    /// of an imported one has to follow.
    fn set_overhead(&mut self, map: &mut Map<'_>, i: u32, overhead: Overhead) {
        let open = overhead == Overhead::Open;
        if let Some(was) = expose(map, i, (open, Some(open))) {
            self.ceilings.entry(i).or_insert(was);
        }
        self.overhead.insert(i, overhead);
    }

    /// The square is generated anew, with the ceiling of its map.
    pub(super) fn reset_overhead(&mut self, map: &mut Map<'_>, i: u32) {
        self.overhead.remove(&i);
        map.open_sky(point(map, i), false);
        if let Some(was) = self.ceilings.remove(&i) {
            expose(map, i, was);
        }
    }

    /// Apply the saved squares to a fresh map. A snapshot taken in this
    /// process still knows the ceilings of its own map.
    pub(super) fn restore_overhead(&mut self, map: &mut Map<'_>, allowed: bool) -> Result<()> {
        let saved = std::mem::take(&mut self.overhead);
        self.ceilings.clear();
        ensure!(
            allowed || saved.is_empty(),
            "collapsed ceiling before its rules"
        );
        let len = u32::from(map.width()) * u32::from(map.height());
        for (i, overhead) in saved {
            ensure!(i < len, "invalid ceiling");
            if let Overhead::Roof(id) = &overhead {
                map.catalog().terrain(id).context("unknown roof")?;
            }
            self.set_overhead(map, i, overhead);
        }
        Ok(())
    }
}

impl<'a> World<'a> {
    pub(super) fn record_overhead(&mut self, zone: &str, p: Point, overhead: Overhead) {
        // A generated map has no sky mask, so newer games note the opening.
        let open = overhead == Overhead::Open && self.takedowns_open();
        let (map, site) = self.floor_parts(zone).expect("visited floor");
        map.open_sky(p, open);
        let i = index(map, p);
        site.set_overhead(map, i, overhead);
    }

    /// Place a finished construction. Building never brings down the floor
    /// above, even where the new tile carries less than the old one.
    pub(super) fn finish_build(
        &mut self,
        p: Point,
        plan: &Construction,
        cell: Cell<'a>,
    ) -> Result<u32> {
        let leftovers = if self.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            self.finish_with_leftovers(p, plan, cell)?
        } else {
            self.place_tile(p, plan, cell);
            self.refresh_senses();
            0
        };
        if let Some(special) = plan.rules.special {
            self.run_build_special(p, special)?;
        }
        Ok(leftovers)
    }

    pub(super) fn place_tile(&mut self, p: Point, plan: &Construction, cell: Cell<'a>) {
        self.set_site_tile(p, cell);
        if self.in_wave(smash::WAVE) && plan.post_terrain.is_some() {
            self.cover_hole(p, cell.terrain);
            let roof = cell.terrain.roof.as_deref().filter(|&id| id != "t_null");
            if let Some(roof) = roof.and_then(|id| self.map.catalog().terrain(id)) {
                self.roof_over(p, roof);
            }
        }
    }

    /// A new floor over a hole is the ceiling of the square below.
    fn cover_hole(&mut self, p: Point, floor: &Definition) {
        let Some(below) = self.floor_beside(self.active_zone(), Vertical::Down) else {
            return;
        };
        let i = index(&self.map, p);
        let sites = &self.settlement.as_ref().expect("settlement").zones;
        if floor.id != AIR && sites[&below].overhead.get(&i) == Some(&Overhead::Open) {
            self.record_overhead(&below, p, Overhead::Roof(floor.id.clone()));
        }
    }

    fn roof_over(&mut self, p: Point, roof: &'a Definition) {
        let zone = self.active_zone().to_owned();
        self.record_overhead(&zone, p, Overhead::Roof(roof.id.clone()));
        if let Some(upper) = self.floor_beside(&zone, Vertical::Up) {
            self.close_air(&upper, p, roof);
        }
    }

    /// Lay a roof where a floor has nothing but air.
    fn close_air(&mut self, zone: &str, p: Point, roof: &'a Definition) {
        let above = self.zone_map(zone).and_then(|m| m.resident(p));
        if let Some(cell) = above.filter(|c| c.terrain.id == AIR) {
            let cell = Cell {
                terrain: roof,
                ..cell
            };
            self.edit_floor(zone, p, cell).expect("visited floor");
        }
    }

    /// A floor that is visited later, or that somebody has left since, still
    /// has the tiles over broken supports and the air over new walls. Change
    /// those nobody worked on, and tell whether there were any.
    pub(super) fn settle_floor(&mut self) -> bool {
        if !self.in_wave(smash::WAVE) {
            return false;
        }
        let upper = self.active_zone().to_owned();
        if self.level_of(&upper) == 0 {
            return false;
        }
        let Some(zone) = self.floor_beside(&upper, Vertical::Down) else {
            return false;
        };
        let sites = &self.settlement.as_ref().expect("settlement").zones;
        let (Some(below), Some(here)) = (sites.get(&zone), sites.get(&upper)) else {
            return false;
        };
        let pending: Vec<_> = below
            .overhead
            .iter()
            .filter(|(i, _)| !here.changes.contains_key(i))
            .map(|(&i, overhead)| (point(&self.map, i), overhead.clone()))
            .collect();
        let known = here.changes.len();
        for (at, overhead) in pending {
            match overhead {
                Overhead::Open => self.open_left_behind(&zone, at),
                Overhead::Roof(id) => {
                    let roof = self.map.catalog().terrain(&id).expect("checked roof");
                    self.close_air(&upper, at, roof);
                }
            }
        }
        self.site_mut().changes.len() != known
    }
}
