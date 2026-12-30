//! `draw_sewer_room` and `lab.nearby_overmap_adjustments` of lab.lua: the
//! rooms of a laboratory beside a sewer, a slime pit or an ant hill.
use super::{effects::broken, paint, Catalog, Cell, GeneratedMap, Point, Random, SECTOR_SIZE};
use crate::{
    mapgen::{open_ground, Neighbors},
    Definition,
};
use anyhow::{Context, Result};

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
const EDGE: u16 = SECTOR_SIZE - 1;
const CENTER: u16 = SECTOR_SIZE / 2;

/// The overmap terrain type `sewer`. A pumping station is another type.
fn sewer(id: &str) -> bool {
    id.strip_prefix("sewer")
        .is_some_and(|shape| !shape.starts_with("_sub_station"))
}

/// The type `slimepit`. The script also asks for names that contain it, but
/// draws nothing beside a `slimepit_down`.
fn slime_pit(id: &str) -> bool {
    id.strip_prefix("slimepit")
        .is_some_and(|side| matches!(side, "" | "_north" | "_east" | "_south" | "_west"))
}

fn sides(around: &Neighbors, wanted: impl Fn(&str) -> bool) -> [bool; 4] {
    [0, 1, 2, 3].map(|side| around.toward(side).is_some_and(&wanted))
}

fn terrain<'a>(data: &'a Catalog, id: &str) -> Result<&'a Definition> {
    data.terrain(id).context("missing terrain of a laboratory")
}

/// The room that replaces the usual one where a sewer lies beside it. A
/// passage crosses it, and nothing closes the south edge.
pub(super) fn sewer_room<'a>(
    data: &'a Catalog,
    around: &Neighbors,
) -> Result<Option<GeneratedMap<'a>>> {
    let [north, east, south, west] = sides(around, sewer);
    if !(north || east || south || west) {
        return Ok(None);
    }
    let [floor, sewage, bars, door, wall] = [
        "t_thconc_floor",
        "t_sewage",
        "t_bars",
        "t_door_metal_c",
        "t_concrete_wall",
    ]
    .map(|id| terrain(data, id));
    let (floor, sewage, bars, door, wall) = (floor?, sewage?, bars?, door?, wall?);
    let mut drawn = open_ground(data)?;
    for p in paint::points(SIZE) {
        let wet = |n: u16| (CENTER - 2..CENTER + 2).contains(&n);
        let flows = (east || west) && wet(p.y) || (north || south) && wet(p.x);
        let gate = |n: u16| matches!(n, 11 | 12);
        let side = p.x == 0 || p.x == EDGE;
        let terrain = match (side || p.y == 0, flows) {
            (false, false) => floor,
            (false, true) => sewage,
            (true, true) => bars,
            (true, false) if side && gate(p.y) || p.y == 0 && gate(p.x) => door,
            (true, false) => wall,
        };
        let cell = Cell {
            terrain,
            furniture: None,
        };
        drawn.map.rebuild_tile(p, cell);
    }
    Ok(Some(drawn))
}

/// Slime and ants come into the finished room. Stairs stay, because CRT has
/// no way to a floor whose stairs are gone.
pub(super) fn apply(drawn: &mut GeneratedMap<'_>, around: &Neighbors, seed: u64) -> Result<()> {
    let mut rng = Random(seed ^ 0x6c61_625f_6265_7369);
    slime(drawn, sides(around, slime_pit), &mut rng)?;
    if sides(around, |id| id.contains("ants")).contains(&true) {
        ants(drawn, &mut rng)?;
    }
    Ok(())
}

fn stairs(cell: Cell<'_>) -> bool {
    ["GOES_DOWN", "GOES_UP"]
        .iter()
        .any(|&flag| cell.terrain.flags.contains(flag))
}

/// The script takes the pit in the west for the east half of the room and the
/// other way round. BN shows it so, and so do we.
fn slime(drawn: &mut GeneratedMap<'_>, pits: [bool; 4], rng: &mut Random) -> Result<()> {
    let data = drawn.map.catalog();
    let slime = terrain(data, "t_slime")?;
    let rubble = data.furniture("f_rubble_rock").context("missing rubble")?;
    let [north, east, south, west] = pits;
    let covered = |p: Point| {
        north && p.y < CENTER
            || south && p.y > CENTER
            || west && p.x > CENTER
            || east && p.x < CENTER
    };
    for p in paint::points(SIZE).filter(|&p| covered(p)) {
        let old = drawn.map.at(p).context("incomplete laboratory")?;
        let furniture = if rng.below(5) == 0 {
            Some(rubble)
        } else if rng.below(5) != 0 {
            old.furniture
        } else {
            continue;
        };
        if !stairs(old) {
            let cell = Cell {
                terrain: slime,
                furniture,
            };
            drawn.map.rebuild_tile(p, cell);
        }
    }
    Ok(())
}

