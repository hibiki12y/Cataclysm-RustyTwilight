//! Adjacent OMT ids supply the connections for tunnels and mines. Authored
//! station sections still take precedence when available in the map library.

use super::{
    blank, connections, fill, finish, index, paint, points, rotate, Canvas, Catalog, GeneratedMap,
    ItemPlacement, Neighbors, Point, Random, SpawnRolls, HALF, LAST, SIZE,
};
use crate::{Cell, FieldKind, FieldPlacement, Map, MapLibrary, Spawn, SpawnKind};
use anyhow::{Context, Result};
use serde_json::json;

pub(super) fn section<'a>(
    data: &'a Catalog,
    id: &str,
    around: &Neighbors,
    seed: u64,
) -> Result<Option<GeneratedMap<'a>>> {
    if matches!(id, "mine" | "mine_down" | "mine_finale") {
        let sides = std::array::from_fn(|i| {
            around.toward(i).is_some_and(|neighbor| {
                matches!(neighbor, "mine" | "mine_down" | "mine_finale")
                    || neighbor.starts_with("mine_shaft_lower")
            })
        });
        return if id == "mine_finale" {
            MapLibrary::mine_finale(data, sides, seed).map(Some)
        } else {
            mine(
                data,
                sides,
                id == "mine_down",
                around.toward(8) == Some("mine_down"),
                seed,
            )
            .map(Some)
        };
    }
    if let Some(turns) = facing(id, "sewer_sub_station") {
        return concourse(data, turns, seed).map(Some);
    }
    if let Some(turns) =
        facing(id, "underground_sub_station").or_else(|| facing(id, "urban_subway"))
    {
        return platform(data, turns, id.starts_with("urban_"), seed).map(Some);
    }
    let rail = id == "subway" || id.starts_with("subway_");
    let kind = if rail { "subway" } else { "sewer" };
    let sides = if id == kind {
        // A bare id may be requested as a starting terrain. Infer adjoining
        // tunnels if known, otherwise use the standalone straight layout.
        let exits = std::array::from_fn(|i| {
            around
                .toward(i)
                .and_then(|s| line(s, kind))
                .is_some_and(|other| other[(i + 2) % 4])
        });
        if exits == [false; 4] {
            [true, false, true, false]
        } else {
            exits
        }
    } else if let Some(sides) = line(id, kind) {
        sides
    } else {
        return Ok(None);
    };
    if !rail {
        return MapLibrary::connected_sewer(data, sides, around, seed).map(Some);
    }
    MapLibrary::connected_subway(data, sides, around, seed).map(Some)
}

impl MapLibrary {
    /// Only directional BN track ids have a layout. A bare or isolated id
    /// does not identify which way a train could enter.
    pub(crate) fn subway_exits(id: &str) -> Option<[bool; 4]> {
        line(id, "subway").filter(|sides| sides.contains(&true))
    }

    /// Use the same station stairs and sewer passages on both kinds of map.
    pub(crate) fn connected_subway<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        around: &Neighbors,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let up = around
            .toward(8)
            .is_some_and(|id| facing(id, "sewer_sub_station").is_some());
        let mut drawn = Self::subway(data, sides, up, seed)?;
        cross_connections(data, &mut drawn, around, sides, true)?;
        Ok(drawn)
    }

    /// BN records the closed side of an end and the open sides of other sewers.
    pub(crate) fn sewer_exits(id: &str) -> Option<[bool; 4]> {
        line(id, "sewer")
    }

    /// A sewer may join a manhole above, a station below or tracks alongside.
    pub(crate) fn connected_sewer<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        around: &Neighbors,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let down = around
            .toward(9)
            .is_some_and(|id| facing(id, "underground_sub_station").is_some());
        let mut drawn = Self::sewer(
            data,
            sides,
            around.toward(8) == Some("road_nesw_manhole"),
            down,
            seed,
        )?;
        cross_connections(data, &mut drawn, around, sides, false)?;
        Ok(drawn)
    }
}

