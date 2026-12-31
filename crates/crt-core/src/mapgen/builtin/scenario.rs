//! Native terrain ids in a newly generated world. The older import path
//! interprets road ends differently and must keep drawing existing saves.

mod underground;

use super::{
    blank, builtin_section, finish, index, points, road_sides, Canvas, Catalog, GeneratedMap,
    Ground, Neighbors, Point, Random, SpawnRolls, SIZE,
};
use crate::mapgen::{loot::ItemPlacement, paint::rotate};
use crate::overmap::geography::Water;
use anyhow::{Context, Result};
use serde_json::json;

const LAST: u16 = SIZE.0 - 1;
const HALF: u16 = SIZE.0 / 2;

pub(crate) fn scenario_section<'a>(
    data: &'a Catalog,
    id: &str,
    around: &Neighbors,
    seed: u64,
    wave28: bool,
    crater_highway: bool,
) -> Result<Option<GeneratedMap<'a>>> {
    if let Some(section) = underground::section(data, id, around, seed)? {
        return Ok(Some(section));
    }
    let mut rng = Random(seed ^ 0x7363_656e_6172_696f);
    let mut rolls = SpawnRolls::default();
    let mut canvas = blank(data);
    match id {
        "rock_border" => fill(&mut canvas, "t_rock")?,
        "lake_surface" | "cargo_ship_surface" | "lake_lab_surface" => {
            fill(&mut canvas, "t_water_dp")?
        }
        "lake_water_cube" => fill(&mut canvas, "t_water_cube")?,
        "lake_bed" => lake_bed(&mut canvas, &mut rng, &mut rolls)?,
        "lake_shore" | "lake_underwater_shore" => {
            shore(&mut canvas, around, seed, id == "lake_underwater_shore")?;
        }
        "river_center" => fill(&mut canvas, "t_water_moving_dp")?,
        "hive" if wave28 => hive(&mut canvas, around, &mut rng, &mut rolls)?,
        "crater" if crater_highway => crater(&mut canvas, around, &mut rng, &mut rolls)?,
        "hiway_ns" | "hiway_ew" if crater_highway => {
            highway(&mut canvas, id == "hiway_ew", &mut rng, &mut rolls)?
        }
        id if id == "river"
            || id.starts_with("river_")
            || matches!(
                id,
                "bridge" | "bridge_north" | "bridge_south" | "bridge_east" | "bridge_west"
            ) =>
        {
            let water = around.river_neighbors(id);
            Ground::RiverShore.draw(&mut canvas, &water, &mut rng, &mut rolls)?;
            if id.starts_with("bridge") {
                let east_west = matches!(id, "bridge_east" | "bridge_west");
                bridge(&mut canvas, east_west, &mut rng, &mut rolls)?;
            }
        }
        _ if id.starts_with("forest_trail_") => {
            let Some(sides) = connections(&id["forest_trail_".len()..]) else {
                return Ok(None);
            };
            Ground::named("forest_thick")
                .context("missing forest generator")?
                .draw(&mut canvas, around, &mut rng, &mut rolls)?;
            trail(&mut canvas, sides, &mut rng, &mut rolls)?;
        }
        _ if id.starts_with("road_") => {
            let Some(sides) = connections(&id["road_".len()..]) else {
                return Ok(None);
            };
            roads(&mut canvas, sides, around)?;
            let litter: ItemPlacement = serde_json::from_value(json!({
                "item": "road", "chance": 5, "x": [0, LAST], "y": [0, LAST]
            }))?;
            litter.roll(None, data, &mut rng, &mut rolls)?;
            if id == "road_nesw_manhole" {
                let mut axis = || 6 + rng.below(13) as u16;
                paint(
                    &mut canvas,
                    Point {
                        x: axis(),
                        y: axis(),
                    },
                    "t_manhole_cover",
                )?;
            }
        }
        _ => return builtin_section(data, id, around, seed),
    }
    finish(data, canvas, rolls, rng).map(Some)
}

fn paint(canvas: &mut Canvas, p: Point, id: &str) -> Result<()> {
    let tile = &mut canvas.tiles[index(p, SIZE.0)];
    tile.terrain = Some(
        canvas
            .catalog
            .terrain(id)
            .with_context(|| format!("unknown terrain {id}"))?,
    );
    tile.furniture = None;
    Ok(())
}

fn fill(canvas: &mut Canvas, id: &str) -> Result<()> {
    let terrain = canvas
        .catalog
        .terrain(id)
        .with_context(|| format!("unknown terrain {id}"))?;
    for tile in &mut canvas.tiles {
        tile.terrain = Some(terrain);
    }
    Ok(())
}

/// The end suffix in BN's om_lines names the closed side. Reject other
/// road-prefixed names so their own mapgen records still get a chance.
fn connections(shape: &str) -> Option<[bool; 4]> {
    match shape {
        "end_north" | "end_east" | "end_south" | "end_west" => {
            let mut sides = road_sides(shape);
            sides.rotate_left(2);
            Some(sides)
        }
        "isolated" | "ne" | "ns" | "es" | "nes" | "wn" | "ew" | "new" | "sw" | "nsw" | "esw"
        | "nesw" | "nesw_manhole" => Some(road_sides(shape)),
        _ => None,
    }
}

