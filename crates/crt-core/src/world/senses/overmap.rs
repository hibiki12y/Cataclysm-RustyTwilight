//! Match absolute overmap tiles with the terrain memory of the right area.

use std::ops::Range;

use super::Trace;
use crate::{overmap::SECTOR_SIZE, Map, World};

impl Map<'_> {
    /// Local columns and rows of an absolute overmap tile on this floor.
    /// A cursor can be far away, including beyond either end of the map.
    pub fn overmap_tile_bounds(&self, [x, y, z]: [i32; 3]) -> Option<[Range<u16>; 2]> {
        self.tile_bounds_at(self.native.as_ref()?.origin, [x, y, z])
    }

    fn tile_bounds_at(
        &self,
        [sx, sy, floor]: [i32; 3],
        [x, y, z]: [i32; 3],
    ) -> Option<[Range<u16>; 2]> {
        if floor != z {
            return None;
        }
        let span = |tile: i32, start: i32, limit: u16| {
            let side = i64::from(SECTOR_SIZE);
            let first = i64::from(tile) * side - i64::from(start);
            let edge = |n: i64| n.clamp(0, i64::from(limit)) as u16;
            let range = edge(first)..edge(first + side);
            (!range.is_empty()).then_some(range)
        };
        Some([span(x, sx, self.width())?, span(y, sy, self.height())?])
    }
}

impl Trace {
    /// The survivor can have seen just one corner of the tile.
    fn remembers_any(&self, width: u16, [xs, mut ys]: [Range<u16>; 2]) -> bool {
        ys.any(|y| {
            let row = u32::from(y) * u32::from(width);
            let cells = row + u32::from(xs.start)..row + u32::from(xs.end);
            self.memory.range(cells).next().is_some()
        })
    }
}

impl World<'_> {
    /// Whether terrain memory contains part of this absolute overmap tile,
    /// even after walking into another area or climbing to another floor.
    /// Generating a map or parking a creature there reveals nothing.
    pub fn remembered_overmap_tile(&self, at: [i32; 3]) -> bool {
        if self.debug_revealed_overmap(at) {
            return true;
        }
        let Some(senses) = &self.senses else {
            return false;
        };
        if let Some(bounds) = self.map.overmap_tile_bounds(at) {
            return senses.here.remembers_any(self.map.width(), bounds);
        }
        self.zones.parked.iter().any(|(id, zone)| {
            let Some(bounds) = zone.map.overmap_tile_bounds(at) else {
                return false;
            };
            senses
                .parked
                .get(id)
                .is_some_and(|trace| trace.remembers_any(zone.map.width(), bounds))
        }) || senses.scouted.iter().any(|(&origin, trace)| {
            self.map
                .tile_bounds_at(origin, at)
                .is_some_and(|bounds| trace.remembers_any(self.map.width(), bounds))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::checkout, map::NativeFloor, overmap::ScenarioStart, Action, Calendar,
        Cell, Direction, Point, Survivor, Wave,
    };
    use anyhow::{Context, Result};

    /// A single seen square at a negative coordinate must reveal only its
    /// own tile. Check the last column, the next row and the floor above.
    #[test]
    fn overmap_memory_stays_inside_each_tile() -> Result<()> {
        let data = crate::catalog::checkout::data();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let mut map = Map::from_cells(data, 25, 25, vec![cell; 25 * 25]);
        map.set_elevation(-1);
        map.native = Some(std::sync::Arc::new(NativeFloor {
            bare: Default::default(),
            origin: [-24, -24, -1],
            saved: (1 << 100) - 1,
            connections: [0; 6],
            offsets: Default::default(),
            sky: Default::default(),
            sites: Default::default(),
        }));
        assert_eq!(map.overmap_tile_bounds([-1, -1, -1]), Some([0..24, 0..24]));
        assert_eq!(map.overmap_tile_bounds([0, 0, -1]), Some([24..25, 24..25]));
        let mut world = World::new(map, Point { x: 2, y: 2 })?;
        assert!(!world.remembered_overmap_tile([-1, -1, -1]));
        world.enable_senses(Calendar::default())?;
        assert!(world.remembered_overmap_tile([-1, -1, -1]));
        assert!(!world.remembered_overmap_tile([0, 0, -1]));
        assert!(world.reveal_tile(Point { x: 24, y: 24 }));
        assert!(world.remembered_overmap_tile([0, 0, -1]));
        for unseen in [
            [-1, 0, -1],
            [0, -1, -1],
            [0, 0, 0],
            [i32::MAX, i32::MIN, -1],
        ] {
            assert!(!world.remembered_overmap_tile(unseen), "{unseen:?}");
        }
        Ok(())
    }

    /// Cross a real shelter area's boundary and reload in the next area.
    /// The starting tile stays known while unseen generated ground does not.
    #[test]
    fn remembered_overmap_tiles_survive_travel_and_reload() -> Result<()> {
        let (data, maps) = checkout();
        let (mut initial, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        initial.clear_starting_monsters(initial.player())?;
        initial.enable_senses(Calendar::default())?;
        let start = initial.scenario_origin().unwrap();
        assert!(initial.remembered_overmap_tile(start));
        let mut world = initial.clone();
        world.apply(Action::Wait);
        world.draw_native_neighbor(maps, Direction::East)?;
        let (edge, [x, y, z]) = world
            .native_exit(Direction::East)
            .context("east crossing")?;
        let arrival = [x.div_euclid(24), y.div_euclid(24), z];
        assert!(!world.remembered_overmap_tile(arrival));
        world.player = edge;
        world.travel_native_horizontal(Direction::East)?;
        let saved = world.snapshot()?;
        let mut restored = initial;
        restored.redraw_native_areas(&saved, maps)?;
        restored.restore_snapshot(&saved, |_| unreachable!())?;
        for game in [&world, &restored] {
            assert_eq!(game.atlas_position(), [arrival[0], arrival[1]]);
            assert!(game.remembered_overmap_tile(arrival));
            assert!(game.remembered_overmap_tile(start));
            assert!(!game.remembered_overmap_tile([start[0], start[1], -1]));
        }
        Ok(())
    }
}