fn line(id: &str, kind: &str) -> Option<[bool; 4]> {
    let shape = id.strip_prefix(kind)?.strip_prefix('_')?;
    if shape.ends_with("_manhole") {
        return None;
    }
    connections(shape)
}

fn facing(id: &str, base: &str) -> Option<u16> {
    match id.strip_prefix(base)? {
        "" | "_north" => Some(0),
        "_east" => Some(1),
        "_south" => Some(2),
        "_west" => Some(3),
        _ => None,
    }
}

/// BN draws passages between adjacent sewer and subway tiles that do not
/// already open into each other. A sewer outlet instead floods the track.
fn cross_connections<'a>(
    data: &'a Catalog,
    drawn: &mut GeneratedMap<'a>,
    around: &Neighbors,
    sides: [bool; 4],
    rail: bool,
) -> Result<()> {
    let other = if rail { "sewer" } else { "subway" };
    let mut cells = Vec::new();
    for (i, open) in sides.into_iter().enumerate() {
        let Some(neighbor) = around.toward(i).and_then(|id| line(id, other)) else {
            continue;
        };
        if open {
            continue;
        }
        if cells.is_empty() {
            cells.extend(points(SIZE).map(|p| drawn.map.at(p).expect("24-square tunnel")));
        }
        let flooded = rail && neighbor[(i + 2) % 4];
        let depth = if flooded {
            HALF - 1
        } else if rail {
            3
        } else {
            HALF - 3
        };
        for y in 0..=depth {
            let id = if flooded {
                "t_sewage"
            } else if y == depth {
                "t_door_metal_c"
            } else {
                "t_rock_floor"
            };
            let terrain = data
                .terrain(id)
                .with_context(|| format!("missing tunnel terrain {id}"))?;
            let width = if flooded { 2 } else { 1 };
            for x in HALF - width..HALF + width {
                let p = rotate(Point { x, y }, SIZE, i as u16);
                let cell = &mut cells[index(p, SIZE.0)];
                if !matches!(
                    cell.terrain.id.as_str(),
                    "t_stairs_up" | "t_stairs_down" | "t_ladder_up"
                ) {
                    *cell = Cell {
                        terrain,
                        furniture: None,
                    };
                }
            }
        }
    }
    if !cells.is_empty() {
        let mut map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
        map.section = drawn.map.section.take();
        map.section_seed = drawn.map.section_seed;
        drawn.map = map;
    }
    Ok(())
}

/// The ticket hall connects the paired entrances at the south end of
/// sub_station.json to the four platform stairs at the north end.
fn concourse(data: &Catalog, turns: u16, seed: u64) -> Result<GeneratedMap<'_>> {
    let mut canvas = blank(data);
    fill(&mut canvas, "t_rock")?;
    for p @ Point { x, y } in points(SIZE) {
        if !((6..=17).contains(&x) && (3..=20).contains(&y)
            || (3..=20).contains(&x) && (9..=15).contains(&y))
        {
            continue;
        }
        let id = match (x, y) {
            (6..=8 | 15..=17, 20) => "t_stairs_up",
            (10..=13, 3) => "t_stairs_down",
            _ => "t_thconc_floor",
        };
        paint(&mut canvas, rotate(p, SIZE, turns), id)?;
    }
    finish(data, canvas, SpawnRolls::default(), Random(seed))
}

/// Keep the track templates and populations of the adjoining line, adding
/// a platform and the matching stairs of the respective station layout.
fn platform(data: &Catalog, turns: u16, urban: bool, seed: u64) -> Result<GeneratedMap<'_>> {
    let ns = turns % 2 == 0;
    let mut drawn = MapLibrary::subway(data, [ns, !ns, ns, !ns], false, seed)?;
    let mut cells: Vec<_> = points(SIZE)
        .map(|p| drawn.map.at(p).expect("24-square track"))
        .collect();
    for y in 0..=LAST {
        for x in 10..=13 {
            let stairs = if urban {
                matches!(x, 11 | 12) && matches!(y, 11 | 12)
            } else {
                y == 3
            };
            let id = if stairs {
                "t_stairs_up"
            } else if urban {
                "t_concrete"
            } else {
                "t_thconc_floor"
            };
            let at = rotate(Point { x, y }, SIZE, turns);
            cells[index(at, SIZE.0)] = Cell {
                terrain: data
                    .terrain(id)
                    .with_context(|| format!("missing platform terrain {id}"))?,
                furniture: None,
            };
        }
    }
    drawn.map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
    Ok(drawn)
}

