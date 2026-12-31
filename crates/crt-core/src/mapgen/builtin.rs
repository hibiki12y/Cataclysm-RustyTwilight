//! BN's builtin generators for the ground of an imported world that BN never saved
//! (`src/mapgen/mapgen_functions.cpp`). The records of `data/json` come from the map library.

mod scenario;
pub(crate) use scenario::scenario_section;

use anyhow::{Context, Result};

use super::neighbors::Neighbors;
use super::paint::{index, points, Canvas, Tile};
use super::predecessor::Ground;
use super::spawn::SpawnRolls;
use super::GeneratedMap;
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Map, Point};

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
/// The pavement of a road, as BN's `mapgen_road` lays it between the sidewalks.
const LANES: std::ops::Range<u16> = 4..20;

/// The sides that a road or a lot opens to: north, east, south, west.
fn road_sides(shape: &str) -> [bool; 4] {
    let shape = shape.strip_suffix("_manhole").unwrap_or(shape);
    let letters = match shape.strip_prefix("end_") {
        Some("north") => "n",
        Some("east") => "e",
        Some("south") => "s",
        Some("west") => "w",
        _ if shape == "isolated" => "",
        _ => shape,
    };
    ['n', 'e', 's', 'w'].map(|c| letters.contains(c))
}

fn road(sides: [bool; 4], p: Point) -> Option<&'static str> {
    let lane = |n| LANES.contains(&n);
    let [north, east, south, west] = sides;
    let arm = |open: bool, along: bool, across: u16| open && along && lane(across);
    let paved = (lane(p.x) && lane(p.y))
        || arm(north, p.y < LANES.start, p.x)
        || arm(south, p.y >= LANES.end, p.x)
        || arm(west, p.x < LANES.start, p.y)
        || arm(east, p.x >= LANES.end, p.y);
    if !paved {
        return None;
    }
    // The dashed center line of a straight stretch.
    let dash = |along: u16| along / 4 % 2 == 0;
    let center = |n| n == 11 || n == 12;
    let yellow = (north || south) && !(east || west) && center(p.x) && dash(p.y)
        || (east || west) && !(north || south) && center(p.y) && dash(p.x);
    Some(if yellow { "t_pavement_y" } else { "t_pavement" })
}

fn parking(p: Point) -> Option<&'static str> {
    let (x, y) = (p.x, p.y);
    if matches!(y, 5 | 9 | 13 | 17 | 21) && ((2..8).contains(&x) || (15..22).contains(&x)) {
        Some("t_pavement_y")
    } else if (y < 2 && (8..17).contains(&x)) || ((2..22).contains(&y) && (2..22).contains(&x)) {
        Some("t_pavement")
    } else {
        None
    }
}

fn blank(data: &Catalog) -> Canvas<'_> {
    Canvas {
        catalog: data,
        size: SIZE,
        tiles: vec![Tile::default(); usize::from(SECTOR_SIZE).pow(2)],
    }
}

/// One section that BN's C++ draws for the overmap terrain `base`, written without its
/// rotation. `None` for a terrain that only a map record or nothing can draw.
pub(crate) fn builtin_section<'a>(
    data: &'a Catalog,
    base: &str,
    around: &Neighbors,
    seed: u64,
) -> Result<Option<GeneratedMap<'a>>> {
    let ground = Ground::named(base)
        .or_else(|| (base == "river" || base.starts_with("river_")).then_some(Ground::RiverShore));
    let mut rng = Random(seed ^ 0x6275_696c_7469_6e73);
    let mut rolls = SpawnRolls::default();
    let mut canvas = blank(data);
    if let Some(ground) = ground {
        ground.draw(&mut canvas, around, &mut rng, &mut rolls)?;
    } else {
        let uniform = match base {
            "open_air" => Some("t_open_air"),
            "empty_rock" | "rock" => Some("t_rock"),
            _ => None,
        };
        let painter: Box<dyn Fn(Point) -> Option<&'static str>> = match uniform {
            Some(id) => Box::new(move |_| Some(id)),
            None if base == "s_lot" => Box::new(parking),
            None => match base.strip_prefix("road_") {
                Some(shape) => {
                    let sides = road_sides(shape);
                    Box::new(move |p| road(sides, p))
                }
                None => return Ok(None),
            },
        };
        for p in points(SIZE) {
            let id = painter(p).unwrap_or("t_region_groundcover");
            canvas.tiles[index(p, SIZE.0)].terrain = Some(
                data.terrain(id)
                    .with_context(|| format!("unknown ground {id}"))?,
            );
        }
    }
    finish(data, canvas, rolls, rng).map(Some)
}

/// The open ground that stands for a terrain that CRT cannot draw.
pub(crate) fn open_ground(data: &Catalog) -> Result<GeneratedMap<'_>> {
    let dirt = data.terrain("t_dirt").context("missing t_dirt")?;
    let canvas = Canvas {
        catalog: data,
        size: SIZE,
        tiles: vec![
            Tile {
                radiation: 0,
                blood: 0,
                terrain: Some(dirt),
                trap: None,
                furniture: None
            };
            usize::from(SECTOR_SIZE).pow(2)
        ],
    };
    finish(data, canvas, SpawnRolls::default(), Random(0))
}

fn finish<'a>(
    data: &'a Catalog,
    canvas: Canvas<'a>,
    mut rolls: SpawnRolls,
    mut rng: Random,
) -> Result<GeneratedMap<'a>> {
    let cells = canvas.tiles.iter().copied().map(Tile::cell);
    let mut map = Map::from_cells(data, SIZE.0, SIZE.1, cells.collect::<Result<_>>()?);
    for (p, tile) in points(SIZE).zip(&canvas.tiles) {
        if tile.radiation != 0 {
            map.radiation.set(p, tile.radiation);
        }
    }
    map.resolve_region(&mut rng);
    rolls.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
    Ok(GeneratedMap {
        map,
        spawns: rolls.spawns,
    })
}