fn roads(canvas: &mut Canvas, sides: [bool; 4], around: &Neighbors) -> Result<()> {
    fill(canvas, "t_region_groundcover")?;
    let count = sides.iter().filter(|&&v| v).count();
    let curves: [i8; 4] = std::array::from_fn(|i| {
        let Some(next) = around
            .toward(i)
            .and_then(|id| id.strip_prefix("road_"))
            .and_then(connections)
        else {
            return 0;
        };
        if next.iter().filter(|&&v| v).count() == 2 && next[(i + 2) % 4] {
            i8::from(next[(i + 1) % 4]) - i8::from(next[(i + 3) % 4])
        } else {
            0
        }
    });
    if count == 2 {
        if let Some(rot) = (0..4).find(|&i| sides[i] && sides[(i + 1) % 4]) {
            // Curves run diagonally from north to east before rotation.
            for p @ Point { x, y } in points(SIZE) {
                if x > y
                    && ((x >= 4 && y < 20)
                        || (x < 4 && curves[rot] < 0)
                        || (y >= 20 && curves[(rot + 1) % 4] > 0))
                {
                    let offset = rot as u16 / 2;
                    let stripe = (x + offset) % 4 != 0 && (12..=13).contains(&(x - y + offset));
                    paint(canvas, rotate(p, SIZE, rot as u16), pavement(stripe))?;
                }
            }
            return Ok(());
        }
    }
    for side in (0..4).filter(|&i| sides[i]) {
        let end = if count == 1 { 20 } else { HALF };
        let dash_end = if count == 4 || (count == 3 && !sides[(side + 2) % 4]) {
            4
        } else {
            HALF
        };
        for p @ Point { x, y } in points((SIZE.0, end)) {
            let edge = if curves[side] < 0 { x } else { LAST - x };
            if (4..20).contains(&x) || (curves[side] != 0 && edge < 4 && y < edge) {
                let stripe =
                    (11..=12).contains(&x) && y < dash_end && (y + side as u16 / 2) % 4 != 0;
                paint(canvas, rotate(p, SIZE, side as u16), pavement(stripe))?;
            }
        }
    }
    Ok(())
}

fn pavement(stripe: bool) -> &'static str {
    if stripe {
        "t_pavement_y"
    } else {
        "t_pavement"
    }
}

/// The default region lays a variable-width dirt track over thick forest.
/// A trail end uses the straight generator in BN, including its far edge.
fn trail(
    canvas: &mut Canvas,
    mut sides: [bool; 4],
    rng: &mut Random,
    rolls: &mut SpawnRolls,
) -> Result<()> {
    if sides == [false; 4] {
        sides.fill(true);
    } else if sides.iter().filter(|&&s| s).count() == 1 {
        let opposite = (sides.iter().position(|&s| s).unwrap() + 2) % 4;
        sides[opposite] = true;
    }
    let cx = HALF - 3 + rng.below(7) as u16;
    let cy = HALF - 3 + rng.below(7) as u16;
    let [n, e, s, w] = sides;
    let mut width = || 1 + rng.below(3) as u16;
    for Point { x, y } in points(SIZE) {
        let vertical = (n || s)
            && x > cx - width()
            && x < cx + width()
            && (n || y > cy - width())
            && (s || y < cy + width());
        let horizontal = (w || e)
            && y > cy - width()
            && y < cy + width()
            && (w || x > cx - width())
            && (e || x < cx + width());
        if vertical || horizontal {
            paint(canvas, Point { x, y }, "t_dirt")?;
        }
    }
    let litter: ItemPlacement = serde_json::from_value(json!({
        "item": "forest_trail", "chance": 75, "x": [cx-2, cx+2], "y": [cy-2, cy+2]
    }))?;
    litter.roll(None, canvas.catalog, rng, rolls)
}

/// BN `mapgen_hive` (`src/mapgen/mapgen_functions.cpp:249-396`): forest base
/// overlaid with hexagonal wax cells, giant bees, beekeepers, and hive loot.
/// Center tiles (surrounded on all four cardinal sides by `hive`) draw
/// `hive_center` at 90% instead of `hive` at 80%. (`apis` NPC placement is
/// handled separately outside `GeneratedMap`.)
fn hive(
    canvas: &mut Canvas,
    around: &Neighbors,
    rng: &mut Random,
    rolls: &mut SpawnRolls,
) -> Result<()> {
    for p in points(SIZE) {
        let roll = rng.below(15);
        let ter = if roll > 13 {
            "t_tree"
        } else if roll > 11 {
            "t_tree_young"
        } else if roll > 10 {
            "t_underbrush"
        } else {
            "t_region_groundcover"
        };
        paint(canvas, p, ter)?;
    }
    let is_center = (0..4).all(|dir| {
        around.toward(dir).is_some_and(|n| {
            matches!(
                n,
                "hive" | "hive_north" | "hive_east" | "hive_south" | "hive_west"
            )
        })
    });
    // BN's exact wall table (including the repeated west-side indices).
    for j in [5u16, 11, 17] {
        let xs: &[u16] = if j == 5 || j == 17 {
            &[3, 9, 15]
        } else {
            &[6, 12, 18]
        };
        for &i in xs {
            if rng.below(8) == 0 {
                continue;
            }
            paint(canvas, Point { x: i, y: j - 5 }, "t_wax")?;
            paint(canvas, Point { x: i, y: j + 5 }, "t_wax")?;
            for k in -2i16..=2 {
                for l in -1i16..=1 {
                    paint(
                        canvas,
                        Point {
                            x: (i as i16 + k) as u16,
                            y: (j as i16 + l) as u16,
                        },
                        "t_floor_wax",
                    )?;
                }
            }
            rolls.spawns.push(crate::mapgen::Spawn::new(
                crate::mapgen::SpawnKind::Monster,
                "mon_bee",
                Point { x: i, y: j },
                2,
            ));
            rolls.spawns.push(crate::mapgen::Spawn::new(
                crate::mapgen::SpawnKind::Monster,
                "mon_beekeeper",
                Point { x: i, y: j },
                1,
            ));
            for (dx, dy) in [
                (0i16, -3i16),
                (0, 3),
                (-1, -2),
                (0, -2),
                (1, -2),
                (-1, 2),
                (0, 2),
                (1, 2),
            ] {
                paint(
                    canvas,
                    Point {
                        x: (i as i16 + dx) as u16,
                        y: (j as i16 + dy) as u16,
                    },
                    "t_floor_wax",
                )?;
            }
            let skip1 = rng.below(u64::from(SIZE.0)) as usize;
            let skip2 = rng.below(u64::from(SIZE.1)) as usize;
            paint_hive_walls(canvas, i, j, skip1, skip2)?;
            let (group, chance) = if is_center {
                ("hive_center", 90)
            } else {
                ("hive", 80)
            };
            let loot: ItemPlacement = serde_json::from_value(json!({
                "item": group,
                "chance": chance,
                "x": [i - 2, i + 2],
                "y": [j - 2, j + 2]
            }))?;
            loot.roll(None, canvas.catalog, rng, rolls)?;
        }
    }
    Ok(())
}

