//! BN puts manholes in streets above sewers and rock slopes above caverns.
//! The frontier places each entrance on open ground of the finished map without
//! changing which surface site was selected or aborting a valid region.

use anyhow::{Context, Result};

use super::{roads, Frontier, FrontierRegion, SIDES};
use crate::{
    overmap::{LevelCoord, Tunnel, Vertical, SECTOR_SIZE},
    Catalog, GeneratedMap, MapLibrary, Point, World,
};

impl Frontier {
    pub(super) fn add_entrance<'a>(
        &self,
        catalog: &'a Catalog,
        maps: &MapLibrary,
        mut region: FrontierRegion<'a>,
    ) -> Result<FrontierRegion<'a>> {
        let below = LevelCoord {
            region: region.coord,
            z: -1,
        };
        let (terrain_id, prefer_paved) = match self.tunnel(below) {
            Some(Tunnel::Sewer { manhole: true, .. }) => ("t_manhole_cover", true),
            Some(Tunnel::Cavern { up: true, .. }) => ("t_slope_down", false),
            _ => return Ok(region),
        };
        // Never overwrite an existing cellar floor or abort a finished region.
        if maps.level_id(&region.map_id, -1).is_some() {
            return Ok(region);
        }
        let gates = SIDES.map(|d| self.gate(region.coord, d));
        let Some(at) = find_entrance_square(&region, gates, prefer_paved)? else {
            return Ok(region);
        };
        let Some(mut cell) = region.generated.map.at(at) else {
            return Ok(region);
        };
        cell.terrain = catalog
            .terrain(terrain_id)
            .with_context(|| format!("missing {terrain_id}"))?;
        region.generated.map.rebuild_tile(at, cell);
        region.modified.push(at);
        Ok(region)
    }
}

fn find_entrance_square(
    region: &FrontierRegion<'_>,
    gates: [Option<Point>; 4],
    prefer_paved: bool,
) -> Result<Option<Point>> {
    let Some(first) = gates.into_iter().flatten().next() else {
        return Ok(None);
    };
    let map = &region.generated.map;
    let check = World::from_frontier(
        GeneratedMap {
            map: map.clone(),
            spawns: region.generated.spawns.clone(),
        },
        region.seed,
        first,
    )?;
    let connected = map.connected_to(first);
    let free = |p: Point| {
        map.at(p).is_some_and(|cell| {
            roads::safe(cell)
                && cell.furniture.is_none()
                && !Vertical::Up.available(cell)
                && !Vertical::Down.available(cell)
        }) && !gates.contains(&Some(p))
            && p.x > 0
            && p.y > 0
            && p.x < SECTOR_SIZE - 1
            && p.y < SECTOR_SIZE - 1
            && check.items_at(p).is_empty()
            && check.monsters().iter().all(|m| m.position != p)
            && map.initial_fields().iter().all(|f| f.position != p)
            && connected(p)
    };
    let middle = SECTOR_SIZE / 2;
    let rank = |p: Point| {
        let id = map.at(p).map_or("", |c| c.terrain.id.as_str());
        let paved = matches!(id, "t_pavement" | "t_pavement_y" | "t_sidewalk");
        let natural = id.starts_with("t_grass") || id == "t_dirt";
        let ground = if prefer_paved {
            if paved {
                0
            } else if natural {
                1
            } else {
                2
            }
        } else if natural {
            0
        } else if !paved {
            1
        } else {
            2
        };
        (ground, p.x.abs_diff(middle) + p.y.abs_diff(middle))
    };
    Ok((0..SECTOR_SIZE)
        .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
        .filter(|&p| free(p))
        .min_by_key(|&p| rank(p)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        overmap::{RegionCoord, RegionKind},
        Cell, Map, Wave,
    };
    use std::path::Path;
    use std::sync::OnceLock;

    fn checkout() -> &'static (Catalog, MapLibrary) {
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&root).unwrap()
        })
    }

    /// What: `add_entrance` when every interior square is solid rock. Why: a tight
    /// surface map must not abort region generation or change which site was chosen.
    /// How: call `add_entrance` on a rock-filled region over a manhole sewer and
    /// confirm it returns `Ok` with zero edits.
    #[test]
    fn missing_entrance_room_does_not_abort_region() {
        let (data, maps) = checkout();
        let coord = RegionCoord::new(0, 1);
        let seed = (1..2000)
            .find(|&s| {
                matches!(
                    Frontier::new(s)
                        .with_wave(Some(Wave::CURRENT))
                        .tunnel(LevelCoord {
                            region: coord,
                            z: -1
                        }),
                    Some(Tunnel::Sewer { manhole: true, .. })
                )
            })
            .unwrap();
        let plan = Frontier::new(seed).with_wave(Some(Wave::CURRENT));
        let rock = data.terrain("t_rock").unwrap();
        let grass = data.terrain("t_grass").unwrap();
        let mut cells = vec![
            Cell {
                terrain: rock,
                furniture: None,
            };
            usize::from(SECTOR_SIZE) * usize::from(SECTOR_SIZE)
        ];
        for d in SIDES {
            if let Some(gate) = plan.gate(coord, d) {
                cells[usize::from(gate.y) * usize::from(SECTOR_SIZE) + usize::from(gate.x)]
                    .terrain = grass;
            }
        }
        let region = FrontierRegion {
            coord,
            seed: plan.region_seed(coord),
            kind: RegionKind::City,
            map_id: "park".into(),
            generated: GeneratedMap {
                map: Map::from_cells(data, SECTOR_SIZE, SECTOR_SIZE, cells),
                spawns: Vec::new(),
            },
            modified: Vec::new(),
            extra: None,
            roads: SIDES.map(|d| plan.road(coord, d)),
        };
        let out = plan.add_entrance(data, maps, region).unwrap();
        assert_eq!(out.map_id, "park");
        assert!(out.modified.is_empty());
    }
}
