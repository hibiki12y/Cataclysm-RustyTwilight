//! One lab.lua room in a real terrain column. The neighboring rooms control
//! the open walls and the terrain immediately above supplies the up stairs.
use super::{
    beside, effects, entry, floors, nested, paint, Catalog, Cell, GeneratedMap, MapLibrary, Point,
    Random, SECTOR_SIZE,
};
use crate::mapgen::{LabRules, Neighbors};
use anyhow::{Context, Result};

pub(crate) fn scenario_lab<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    id: &str,
    around: &Neighbors,
    (seed, z): (u64, i32),
    rules: LabRules,
) -> Result<Option<GeneratedMap<'a>>> {
    let room = id.strip_prefix("ice_").unwrap_or(id);
    let tower = rules >= LabRules::CodexMapgenW2B1
        && matches!(
            room,
            "tower_lab" | "tower_lab_filler" | "tower_lab_stairs" | "tower_lab_finale"
        );
    if !tower
        && !matches!(
            room,
            "lab"
                | "lab_core"
                | "lab_filler"
                | "lab_stairs"
                | "lab_finale"
                | "central_lab_core"
                | "central_lab_stairs"
        )
    {
        return Ok(None);
    }
    if z == 0 && room == "lab_stairs" {
        let mut drawn = entry(data, maps, seed)?;
        if let Some(dir) =
            (0..4).find(|&n| around.toward(n).is_some_and(|s| s.starts_with("road_")))
        {
            nested::rotate_section(&mut drawn, dir as u16)?;
        }
        return Ok(Some(drawn));
    }
    let sewer = if rules >= LabRules::Beside {
        beside::sewer_room(data, around)?
    } else {
        None
    };
    let mut drawn = if let Some(mut drawn) = sewer {
        // The script has no stairs here. CRT needs them to change the floor.
        let mut rng = Random(seed ^ STAIRS);
        if let Some(stair) = stair_of(room, around) {
            // Bars can close each side that a laboratory lies on.
            let spot = stair_spot(&drawn, lab_sides(around), &mut rng)
                .or_else(|| stair_spot(&drawn, [false; 4], &mut rng));
            place_stair(&mut drawn, stair, spot.context("no floor beside a sewer")?)?;
        }
        drawn
    } else {
        // A nested template can fail to draw or leave no eligible stair square.
        // Keep the first successful room and its real neighbors on every retry.
        let mut rolls = Random(seed ^ 0x6c61_625f_726f_6c6c);
        let mut result = underground_room(data, maps, id, around, seed, rules);
        for _ in 1..8 {
            if result.is_ok() {
                break;
            }
            result = underground_room(data, maps, id, around, rolls.next(), rules);
        }
        result?
    };
    if rules >= LabRules::Beside {
        beside::apply(&mut drawn, around, seed)?;
    }
    if rules >= LabRules::Whole {
        effects::apply(&mut drawn, id, seed)?;
    }
    Ok(Some(drawn))
}

const STAIRS: u64 = 0x6c61_625f_7374_6169;

fn lab_sides(around: &Neighbors) -> [bool; 4] {
    [0, 1, 2, 3].map(|n| around.toward(n).is_some_and(|s| s.contains("lab")))
}

fn stair_of(room: &str, around: &Neighbors) -> Option<&'static str> {
    if around.toward(8).is_some_and(|s| s.contains("stairs")) {
        Some("t_stairs_up")
    } else {
        room.ends_with("lab_stairs").then_some("t_stairs_down")
    }
}

/// A free square of the floor that a corridor leads to.
fn stair_spot(drawn: &GeneratedMap<'_>, sides: [bool; 4], rng: &mut Random) -> Option<Point> {
    let spots: Vec<_> = paint::points((SECTOR_SIZE, SECTOR_SIZE))
        .filter(|&p| {
            drawn.map.at(p).is_some_and(|cell| {
                let name = cell.terrain.id.as_str();
                name.contains("floor")
                    && !matches!(name, "t_strconc_floor" | "t_floor_blue")
                    && cell.furniture.is_none()
                    && cell.move_cost().is_some()
                    && !drawn.map.initial_traps.iter().any(|t| t.position == p)
            })
        })
        .collect();
    let first = rng.below(spots.len().max(1) as u64) as usize;
    let mut spots = spots[first..].iter().chain(&spots[..first]).copied();
    spots.find(|&p| reaches_corridor(&drawn.map, p, sides))
}

fn place_stair(drawn: &mut GeneratedMap<'_>, stair: &str, at: Point) -> Result<()> {
    let data = drawn.map.catalog();
    let cell = Cell {
        terrain: data.terrain(stair).context("missing lab stairs")?,
        furniture: None,
    };
    drawn.map.rebuild_tile(at, cell);
    Ok(())
}

