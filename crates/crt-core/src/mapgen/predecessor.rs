//! The ground under a `predecessor_mapgen` record: BN's builtin `field`, `forest`, `forest_thick`,
//! `forest_water` and `river_shore` generators (`src/mapgen/mapgen_functions.cpp`) with the
//! numbers of the "default" region in `data/json/regional_map_settings.json`.

use anyhow::{Context, Result};
use serde_json::json;

use super::known::Known;
use super::loot::ItemPlacement;
use super::neighbors::Neighbors;
use super::paint::{index, rotate, Canvas};
use super::spawn::SpawnRolls;
use crate::{overmap::SECTOR_SIZE, random::Random, Point};

/// A builtin generator that a record can draw on top of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Ground {
    Field,
    Forest(Biome),
    RiverShore,
    /// The `lake_surface` record of `data/json/mapgen/lake.json`: deep water. Its rare
    /// debris and boats are not drawn.
    Lake,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Biome {
    Forest,
    Thick,
    Water,
}

/// `one_in` chance and the weighted types of one biome component, in sequence order.
type Component = (u32, &'static [(&'static str, u32)]);

const SIDE: i32 = SECTOR_SIZE as i32;
/// The blending margin of BN's forest, a third of a section.
const MARGIN: i32 = SIDE / 3;
/// BN `percent_coverage` and `boost_chance`, in millionths.
const COVERAGE: u64 = 2_000;
const BOOSTED_COVERAGE: u64 = 25_000;
const BOOST: u64 = 8_330;
const BOOSTED_OTHER: u64 = 500_000;
const COVER_DEFAULT: &str = "t_shrub";

const OTHER: &[(&str, u64)] = &[
    ("f_boulder_large", 10000),
    ("f_boulder_medium", 40000),
    ("f_boulder_small", 50000),
    ("f_region_flower", 370000),
    ("f_region_weed", 490000),
    ("t_region_shrub", 30000),
    ("t_region_tree", 10000),
];

const BOOSTED: &[(&str, u64)] = &[
    ("f_black_eyed_susan", 30000),
    ("f_bluebell", 35000),
    ("f_burdock", 20000),
    ("f_chicory", 30000),
    ("f_dahlia", 35000),
    ("f_dandelion", 50000),
    ("f_datura", 2000),
    ("f_flower_spurge", 35000),
    ("f_flower_tulip", 30000),
    ("f_lily", 30000),
    ("f_mustard", 2000),
    ("f_mutpoppy", 35000),
    ("f_sunflower", 35000),
    ("t_shrub_blackberry", 50000),
    ("t_shrub_blueberry", 80000),
    ("t_shrub_grape", 50000),
    ("t_shrub_huckleberry", 50000),
    ("t_shrub_hydrangea", 30000),
    ("t_shrub_lilac", 30000),
    ("t_shrub_raspberry", 80000),
    ("t_shrub_rose", 30000),
    ("t_shrub_strawberry", 50000),
    ("t_tree", 1000),
    ("t_tree_apple", 200),
    ("t_tree_apricot", 200),
    ("t_tree_beech", 200),
    ("t_tree_birch", 500),
    ("t_tree_blackjack", 500),
    ("t_tree_cherry", 200),
    ("t_tree_chestnut", 500),
    ("t_tree_coffee", 200),
    ("t_tree_cottonwood", 500),
    ("t_tree_dead", 500),
    ("t_tree_deadpine", 500),
    ("t_tree_elderberry", 200),
    ("t_tree_elm", 500),
    ("t_tree_hazelnut", 200),
    ("t_tree_hickory", 1000),
    ("t_tree_hickory_dead", 500),
    ("t_tree_juniper", 200),
    ("t_tree_maple", 1000),
    ("t_tree_mulberry", 200),
    ("t_tree_peach", 200),
    ("t_tree_pear", 200),
    ("t_tree_pine", 1000),
    ("t_tree_plum", 200),
    ("t_tree_walnut", 500),
    ("t_tree_willow", 1000),
    ("t_tree_young", 2000),
];

const FOREST: &[Component] = &[
    (12, &[("t_region_tree", 128)]),
    (10, &[("t_region_shrub", 100), ("f_region_weed", 20)]),
    (
        80,
        &[
            ("t_trunk", 128),
            ("t_dirtmound", 128),
            ("f_boulder_small", 128),
            ("f_rubble_rock", 32),
            ("f_boulder_medium", 8),
            ("f_boulder_large", 1),
            ("t_pit", 1),
            ("t_pit_shallow", 1),
        ],
    ),
];

