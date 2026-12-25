//! BN's built-in underground maps (`src/mapgen/mapgen_functions.cpp`), one
//! 24×24 section for each call. The sides are north, east, south and west.

use anyhow::{bail, Context, Result};
use serde_json::json;

use super::{loot::ItemPlacement, paint, spawn::SpawnRolls, GeneratedMap, MapLibrary};
use super::{Spawn, SpawnKind};
use crate::{
    overmap::{SiteSection, SECTOR_SIZE},
    random::Random,
    Catalog, Cell, Direction, Map, Point,
};

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
const LETTERS: [char; 4] = ['n', 'e', 's', 'w'];

const SUBWAY_FOUR_WAY: [&str; 24] = [
    "...^X^^^X^....^X^^^X^...",
    "..^DX^^DX^....^XD^^XD^..",
    ".^D^X^D^X^....^X^D^X^D^.",
    "^D^^XD^^X^^^^^^X^^DX^^D^",
    "XXXXDXXXXXXXXXXXXXXDXXXX",
    "^^^DX^^^X^^^^^^X^^^XD^^^",
    "^^D^X^^^X^^^^^^X^^^X^D^^",
    "^D^^X^^^X^^^^^^X^^^X^^D^",
    "XXXXXXXXXXXXXXXXXXXXXXXX",
    "^^^^X^^^X^^^^^^X^^^X^^^^",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "^^^^X^^^X^^^^^^X^^^X^^^^",
    "XXXXXXXXXXXXXXXXXXXXXXXX",
    "^D^^X^^^X^^^^^^X^^^X^^D^",
    "^^D^X^^^X^^^^^^X^^^X^D^^",
    "^^^DX^^^X^^^^^^X^^^XD^^^",
    "XXXXDXXXXXXXXXXXXXXDXXXX",
    "^D^^XD^^X^^^^^^X^^DX^^D^",
    ".^D^X^D^X^....^X^D^X^D^.",
    "..^DX^^DX^....^XD^^XD^..",
    "...^X^^^X^....^X^^^X^...",
];

const SUBWAY_TEE: [&str; 24] = [
    "..^D^^^D^....^D^^^D^....",
    ".^D^^^D^....^D^^^D^.....",
    "^D^^^D^....^D^^^D^......",
    "D^^^D^^^^^^D^^^D^^^^^^^^",
    "XXXDXXXXXXDXXXDXXXXXXXXX",
    "^^D^^^^^^D^^^D^^^^^^^^^^",
    "^D^^^^^^D^^^D^^^^^^^^^^^",
    "D^^^^^^D^^^D^^^^^^^^^^^^",
    "XXXXXXDXXXDXXXXXXXXXXXXX",
    "^^^^^D^^^D^^^^^^^^^^^^^^",
    "...^D^^^D^..............",
    "..^D^^^D^...............",
    ".^D^^^D^................",
    "^D^^^D^.................",
    "D^^^D^^^^^|^^|^^|^^|^^|^",
    "XXXDXXXXXXxXXxXXxXXxXXxX",
    "^^D^^^^^^^|^^|^^|^^|^^|^",
    "^D^^^^^^^^|^^|^^|^^|^^|^",
    "D^^^^^^^^^|^^|^^|^^|^^|^",
    "XXXXXXXXXXxXXxXXxXXxXXxX",
    "^^^^^^^^^^|^^|^^|^^|^^|^",
    "........................",
    "........................",
    "........................",
];

const SUBWAY_DIAG: [&str; 24] = [
    "...^D^^^D^....^D^^^D^...",
    "....^D^^^D^....^D^^^D^..",
    ".....^D^^^D^....^D^^^D^.",
    "......^D^^^D^....^D^^^D^",
    ".......^D^^^D^....^D^^^D",
    "#.......^D^^^D^....^D^^^",
    "##.......^D^^^D^....^D^^",
    "###.......^D^^^D^....^D^",
    "####.......^D^^^D^....^D",
    "#####.......^D^^^D^....^",
    "######.......^D^^^D^....",
    "#######.......^D^^^D^...",
    "########.......^D^^^D^..",
    "#########.......^D^^^D^.",
    "##########.......^D^^^D^",
    "###########.......^D^^^D",
    "############.......^D^^^",
    "#############.......^D^^",
    "##############.......^D^",
    "###############.......^D",
    "################.......^",
    "#################.......",
    "##################......",
    "###################.....",
];

