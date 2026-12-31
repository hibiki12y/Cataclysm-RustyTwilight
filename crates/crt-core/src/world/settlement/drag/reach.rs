//! Where held furniture stands and goes: BN's one map in the areas of CRT.
//!
//! A square belongs to an area here. The next square can lie over the border
//! of the area, and a ramp leads to the floor above or below
//! (`ramp_adjusted_furniture_destination`). The gate is
//! `gates::FURNITURE_ZONES`; before it a piece never leaves its area.

use super::{gates, Motion, Spot, World};
use crate::{
    catalog::flags::TileFlags,
    overmap::Vertical,
    world::{settlement::index, vehicles::step_offset},
    Cell, Definition, Direction, Point,
};

const HEIGHTS: [Vertical; 2] = [Vertical::Up, Vertical::Down];

/// The direction of a square beside the survivor.
fn side_of(dx: i32, dy: i32) -> Option<Direction> {
    Direction::ALL.into_iter().find(|&dir| {
        let (x, y) = step_offset(dir);
        (i32::from(x), i32::from(y)) == (dx, dy)
    })
}

fn flagged(cell: Cell<'_>, mask: u64) -> bool {
    cell.terrain.flag_bits.has(mask) || cell.furniture.is_some_and(|f| f.flag_bits.has(mask))
}

impl<'a> World<'a> {
    /// Whether held furniture can leave its area.
    pub fn drags_far(&self) -> bool {
        self.in_wave(gates::FURNITURE_ZONES)
    }

    pub(super) fn here(&self) -> Spot {
        self.on_this_floor(self.player)
    }

    pub(super) fn on_this_floor(&self, at: Point) -> Spot {
        Spot {
            zone: self.active_zone().to_owned(),
            at,
        }
    }

    pub(super) fn is_here(&self, spot: &Spot) -> bool {
        spot.zone == self.active_zone()
    }