const THICK: &[Component] = &[
    (5, &[("t_region_tree", 100)]),
    (5, &[("t_region_shrub", 100), ("f_region_weed", 20)]),
    (
        64,
        &[
            ("t_trunk", 64),
            ("t_dirtmound", 64),
            ("f_boulder_small", 32),
            ("f_rubble_rock", 32),
            ("f_boulder_medium", 16),
            ("f_boulder_large", 4),
            ("t_pit", 1),
            ("t_pit_shallow", 1),
        ],
    ),
];

const WATER: &[Component] = &[
    (
        45,
        &[
            ("t_tree_elm", 128),
            ("t_tree_cottonwood", 32),
            ("t_tree_young", 128),
            ("t_tree_birch", 16),
            ("t_tree", 12),
            ("t_tree_pine", 64),
            ("t_tree_maple", 32),
            ("t_tree_willow", 32),
            ("t_tree_hickory", 8),
            ("t_tree_walnut", 4),
            ("t_tree_chestnut", 4),
            ("t_tree_hazelnut", 2),
            ("t_tree_beech", 2),
            ("t_tree_blackjack", 8),
            ("t_tree_coffee", 2),
            ("t_tree_apple", 2),
            ("t_tree_apricot", 2),
            ("t_tree_cherry", 2),
            ("t_tree_juniper", 2),
            ("t_tree_peach", 2),
            ("t_tree_pear", 2),
            ("t_tree_plum", 2),
            ("t_tree_elderberry", 2),
            ("t_tree_mulberry", 2),
            ("t_tree_deadpine", 64),
            ("t_tree_hickory_dead", 64),
            ("t_tree_dead", 96),
            ("t_tree_cacao", 1),
            ("t_tree_coca", 1),
        ],
    ),
    (15, &[("t_region_shrub", 80), ("f_region_weed", 30)]),
    (
        75,
        &[
            ("t_trunk", 1),
            ("f_boulder_small", 2),
            ("f_boulder_medium", 1),
        ],
    ),
    (
        2,
        &[("t_swater_sh", 12), ("t_swater_dp", 1), ("t_water_sh", 6)],
    ),
];

impl Biome {
    fn named(id: &str) -> Option<Self> {
        match id {
            "forest" => Some(Self::Forest),
            "forest_thick" => Some(Self::Thick),
            "forest_water" => Some(Self::Water),
            _ => None,
        }
    }

    /// BN `sparseness_adjacency_factor`.
    fn factor(self) -> i32 {
        match self {
            Self::Forest => 3,
            Self::Thick => 4,
            Self::Water => 2,
        }
    }

    fn groundcover(self) -> &'static str {
        match self {
            Self::Water => "t_region_groundcover_swamp",
            _ => "t_region_groundcover_forest",
        }
    }

    fn components(self) -> &'static [Component] {
        match self {
            Self::Forest => FOREST,
            Self::Thick => THICK,
            Self::Water => WATER,
        }
    }

    /// `forest_biome::pick`: the first component that passes its `one_in` gives the feature.
    fn pick(self, rng: &mut Random) -> Option<&'static str> {
        let (_, types) = self
            .components()
            .iter()
            .find(|&&(chance, _)| rng.below(u64::from(chance)) == 0)?;
        let total: u32 = types.iter().map(|&(_, n)| n).sum();
        let mut draw = rng.below(u64::from(total)) as u32;
        types.iter().find_map(|&(id, n)| {
            if draw < n {
                Some(id)
            } else {
                draw -= n;
                None
            }
        })
    }
}

/// BN's `cumulative.lower_bound(rng(0, 1000000))`, with the default filling up to a million.
fn covered(table: &'static [(&'static str, u64)], rng: &mut Random) -> &'static str {
    let draw = rng.below(1_000_001);
    let mut total = 0;
    table
        .iter()
        .find(|&&(_, n)| {
            total += n;
            draw <= total
        })
        .map_or(COVER_DEFAULT, |&(id, _)| id)
}

/// Rivers, lakes and their bridges, which a river shore does not touch with ground.
fn wet(id: Option<&str>) -> bool {
    id.is_some_and(|id| {
        ["river", "lake", "bridge_under", "bridgehead_ground", "dam"]
            .iter()
            .any(|start| id.starts_with(start))
            || id == "bridge"
    })
}