const SUBWAY_STRAIGHT: [&str; 24] = [
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
];

const SUBWAY_DEAD_END: [&str; 24] = [
    "...^X^^^X^....^D^^^D^...",
    "...-x---x-...^DX^^DX^...",
    "...^X^^^X^..^D^X^D^X^...",
    "...^X^^^X^.^D^^XD^^X^...",
    "...^X^^^X^^D^^^D^^^X^...",
    "...^X^^^X^D^^^DX^^^X^...",
    "...^X^^^XD^^^D^X^^^X^...",
    "...^X^^^D^^^D^-x---x-...",
    "...^X^^DX^^D^.^X^^^X^...",
    "...^X^D^X^D^..^X^^^X^...",
    "...^XD^^XD^...-x---x-...",
    "...^D^^^D^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...-x---x-....-x---x-...",
    "...^X^^^X^....^X^^^X^...",
    "...^X^^^X^....^X^^^X^...",
    "...^S^^^S^....^S^^^S^...",
    "...^^^^^^^....^^^^^^^...",
    "#......................#",
    "##....................##",
    "########################",
];

/// A map name in the manner of BN's linear terrain ids, e.g. `sewer_ns`.
pub(crate) fn linear_id(kind: &str, sides: [bool; 4]) -> String {
    let letters: String = LETTERS
        .into_iter()
        .zip(sides)
        .filter_map(|(letter, open)| open.then_some(letter))
        .collect();
    if letters.is_empty() {
        kind.to_owned()
    } else {
        format!("{kind}_{letters}")
    }
}

fn assemble<'a>(
    data: &'a Catalog,
    id: &str,
    seed: u64,
    cells: Vec<Cell<'a>>,
    spawns: Vec<Spawn>,
    rng: &mut Random,
) -> GeneratedMap<'a> {
    let mut map = Map::from_cells(data, SIZE.0, SIZE.1, cells);
    map.resolve_region(rng);
    map.section_seed = Some(seed);
    map.section = Some(SiteSection {
        map: id.into(),
        origin: Point { x: 0, y: 0 },
        turns: 0,
    });
    GeneratedMap { map, spawns }
}

fn is_portal(cell: &Cell<'_>) -> bool {
    cell.terrain.flags.contains("GOES_UP") || cell.terrain.flags.contains("GOES_DOWN")
}

/// BN's static overmap group of a section: in `chance` percent of the
/// sections, a population of one to six from `group`. They keep away from the
/// edges and from any stairs or ladder, where the survivor arrives.
fn residents(
    data: &Catalog,
    group: &str,
    chance: u64,
    map: &[Cell<'_>],
    rng: &mut Random,
) -> Result<Vec<Spawn>> {
    if rng.below(100) >= chance {
        return Ok(Vec::new());
    }
    let population = 1 + rng.below(6);
    let mut spawns = data.groups.population(group, population, rng)?;
    let portals: Vec<Point> = paint::points(SIZE)
        .filter(|&p| is_portal(&map[paint::index(p, SIZE.0)]))
        .collect();
    let clear = SECTOR_SIZE / 6;
    let free: Vec<Point> = paint::points(SIZE)
        .filter(|&p| {
            map[paint::index(p, SIZE.0)].move_cost().is_some()
                && (clear..SECTOR_SIZE - clear).contains(&p.x)
                && (clear..SECTOR_SIZE - clear).contains(&p.y)
                && portals
                    .iter()
                    .all(|&at| at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) >= clear)
        })
        .collect();
    if free.is_empty() {
        return Ok(Vec::new());
    }
    for spawn in &mut spawns {
        spawn.position = free[rng.below(free.len() as u64) as usize];
    }
    spawns.retain(|s| data.spawn_enabled(SpawnKind::Monster, &s.id));
    Ok(spawns)
}