/// Paint all 24 BN `mapgen_hive` wall squares first, then carve `t_floor_wax`
/// entrances at `skip1` and `skip2` so repeated west-side indices (13/15/16)
/// never re-seal an opening at 11/12/14 (`src/mapgen/mapgen_functions.cpp:299-385`).
fn paint_hive_walls(
    canvas: &mut Canvas,
    cx: u16,
    cy: u16,
    skip1: usize,
    skip2: usize,
) -> Result<()> {
    const WALLS: [(i16, i16); 24] = [
        (-1, -4),
        (0, -4),
        (1, -4),
        (-2, -3),
        (-1, -3),
        (1, -3),
        (2, -3),
        (-3, -2),
        (-2, -2),
        (2, -2),
        (3, -2),
        (-3, -1),
        (-3, 0),
        (-3, -1),
        (-3, 1),
        (-3, 0),
        (-3, 1),
        (-2, 3),
        (-1, 3),
        (1, 3),
        (2, 3),
        (-1, 4),
        (0, 4),
        (1, 4),
    ];
    for &(dx, dy) in &WALLS {
        paint(
            canvas,
            Point {
                x: (cx as i16 + dx) as u16,
                y: (cy as i16 + dy) as u16,
            },
            "t_wax",
        )?;
    }
    for skip in [skip1, skip2] {
        if let Some(&(dx, dy)) = WALLS.get(skip) {
            paint(
                canvas,
                Point {
                    x: (cx as i16 + dx) as u16,
                    y: (cy as i16 + dy) as u16,
                },
                "t_floor_wax",
            )?;
        }
    }
    Ok(())
}

/// BN `mapgen_crater` (`src/mapgen/mapgen_functions.cpp:177-198`): shallow
/// pit, rock rubble and radiation bounded by non-crater cardinal neighbors,
/// with `wreckage` loot at 83%.
fn crater(
    canvas: &mut Canvas,
    around: &Neighbors,
    rng: &mut Random,
    rolls: &mut SpawnRolls,
) -> Result<()> {
    let fac = |dir: usize| {
        if around.toward(dir) == Some("crater") {
            0u64
        } else {
            6u64
        }
    };
    let [n_fac, e_fac, s_fac, w_fac] = [fac(0), fac(1), fac(2), fac(3)];
    let rubble = canvas
        .catalog
        .furniture("f_rubble_rock")
        .context("unknown furniture f_rubble_rock")?;
    for p @ Point { x, y } in points(SIZE) {
        let inside = rng.below(w_fac + 1) as u16 <= x
            && rng.below(e_fac + 1) as u16 <= LAST - x
            && rng.below(n_fac + 1) as u16 <= y
            && rng.below(s_fac + 1) as u16 <= LAST - y;
        if inside {
            paint(canvas, p, "t_pit_shallow")?;
            let tile = &mut canvas.tiles[index(p, SIZE.0)];
            tile.furniture = Some(rubble);
            tile.radiation = (rng.below(5) * rng.below(3)) as u32;
        } else {
            paint(canvas, p, "t_region_groundcover")?;
            canvas.tiles[index(p, SIZE.0)].radiation =
                (rng.below(3) * rng.below(3) * rng.below(3)) as u32;
        }
    }
    let wreckage: ItemPlacement = serde_json::from_value(json!({
        "item": "wreckage",
        "chance": 83,
        "x": [0, LAST],
        "y": [0, LAST]
    }))?;
    wreckage.roll(None, canvas.catalog, rng, rolls)
}

/// BN `mapgen_highway` (`src/mapgen/mapgen_functions.cpp:1139-1163`):
/// groundcover shoulders, `t_railing` guardrails, `t_pavement` lanes with
/// dashed `t_pavement_y` centerline, rotated 90° for `hiway_ew`, and `road`
/// litter at 8%. (`default_highway` vehicles spawn outside `GeneratedMap`.)
fn highway(
    canvas: &mut Canvas,
    east_west: bool,
    rng: &mut Random,
    rolls: &mut SpawnRolls,
) -> Result<()> {
    for p @ Point { x, y } in points(SIZE) {
        let ter = if !(3..=LAST - 3).contains(&x) {
            "t_region_groundcover"
        } else if x == 3 || x == LAST - 3 {
            "t_railing"
        } else if (x == HALF - 1 || x == HALF) && y % 4 != 0 {
            "t_pavement_y"
        } else {
            "t_pavement"
        };
        let target = if east_west { rotate(p, SIZE, 1) } else { p };
        paint(canvas, target, ter)?;
    }
    let litter: ItemPlacement = serde_json::from_value(json!({
        "item": "road",
        "chance": 8,
        "x": [0, LAST],
        "y": [0, LAST]
    }))?;
    litter.roll(None, canvas.catalog, rng, rolls)
}