/// Terrain or furniture, as BN's `ter_or_furn_set`.
fn put(canvas: &mut Canvas, p: Point, id: &str) {
    let catalog = canvas.catalog;
    let tile = &mut canvas.tiles[index(p, canvas.size.0)];
    if let Some(terrain) = catalog.terrain(id) {
        tile.terrain = Some(terrain);
    } else if let Some(furniture) = catalog.furniture(id) {
        tile.furniture = Some(furniture);
    }
}

fn all() -> impl Iterator<Item = Point> {
    super::paint::points((SECTOR_SIZE, SECTOR_SIZE))
}

/// BN `rng(low, high)` for small non-negative numbers.
fn between(rng: &mut Random, low: i32, high: i32) -> i32 {
    low + rng.below((high - low + 1) as u64) as i32
}

fn grass_or_dirt(rng: &mut Random) -> &'static str {
    if rng.below(4) == 0 {
        "t_grass"
    } else {
        "t_dirt"
    }
}

fn clay_or_sand(rng: &mut Random) -> &'static str {
    if rng.below(16) == 0 {
        "t_alluvial_deposit"
    } else if rng.below(16) == 0 {
        "t_sand"
    } else {
        "t_clay"
    }
}

/// `place_items(group, 60, whole section)` of the field and the forest.
fn litter(group: &str) -> Result<ItemPlacement> {
    let last = SECTOR_SIZE - 1;
    Ok(serde_json::from_value(
        json!({"item": group, "chance": 60, "x": [0, last], "y": [0, last]}),
    )?)
}

impl Ground {
    pub(super) fn named(id: &str) -> Option<Self> {
        match id {
            "field" => Some(Self::Field),
            "river_shore" => Some(Self::RiverShore),
            "lake_surface" => Some(Self::Lake),
            id => Biome::named(id).map(Self::Forest),
        }
    }

    fn items(self) -> Option<&'static str> {
        match self {
            Self::Field => Some("field"),
            Self::Forest(_) => Some("forest"),
            Self::RiverShore | Self::Lake => None,
        }
    }

    /// Whether the catalog has everything that this ground can place.
    pub(super) fn check(self, catalog: Known) -> Result<()> {
        let mut ids: Vec<&str> = Vec::new();
        match self {
            Self::Field => {
                ids.push("t_region_groundcover");
                ids.push(COVER_DEFAULT);
                ids.extend(OTHER.iter().chain(BOOSTED).map(|&(id, _)| id));
            }
            Self::Forest(_) => {
                // A blend takes features of every forest.
                for biome in [Biome::Forest, Biome::Thick, Biome::Water] {
                    ids.push(biome.groundcover());
                    let types = biome.components().iter().flat_map(|c| c.1);
                    ids.extend(types.map(|&(id, _)| id));
                }
                ids.push("f_region_water_plant");
            }
            Self::Lake => ids.push("t_water_dp"),
            Self::RiverShore => ids.extend([
                "t_water_moving_dp",
                "t_water_moving_sh",
                "t_grass",
                "t_dirt",
                "t_alluvial_deposit",
                "t_sand",
                "t_clay",
            ]),
        }
        for id in ids {
            catalog
                .terrain(id)
                .or_else(|| catalog.furniture(id))
                .with_context(|| format!("unknown ground {id}"))?;
        }
        if let Some(group) = self.items() {
            litter(group)?.validate(Some((SECTOR_SIZE, SECTOR_SIZE)), catalog)?;
        }
        Ok(())
    }

    /// Paint a whole section. The canvas must be one section large.
    pub(super) fn draw(
        self,
        canvas: &mut Canvas,
        around: &Neighbors,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<()> {
        match self {
            Self::Field => {
                let boosted = BOOST > rng.below(1_000_001);
                let coverage = if boosted { BOOSTED_COVERAGE } else { COVERAGE };
                // One dominant plant for a boosted field.
                let dominant = covered(BOOSTED, rng);
                for p in all() {
                    put(canvas, p, "t_region_groundcover");
                    if coverage > rng.below(1_000_001) {
                        let id = if boosted && BOOSTED_OTHER > rng.below(1_000_001) {
                            dominant
                        } else {
                            covered(OTHER, rng)
                        };
                        put(canvas, p, id);
                    }
                }
            }
            Self::Forest(biome) => forest(biome, canvas, around, rng),
            Self::RiverShore => river_shore(canvas, around, rng),
            Self::Lake => all().for_each(|p| put(canvas, p, "t_water_dp")),
        }
        if let Some(group) = self.items() {
            litter(group)?.roll(None, canvas.catalog, rng, out)?;
        }
        Ok(())
    }
}