fn litter(
    data: &Catalog,
    group: &str,
    chance: u64,
    cells: &[Cell<'_>],
    rng: &mut Random,
) -> Result<Vec<Spawn>> {
    let last = SECTOR_SIZE - 1;
    let rule: ItemPlacement = serde_json::from_value(json!({
        "item": group, "chance": chance, "x": [0, last], "y": [0, last]
    }))?;
    let mut out = SpawnRolls::default();
    rule.roll(None, data, rng, &mut out)?;
    // BN's `ongrass = true` lets items roll into solid rock; drop unreachable tiles.
    out.spawns.retain(|s| {
        data.spawn_enabled(s.kind, &s.id)
            && cells
                .get(paint::index(s.position, SIZE.0))
                .is_some_and(|c| c.move_cost().is_some())
    });
    Ok(out.spawns)
}

fn reachable(cells: &[Cell<'_>], from: Point) -> Vec<Point> {
    let mut seen = vec![false; cells.len()];
    let mut queue = Vec::new();
    let start = paint::index(from, SIZE.0);
    if cells.get(start).is_some_and(|c| c.move_cost().is_some()) {
        seen[start] = true;
        queue.push(from);
    }
    let mut head = 0;
    while head < queue.len() {
        let at = queue[head];
        head += 1;
        for next in Direction::ALL.into_iter().filter_map(|d| at.neighbor(d)) {
            if next.x >= SIZE.0 || next.y >= SIZE.1 {
                continue;
            }
            let idx = paint::index(next, SIZE.0);
            if !seen[idx] && cells[idx].move_cost().is_some() {
                seen[idx] = true;
                queue.push(next);
            }
        }
    }
    queue
}

fn subway_shape(sides: [bool; 4]) -> (&'static [&'static str; 24], u16) {
    let [north, east, south, west] = sides;
    let count = sides.iter().filter(|&&open| open).count();
    match count {
        4 => (&SUBWAY_FOUR_WAY, 0),
        3 => {
            let rot = if !north {
                2
            } else if !east {
                3
            } else if !west {
                1
            } else {
                0
            };
            (&SUBWAY_TEE, rot)
        }
        2 => {
            if east && west {
                (&SUBWAY_STRAIGHT, 1)
            } else if east && south {
                (&SUBWAY_DIAG, 1)
            } else if south && west {
                (&SUBWAY_DIAG, 2)
            } else if west && north {
                (&SUBWAY_DIAG, 3)
            } else if north && east {
                (&SUBWAY_DIAG, 0)
            } else {
                (&SUBWAY_STRAIGHT, 0)
            }
        }
        1 => {
            let rot = if east {
                1
            } else if south {
                2
            } else if west {
                3
            } else {
                0
            };
            (&SUBWAY_DEAD_END, rot)
        }
        _ => (&SUBWAY_DEAD_END, 0),
    }
}

fn subway_terrain(ch: char) -> Result<&'static str> {
    Ok(match ch {
        '.' => "t_rock_floor",
        '#' => "t_rock",
        '^' => "t_railroad_rubble",
        '|' | '-' => "t_railroad_tie",
        'X' => "t_railroad_track",
        'x' => "t_railroad_track_on_tie",
        'D' => "t_railroad_track_d",
        'S' => "t_buffer_stop",
        other => bail!("unexpected subway map glyph {other:?}"),
    })
}

fn miner_remains(data: &Catalog, at: Point, rng: &mut Random) -> Result<Vec<Spawn>> {
    let mut spawns = Vec::new();
    let mut push_item = |id: &str| {
        if data.spawn_enabled(SpawnKind::Item, id) {
            spawns.push(Spawn::new(SpawnKind::Item, id, at, 1));
        }
    };
    if rng.below(3) != 0 {
        push_item("jackhammer");
    }
    if rng.below(3) == 0 {
        push_item("mask_dust");
    }
    if rng.below(2) == 0 {
        push_item("hat_hard");
    }
    let food_rule: ItemPlacement = serde_json::from_value(json!({
        "item": "cannedfood", "chance": 100, "x": [at.x, at.x], "y": [at.y, at.y]
    }))?;
    while rng.below(3) != 0 {
        for _ in 0..3 {
            let mut out = SpawnRolls::default();
            food_rule.roll(None, data, rng, &mut out)?;
            out.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
            spawns.extend(out.spawns);
        }
    }
    Ok(spawns)
}

