//! BN puts a manhole in the streets above its sewers. The frontier puts its
//! cover on open ground of the finished map, where the sewers have a ladder.

use anyhow::{Context, Result};

use super::{roads, Frontier, FrontierRegion, SIDES};
use crate::{
    overmap::{LevelCoord, Tunnel, Vertical, SECTOR_SIZE},
    Catalog, GeneratedMap, Point, World,
};

impl Frontier {
    pub(super) fn add_manhole<'a>(
        &self,
        catalog: &'a Catalog,
        mut region: FrontierRegion<'a>,
    ) -> Result<FrontierRegion<'a>> {
        let below = LevelCoord {
            region: region.coord,
            z: -1,
        };
        if !matches!(
            self.tunnel(below),
            Some(Tunnel::Sewer { manhole: true, .. })
        ) {
            return Ok(region);
        }
        let gates = SIDES.map(|d| self.gate(region.coord, d));
        let first = gates.into_iter().flatten().next().context("no entrances")?;
        let check = World::from_frontier(
            GeneratedMap {
                map: region.generated.map.clone(),
                spawns: region.generated.spawns.clone(),
            },
            region.seed,
            first,
        )?;
        let map = &region.generated.map;
        let connected = map.connected_to(first);
        let free = |p: Point| {
            map.at(p).is_some_and(|cell| {
                roads::safe(cell)
                    && cell.furniture.is_none()
                    && !Vertical::Up.available(cell)
                    && !Vertical::Down.available(cell)
            }) && !gates.contains(&Some(p))
                && check.items_at(p).is_empty()
                && check.monsters().iter().all(|m| m.position != p)
                && map.initial_fields().iter().all(|f| f.position != p)
                && connected(p)
        };
        let middle = SECTOR_SIZE / 2;
        // BN paves its streets. Indoors is the last choice.
        let rank = |p: Point| {
            let id = map.at(p).map_or("", |c| c.terrain.id.as_str());
            let ground = match id {
                "t_pavement" | "t_pavement_y" | "t_sidewalk" => 0,
                _ if id.starts_with("t_grass") || id == "t_dirt" => 1,
                _ => 2,
            };
            (ground, p.x.abs_diff(middle) + p.y.abs_diff(middle))
        };
        let at = (0..SECTOR_SIZE)
            .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
            .filter(|&p| free(p))
            .min_by_key(|&p| rank(p))
            .context("no room for a manhole")?;
        let mut cell = map.at(at).context("manhole outside the section")?;
        cell.terrain = catalog
            .terrain("t_manhole_cover")
            .context("missing manhole cover")?;
        drop(connected);
        region.generated.map.rebuild_tile(at, cell);
        region.modified.push(at);
        Ok(region)
    }
}
