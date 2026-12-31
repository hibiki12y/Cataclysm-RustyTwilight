//! BN `mapgen_constructor::draw_temple` (`6643f8feb1:src/mapgen/mapgen.cpp:4884-5133`):
//! surface grate and pedestal, four deterministic underground puzzle rooms, and
//! the bottom rock chamber.

use super::paint;
use crate::mapgen::{monster_placement::MonsterPlacement, spawn::SpawnRolls, GeneratedMap};
use crate::{
    map::{FieldPlacement, TrapPlacement},
    overmap::SECTOR_SIZE,
    random::Random,
    Catalog, Cell, FieldKind, Map, Neighbors, Point,
};
use anyhow::{Context, Result};
use serde_json::json;

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
const SEEX: u16 = SECTOR_SIZE / 2;
const SEEY: u16 = SECTOR_SIZE / 2;
const LAST: u16 = SECTOR_SIZE - 1;

fn idx(x: u16, y: u16) -> usize {
    paint::index(Point { x, y }, SIZE.0)
}

fn fill_rect<'a>(
    cells: &mut [Cell<'a>],
    data: &'a Catalog,
    (x0, y0): (u16, u16),
    (x1, y1): (u16, u16),
    id: &str,
) -> Result<()> {
    let ter = data.terrain(id).with_context(|| format!("unknown {id}"))?;
    for y in y0..=y1 {
        for x in x0..=x1 {
            cells[idx(x, y)] = Cell {
                terrain: ter,
                furniture: None,
            };
        }
    }
    Ok(())
}

fn set_ter<'a>(cells: &mut [Cell<'a>], data: &'a Catalog, x: u16, y: u16, id: &str) -> Result<()> {
    fill_rect(cells, data, (x, y), (x, y), id)
}

fn between(rng: &mut Random, lo: u16, hi: u16) -> u16 {
    lo + rng.below(u64::from(hi - lo) + 1) as u16
}

fn toggle_color<'a>(
    cells: &mut [Cell<'a>],
    data: &'a Catalog,
    x: u16,
    y: u16,
    a: (&str, &str),
    b: (&str, &str),
) -> Result<()> {
    let cur = cells[idx(x, y)].terrain.id.as_str();
    let next = if cur == a.0 {
        Some(a.1)
    } else if cur == a.1 {
        Some(a.0)
    } else if cur == b.0 {
        Some(b.1)
    } else if cur == b.1 {
        Some(b.0)
    } else {
        None
    };
    if let Some(id) = next {
        set_ter(cells, data, x, y, id)?;
    }
    Ok(())
}