impl MapLibrary {
    /// BN `mapgen_sewer`: a channel of sewage four squares wide toward every
    /// connected side, through solid rock. `manhole` puts the ladder of BN's
    /// `draw_connections` under a manhole in the middle; `station` puts stairs
    /// down to the subway floor beneath on a separate central square.
    pub(crate) fn sewer<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        manhole: bool,
        station: bool,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed ^ 0x0073_6577_6572);
        let terrain = |id: &str| data.terrain(id).with_context(|| format!("unknown {id}"));
        let (rock, sewage) = (terrain("t_rock")?, terrain("t_sewage")?);
        let half = SECTOR_SIZE / 2;
        let [north, east, south, west] = sides;
        let mut cells: Vec<Cell<'a>> = paint::points(SIZE)
            .map(|p| {
                let open = if (half - 2..=half + 1).contains(&p.y) {
                    if p.x <= half - 2 {
                        west
                    } else if p.x > half {
                        east
                    } else {
                        true
                    }
                } else if (half - 2..=half + 1).contains(&p.x) {
                    if p.y <= half - 2 {
                        north
                    } else {
                        south
                    }
                } else {
                    false
                };
                Cell {
                    terrain: if open { sewage } else { rock },
                    furniture: None,
                }
            })
            .collect();
        let mut ladder_at = None;
        if manhole {
            let at = Point {
                x: half - 2 + rng.below(4) as u16,
                y: half - 2 + rng.below(4) as u16,
            };
            cells[paint::index(at, SIZE.0)].terrain = terrain("t_ladder_up")?;
            ladder_at = Some(at);
        }
        if station {
            let mut choices = Vec::new();
            for y in half - 2..=half + 1 {
                for x in half - 2..=half + 1 {
                    let at = Point { x, y };
                    if Some(at) != ladder_at {
                        choices.push(at);
                    }
                }
            }
            let at = choices[rng.below(choices.len() as u64) as usize];
            cells[paint::index(at, SIZE.0)].terrain = terrain("t_stairs_down")?;
        }
        let ways = sides.iter().filter(|&&side| side).count() as u64;
        let mut spawns = litter(data, "sewer", 4 + ways * 6, &cells, &mut rng)?;
        // `sewer`: GROUP_SEWER, population 1 to 6, chance 30.
        spawns.extend(residents(data, "GROUP_SEWER", 30, &cells, &mut rng)?);
        let id = linear_id("sewer", sides);
        Ok(assemble(data, &id, seed, cells, spawns, &mut rng))
    }

    /// BN `mapgen_subway`: rotated track templates with underground moss and
    /// mushrooms. `stairs` adds `t_stairs_up` leading back to the sewer hub.
    pub(crate) fn subway<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        stairs: bool,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed ^ 0x7375_6277_6179);
        let terrain = |id: &str| data.terrain(id).with_context(|| format!("unknown {id}"));
        let rock = terrain("t_rock")?;
        let moss = terrain("t_moss_underground")?;
        let mushrooms = data
            .furniture("f_cave_mushrooms")
            .context("unknown f_cave_mushrooms")?;
        let (rows, rot) = subway_shape(sides);
        let mut cells = vec![
            Cell {
                terrain: rock,
                furniture: None,
            };
            usize::from(SIZE.0) * usize::from(SIZE.1)
        ];
        for (y, row) in rows.iter().enumerate() {
            let bytes = row.as_bytes();
            if bytes.len() != usize::from(SIZE.0) {
                bail!("subway row {y} has width {}", bytes.len());
            }
            for (x, &byte) in bytes.iter().enumerate() {
                let target = paint::rotate(
                    Point {
                        x: x as u16,
                        y: y as u16,
                    },
                    SIZE,
                    rot,
                );
                cells[paint::index(target, SIZE.0)] = Cell {
                    terrain: terrain(subway_terrain(byte as char)?)?,
                    furniture: None,
                };
            }
        }
        for cell in &mut cells {
            if rng.below(12) == 0 && cell.terrain.id == "t_rock_floor" {
                cell.terrain = moss;
                if rng.below(15) == 0 {
                    cell.furniture = Some(mushrooms);
                }
            }
        }
        if stairs {
            let half = SECTOR_SIZE / 2;
            let at = paint::points(SIZE)
                .filter(|&p| cells[paint::index(p, SIZE.0)].move_cost().is_some())
                .min_by_key(|&p| (p.x.abs_diff(half) + p.y.abs_diff(half), p.y, p.x))
                .context("no room for subway stairs")?;
            let cell = &mut cells[paint::index(at, SIZE.0)];
            cell.terrain = terrain("t_stairs_up")?;
            cell.furniture = None;
        }
        // `subway`: GROUP_SUBWAY, population 1 to 6, chance 30.
        let spawns = residents(data, "GROUP_SUBWAY", 30, &cells, &mut rng)?;
        let id = linear_id("subway", sides);
        Ok(assemble(data, &id, seed, cells, spawns, &mut rng))
    }

    /// BN `mapgen_cavern`: rough stone walls, random pillars, wide edge
    /// corridors toward connected neighbors, cavern litter and miner remains.
    /// `up` and `down` place distinct rock slopes linking the floor stack.
    pub(crate) fn cavern<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        up: bool,
        down: bool,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed ^ 0x6361_7665_726e);
        let terrain = |id: &str| data.terrain(id).with_context(|| format!("unknown {id}"));
        let (rock, floor) = (terrain("t_rock")?, terrain("t_rock_floor")?);
        let last = SECTOR_SIZE - 1;
        let half = SECTOR_SIZE / 2;
        let [north, east, south, west] = sides;
        let n_fac = if north { 0 } else { 3 };
        let e_fac = last - if east { 0 } else { 3 };
        let s_fac = last - if south { 0 } else { 3 };
        let w_fac = if west { 0 } else { 3 };
        let mut cells: Vec<Cell<'a>> = paint::points(SIZE)
            .map(|p| {
                let border = p.y < n_fac || p.y > s_fac || p.x < w_fac || p.x > e_fac;
                let solid = border
                    && (rng.below(3) != 0 || p.y == 0 || p.y == last || p.x == 0 || p.x == last);
                Cell {
                    terrain: if solid { rock } else { floor },
                    furniture: None,
                }
            })
            .collect();
        let pillars = rng.below(3) * rng.below(4) + rng.below(2);
        for _ in 0..pillars {
            let cx = 5 + rng.below(u64::from(SECTOR_SIZE - 10)) as u16;
            let cy = 5 + rng.below(u64::from(SECTOR_SIZE - 10)) as u16;
            for y in cy - 1..=cy + 1 {
                for x in cx - 1..=cx + 1 {
                    cells[paint::index(Point { x, y }, SIZE.0)].terrain = rock;
                }
            }
        }
        // Keep a central landing clear before carving connected edge passages.
        for y in half - 1..=half + 1 {
            for x in half - 1..=half + 1 {
                cells[paint::index(Point { x, y }, SIZE.0)].terrain = floor;
            }
        }
        let mut carve = |x0: u16, x1: u16, y0: u16, y1: u16| {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells[paint::index(Point { x, y }, SIZE.0)].terrain = floor;
                }
            }
        };
        if north {
            carve(half - 2, half + 3, 0, half);
        }
        if east {
            carve(half, last, half - 2, half + 3);
        }
        if south {
            carve(half - 2, half + 3, half, last);
        }
        if west {
            carve(0, half, half - 2, half + 3);
        }
        if up {
            let at = Point {
                x: half - 1,
                y: half - 1,
            };
            cells[paint::index(at, SIZE.0)].terrain = terrain("t_slope_up")?;
        }
        if down {
            let at = Point {
                x: half + 1,
                y: half + 1,
            };
            cells[paint::index(at, SIZE.0)].terrain = terrain("t_slope_down")?;
        }
        let main = reachable(&cells, Point { x: half, y: half });
        let mut spawns = litter(data, "cavern", 60, &cells, &mut rng)?;
        if rng.below(6) == 0 && !main.is_empty() {
            let open_for_miner: Vec<Point> = main
                .into_iter()
                .filter(|&p| !is_portal(&cells[paint::index(p, SIZE.0)]))
                .collect();
            if !open_for_miner.is_empty() {
                let at = open_for_miner[rng.below(open_for_miner.len() as u64) as usize];
                spawns.extend(miner_remains(data, at, &mut rng)?);
            }
        }
        spawns.extend(residents(data, "GROUP_CAVE", 30, &cells, &mut rng)?);
        let id = linear_id("cavern", sides);
        Ok(assemble(data, &id, seed, cells, spawns, &mut rng))
    }
}