/// BN's mine chambers have ragged walls, one of five hazards and separate
/// rock inclines. An ascent exists only below a descending tunnel.
fn mine(
    data: &Catalog,
    sides: [bool; 4],
    down: bool,
    up: bool,
    seed: u64,
) -> Result<GeneratedMap<'_>> {
    let mut rng = Random(seed ^ 0x6d69_6e65);
    let mut canvas = blank(data);
    let mut out = SpawnRolls::default();
    let walls = sides.map(|connected| {
        if !connected {
            4
        } else if rng.below(10) == 0 {
            0
        } else {
            -2
        }
    });
    let [north, east, south, west] = walls;
    for p @ Point { x, y } in points(SIZE) {
        let distances = [x, LAST - x, y, LAST - y];
        let floor = distances
            .into_iter()
            .zip([west, east, north, south])
            .all(|(d, wall)| i32::from(d) >= wall + rng.below(3) as i32)
            && x.min(LAST - x) + y.min(LAST - y) >= 3;
        paint(
            &mut canvas,
            p,
            if floor { "t_rock_floor" } else { "t_rock" },
        )?;
    }
    // Even a narrow edge has to meet the two-square finale entrance.
    for (i, open) in sides.into_iter().enumerate() {
        if !open {
            continue;
        }
        for y in 0..=5 {
            for x in 10..=13 {
                paint(
                    &mut canvas,
                    rotate(Point { x, y }, SIZE, i as u16),
                    "t_rock_floor",
                )?;
            }
        }
    }
    let vent = mine_hazard(&mut canvas, &mut out, &mut rng)?;
    if down {
        let closed: Vec<_> = (0..4).filter(|&i| !sides[i]).collect();
        if closed.is_empty() {
            center_slope(&mut canvas, &mut rng, "t_slope_down")?;
        } else {
            let turn = closed[rng.below(closed.len() as u64) as usize] as u16;
            for y in 6..=12 {
                for x in 9..=14 {
                    let id = if y == 6 && (10..=13).contains(&x) {
                        "t_slope_down"
                    } else {
                        "t_rock_floor"
                    };
                    paint(&mut canvas, rotate(Point { x, y }, SIZE, turn), id)?;
                }
            }
        }
    }
    if up {
        center_slope(&mut canvas, &mut rng, "t_slope_up")?;
    }
    for p in points(SIZE) {
        let tile = &mut canvas.tiles[index(p, SIZE.0)];
        if rng.below(10) == 0 && tile.terrain.is_some_and(|t| t.id == "t_rock_floor") {
            tile.terrain = Some(
                data.terrain("t_moss_underground")
                    .context("missing cave moss")?,
            );
            if rng.below(15) == 0 {
                tile.furniture = data.furniture("f_cave_mushrooms");
            }
        }
    }
    let mut drawn = finish(data, canvas, out, rng)?;
    if let Some(position) =
        vent.filter(|&p| drawn.map.at(p).is_some_and(|c| c.terrain.id == "t_rock"))
    {
        drawn.map.initial_fields.push(FieldPlacement {
            position,
            kind: FieldKind::GasVent,
            intensity: 2,
            age: 0,
        });
    }
    Ok(drawn)
}

