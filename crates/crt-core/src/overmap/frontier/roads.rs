//! Connect the selected BN map using only its outside surfaces. A road
//! must never demolish a wall, bridge a pond, or remove furniture.

use std::collections::VecDeque;

use anyhow::{ensure, Context, Result};

use super::{Frontier, RegionCoord, SIDES, WORLD};
use crate::overmap::{Overmap, Site, SECTOR_SIZE};
use crate::{random::Random, Cell, Direction, Distance, GeneratedMap, Map, Point};

const COUNT: usize = (SECTOR_SIZE * SECTOR_SIZE) as usize;

fn edge(direction: Direction, lane: u16, side: u16) -> Option<Point> {
    use Direction::*;
    Some(match direction {
        North => Point { x: lane, y: 0 },
        East => Point {
            x: side - 1,
            y: lane,
        },
        South => Point {
            x: lane,
            y: side - 1,
        },
        West => Point { x: 0, y: lane },
        _ => return None,
    })
}

impl Frontier {
    pub(super) fn gate(&self, coord: RegionCoord, direction: Direction) -> Option<Point> {
        let other = self.neighbor(coord, direction)?;
        if self.waterlogged(coord, direction) {
            return None;
        }
        let key = coord.min(other);
        let salt = if coord.x == other.x {
            0x6e73_6761_7465
        } else {
            0x6577_6761_7465
        };
        let mut rng = Random(self.region_seed(key) ^ salt);
        let lane = if self.road(coord, direction) {
            10 + rng.below(4) as u16
        } else {
            3 + rng.below(18) as u16
        };
        edge(direction, lane, SECTOR_SIZE)
    }
}

pub(in crate::overmap) fn safe(cell: Cell<'_>) -> bool {
    cell.move_cost().is_some()
        && !["NO_FLOOR", "SWIMMABLE", "DEEP_WATER", "SHARP", "LAVA"]
            .iter()
            .any(|&flag| {
                cell.terrain.flags.contains(flag)
                    || cell.furniture.is_some_and(|f| f.flags.contains(flag))
            })
}

/// Keep all 14,400 original valley squares. Select the closest dry boundary
/// tile reachable from the shelter, allowing the same doors as normal travel.
pub(super) fn valley_exit(seed: u64, map: &Map, direction: Direction) -> Option<Point> {
    let home = Overmap::new(seed).landmark(Site::Shelter)?;
    let mut lanes = (0..WORLD).collect::<Vec<_>>();
    lanes.sort_by_key(|&lane| lane.abs_diff(WORLD / 2));
    lanes
        .into_iter()
        .filter_map(|lane| edge(direction, lane, WORLD))
        .find(|&p| map.at(p).is_some_and(safe) && map.route(home, p, Distance::Circular).is_some())
}

fn roadbed(cell: Cell<'_>) -> bool {
    let id = cell.terrain.id.as_str();
    cell.furniture.is_none()
        && safe(cell)
        && (id.starts_with("t_grass")
            || matches!(
                id,
                "t_dirt"
                    | "t_sand"
                    | "t_mud"
                    | "t_sidewalk"
                    | "t_pavement"
                    | "t_pavement_y"
                    | "t_concrete"
                    | "t_gravel"
            ))
}

fn index(p: Point) -> usize {
    usize::from(p.y * SECTOR_SIZE + p.x)
}