pub(crate) fn draw<'a>(
    data: &'a Catalog,
    id: &str,
    around: &Neighbors,
    (seed, z): (u64, i32),
) -> Result<GeneratedMap<'a>> {
    let mut rng = Random(seed ^ 0x7465_6d70_6c65_3031);
    let dirt = data.terrain("t_dirt").context("missing t_dirt")?;
    let mut cells = vec![
        Cell {
            terrain: dirt,
            furniture: None,
        };
        usize::from(SIZE.0) * usize::from(SIZE.1)
    ];
    let mut fields = Vec::new();
    let mut traps = Vec::new();
    let mut rolls = SpawnRolls::default();

    if id == "temple_finale" {
        fill_rect(&mut cells, data, (0, 0), (LAST, LAST), "t_rock")?;
        fill_rect(
            &mut cells,
            data,
            (SEEX - 1, 1),
            (SEEX + 2, 4),
            "t_rock_floor",
        )?;
        fill_rect(
            &mut cells,
            data,
            (SEEX, 5),
            (SEEX + 1, LAST),
            "t_rock_floor",
        )?;
        fill_rect(
            &mut cells,
            data,
            (SEEX, LAST),
            (SEEX + 1, LAST),
            "t_stairs_up",
        )?;
        // BN spawns two natural artifacts in (SEEX..=SEEX+1, 2..=3); CRT has
        // no artifact generator yet (see `mapgen/extras/nature.rs:728`).
        let map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
        return Ok(GeneratedMap {
            map,
            spawns: Vec::new(),
        });
    }

    if z == 0 {
        fill_rect(
            &mut cells,
            data,
            (SEEX - 1, SEEY - 1),
            (SEEX, SEEY),
            "t_grate",
        )?;
        set_ter(&mut cells, data, SEEX + 1, SEEY + 1, "t_pedestal_temple")?;
        let map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
        return Ok(GeneratedMap {
            map,
            spawns: Vec::new(),
        });
    }

    fill_rect(&mut cells, data, (0, 0), (LAST, LAST), "t_rock_floor")?;
    // Shift by the low bits of seed while stepping monotonically with `z` so
    // consecutive underground floors never repeat the same puzzle type.
    let room = 1 + ((seed as i64 & 3) + i64::from(z) + 4).unsigned_abs() % 4;
    match room {
        1 => {
            // Flame bursts down the central corridor.
            fill_rect(&mut cells, data, (0, 0), (SEEX - 1, LAST), "t_rock")?;
            fill_rect(&mut cells, data, (SEEX + 2, 0), (LAST, LAST), "t_rock")?;
            for y in 2..(LAST - 3) {
                for x in [SEEX, SEEX + 1] {
                    fields.push(FieldPlacement {
                        position: Point { x, y },
                        kind: FieldKind::FireVent,
                        intensity: between(&mut rng, 1, 3) as u8,
                        age: 0,
                    });
                }
            }
        }
        2 => {
            // Spreading water trap room with corner pools and sewer inhabitants.
            fill_rect(&mut cells, data, (4, 4), (5, 5), "t_water_dp")?;
            fill_rect(&mut cells, data, (LAST - 4, 4), (LAST - 3, 6), "t_water_dp")?;
            fill_rect(&mut cells, data, (4, LAST - 4), (6, LAST - 3), "t_water_dp")?;
            fill_rect(
                &mut cells,
                data,
                (LAST - 4, LAST - 4),
                (LAST - 3, LAST - 3),
                "t_water_dp",
            )?;
            fill_rect(&mut cells, data, (0, LAST - 1), (SEEX - 1, LAST), "t_rock")?;
            fill_rect(
                &mut cells,
                data,
                (SEEX + 2, LAST - 1),
                (LAST, LAST),
                "t_rock",
            )?;
            fill_rect(&mut cells, data, (SEEX, 1), (SEEX + 1, 1), "t_grate")?;
            let flood_id = &data
                .trap("tr_temple_flood")
                .context("missing tr_temple_flood")?
                .id;
            for x in [SEEX, SEEX + 1] {
                traps.push(TrapPlacement {
                    position: Point { x, y: LAST - 1 },
                    id: flood_id,
                });
            }
            for y in 2..(LAST - 1) {
                for x in 2..(LAST - 1) {
                    if cells[idx(x, y)].terrain.id == "t_rock_floor" && rng.below(4) == 0 {
                        traps.push(TrapPlacement {
                            position: Point { x, y },
                            id: flood_id,
                        });
                    }
                }
            }
            let probe = Map::from_cells(data, SIZE.0, SIZE.1, cells.clone());
            for (x, y) in [(4u16, 4u16), (1u16, LAST - 4)] {
                let rule: MonsterPlacement = serde_json::from_value(json!({
                    "monster": "GROUP_SEWER", "density": 1.0, "x": x, "y": y
                }))?;
                rule.roll(None, &probe, &mut rng, &mut rolls)?;
            }
        }
        3 => {
            // Flipping walls puzzle: start clear and apply reversible switches.
            fill_rect(&mut cells, data, (0, 0), (SEEX - 1, 0), "t_rock")?;
            fill_rect(&mut cells, data, (SEEX + 2, 0), (LAST, 0), "t_rock")?;
            fill_rect(&mut cells, data, (SEEX - 1, 1), (SEEX - 1, 6), "t_rock")?;
            fill_rect(&mut cells, data, (SEEX + 2, 1), (SEEX + 2, 6), "t_bars")?;
            set_ter(&mut cells, data, 14, 1, "t_switch_rg")?;
            set_ter(&mut cells, data, 15, 1, "t_switch_gb")?;
            set_ter(&mut cells, data, 16, 1, "t_switch_rb")?;
            set_ter(&mut cells, data, 17, 1, "t_switch_even")?;
            for (y, id) in [
                (1, "t_floor_red"),
                (2, "t_floor_green"),
                (3, "t_floor_blue"),
                (4, "t_floor_red"),
                (5, "t_floor_green"),
                (6, "t_floor_blue"),
            ] {
                fill_rect(&mut cells, data, (SEEX, y), (SEEX + 1, y), id)?;
            }
            let mut actions = vec![1u8, 2, 3, 4, between(&mut rng, 1, 3) as u8];
            while !actions.is_empty() {
                let pick = rng.below(actions.len() as u64) as usize;
                let action = actions.swap_remove(pick);
                for y in 1..7 {
                    for x in [SEEX, SEEX + 1] {
                        match action {
                            1 => toggle_color(
                                &mut cells,
                                data,
                                x,
                                y,
                                ("t_floor_red", "t_rock_red"),
                                ("t_floor_green", "t_rock_green"),
                            )?,
                            2 => toggle_color(
                                &mut cells,
                                data,
                                x,
                                y,
                                ("t_floor_blue", "t_rock_blue"),
                                ("t_floor_green", "t_rock_green"),
                            )?,
                            3 => toggle_color(
                                &mut cells,
                                data,
                                x,
                                y,
                                ("t_floor_blue", "t_rock_blue"),
                                ("t_floor_red", "t_rock_red"),
                            )?,
                            _ if y % 2 == 0 => {
                                toggle_color(
                                    &mut cells,
                                    data,
                                    x,
                                    y,
                                    ("t_floor_green", "t_rock_green"),
                                    ("t_floor_blue", "t_rock_blue"),
                                )?;
                                toggle_color(
                                    &mut cells,
                                    data,
                                    x,
                                    y,
                                    ("t_floor_red", "t_rock_red"),
                                    ("t_floor_red", "t_rock_red"),
                                )?;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        _ => {
            // Toggling walls maze with a solvable color-flipped path.
            fill_rect(&mut cells, data, (0, 0), (SEEX - 1, 1), "t_rock")?;
            fill_rect(&mut cells, data, (0, LAST - 1), (SEEX - 1, LAST), "t_rock")?;
            fill_rect(&mut cells, data, (0, 2), (SEEX - 4, LAST - 2), "t_rock")?;
            fill_rect(&mut cells, data, (SEEX + 2, 0), (LAST, 1), "t_rock")?;
            fill_rect(
                &mut cells,
                data,
                (SEEX + 2, LAST - 1),
                (LAST, LAST),
                "t_rock",
            )?;
            fill_rect(&mut cells, data, (SEEX + 5, 2), (LAST, LAST - 2), "t_rock")?;
            let floors = ["t_floor_red", "t_floor_green", "t_floor_blue"];
            let mixed = [
                "t_rock_red",
                "t_rock_green",
                "t_rock_blue",
                "t_floor_red",
                "t_floor_green",
                "t_floor_blue",
            ];
            let (mut x, mut y) = (between(&mut rng, SEEX - 1, SEEX + 2), 2u16);
            let mut path = Vec::new();
            while !(SEEX..=SEEX + 1).contains(&x) || y < LAST - 1 {
                path.push((x, y));
                set_ter(&mut cells, data, x, y, floors[rng.below(3) as usize])?;
                if y == LAST - 1 {
                    if x < SEEX {
                        x += 1;
                    } else if x > SEEX + 1 {
                        x -= 1;
                    }
                } else {
                    let mut next = Vec::new();
                    for nx in x.saturating_sub(1)..=(x + 1).min(LAST) {
                        for ny in y..=(y + 1).min(LAST - 1) {
                            if cells[idx(nx, ny)].terrain.id == "t_rock_floor" {
                                next.push((nx, ny));
                            }
                        }
                    }
                    if next.is_empty() {
                        break;
                    }
                    let (nx, ny) = next[rng.below(next.len() as u64) as usize];
                    x = nx;
                    y = ny;
                }
            }
            let (mut red, mut green, mut blue) = (false, false, false);
            for &(px, py) in path.iter().rev() {
                match cells[idx(px, py)].terrain.id.as_str() {
                    "t_floor_red" => {
                        green = !green;
                        if red {
                            set_ter(&mut cells, data, px, py, "t_rock_red")?;
                        }
                    }
                    "t_floor_green" => {
                        blue = !blue;
                        if green {
                            set_ter(&mut cells, data, px, py, "t_rock_green")?;
                        }
                    }
                    "t_floor_blue" => {
                        red = !red;
                        if blue {
                            set_ter(&mut cells, data, px, py, "t_rock_blue")?;
                        }
                    }
                    _ => {}
                }
            }
            let toggle_id = &data
                .trap("tr_temple_toggle")
                .context("missing tr_temple_toggle")?
                .id;
            for py in 2..(LAST - 1) {
                for px in (SEEX - 3)..=(SEEX + 4) {
                    traps.push(TrapPlacement {
                        position: Point { x: px, y: py },
                        id: toggle_id,
                    });
                    if cells[idx(px, py)].terrain.id == "t_rock_floor" {
                        set_ter(&mut cells, data, px, py, mixed[rng.below(6) as usize])?;
                    }
                }
            }
        }
    }

    if id == "temple_stairs" {
        fill_rect(&mut cells, data, (SEEX, 0), (SEEX + 1, 0), "t_stairs_down")?;
    }
    if around.toward(8) == Some("temple_stairs") {
        fill_rect(
            &mut cells,
            data,
            (SEEX, LAST),
            (SEEX + 1, LAST),
            "t_stairs_up",
        )?;
    }

    let mut map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
    map.initial_fields = fields;
    map.initial_traps = traps;
    rolls.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
    Ok(GeneratedMap {
        map,
        spawns: rolls.spawns,
    })
}