/// Try a clear six-square landing, then clear the least obstructed one.
/// Never remove the other incline on a floor with two vertical exits.
fn center_slope(canvas: &mut Canvas, rng: &mut Random, id: &str) -> Result<()> {
    let mut candidates = Vec::new();
    for y in 6..=13 {
        for x in 6..=13 {
            let mut blocked = 0;
            let mut other_slope = false;
            for offset in points((6, 6)) {
                let p = Point {
                    x: x + offset.x,
                    y: y + offset.y,
                };
                let tile = canvas.tiles[index(p, SIZE.0)];
                match tile.terrain.map(|t| t.id.as_str()) {
                    Some("t_slope_down" | "t_slope_up") => other_slope = true,
                    Some("t_rock_floor") if tile.furniture.is_none() => {}
                    _ => blocked += 1,
                }
            }
            if !other_slope {
                candidates.push((blocked, Point { x, y }));
            }
        }
    }
    let best = candidates
        .iter()
        .map(|&(score, _)| score)
        .min()
        .context("no mine landing")?;
    candidates.retain(|&(score, _)| score == best);
    let (_, origin) = candidates[rng.below(candidates.len() as u64) as usize];
    for offset in points((6, 6)) {
        let p = Point {
            x: origin.x + offset.x,
            y: origin.y + offset.y,
        };
        let slope = (1..=2).contains(&offset.x) && (1..=2).contains(&offset.y);
        paint(canvas, p, if slope { id } else { "t_rock_floor" })?;
    }
    Ok(())
}

fn mine_hazard(
    canvas: &mut Canvas,
    out: &mut SpawnRolls,
    rng: &mut Random,
) -> Result<Option<Point>> {
    let data = canvas.catalog;
    let center = |rng: &mut Random| Point {
        x: 9 + rng.below(6) as u16,
        y: 9 + rng.below(6) as u16,
    };
    match rng.below(5) {
        1 => {
            let at = center(rng);
            paint(canvas, at, "t_rock")?;
            return Ok(Some(at));
        }
        2 => {
            let start = Point {
                x: 6 + rng.below(7) as u16,
                y: 6 + rng.below(7) as u16,
            };
            let end = Point {
                x: 13 + rng.below(5) as u16,
                y: 13 + rng.below(5) as u16,
            };
            for _ in 0..2 + rng.below(3) {
                let mut jitter = |p: Point| Point {
                    x: p.x - 1 + rng.below(3) as u16,
                    y: p.y - 1 + rng.below(3) as u16,
                };
                let a = jitter(start);
                for p in std::iter::once(a).chain(a.line_to(jitter(end))) {
                    paint(canvas, p, "t_lava")?;
                }
            }
            for y in start.y..=end.y {
                for x in start.x..=end.x {
                    let p = Point { x, y };
                    if canvas.tiles[index(p, SIZE.0)]
                        .terrain
                        .is_some_and(|t| t.id == "t_rock_floor")
                        && rng.below(10) == 0
                    {
                        out.spawns
                            .push(Spawn::new(SpawnKind::Item, "chunk_sulfur", p, 1));
                    }
                }
            }
        }
        3 => {
            let at = center(rng);
            for x in at.x - 3..at.x + 3 {
                for y in at.y - 3..at.y + 3 {
                    if rng.below(4) != 0 {
                        canvas.tiles[index(Point { x, y }, SIZE.0)].furniture =
                            data.furniture("f_wreckage");
                    }
                }
            }
        }
        4 => {
            let loot: ItemPlacement = serde_json::from_value(
                json!({"item":"mon_zombie_miner_death_drops","chance":100}),
            )?;
            let floors: Vec<_> = points(SIZE)
                .filter(|&p| {
                    canvas.tiles[index(p, SIZE.0)]
                        .terrain
                        .is_some_and(|t| t.id == "t_rock_floor")
                })
                .collect();
            for _ in 0..4 + rng.below(5) {
                let at = floors[rng.below(floors.len() as u64) as usize];
                out.spawns
                    .push(Spawn::new(SpawnKind::Item, "corpse", at, 1));
                loot.roll(Some(at), data, rng, out)?;
            }
        }
        _ => {}
    }
    Ok(None)
}