fn underground_room<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    id: &str,
    around: &Neighbors,
    seed: u64,
    rules: LabRules,
) -> Result<GeneratedMap<'a>> {
    let room = id.strip_prefix("ice_").unwrap_or(id);
    let sides = lab_sides(around);
    let ice = id.starts_with("ice_");
    let mut rng = Random(seed ^ STAIRS);
    let single = sides.iter().filter(|&&open| open).count() == 1;
    let template = match room {
        "lab_finale" | "tower_lab_finale" if ice => "lab_finale_1level_ice",
        "lab_finale" | "tower_lab_finale" => "lab_finale_1level",
        _ if single && ice && rng.below(4) == 0 => "lab_1side_ice",
        _ if single => "lab_1side",
        "lab_filler" | "tower_lab_filler" => "lab_4side_filler",
        _ => "lab_4side",
    };
    let mut drawn = maps.scenario_record(
        data,
        template,
        seed,
        around,
        0,
        rules >= LabRules::HiveChunks,
        rules >= LabRules::NeighborRotation,
        rules >= LabRules::CodexMapgenFixes,
        rules >= LabRules::CodexMapgenB2,
        rules >= LabRules::CodexMapgenW2B1,
        rules >= LabRules::CodexMapgenW2B2,
    )?;
    if single && !matches!(room, "lab_finale" | "tower_lab_finale") {
        let dir = sides
            .iter()
            .position(|&open| open)
            .context("missing lab corridor")?;
        nested::rotate_section(&mut drawn, dir as u16)?;
    }
    let wall = data
        .terrain("t_concrete_wall")
        .context("missing laboratory wall")?;
    let exterior = if room.starts_with("tower_lab") {
        data.terrain("t_reinforced_glass")
            .context("missing reinforced glass")?
    } else {
        wall
    };
    let door = data
        .terrain("t_door_metal_c")
        .context("missing laboratory door")?;
    let edge = |p: Point| p.x == 23 || p.y == 23 || p.y == 0 && !sides[0] || p.x == 0 && !sides[3];
    let size = (SECTOR_SIZE, SECTOR_SIZE);
    for p in paint::points(size).filter(|&p| edge(p)) {
        let joins = sides[1] && p.x == 23 && matches!(p.y, 11 | 12)
            || sides[2] && p.y == 23 && matches!(p.x, 11 | 12);
        let outside = (p.y == 0 && !sides[0])
            || (p.x == 23 && !sides[1])
            || (p.y == 23 && !sides[2])
            || (p.x == 0 && !sides[3]);
        drawn.map.rebuild_tile(
            p,
            Cell {
                terrain: if joins {
                    door
                } else if outside {
                    exterior
                } else {
                    wall
                },
                furniture: None,
            },
        );
    }
    drawn.spawns.retain(|s| !edge(s.position));
    drawn.map.initial_traps.retain(|s| !edge(s.position));
    if let Some(stair) = stair_of(room, around) {
        let spot = stair_spot(&drawn, sides, &mut rng)
            .context("no laboratory stair square connected to a corridor")?;
        place_stair(&mut drawn, stair, spot)?;
    }
    floors::lamps(&mut drawn.map, seed, room.starts_with("central_lab"))?;
    Ok(drawn)
}

/// The shared wall belongs to the room to its north or west. Include
/// openable metal doors when checking either side of that wall.
fn reaches_corridor(map: &crate::Map<'_>, point: Point, sides: [bool; 4]) -> bool {
    if !sides.contains(&true) {
        return true;
    }
    let reaches = map.connected_to(point);
    [11, 12].into_iter().any(|i| {
        sides[0] && reaches(Point { x: i, y: 0 })
            || sides[1] && reaches(Point { x: 23, y: i })
            || sides[2] && reaches(Point { x: i, y: 23 })
            || sides[3] && reaches(Point { x: 0, y: i })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::Vertical};

    /// Real one-sided rooms rotate to match the only neighbor. The stairs
    /// linking a pair of floors must remain connected in each orientation.
    #[test]
    fn scenario_lab_stairs_connect_in_every_orientation() -> Result<()> {
        let (data, maps) = checkout();
        for (index, side) in ["north", "east", "south", "west"].into_iter().enumerate() {
            for seed in [42, 104, 161, 297] {
                for (id, dir, z) in [
                    ("lab_stairs", Vertical::Down, -1),
                    ("lab_core", Vertical::Up, -2),
                ] {
                    let mut around = Neighbors::default().with(side, "lab");
                    if dir == Vertical::Up {
                        around.set("above", "lab_stairs");
                    }
                    let tile = maps
                        .scenario_tile(data, id, &around, (seed, z), LabRules::Beside)
                        .with_context(|| format!("{id} {side} {seed}"))?;
                    let spot = paint::points((SECTOR_SIZE, SECTOR_SIZE))
                        .find(|&p| dir.available(tile.map.at(p).unwrap()))
                        .context("missing stairs")?;
                    let mut sides = [false; 4];
                    sides[index] = true;
                    assert!(reaches_corridor(&tile.map, spot, sides));
                }
            }
        }
        Ok(())
    }
}