impl Neighbors {
    /// Reuse the river shore painter for straight and curved banks. These have
    /// a fixed shape even if the adjacent section has not been generated yet.
    /// Bridges and unshaped shores follow the actual terrain on all eight sides.
    pub(in crate::mapgen) fn river_neighbors(&self, id: &str) -> Self {
        let dry: &[&str] = match id {
            "river" | "river_north" => &["north"],
            "river_east" => &["east"],
            "river_south" => &["south"],
            "river_west" => &["west"],
            "river_ne" => &["north", "east"],
            "river_se" => &["south", "east"],
            "river_sw" => &["south", "west"],
            "river_nw" => &["north", "west"],
            "river_c_not_ne" => &["north_east"],
            "river_c_not_se" => &["south_east"],
            "river_c_not_sw" => &["south_west"],
            "river_c_not_nw" => &["north_west"],
            _ => &[],
        };
        let directions = [
            "north",
            "east",
            "south",
            "west",
            "north_east",
            "south_east",
            "south_west",
            "north_west",
        ];
        let mut water = Neighbors::default();
        for (i, side) in directions.into_iter().enumerate() {
            let wet = if dry.is_empty() {
                Water::neighbor(self.toward(i)) != Water::Dry
            } else {
                !dry.contains(&side)
            };
            if wet {
                water.set(side, "river_center");
            }
        }
        water
    }
}

/// The ground-level BN bridge spans 16 pavement squares plus two sidewalks
/// and guardrails. The two outer squares on each bank retain the river.
fn bridge(
    canvas: &mut Canvas,
    east_west: bool,
    rng: &mut Random,
    rolls: &mut SpawnRolls,
) -> Result<()> {
    let litter: ItemPlacement = serde_json::from_value(json!({"item": "road", "chance": 1}))?;
    for p in points(SIZE) {
        let Point { x, y } = rotate(p, SIZE, u16::from(east_west));
        let terrain = match x {
            2 | 21 => "t_guardrail_bg_dp",
            3 | 20 => {
                litter.roll(Some(p), canvas.catalog, rng, rolls)?;
                "t_sidewalk_bg_dp"
            }
            11 | 12 if y % 4 != 0 => "t_pavement_y_bg_dp",
            4..=19 => "t_pavement_bg_dp",
            _ => continue,
        };
        paint(canvas, p, terrain)?;
    }
    Ok(())
}

fn lake_bed(canvas: &mut Canvas, rng: &mut Random, rolls: &mut SpawnRolls) -> Result<()> {
    let litter: ItemPlacement = serde_json::from_value(json!({"item": "lake_bed", "chance": 1}))?;
    for p in points(SIZE) {
        let id = match rng.below(100) {
            0..=74 => "t_lake_bed",
            75..=98 => "t_lake_moss",
            _ => "t_lake_trunk",
        };
        paint(canvas, p, id)?;
        let furniture = match rng.below(100) {
            0..=74 => None,
            75..=79 => Some("f_lake_liverwort"),
            80..=82 => Some("f_lake_hornwort"),
            83..=84 => Some("f_lake_eelgrass"),
            85..=89 => Some("f_lake_detritus"),
            90..=94 => Some("f_lake_pondweed"),
            95..=96 => Some("f_rubble_rock"),
            97 => Some("f_boulder_small_underwater"),
            98 => Some("f_boulder_medium"),
            _ => Some("f_boulder_large"),
        };
        canvas.tiles[index(p, SIZE.0)].furniture =
            furniture.and_then(|id| canvas.catalog.furniture(id));
        litter.roll(Some(p), canvas.catalog, rng, rolls)?;
    }
    Ok(())
}

/// Continue the most common adjoining biome up to the water. The native
/// generator discards inherited loot before it cuts the shoreline.
fn shore_ground(canvas: &mut Canvas, around: &Neighbors, rng: &mut Random) -> Result<()> {
    let common = ["field", "forest", "forest_thick", "forest_water"]
        .into_iter()
        .map(|id| {
            let count = (0..8)
                .filter_map(|i| around.toward(i))
                .filter(|s| s.strip_prefix("island_").unwrap_or(s) == id)
                .count();
            (id, count)
        })
        .filter(|&(_, count)| count != 0)
        .max_by_key(|&(_, count)| count);
    if let Some(ground) = common.and_then(|(id, _)| Ground::named(id)) {
        ground.draw(canvas, around, rng, &mut SpawnRolls::default())
    } else {
        fill(canvas, "t_region_groundcover")
    }
}