/// A four-way flood ensures there are actual walkable paths. The same
/// predecessor table gives us a reproducible set of road squares to paint.
fn flood(map: &Map, start: Point, passable: fn(Cell<'_>) -> bool) -> [Option<Point>; COUNT] {
    let mut previous = [None; COUNT];
    if !map.at(start).is_some_and(passable) {
        return previous;
    }
    let mut pending = VecDeque::from([start]);
    previous[index(start)] = Some(start);
    while let Some(at) = pending.pop_front() {
        for direction in SIDES {
            let Some(next) = at.neighbor(direction) else {
                continue;
            };
            if map.at(next).is_some_and(passable) && previous[index(next)].is_none() {
                previous[index(next)] = Some(at);
                pending.push_back(next);
            }
        }
    }
    previous
}

/// Whether all entrances are walkable and joined. A walker passes between two diagonal
/// squares, so the flood has eight directions.
pub(super) fn open(map: &Map, gates: [Option<Point>; 4]) -> bool {
    let Some(first) = gates.into_iter().flatten().next() else {
        return false;
    };
    let mut seen = [false; COUNT];
    let mut pending = Vec::new();
    if map.at(first).is_some_and(safe) {
        seen[index(first)] = true;
        pending.push(first);
    }
    while let Some(at) = pending.pop() {
        for direction in Direction::ALL {
            let Some(next) = at.neighbor(direction) else {
                continue;
            };
            if map.at(next).is_some_and(safe) && !seen[index(next)] {
                seen[index(next)] = true;
                pending.push(next);
            }
        }
    }
    gates.into_iter().flatten().all(|p| seen[index(p)])
}

pub(super) fn connect(
    generated: &mut GeneratedMap,
    gates: [Option<Point>; 4],
    roads: [bool; 4],
    preserve_notes: bool,
) -> Result<Vec<Point>> {
    let map = &generated.map;
    ensure!(
        (map.width(), map.height()) == (SECTOR_SIZE, SECTOR_SIZE),
        "expected one BN section"
    );
    let first = gates.into_iter().flatten().next().context("no boundary")?;
    let reachable = flood(map, first, safe);
    ensure!(
        gates
            .into_iter()
            .flatten()
            .all(|p| reachable[index(p)].is_some()),
        "disconnected entrances"
    );
    let paved = gates
        .into_iter()
        .zip(roads)
        .filter_map(|(gate, road)| gate.filter(|_| road))
        .collect::<Vec<_>>();
    let Some(&start) = paved.first() else {
        return Ok(Vec::new());
    };
    let outside = flood(map, start, roadbed);
    let junction = (0..SECTOR_SIZE)
        .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
        .filter(|&p| outside[index(p)].is_some())
        .min_by_key(|p| p.x.abs_diff(SECTOR_SIZE / 2) + p.y.abs_diff(SECTOR_SIZE / 2))
        .context("no outdoor road junction")?;
    let paths = flood(map, junction, roadbed);
    let mut paint = [false; COUNT];
    for mut point in paved {
        while point != junction {
            paint[index(point)] = true;
            point = paths[index(point)].context("road blocked by building or water")?;
        }
    }
    paint[index(junction)] = true;
    let catalog = map.catalog();
    let surface = catalog.terrain("t_pavement").context("missing pavement")?;
    let mut modified = Vec::new();
    let mut cells = Vec::with_capacity(COUNT);
    for y in 0..SECTOR_SIZE {
        for x in 0..SECTOR_SIZE {
            let p = Point { x, y };
            let mut cell = map.at(p).context("incomplete road map")?;
            if paint[index(p)] && cell.terrain.id != surface.id {
                cell.terrain = surface;
                ensure!(safe(cell), "impassable road surface");
                modified.push(p);
            }
            cells.push(cell);
        }
    }
    let section_seed = generated.map.section_seed;
    let section = generated.map.section.take();
    let mut next = Map::from_cells(catalog, SECTOR_SIZE, SECTOR_SIZE, cells);
    next.section = section;
    next.section_seed = section_seed;
    if preserve_notes {
        // Keep road-connected frontier vehicle & sign annotations while
        // excluding vehicles near gates or on newly paved roadbed tiles so
        // frontier vehicles never block region entrances (`DLG-01`).
        next.annotations = std::mem::take(&mut generated.map.annotations).retain(|entry| {
            if !matches!(entry.note, crate::annotations::Note::Vehicle(_)) {
                return true;
            }
            let at = entry.position;
            !paint[index(at)]
                && gates
                    .into_iter()
                    .flatten()
                    .all(|g| at.x.abs_diff(g.x).max(at.y.abs_diff(g.y)) > 4)
        });
        next.initial_traps = std::mem::take(&mut generated.map.initial_traps);
        next.initial_fields = std::mem::take(&mut generated.map.initial_fields);
        next.radiation = std::mem::take(&mut generated.map.radiation);
        for (p, level) in generated.map.blood_stains() {
            next.mark_blood(p, level);
        }
    }
    generated.map = next;
    Ok(modified)
}
