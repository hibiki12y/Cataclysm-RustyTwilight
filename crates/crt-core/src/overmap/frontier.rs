//! A coordinate selects one reproducible map. Planning and generation never
//! depend on how many other regions have already been visited.

mod reveal;
pub(super) mod roads;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{levels::closest, Overmap, Vertical, REGION_SIZE, SECTOR_SIZE};
use crate::{
    random::Random, world::gates, Catalog, Direction, Distance, GeneratedMap, Map, MapLibrary,
    Point, Surroundings, Wave, World,
};

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];
const WORLD: u16 = REGION_SIZE * SECTOR_SIZE;
/// Draws of the same extra before a region goes without it.
const EXTRA_TRIES: usize = 4;

fn side(direction: Direction) -> Option<usize> {
    SIDES.iter().position(|&d| d == direction)
}

/// Signed coordinates outside the original 120×120 valley. Each other
/// coordinate identifies a single 24×24 section, not an absolute square.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(deny_unknown_fields)]
pub struct RegionCoord {
    pub x: i32,
    pub y: i32,
}

impl RegionCoord {
    pub const VALLEY: Self = Self::new(0, 0);

    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn neighbor(self, direction: Direction) -> Option<Self> {
        use Direction::*;
        let (dx, dy) = match direction {
            North => (0, -1),
            East => (1, 0),
            South => (0, 1),
            West => (-1, 0),
            _ => return None,
        };
        Some(Self::new(self.x.checked_add(dx)?, self.y.checked_add(dy)?))
    }

    pub fn zone_id(self) -> String {
        if self == Self::VALLEY {
            return "valley".into();
        }
        format!("frontier/{}/{}", self.x, self.y)
    }

    /// Reject aliases such as frontier/00/-0. A parked map must have one key.
    pub fn from_zone_id(id: &str) -> Option<Self> {
        if id == "valley" {
            return Some(Self::VALLEY);
        }
        let (x, y) = id.strip_prefix("frontier/")?.split_once('/')?;
        let coord = Self::new(x.parse().ok()?, y.parse().ok()?);
        (coord.zone_id() == id).then_some(coord)
    }

    fn bits(self) -> u64 {
        u64::from(self.x as u32) | (u64::from(self.y as u32) << 32)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionKind {
    Valley,
    City,
    Road,
    Wilderness,
    Special,
}

impl RegionKind {
    /// Ground-level sites with room for through traffic. Try each at most
    /// once in a seeded order, then use an open BN crossroads as a fallback.
    fn candidates(self) -> &'static [&'static str] {
        match self {
            Self::Valley => &[],
            Self::City => &[
                "house_01",
                "house_02",
                "house_06",
                "house_15",
                "house_library",
                "house_gardener",
                "office_doctor_1",
                "s_library",
                "s_library_1",
                "s_clothes_1",
                "s_clothes_2",
                "park",
                "publicgarden",
                "cs_market_small",
                "cs_public_space",
                "cs_public_art_piece",
                "emptycommerciallot",
            ],
            Self::Road => &[
                "4way_road",
                "dirtroad",
                "dirtroad1_aban1",
                "dirtroad2_aban1",
                "railroad_level_crossing",
                "s_restparking_1",
                "s_restparking_2",
                "s_reststop_1",
                "s_reststop_2",
            ],
            Self::Wilderness => &[
                "forest_aban1",
                "campsite",
                "campsite_a",
                "campsite_cabin_incomplete",
                "pond_forest",
                "pond_field",
                "cabin",
                "cabin_2",
                "hunter_shack_1",
                "orchard_tree_apple",
                "rural_house1",
                "rural_house2",
                "barn_aban1",
                "farm_2",
                "hayfield_straight",
                "hayfield_end",
            ],
            Self::Special => &[
                "cave",
                "pump_station_2",
                "wind_turbine_ground",
                "paintball_field",
                "central_lab_surface_plaza",
                "central_lab_surface_utilities",
                "abandonedwarehouse_3",
                "abandonedwarehouse_4",
                "cemetery_small",
            ],
        }
    }
}

/// The id and seed select the original BN record. Modified squares record
/// only changes required to connect its streets to neighboring regions.
#[derive(Debug)]
pub struct FrontierRegion<'a> {
    pub coord: RegionCoord,
    pub seed: u64,
    pub kind: RegionKind,
    pub map_id: String,
    pub generated: GeneratedMap<'a>,
    pub modified: Vec<Point>,
    /// The map extra that changed the finished section.
    pub extra: Option<String>,
    roads: [bool; 4],
}