/// In BN the two possible coastline attachments along each edge are ordered
/// counterclockwise, from the northeast corner. Share an attachment only
/// with a shore or riverbank that borders the same body of water.
fn shore_lines(neighbors: [Water; 8]) -> Vec<[Point; 2]> {
    use Water::{Bank, Dry, Lake, Shore};
    const SIDES: [usize; 4] = [0, 3, 2, 1];
    let mut slots = [None; 8];
    for (pair, side) in SIDES.into_iter().enumerate() {
        let left = (side + 3) % 4;
        let right = (side + 1) % 4;
        let [nw, ne] = [neighbors[4 + left], neighbors[4 + side]];
        let [w, e] = [neighbors[left], neighbors[right]];
        let (first, second, beach) = match neighbors[side] {
            Shore => (
                nw == Lake || w == Lake,
                ne == Lake || e == Lake,
                2 * (LAST / 3),
            ),
            Bank => (
                nw != Dry && (ne == Dry || e == Dry),
                ne != Dry && (nw == Dry || w == Dry),
                LAST / 6,
            ),
            _ => continue,
        };
        let edge = |x| rotate(Point { x, y: 0 }, SIZE, side as u16);
        slots[2 * pair] = first.then(|| edge(LAST - beach));
        slots[2 * pair + 1] = second.then(|| edge(beach));
        if first && second {
            slots.swap(2 * pair, 2 * pair + 1);
        }
    }
    let mut lines = Vec::new();
    let mut open = slots.map(|s| s.is_some());
    for (i, slot) in slots.iter().enumerate() {
        if !open[i] {
            continue;
        }
        let start = slot.unwrap();
        let forward = (i % 2 == 0) != slots[i ^ 1].is_some();
        let ring = (1..8).map(|step| (i + if forward { step } else { 8 - step }) % 8);
        if let Some(j) = ring.clone().find(|&j| open[j]) {
            let end = slots[j].unwrap();
            if j == i ^ 1 {
                let center = Point {
                    x: LAST / 2,
                    y: LAST / 2,
                };
                lines.extend([[center, start], [center, end]]);
            } else {
                lines.push([start, end]);
            }
            open[j] = false;
        } else {
            let fallback = ring
                .map(|j| SIDES[j / 2])
                .find(|&side| neighbors[side] == Dry)
                .unwrap_or(SIDES[i / 2]);
            let middle = rotate(Point { x: LAST / 2, y: 0 }, SIZE, fallback as u16);
            lines.push([start, middle]);
        }
        open[i] = false;
    }
    // No matching coastline in the next section. BN draws an island.
    if lines.is_empty() {
        let inset = LAST / 3;
        let corner = Point { x: inset, y: inset };
        for turn in 0..4 {
            lines.push([rotate(corner, SIZE, turn), rotate(corner, SIZE, turn + 1)]);
        }
    }
    lines
}

fn midpoint(a: Point, b: Point, rng: &mut Random) -> Point {
    let jitter = a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) / 4;
    let mut coordinate = |x: u16, y: u16| {
        let offset = rng.below(u64::from(2 * jitter + 1)) as u16;
        ((x + y) / 2 + offset).saturating_sub(jitter).min(LAST)
    };
    Point {
        x: coordinate(a.x, b.x),
        y: coordinate(a.y, b.y),
    }
}