/// `mapgen_forest`: features of this forest and of its forest neighbors, thinned out toward
/// neighbors that are no forest.
fn forest(own: Biome, canvas: &mut Canvas, around: &Neighbors, rng: &mut Random) {
    let sides: [Option<Biome>; 4] =
        std::array::from_fn(|side| around.toward(side).and_then(Biome::named));
    let factor = own.factor();
    // North, east, south, west: the own factor plus the one of the neighbor.
    let [n, e, s, w] = sides.map(|side| factor + side.map_or(0, Biome::factor));
    let max = Biome::Thick.factor();
    for p in all() {
        put(canvas, p, own.groundcover());
    }
    for x in 0..SIDE {
        for y in 0..SIDE {
            let drawn = [Biome::Forest, Biome::Thick, Biome::Water].map(|b| (b, b.pick(rng)));
            let of = |biome: Option<Biome>| {
                biome.and_then(|b| drawn.iter().find(|d| d.0 == b).and_then(|d| d.1))
            };
            let [north, east, south, west] = sides.map(of);
            let this = of(Some(own));
            let west_weight = (MARGIN - x).max(0);
            let east_weight = (x - (SIDE - MARGIN) + 1).max(0);
            let north_weight = (MARGIN - y).max(0);
            let south_weight = (y - (SIDE - MARGIN) + 1).max(0);
            let pool: Vec<(Option<&str>, i32)> = if x < MARGIN {
                if y < MARGIN {
                    // BN gives the own feature of this corner a weight of one.
                    vec![
                        (None, 3 * max - (n + w + factor * 2)),
                        (this, 1),
                        (west, west_weight),
                        (north, north_weight),
                    ]
                } else if y > SIDE - MARGIN {
                    vec![
                        (None, 3 * max - (s + w + factor * 2)),
                        (this, factor),
                        (west, west_weight),
                        (south, south_weight),
                    ]
                } else {
                    vec![
                        (None, 2 * max - (w + factor * 2)),
                        (this, factor),
                        (west, west_weight),
                    ]
                }
            } else if x > SIDE - MARGIN {
                if y < MARGIN {
                    vec![
                        (None, 3 * max - (n + e + factor * 2)),
                        (this, factor),
                        (east, east_weight),
                        (north, north_weight),
                    ]
                } else if y > SIDE - MARGIN {
                    vec![
                        (None, 3 * max - (s + e + factor * 2)),
                        (this, factor),
                        (east, east_weight),
                        (south, south_weight),
                    ]
                } else {
                    vec![
                        (None, 2 * max - (e + factor * 2)),
                        (this, factor),
                        (east, east_weight),
                    ]
                }
            } else if y < MARGIN {
                vec![
                    (None, 2 * max - (n + factor * 2)),
                    (this, factor),
                    (north, north_weight),
                ]
            } else if y > SIDE - MARGIN {
                vec![
                    (None, 2 * max - (s + factor * 2)),
                    (this, factor),
                    (south, south_weight),
                ]
            } else {
                vec![(None, max - factor * 2), (this, factor)]
            };
            // BN's weighted list drops entries without a positive weight.
            let total: i32 = pool.iter().map(|&(_, weight)| weight.max(0)).sum();
            if total == 0 {
                continue;
            }
            let mut draw = rng.below(total as u64) as i32;
            let picked = pool.iter().find(|&&(_, weight)| {
                let weight = weight.max(0);
                let hit = draw < weight;
                draw -= weight;
                hit
            });
            let Some(&(Some(id), _)) = picked else {
                continue;
            };
            let p = Point {
                x: x as u16,
                y: y as u16,
            };
            put(canvas, p, id);
            if id == "t_water_sh" && rng.below(2) == 0 {
                put(canvas, p, "f_region_water_plant");
            }
        }
    }
}