impl FrontierRegion<'_> {
    pub fn road(&self, direction: Direction) -> bool {
        side(direction).is_some_and(|index| self.roads[index])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Frontier {
    seed: u64,
    /// The rules of the game. None gives the maps of games without them.
    wave: Option<Wave>,
}

impl Frontier {
    pub const fn new(seed: u64) -> Self {
        Self { seed, wave: None }
    }

    /// The rules decide whether a new region rolls a map extra.
    pub const fn with_wave(self, wave: Option<Wave>) -> Self {
        Self { wave, ..self }
    }

    pub(crate) fn world_seed(&self) -> u64 {
        self.seed
    }

    pub fn region_seed(&self, coord: RegionCoord) -> u64 {
        if coord == RegionCoord::VALLEY {
            return self.seed;
        }
        Random(self.seed ^ Random(coord.bits()).next() ^ 0x6672_6f6e_7469_6572).next()
    }

    /// Each seven-region strip has one continuous arterial. The offset is
    /// shared along its entire length. The central two roads meet at the valley.
    fn offsets(&self, coord: RegionCoord) -> (i64, i64) {
        let distance = |v: i32, salt| {
            let v = i64::from(v);
            let band = (v + 3).div_euclid(7);
            let shift = if band == 0 {
                0
            } else {
                Random(self.seed ^ salt ^ band as u64).below(3) as i64 - 1
            };
            v - 7 * band - shift
        };
        (
            distance(coord.x, 0x5174_89a3),
            distance(coord.y, 0xb8cd_f371),
        )
    }

    /// Center of the three-by-three city in this arterial strip.
    pub(crate) fn city_center(&self, coord: RegionCoord) -> RegionCoord {
        let (x, y) = self.offsets(coord);
        RegionCoord::new(
            coord.x.saturating_sub(x as i32),
            coord.y.saturating_sub(y as i32),
        )
    }

    pub fn kind(&self, coord: RegionCoord) -> RegionKind {
        if coord == RegionCoord::VALLEY {
            return RegionKind::Valley;
        }
        let (dx, dy) = self.offsets(coord);
        if dx.abs() <= 1 && dy.abs() <= 1 {
            RegionKind::City
        } else if dx == 0 || dy == 0 {
            RegionKind::Road
        } else if Random(self.region_seed(coord) ^ 0x7369_7465).below(7) == 0 {
            RegionKind::Special
        } else {
            RegionKind::Wilderness
        }
    }

    /// Roads use shared, undirected boundaries. Non-road edges remain
    /// walkable as paths between sites.
    pub fn road(&self, coord: RegionCoord, direction: Direction) -> bool {
        let Some(other) = coord.neighbor(direction) else {
            return false;
        };
        let (dx, dy) = self.offsets(coord);
        let arterial = match direction {
            Direction::North | Direction::South => dx == 0,
            _ => dy == 0,
        };
        arterial || self.kind(coord) == RegionKind::City && self.kind(other) == RegionKind::City
    }

    /// Exit in the direction of movement. For a 24×24 pair the transverse
    /// coordinate is derived from the shared boundary, so both sides agree.
    pub fn exit(&self, coord: RegionCoord, map: &Map, direction: Direction) -> Option<Point> {
        coord.neighbor(direction)?;
        let point = if coord == RegionCoord::VALLEY {
            if (map.width(), map.height()) != (WORLD, WORLD) {
                return None;
            }
            roads::valley_exit(self.seed, map, direction)?
        } else {
            if (map.width(), map.height()) != (SECTOR_SIZE, SECTOR_SIZE) {
                return None;
            }
            self.gate(coord, direction)?
        };
        map.at(point)
            .filter(|cell| roads::safe(*cell))
            .map(|_| point)
    }

    /// Arrival on the destination map after moving in the given direction.
    pub fn entry(&self, coord: RegionCoord, map: &Map, direction: Direction) -> Option<Point> {
        self.exit(coord, map, SIDES[(side(direction)? + 2) % 4])
    }

    pub fn generate<'a>(
        &self,
        catalog: &'a Catalog,
        maps: &MapLibrary,
        coord: RegionCoord,
    ) -> Result<FrontierRegion<'a>> {
        let seed = self.region_seed(coord);
        let kind = self.kind(coord);
        let roads = SIDES.map(|d| self.road(coord, d));
        if kind == RegionKind::Valley {
            let map = Overmap::new(seed).generate(catalog)?;
            for direction in SIDES {
                self.exit(coord, &map, direction)
                    .with_context(|| format!("no valley exit toward {direction:?}"))?;
            }
            return Ok(FrontierRegion {
                coord,
                seed,
                kind,
                map_id: "valley".into(),
                generated: GeneratedMap {
                    map,
                    spawns: Vec::new(),
                },
                modified: Vec::new(),
                extra: None,
                roads,
            });
        }
        let mut rng = Random(seed ^ 0x6275_696c_6469_6e67);
        let mut candidates = kind.candidates().to_vec();
        for n in (2..=candidates.len()).rev() {
            candidates.swap(n - 1, rng.below(n as u64) as usize);
        }
        if !candidates.contains(&"4way_road") {
            candidates.push("4way_road");
        }
        let mut failure = None;
        for id in candidates {
            let attempt = || -> Result<_> {
                let mut generated = maps.build_populated(catalog, id, seed)?;
                let gates = SIDES.map(|d| self.gate(coord, d));
                let modified = roads::connect(&mut generated, gates, roads)?;
                let first = gates.into_iter().flatten().next().context("no entrances")?;
                // Check actual placements, including stack overflow and pack
                // spreading, before committing to an id. No side gets priority.
                let check = World::from_frontier(
                    GeneratedMap {
                        map: generated.map.clone(),
                        spawns: generated.spawns.clone(),
                    },
                    seed,
                    first,
                )?;
                ensure!(check.unplaced_monsters() == 0, "crowded site");
                for p in gates.into_iter().flatten() {
                    ensure!(
                        check.items_at(p).is_empty()
                            && !check.monsters().iter().any(|m| m.position == p),
                        "occupied entrance"
                    );
                }
                Ok(FrontierRegion {
                    coord,
                    seed,
                    kind,
                    map_id: id.to_owned(),
                    generated,
                    modified,
                    extra: None,
                    roads,
                })
            };
            match attempt() {
                Ok(region) => return self.add_extra(catalog, maps, region),
                Err(e) => failure = Some(e),
            }
        }
        bail!(
            "no suitable BN site at {coord:?}: {:#}",
            failure.context("empty site list")?
        )
    }

    /// BN rolls a map extra once the map of a tile is finished, so the extra never changes
    /// which map a region has. An extra that would close the way is left out.
    fn add_extra<'a>(
        &self,
        catalog: &'a Catalog,
        maps: &MapLibrary,
        mut region: FrontierRegion<'a>,
    ) -> Result<FrontierRegion<'a>> {
        let Some(wave) = self.wave.filter(|w| w.reaches(gates::W_EXTRAS_CORE)) else {
            return Ok(region);
        };
        // Without the tables a restore would build other maps than the game did.
        ensure!(maps.has_extras(), "map extras need the start maps");
        let Some(mut extra) = maps.choose_extra(&region.map_id, region.seed) else {
            return Ok(region);
        };
        let around = Surroundings {
            roads: region.roads,
            forest: SIDES.map(|d| {
                let other = region.coord.neighbor(d);
                other.is_some_and(|c| self.kind(c) == RegionKind::Wilderness)
            }),
            gates: SIDES.map(|d| self.gate(region.coord, d)),
        };
        let gates = around.gates;
        let first = gates.into_iter().flatten().next().context("no entrances")?;
        let stairs = |map: &Map<'_>| {
            [Vertical::Up, Vertical::Down]
                .map(|dir| closest(map, Point { x: 0, y: 0 }, dir, Distance::default()))
        };
        let mut seeds = Random(extra.seed);
        for _ in 0..EXTRA_TRIES {
            extra.seed = seeds.next();
            let attempt = || -> Result<_> {
                let Some(generated) =
                    maps.apply_extra(catalog, &region.generated, &extra, around, wave)?
                else {
                    return Ok(None);
                };
                ensure!(
                    roads::open(&generated.map, gates),
                    "extra closes an entrance"
                );
                ensure!(
                    stairs(&generated.map) == stairs(&region.generated.map),
                    "extra changes the stairs"
                );
                let copy = GeneratedMap {
                    map: generated.map.clone(),
                    spawns: generated.spawns.clone(),
                };
                // BN drops a monster without a free square, so packs may be crowded.
                let check = World::from_frontier(copy, region.seed, first)?;
                for p in gates.into_iter().flatten() {
                    ensure!(
                        check.items_at(p).is_empty()
                            && !check.monsters().iter().any(|m| m.position == p),
                        "occupied entrance"
                    );
                }
                Ok(Some(generated))
            };
            match attempt() {
                Ok(Some(generated)) => {
                    region.generated = generated;
                    region.extra = Some(extra.id);
                    break;
                }
                Ok(None) => break,
                Err(_) => {}
            }
        }
        Ok(region)
    }
}