/// Draw a three-square band along the jittered shore, then flood from the
/// lake-facing corners. Keep the same mask above and below the surface.
fn shore(canvas: &mut Canvas, around: &Neighbors, seed: u64, submerged: bool) -> Result<()> {
    let mut rng = Random(seed);
    if submerged {
        fill(canvas, "t_rock")?;
    } else {
        shore_ground(canvas, around, &mut rng)?;
    }
    let neighbors = std::array::from_fn(|i| Water::neighbor(around.toward(i)));
    if !neighbors.contains(&Water::Lake) {
        return Ok(());
    }
    let mut shore_rng = Random(seed);
    let mut blocked = [false; SIZE.0 as usize * SIZE.1 as usize];
    for [a, b] in shore_lines(neighbors) {
        let mid = midpoint(a, b, &mut shore_rng);
        let route = [
            a,
            midpoint(a, mid, &mut shore_rng),
            mid,
            midpoint(mid, b, &mut shore_rng),
            b,
        ];
        for pair in route.windows(2) {
            for p in pair[0].line_to(pair[1]) {
                for y in p.y.saturating_sub(1)..=(p.y + 1).min(LAST) {
                    for x in p.x.saturating_sub(1)..=(p.x + 1).min(LAST) {
                        let at = Point { x, y };
                        blocked[index(at, SIZE.0)] = true;
                        if !submerged {
                            paint(canvas, at, "t_water_sh")?;
                        }
                    }
                }
            }
        }
    }
    let mut pending = Vec::new();
    for i in 0..4 {
        if [neighbors[i], neighbors[(i + 1) % 4], neighbors[4 + i]].contains(&Water::Lake) {
            pending.push(rotate(Point { x: LAST, y: 0 }, SIZE, i as u16));
        }
    }
    let bed = submerged && around.toward(9) == Some("empty_rock");
    use crate::Direction::{East, North, South, West};
    while let Some(p) = pending.pop() {
        if std::mem::replace(&mut blocked[index(p, SIZE.0)], true) {
            continue;
        }
        let id = if !submerged {
            "t_water_dp"
        } else if !bed {
            "t_water_cube"
        } else if rng.below(4) == 0 {
            "t_lake_moss"
        } else {
            "t_lake_bed"
        };
        paint(canvas, p, id)?;
        if bed {
            let plant = match rng.below(20) {
                0 => Some("f_lake_pondweed"),
                1 => Some("f_lake_detritus"),
                2 => Some("f_lake_liverwort"),
                3 if rng.below(5) < 2 => Some("f_lake_eelgrass"),
                3 => Some("f_lake_hornwort"),
                _ => None,
            };
            canvas.tiles[index(p, SIZE.0)].furniture =
                plant.and_then(|id| canvas.catalog.furniture(id));
        }
        pending.extend(
            [North, East, South, West]
                .into_iter()
                .filter_map(|direction| p.neighbor(direction))
                .filter(|q| q.x <= LAST && q.y <= LAST && !blocked[index(*q, SIZE.0)]),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::checkout::{checkout, data},
        mapgen::LabRules,
    };

    fn draw(id: &str, around: &Neighbors) -> GeneratedMap<'static> {
        scenario_section(data(), id, around, 42, true, true)
            .unwrap()
            .unwrap()
    }

    fn tile<'a>(drawn: &'a GeneratedMap<'_>, point: Point) -> &'a str {
        &drawn.map.at(point).unwrap().terrain.id
    }

    /// Check each rotation of a straight bank, a bend and a corner cut.
    /// The shape comes from the overmap even before neighbors are loaded.
    #[test]
    fn river_shapes_keep_the_open_sides_deep() {
        let around = Neighbors::default();
        let center = draw("river_center", &around);
        assert!(points(SIZE).all(|p| tile(&center, p) == "t_water_moving_dp"));
        for (turn, (edge, corner)) in [
            ("north", "ne"),
            ("east", "se"),
            ("south", "sw"),
            ("west", "nw"),
        ]
        .into_iter()
        .enumerate()
        {
            let straight = draw(&format!("river_{edge}"), &around);
            let bend = draw(&format!("river_{corner}"), &around);
            let cut = draw(&format!("river_c_not_{corner}"), &around);
            let at = |x, y| rotate(Point { x, y }, SIZE, turn as u16);
            for drawn in [&straight, &bend, &cut] {
                assert_eq!(tile(drawn, at(0, HALF)), "t_water_moving_dp");
                assert_eq!(tile(drawn, at(HALF, LAST)), "t_water_moving_dp");
                assert!(points(SIZE).any(|p| tile(drawn, p) == "t_water_moving_sh"));
                assert!(matches!(tile(drawn, at(LAST, 0)), "t_grass" | "t_dirt"));
            }
            assert!(matches!(tile(&straight, at(HALF, 0)), "t_grass" | "t_dirt"));
            assert_eq!(tile(&straight, at(LAST, HALF)), "t_water_moving_dp");
            assert!(matches!(tile(&bend, at(HALF, 0)), "t_grass" | "t_dirt"));
            assert!(matches!(tile(&bend, at(LAST, HALF)), "t_grass" | "t_dirt"));
            assert_eq!(tile(&cut, at(HALF, 0)), "t_water_moving_dp");
            assert_eq!(tile(&cut, at(LAST, HALF)), "t_water_moving_dp");
        }
    }

    /// Two successive bridge spans must leave open water at their corners,
    /// including when the other side meets a dock, shoal or submerged lab.
    #[test]
    fn water_continues_between_rotated_bridge_spans() {
        let (data, maps) = checkout();
        let around = Neighbors::default()
            .with("north", "bridge_north")
            .with("east", "bridge_east")
            .with("south", "bridge_south")
            .with("west", "bridge_west")
            .with("north_east", "lake_shore_dock_small_west")
            .with("south_east", "cove_shoal_north")
            .with("south_west", "lake_lab_surface")
            .with("north_west", "cargo_ship_surface");
        for (id, turns) in [("bridge_north", 0), ("bridge_east", 1)] {
            let placed = maps
                .scenario_tile(data, id, &around, (42, 0), LabRules::CraterHighway)
                .unwrap();
            for span in [placed, draw(id, &around)] {
                for y in 0..=LAST {
                    for x in [0, 1, LAST - 1, LAST] {
                        let p = rotate(Point { x, y }, SIZE, turns);
                        assert_eq!(tile(&span, p), "t_water_moving_dp", "{id} {p:?}");
                    }
                }
            }
        }
    }

    /// Check all four BN line endings at the open and closed edges. The
    /// imported-world drawing must still match its previous interpretation.
    #[test]
    fn road_ends_and_imports_face_opposite_directions() {
        let around = Neighbors::default();
        for (turn, suffix) in ["south", "west", "north", "east"].iter().enumerate() {
            let id = format!("road_end_{suffix}");
            let new = draw(&id, &around);
            let old = builtin_section(data(), &id, &around, 42).unwrap().unwrap();
            for y in [0, 19, 20, LAST] {
                let p = rotate(Point { x: 10, y }, SIZE, turn as u16);
                assert_eq!(tile(&new, p) == "t_pavement", y < 20, "{id} {p:?}");
                assert_eq!(tile(&old, p) == "t_pavement", y >= 4, "{id} {p:?}");
            }
        }
        assert!(
            scenario_section(data(), "road_special", &around, 42, true, true)
                .unwrap()
                .is_none()
        );
    }

    /// A manhole intersection has exactly one cover where a player can
    /// reach it. A bridge carries traffic between the two correct edges.
    #[test]
    fn intersection_cover_and_bridge_deck() {
        let around = Neighbors::default();
        let intersection = draw("road_nesw_manhole", &around);
        let covers: Vec<_> = points(SIZE)
            .filter(|&p| tile(&intersection, p) == "t_manhole_cover")
            .collect();
        assert_eq!(covers.len(), 1);
        assert!((6..=18).contains(&covers[0].x) && (6..=18).contains(&covers[0].y));
        for (id, turns) in [("bridge_north", 0), ("bridge_east", 1)] {
            let bridge = draw(id, &around);
            for y in 0..=LAST {
                for (x, expected) in [
                    (2, "t_guardrail_bg_dp"),
                    (3, "t_sidewalk_bg_dp"),
                    (4, "t_pavement_bg_dp"),
                ] {
                    assert_eq!(tile(&bridge, rotate(Point { x, y }, SIZE, turns)), expected);
                }
            }
        }
    }

    /// The whole track is traversable dirt, even when BN uses the straight
    /// trail generator for an end. Thick forest should survive on its sides.
    #[test]
    fn trail_crosses_the_forest_in_both_axes() {
        for (shape, turns) in [("ns", 0), ("end_west", 1)] {
            let trail = draw(&format!("forest_trail_{shape}"), &Neighbors::default());
            assert!((8..=15).any(|x| (0..=LAST).all(|y| {
                let p = rotate(Point { x, y }, SIZE, turns);
                tile(&trail, p) == "t_dirt" && trail.map.at(p).unwrap().furniture.is_none()
            })));
            assert!(points(SIZE).any(|p| tile(&trail, p).starts_with("t_tree")));
        }
    }

    /// Flood from the east and verify identical shore geometry in all three
    /// levels. The dry forest side must become rock beneath the shore.
    #[test]
    fn lake_surface_water_column_and_bed_line_up() {
        let neighbors = |shore: &str, lake: &str, west: &str| {
            Neighbors::default()
                .with("north", shore)
                .with("south", shore)
                .with("east", lake)
                .with("west", west)
        };
        let surface = draw(
            "lake_shore",
            &neighbors("lake_shore", "lake_surface", "forest"),
        );
        let below = neighbors("lake_underwater_shore", "lake_water_cube", "empty_rock");
        let column = draw("lake_underwater_shore", &below);
        let bed = draw("lake_underwater_shore", &below.with("below", "empty_rock"));
        assert_eq!(tile(&surface, Point { x: LAST, y: HALF }), "t_water_dp");
        assert_eq!(tile(&column, Point { x: 0, y: HALF }), "t_rock");
        assert!(points(SIZE).any(|p| tile(&surface, p) == "t_water_sh"));
        for p in points(SIZE) {
            let deep = tile(&surface, p) == "t_water_dp";
            assert_eq!(tile(&column, p) == "t_water_cube", deep);
            assert_eq!(matches!(tile(&bed, p), "t_lake_bed" | "t_lake_moss"), deep);
        }
    }

    /// Check the non-surface fallback ids against the shipped catalog and
    /// verify that a bounded world cannot leak out through open ground.
    #[test]
    fn uniform_sections_and_lake_bed() {
        let around = Neighbors::default();
        for (id, terrain) in [
            ("rock_border", "t_rock"),
            ("empty_rock", "t_rock"),
            ("open_air", "t_open_air"),
            ("lake_water_cube", "t_water_cube"),
        ] {
            let section = draw(id, &around);
            assert!(points(SIZE).all(|p| tile(&section, p) == terrain), "{id}");
        }
        let bed = draw("lake_bed", &around);
        for id in ["t_lake_bed", "t_lake_moss", "t_lake_trunk"] {
            assert!(points(SIZE).any(|p| tile(&bed, p) == id));
        }
    }

    /// A sewer has a ladder only below a manhole. Check its closed end
    /// and both forms of passage into a subway on the neighboring tile.
    #[test]
    fn sewer_ladders_and_track_connections() {
        let plain = Neighbors::default();
        let manhole = plain
            .clone()
            .with("above", "road_nesw_manhole")
            .with("north", "subway_ew");
        let sewer = draw("sewer_end_east", &manhole);
        assert_eq!(tile(&sewer, Point { x: 0, y: 12 }), "t_sewage");
        assert_eq!(tile(&sewer, Point { x: 23, y: 12 }), "t_rock");
        assert_eq!(tile(&sewer, Point { x: 12, y: 9 }), "t_door_metal_c");
        assert_eq!(
            points(SIZE)
                .filter(|&p| tile(&sewer, p) == "t_ladder_up")
                .count(),
            1
        );
        let sewer = draw("sewer_end_east", &plain);
        assert!(!points(SIZE).any(|p| tile(&sewer, p) == "t_ladder_up"));
        let rail = draw("subway_ew", &plain.clone().with("north", "sewer_ns"));
        assert_eq!(tile(&rail, Point { x: 12, y: 1 }), "t_sewage");
        let rail = draw("subway_ew", &plain.with("north", "sewer_ew"));
        assert_eq!(tile(&rail, Point { x: 12, y: 3 }), "t_door_metal_c");
    }

    /// The station hall and platform must share all four staircase squares
    /// after every rotation. The track direction rotates with the stairs.
    #[test]
    fn station_stairs_line_up_with_rotated_track() {
        for (turns, suffix) in ["north", "east", "south", "west"].iter().enumerate() {
            let around = Neighbors::default();
            let hall = draw(&format!("sewer_sub_station_{suffix}"), &around);
            let tracks = draw(&format!("underground_sub_station_{suffix}"), &around);
            let at = |x, y| rotate(Point { x, y }, SIZE, turns as u16);
            for x in 10..=13 {
                assert_eq!(tile(&hall, at(x, 3)), "t_stairs_down");
                assert_eq!(tile(&tracks, at(x, 3)), "t_stairs_up");
            }
            assert_eq!(tile(&hall, at(7, 20)), "t_stairs_up");
            assert!(tile(&tracks, at(4, 0)).starts_with("t_railroad_track"));
        }
    }

    /// Follow a shaft to a tunnel and a descending section. Verify the
    /// linked floor, an unrelated rock ceiling and separate up/down slopes.
    #[test]
    fn mine_exits_and_vertical_links() {
        let around = Neighbors::default()
            .with("west", "mine_shaft_lower_north")
            .with("east", "mine_down");
        let entry = draw("mine", &around);
        for x in [0, LAST] {
            assert_ne!(tile(&entry, Point { x, y: 12 }), "t_rock");
        }
        assert_eq!(tile(&entry, Point { x: 12, y: 0 }), "t_rock");
        assert!(!points(SIZE).any(|p| tile(&entry, p).starts_with("t_slope")));
        let below = around.with("above", "mine_down");
        let landing = draw("mine", &below);
        assert_eq!(
            points(SIZE)
                .filter(|&p| tile(&landing, p) == "t_slope_up")
                .count(),
            4
        );
        let surrounded = below.with("north", "mine").with("south", "mine");
        for seed in 0..12 {
            let drawn = scenario_section(data(), "mine_down", &surrounded, seed, true, true)
                .unwrap()
                .unwrap();
            for slope in ["t_slope_up", "t_slope_down"] {
                assert_eq!(
                    points(SIZE).filter(|&p| tile(&drawn, p) == slope).count(),
                    4,
                    "{slope} {seed}"
                );
            }
        }
    }

    /// The finale's chamber must open toward the actual mine, retain the
    /// miner remains, and never invent an entrance to the north.
    #[test]
    fn mine_finale_follows_its_neighbor() {
        let finale = draw("mine_finale", &Neighbors::default().with("east", "mine"));
        assert_eq!(tile(&finale, Point { x: 12, y: 0 }), "t_rock");
        assert_ne!(tile(&finale, Point { x: LAST, y: 12 }), "t_rock");
        assert!(finale.spawns.iter().filter(|s| s.id == "corpse").count() >= 4);
    }

    /// What: `hive` tiles draw wax cells, giant bees, beekeepers, and hive
    /// loot (`hive_center` when surrounded on all four cardinal sides). Why:
    /// previously CRT logged `그릴 수 없는 지형 hive: 트인 땅입니다.` and
    /// rendered bare open ground (`#270`). How: generate an edge tile and a
    /// surrounded center tile with fixed seed `42` and assert terrain, spawns,
    /// and items appear.
    #[test]
    fn hive_draws_wax_cells_bees_and_loot() {
        let edge = draw("hive", &Neighbors::default());
        assert!(points(SIZE).any(|p| tile(&edge, p) == "t_wax"));
        assert!(points(SIZE).any(|p| tile(&edge, p) == "t_floor_wax"));
        assert!(edge.spawns.iter().any(|s| s.id == "mon_bee"));
        assert!(edge.spawns.iter().any(|s| s.id == "mon_beekeeper"));

        let surrounded = Neighbors::default()
            .with("north", "hive")
            .with("east", "hive")
            .with("south", "hive")
            .with("west", "hive");
        let center = draw("hive", &surrounded);
        assert!(points(SIZE).any(|p| tile(&center, p) == "t_wax"));
        assert!(center.spawns.iter().any(|s| s.id == "mon_bee"));
        assert!(center
            .spawns
            .iter()
            .any(|s| s.kind == crate::mapgen::SpawnKind::Item));

        // Repeated west-side entries (13/15/16) must never re-seal an entrance
        // carved at indices 11/12/14 before any overlapping neighbor draws.
        for (skip1, skip2, open) in [
            (11, 12, vec![Point { x: 3, y: 10 }, Point { x: 3, y: 11 }]),
            (14, 14, vec![Point { x: 3, y: 12 }]),
        ] {
            let mut canvas = blank(data());
            paint_hive_walls(&mut canvas, 6, 11, skip1, skip2).unwrap();
            for p in open {
                assert_eq!(
                    canvas.tiles[index(p, SIZE.0)].terrain.unwrap().id,
                    "t_floor_wax",
                    "skip=({skip1},{skip2}) closed {p:?}"
                );
            }
        }
    }

    /// What: `crater` draws shallow pits, rock rubble, radiation and `wreckage`
    /// items bounded by non-crater neighbors, and `hiway_ns` / `hiway_ew` draw
    /// groundcover shoulders, guardrails, pavement and rotated centerlines.
    /// Why: CRT lacked builtin handlers for these BN mapgens (`#272`). How:
    /// generate isolated and surrounded craters plus both highway orientations
    /// with fixed seeds.
    #[test]
    fn crater_and_highway_draw_bn_layouts() {
        let isolated = draw("crater", &Neighbors::default());
        assert!(points(SIZE).any(|p| tile(&isolated, p) == "t_pit_shallow"));
        assert!(points(SIZE).any(|p| {
            isolated
                .map
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == "f_rubble_rock")
        }));
        let surrounded = Neighbors::default()
            .with("north", "crater")
            .with("east", "crater")
            .with("south", "crater")
            .with("west", "crater");
        let full = draw("crater", &surrounded);
        assert!(points(SIZE).all(|p| tile(&full, p) == "t_pit_shallow"));
        assert!(points(SIZE).any(|p| full.map.initial_radiation(p).unwrap_or(0) > 0));
        let saw_wreck = (0..12).any(|seed| {
            scenario_section(data(), "crater", &Neighbors::default(), seed, true, true)
                .unwrap()
                .unwrap()
                .spawns
                .iter()
                .any(|s| s.kind == crate::mapgen::SpawnKind::Item)
        });
        assert!(saw_wreck, "expected crater wreckage loot");
        for gated in ["crater", "hiway_ns", "hiway_ew"] {
            assert!(
                scenario_section(data(), gated, &Neighbors::default(), 42, true, false)
                    .unwrap()
                    .is_none(),
                "{gated} must stay gated for pre-OPEN saves"
            );
        }

        let ns = draw("hiway_ns", &Neighbors::default());
        assert!(matches!(
            tile(&ns, Point { x: 0, y: 5 }),
            "t_grass" | "t_dirt"
        ));
        assert_eq!(tile(&ns, Point { x: 3, y: 5 }), "t_railing");
        assert_eq!(tile(&ns, Point { x: LAST - 3, y: 5 }), "t_railing");
        assert_eq!(tile(&ns, Point { x: HALF, y: 1 }), "t_pavement_y");
        assert_eq!(tile(&ns, Point { x: HALF, y: 4 }), "t_pavement");
        assert_eq!(tile(&ns, Point { x: 6, y: 1 }), "t_pavement");

        let ew = draw("hiway_ew", &Neighbors::default());
        assert!(matches!(
            tile(&ew, Point { x: 5, y: 0 }),
            "t_grass" | "t_dirt"
        ));
        assert_eq!(tile(&ew, Point { x: 5, y: 3 }), "t_railing");
        assert_eq!(tile(&ew, Point { x: 5, y: LAST - 3 }), "t_railing");
        assert_eq!(
            tile(
                &ew,
                Point {
                    x: LAST - 1,
                    y: HALF
                }
            ),
            "t_pavement_y"
        );
        assert_eq!(
            tile(
                &ew,
                Point {
                    x: LAST - 4,
                    y: HALF
                }
            ),
            "t_pavement"
        );
    }
}