    /// Any square of any visited area, also ground that BN never saved.
    pub(super) fn tile(&self, spot: &Spot) -> Option<Cell<'a>> {
        self.zone_map(&spot.zone)?.at(spot.at)
    }

    /// How far a square is from the survivor, and how many floors above.
    pub(super) fn offset_of(&self, spot: &Spot) -> Option<[i32; 3]> {
        let flat = |p: Point| {
            let [dx, dy] = [(p.x, self.player.x), (p.y, self.player.y)]
                .map(|(to, from)| i32::from(to) - i32::from(from));
            [dx, dy]
        };
        let [dx, dy] = flat(spot.at);
        if self.is_here(spot) {
            return Some([dx, dy, 0]);
        }
        if !self.drags_far() {
            return None;
        }
        let there = self.zone_map(&spot.zone)?;
        if let (Some(here), Some(there)) = (&self.map.native, &there.native) {
            let [x, y, z] = [0, 1, 2].map(|i| there.origin[i] - here.origin[i]);
            return Some([x + dx, y + dy, z]);
        }
        HEIGHTS.into_iter().find_map(|dir| {
            let floor = self.floor_beside(self.active_zone(), dir)?;
            let up = if dir == Vertical::Up { 1 } else { -1 };
            (floor == spot.zone).then_some([dx, dy, up])
        })
    }

    /// The side on which a square is in the hand's reach.
    pub(super) fn side_in_reach(&self, spot: &Spot) -> Option<Direction> {
        let [dx, dy, dz] = self.offset_of(spot)?;
        side_of(dx, dy).filter(|_| dz.abs() <= 1)
    }

    /// The next square to `dir` on the same floor, over a border too.
    pub(super) fn next_square(&self, from: &Spot, dir: Direction) -> Option<Spot> {
        let map = self.zone_map(&from.zone)?;
        if let Some(at) = from.at.neighbor(dir).filter(|&p| map.at(p).is_some()) {
            return Some(Spot {
                zone: from.zone.clone(),
                at,
            });
        }
        let (origin, at) = self.beyond(from, dir)?;
        let floors = &self.settlement.as_ref()?.zones;
        let zone = self.visited_zones().find(|&id| {
            let map = self.zone_map(id).and_then(|m| m.native.as_ref());
            map.is_some_and(|n| n.origin == origin) && floors.contains_key(id)
        })?;
        Some(Spot {
            zone: zone.to_owned(),
            at,
        })
    }

    /// The area over the border and the square there. Only the areas of a
    /// world that BN's rules lay out join each other square by square.
    fn beyond(&self, from: &Spot, dir: Direction) -> Option<([i32; 3], Point)> {
        if !self.drags_far() {
            return None;
        }
        let map = self.zone_map(&from.zone)?;
        let [x, y, z] = map.native.as_ref()?.origin;
        let (dx, dy) = step_offset(dir);
        let along = |at: u16, by: i8, size: u16| {
            let (to, size) = (i32::from(at) + i32::from(by), i32::from(size));
            (to.div_euclid(size) * size, to.rem_euclid(size) as u16)
        };
        let (right, x_at) = along(from.at.x, dx, map.width());
        let (down, y_at) = along(from.at.y, dy, map.height());
        let at = Point { x: x_at, y: y_at };
        (right != 0 || down != 0).then_some(([x + right, y + down, z], at))
    }

    /// The other floor that a step onto a ramp square leads to.
    fn ramp_floor_of(&self, spot: &Spot) -> Option<String> {
        self.ramp_leads(&spot.zone, self.tile(spot)?)
    }

    /// `ramp_adjusted_furniture_destination`.
    pub(super) fn furniture_beside(&self, from: &Spot, dir: Direction) -> Option<Spot> {
        let to = self.next_square(from, dir)?;
        if !self.drags_far() {
            return Some(to);
        }
        match self.ramp_floor_of(&to) {
            Some(zone) => Some(Spot { zone, ..to }),
            None => Some(to),
        }
    }

    /// `is_ramp_tile_or_mate`: a slope does not have to be flat.
    pub(super) fn on_slope(&self, spot: &Spot) -> bool {
        let Some(cell) = self.tile(spot).filter(|_| self.drags_far()) else {
            return false;
        };
        let (up, down) = (TileFlags::RAMP_UP, TileFlags::RAMP_DOWN);
        flagged(cell, up | down)
            || cell.terrain.flags.contains("RAMP")
            || HEIGHTS.into_iter().any(|dir| {
                let mate = if dir == Vertical::Up { down } else { up };
                self.floor_joined(&spot.zone, dir)
                    .and_then(|zone| self.zone_map(&zone)?.at(spot.at))
                    .is_some_and(|cell| flagged(cell, mate))
            })
    }

    /// Whether anybody but the mount of the survivor stands there.
    pub(super) fn occupied(&self, spot: &Spot) -> bool {
        let stands = |m: &crate::Monster<'_>| m.position == spot.at;
        let creature = if self.is_here(spot) {
            self.zombies
                .iter()
                .any(|m| stands(m) && self.ridden_slot() != Some(m.spawn_index))
        } else {
            let area = self.zones.parked.get(&spot.zone);
            area.is_some_and(|area| area.monsters.iter().any(stands))
        };
        creature || self.npc_in_zone(&spot.zone, spot.at).is_some()
    }

    /// Whether the survivor stands at the border of the area and the held
    /// piece goes along over it.
    pub fn leads_furniture_out(&self, dir: Direction) -> bool {
        let inside = self.player.neighbor(dir);
        inside.map_or(true, |p| self.map.at(p).is_none())
            && self
                .furniture_try(dir)
                .is_some_and(|held| held.motion != Motion::Shift)
    }

    /// Whether a step to `dir` puts the held piece into another area.
    pub fn moves_furniture_out(&self, dir: Direction) -> bool {
        self.furniture_try(dir)
            .and_then(|held| held.to)
            .is_some_and(|to| !self.is_here(&to))
    }

    /// The area that a step to `dir` needs for the held piece or for the
    /// survivor who leads it.
    pub(in crate::world) fn furniture_ahead(&self, dir: Direction) -> Vec<[i32; 3]> {
        let Some((held, _)) = self.held_piece() else {
            return Vec::new();
        };
        [held, self.here()]
            .iter()
            .filter_map(|from| Some(self.beyond(from, dir)?.0))
            .collect()
    }

    /// Whether that step needs the ground beyond a border.
    pub fn furniture_meets_border(&self, dir: Direction) -> bool {
        !self.furniture_ahead(dir).is_empty()
    }

    /// Run a change on the area of a square. The hook sees that area as the
    /// one of the survivor.
    pub(super) fn at_spot<T>(
        &mut self,
        spot: &Spot,
        change: impl FnOnce(&mut Self, Point) -> T,
    ) -> Option<T> {
        if self.is_here(spot) {
            return Some(change(self, spot.at));
        }
        self.with_parked_area(&spot.zone, |world| change(world, spot.at))
    }

    pub(super) fn put_tile(&mut self, spot: &Spot, cell: Cell<'a>) {
        self.edit_floor(&spot.zone, spot.at, cell)
            .expect("visited floor");
    }

    /// `avatar::clear_memorized_overlay` on any floor.
    pub(super) fn forget_square(&mut self, spot: &Spot) {
        if self.is_here(spot) {
            self.forget_tile(spot.at);
        } else {
            let i = self
                .zone_map(&spot.zone)
                .map_or(0, |map| index(map, spot.at));
            self.forget_parked_tile(&spot.zone, i);
        }
    }

    /// The survivor returns to an area on a square that has room. The piece
    /// can take the one that was kept for that.
    pub(super) fn keep_way_back(&mut self, spot: &Spot) {
        let blocked = self.zones.parked.get(&spot.zone).is_some_and(|area| {
            area.player == spot.at && area.map.standing_cost(spot.at).is_none()
        });
        if !blocked {
            return;
        }
        if let Some(free) = self.vacant_square(&spot.zone, spot.at) {
            let area = self.zones.parked.get_mut(&spot.zone).expect("left area");
            std::sync::Arc::make_mut(area).player = free;
        }
    }

    /// The piece in the hand and its side, wherever it stands.
    pub fn held_furniture(&self) -> Option<(Direction, &'a Definition)> {
        let (spot, def) = self.held_piece()?;
        Some((self.side_in_reach(&spot)?, def))
    }
}