/// `mapgen_river_shore`: deep water with banks toward the neighbors that are ground.
fn river_shore(canvas: &mut Canvas, around: &Neighbors, rng: &mut Random) {
    let size = (SECTOR_SIZE, SECTOR_SIZE);
    for p in all() {
        put(canvas, p, "t_water_moving_dp");
    }
    let ground: [bool; 8] = std::array::from_fn(|at| !wet(around.toward(at)));
    // Draw along the north edge and turn the square toward its side.
    let turned = |x: i32, y: i32, side: usize| {
        let p = Point {
            x: x as u16,
            y: y as u16,
        };
        rotate(p, size, side as u16)
    };
    for side in (0..4).filter(|&side| ground[side]) {
        for x in 0..SIDE {
            let mut edge = between(rng, 1, 3);
            let shallow = between(rng, 4, 6);
            let bank = grass_or_dirt(rng);
            for y in 0..=edge {
                put(canvas, turned(x, y, side), bank);
            }
            if rng.below(20) == 0 {
                edge += 1;
                put(canvas, turned(x, edge, side), clay_or_sand(rng));
            }
            edge += 1;
            for y in edge.min(shallow)..=edge.max(shallow) {
                put(canvas, turned(x, y, side), "t_water_moving_sh");
            }
        }
    }
    // Bite a corner unless a bank runs there already.
    for side in 0..4 {
        if !ground[side + 4] || ground[side] || ground[(side + 1) % 4] {
            continue;
        }
        let north = between(rng, 16, 18);
        let east = between(rng, 4, 8);
        for x in north..SIDE {
            for y in 0..east {
                let edge = (SIDE - x) * (SIDE - x) + y * y;
                let id = if edge <= 8 {
                    grass_or_dirt(rng)
                } else if edge == 9 && rng.below(20) == 0 {
                    clay_or_sand(rng)
                } else if edge <= 36 {
                    "t_water_moving_sh"
                } else {
                    continue;
                };
                put(canvas, turned(x, y, side), id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mapgen::paint::Tile, Catalog};

    fn catalog() -> Catalog {
        let terrain: Vec<_> = [
            "t_water_moving_dp",
            "t_water_moving_sh",
            "t_grass",
            "t_dirt",
            "t_alluvial_deposit",
            "t_sand",
            "t_clay",
        ]
        .into_iter()
        .map(|id| json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":2}))
        .collect();
        Catalog::from_json(&serde_json::to_string(&terrain).unwrap()).unwrap()
    }

    fn shore(catalog: &Catalog, around: &Neighbors) -> Vec<String> {
        let mut canvas = Canvas {
            catalog,
            size: (SECTOR_SIZE, SECTOR_SIZE),
            tiles: vec![
                Tile {
                    radiation: 0,
                    blood: 0,
                    terrain: None,
                    trap: None,
                    furniture: None
                };
                usize::from(SECTOR_SIZE).pow(2)
            ],
        };
        river_shore(&mut canvas, around, &mut Random(7));
        canvas
            .tiles
            .iter()
            .map(|t| t.terrain.unwrap().id.clone())
            .collect()
    }

    /// What: a river shore has banks only toward neighbors that are ground. Why: BN
    /// `mapgen_river_shore` draws one to three tiles of grass or dirt there and four to six
    /// of shallow water. How: water all around, then ground to the west only.
    #[test]
    fn banks_face_the_ground() {
        let data = catalog();
        let mut around = Neighbors::default();
        for side in ["north", "east", "south", "west"] {
            around.set(side, "river_center");
        }
        for corner in ["north_east", "south_east", "south_west", "north_west"] {
            around.set(corner, "bridge_under");
        }
        assert!(shore(&data, &around)
            .iter()
            .all(|id| id == "t_water_moving_dp"));
        around.set("west", "road");
        let map = shore(&data, &around);
        let at = |x: usize, y: usize| map[y * usize::from(SECTOR_SIZE) + x].as_str();
        for y in 0..usize::from(SECTOR_SIZE) {
            assert!(
                matches!(at(0, y), "t_grass" | "t_dirt"),
                "{y}: {}",
                at(0, y)
            );
            assert_eq!(at(4, y), "t_water_moving_sh");
            assert_eq!(at(8, y), "t_water_moving_dp");
        }
    }

    /// What: the builtin names that `predecessor_mapgen` may use. Why: a record with another
    /// name must stay unsupported instead of getting a wrong ground. How: each name and one
    /// that CRT does not draw.
    #[test]
    fn only_known_grounds_are_drawn() {
        for name in [
            "field",
            "forest",
            "forest_thick",
            "forest_water",
            "river_shore",
            "lake_surface",
        ] {
            assert!(Ground::named(name).is_some(), "{name}");
        }
        assert_eq!(Ground::named("lake_bed"), None);
    }
}