/// The ants dig through walls and doors in a diamond that leaves the corners.
fn ants(drawn: &mut GeneratedMap<'_>, rng: &mut Random) -> Result<()> {
    let data = drawn.map.catalog();
    let floor = terrain(data, "t_rock_floor")?;
    let dug = |p: Point| (11..36).contains(&(p.x + p.y)) && p.x.abs_diff(p.y) < 13;
    for p in paint::points(SIZE).filter(|&p| dug(p)) {
        let old = drawn.map.at(p).context("incomplete laboratory")?;
        let flags = &old.terrain.flags;
        let new = if flags.contains("DOOR") || flags.contains("WALL") {
            let edge = p.x == 0 || p.y == 0 || p.x == EDGE;
            let middle = [p.x, p.y].iter().any(|n| matches!(n, 11 | 12));
            (edge || rng.below(4) == 0 || rng.below(3) != 2 && middle)
                .then(|| broken(data, old, floor))
        } else {
            (rng.below(20) == 0 && !stairs(old)).then(|| Cell {
                terrain: floor,
                // BN `destroy` only strikes what closes the square.
                furniture: old.furniture.filter(|_| old.move_cost().is_some()),
            })
        };
        if let Some(cell) = new {
            drawn.map.rebuild_tile(p, cell);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, mapgen::LabRules};

    const SEEDS: [u64; 4] = [42, 104, 161, 297];

    fn room(around: &Neighbors, seed: u64, rules: LabRules) -> GeneratedMap<'static> {
        let (data, maps) = checkout();
        maps.scenario_tile(data, "lab", around, (seed, -2), rules)
            .unwrap()
    }

    fn id(drawn: &GeneratedMap<'_>, x: u16, y: u16) -> String {
        drawn.map.at(Point { x, y }).unwrap().terrain.id.clone()
    }

    fn inside() -> Neighbors {
        Neighbors::default()
            .with("north", "lab")
            .with("south", "lab")
    }

    /// What: a laboratory room beside a sewer is a hall with a sewage passage,
    /// and it still has the stairs of the floor above. Why: BN draws it instead
    /// of the usual room, but its hall has no stairs, which would cut a floor
    /// off here. How: draw one with a sewer in the east and look at its squares.
    #[test]
    fn a_sewer_runs_through_the_room_beside_it() {
        let around = inside()
            .with("east", "sewer_ew")
            .with("above", "lab_stairs");
        for seed in SEEDS {
            let drawn = room(&around, seed, LabRules::Whole);
            assert!(!paint::points(SIZE).any(|p| id(&drawn, p.x, p.y) == "t_bars" && p.x == 0));
            let drawn = room(&around, seed, LabRules::Beside);
            for y in 10..14 {
                assert_eq!([0, 23].map(|x| id(&drawn, x, y)), ["t_bars"; 2]);
                assert!((1..23).all(|x| id(&drawn, x, y) != "t_thconc_floor"));
            }
            assert_eq!(id(&drawn, 5, 0), "t_concrete_wall");
            let up = paint::points(SIZE).filter(|&p| id(&drawn, p.x, p.y) == "t_stairs_up");
            assert_eq!(up.count(), 1, "seed {seed}");
        }
        // A pumping station is another terrain type.
        let around = inside().with("east", "sewer_sub_station_north");
        assert_ne!(id(&room(&around, 42, LabRules::Beside), 0, 10), "t_bars");
    }

    /// What: slime covers the half of a room that BN chooses for a slime pit.
    /// Why: the script takes the west pit for the east half, and only the type
    /// `slimepit` counts. How: compare the squares with those of the same room
    /// without a pit.
    #[test]
    fn slime_covers_half_of_the_room() {
        for (side, covered) in [
            ("north", (|p| p.y < CENTER) as fn(Point) -> bool),
            ("south", |p| p.y > CENTER),
            ("west", |p| p.x > CENTER),
            ("east", |p| p.x < CENTER),
        ] {
            let around =
                Neighbors::default().with(if side == "north" { "south" } else { "north" }, "lab");
            let drawn = room(&around.clone().with(side, "slimepit"), 42, LabRules::Beside);
            let slimy = |p: &Point| id(&drawn, p.x, p.y) == "t_slime";
            let (here, there): (Vec<_>, Vec<_>) = paint::points(SIZE).partition(|&p| covered(p));
            let share = here.iter().filter(|p| slimy(p)).count() * 100 / here.len();
            assert!((75..95).contains(&share), "{side} {share}");
            assert!(!there.iter().any(slimy), "{side}");
            let drawn = room(&around.with(side, "slimepit_down"), 42, LabRules::Beside);
            assert!(!paint::points(SIZE).any(|p| id(&drawn, p.x, p.y) == "t_slime"));
        }
    }

    /// What: ants open the walls of a room toward their tunnels, but leave its
    /// corners and its stairs. Why: the tunnels of an ant hill under a
    /// laboratory start at such a room. How: draw a room with one tunnel in the
    /// east and look at the walls on the edge of the diamond that they dig.
    #[test]
    fn ants_open_the_walls_of_the_room() {
        let around = Neighbors::default()
            .with("north", "lab")
            .with("above", "lab_stairs");
        for seed in SEEDS {
            let whole = room(&around, seed, LabRules::Beside);
            assert_eq!(id(&whole, 23, 5), "t_concrete_wall");
            let dug = room(
                &around.clone().with("east", "ants_ew"),
                seed,
                LabRules::Beside,
            );
            for y in 11..13 {
                let cell = dug.map.at(Point { x: 23, y }).unwrap();
                assert!(
                    cell.move_cost().is_some(),
                    "seed {seed}: {}",
                    cell.terrain.id
                );
            }
            assert_eq!(id(&dug, 23, 23), "t_concrete_wall");
            let up = paint::points(SIZE).filter(|&p| id(&dug, p.x, p.y) == "t_stairs_up");
            assert_eq!(up.count(), 1, "seed {seed}");
        }
    }
}
