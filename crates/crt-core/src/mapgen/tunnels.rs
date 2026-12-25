//! BN's built-in underground maps (`src/mapgen/mapgen_functions.cpp`), one
//! 24×24 section for each call. The sides are north, east, south and west.

use anyhow::{Context, Result};
use serde_json::json;

use super::{loot::ItemPlacement, paint, spawn::SpawnRolls, GeneratedMap, MapLibrary};
use super::{Spawn, SpawnKind};
use crate::{
    overmap::{SiteSection, SECTOR_SIZE},
    random::Random,
    Catalog, Cell, Map, Point,
};

const SIZE: (u16, u16) = (SECTOR_SIZE, SECTOR_SIZE);
const LETTERS: [char; 4] = ['n', 'e', 's', 'w'];

/// A map name in the manner of BN's linear terrain ids, e.g. `sewer_ns`.
pub(crate) fn linear_id(kind: &str, sides: [bool; 4]) -> String {
    let letters: String = LETTERS
        .into_iter()
        .zip(sides)
        .filter_map(|(letter, open)| open.then_some(letter))
        .collect();
    format!("{kind}_{letters}")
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

/// BN's static overmap group of a section: in `chance` percent of the
/// sections, a population of one to six from `group`. They keep away from the
/// edges and from the ladder, where the survivor arrives.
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
    let ladder = paint::points(SIZE).find(|&p| {
        map[paint::index(p, SIZE.0)]
            .terrain
            .flags
            .contains("GOES_UP")
    });
    let clear = SECTOR_SIZE / 6;
    let free: Vec<Point> = paint::points(SIZE)
        .filter(|&p| {
            map[paint::index(p, SIZE.0)].move_cost().is_some()
                && (clear..SECTOR_SIZE - clear).contains(&p.x)
                && (clear..SECTOR_SIZE - clear).contains(&p.y)
                && ladder.map_or(true, |at| {
                    at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) >= clear
                })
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

impl MapLibrary {
    /// BN `mapgen_sewer`: a channel of sewage four squares wide toward every
    /// connected side, through solid rock. `manhole` puts the ladder of BN's
    /// `draw_connections` under a manhole in the middle.
    pub(crate) fn sewer<'a>(
        data: &'a Catalog,
        sides: [bool; 4],
        manhole: bool,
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
        if manhole {
            let at = Point {
                x: half - 2 + rng.below(4) as u16,
                y: half - 2 + rng.below(4) as u16,
            };
            cells[paint::index(at, SIZE.0)].terrain = terrain("t_ladder_up")?;
        }
        let ways = sides.iter().filter(|&&side| side).count() as u64;
        let mut spawns = litter(data, "sewer", 4 + ways * 6, &cells, &mut rng)?;
        // `sewer`: GROUP_SEWER, population 1 to 6, chance 30.
        spawns.extend(residents(data, "GROUP_SEWER", 30, &cells, &mut rng)?);
        let id = linear_id("sewer", sides);
        Ok(assemble(data, &id, seed, cells, spawns, &mut rng))
    }
}
