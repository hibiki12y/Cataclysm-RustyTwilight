//! A small single-level region. Plan roads before generating the 24×24 local maps.
//! Sector generation depends on the plan and coordinates, never on the order of visits.

mod complex;
pub use complex::{Building, BuildingStart};
mod frontier;
pub(crate) mod geography;
pub(crate) use geography::SIZE;
pub use geography::{walking_path, PracticeGround, ScenarioStart};
pub(crate) mod levels;
mod procedural;
mod terrain;

pub(crate) use frontier::strip_omt_shape_suffix;
pub use frontier::{
    any_target, BridgePart, Frontier, FrontierRegion, OterMatch, RegionCoord, RegionKind,
    TerrainTarget,
};
pub use levels::{LevelCoord, LevelRegion, Vertical};
pub use procedural::Tunnel;

use serde::Deserialize;

use crate::{random::Random, Direction, Point};

pub use crate::mapgen::{SiteCatalog, SiteFloor, SiteSection, SiteStairs, SiteStart};

/// Width and height of a local map in squares, as in a single BN overmap terrain.
pub const SECTOR_SIZE: u16 = 24;
/// Width and height of this region in sectors.
pub const REGION_SIZE: u16 = 5;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Site {
    Shelter,
    Depot,
    Tower,
    Cabin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Landscape {
    Meadow,
    Woods,
    River,
    Bridge,
    Building(Site),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sector {
    pub landscape: Landscape,
    roads: [bool; 4],
    facing: u8,
}

impl Sector {
    /// A connection always has a matching exit in the neighboring sector.
    pub fn road(self, direction: Direction) -> bool {
        match direction {
            Direction::North => self.roads[0],
            Direction::East => self.roads[1],
            Direction::South => self.roads[2],
            Direction::West => self.roads[3],
            _ => false,
        }
    }

    /// Mirror the building and its driveway together into one of the four quadrants.
    fn orient(self, x: u16, y: u16) -> Point {
        let flip = |v, bit| {
            if self.facing & bit == 0 {
                v
            } else {
                SECTOR_SIZE - 1 - v
            }
        };
        Point {
            x: flip(x, 1),
            y: flip(y, 2),
        }
    }

    /// Convert a square in the unmirrored template to its absolute world position.
    fn square(self, sector: Point, x: u16, y: u16) -> Point {
        let local = self.orient(x, y);
        Point {
            x: sector.x * SECTOR_SIZE + local.x,
            y: sector.y * SECTOR_SIZE + local.y,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Overmap {
    seed: u64,
    horizontal_river: bool,
    sectors: [[Sector; REGION_SIZE as usize]; REGION_SIZE as usize],
}

impl Overmap {
    pub fn new(seed: u64) -> Self {
        let mut rng = Random(seed);
        let horizontal_river = rng.below(2) != 0;
        let mirror_x = rng.below(2) != 0;
        let mirror_y = rng.below(2) != 0;
        let orient = |x, y| {
            let x = if mirror_x { REGION_SIZE - 1 - x } else { x };
            let y = if mirror_y { REGION_SIZE - 1 - y } else { y };
            if horizontal_river {
                Point { x: y, y: x }
            } else {
                Point { x, y }
            }
        };
        let mut plan = Self {
            seed,
            horizontal_river,
            sectors: std::array::from_fn(|_| {
                std::array::from_fn(|_| Sector {
                    landscape: if rng.below(5) < 2 {
                        Landscape::Woods
                    } else {
                        Landscape::Meadow
                    },
                    roads: [false; 4],
                    facing: rng.below(4) as u8,
                })
            }),
        };

        // Lay out a river, two crossings, and a settlement on each bank.
        // Work in a north-south frame, then orient the whole network for this seed.
        let north = rng.below(2) as u16;
        let south = 3 + rng.below(2) as u16;
        for y in 0..REGION_SIZE {
            let crossing = y == north || y == south;
            plan.at_mut(orient(2, y)).landscape = if crossing {
                Landscape::Bridge
            } else {
                Landscape::River
            };
            if crossing {
                plan.link(orient(1, y), orient(3, y), true);
            }
        }
        for (inner, outer, sites) in [
            (1, 0, [Site::Depot, Site::Cabin, Site::Shelter]),
            (3, 4, [Site::Cabin, Site::Cabin, Site::Tower]),
        ] {
            let mut previous = orient(inner, north);
            for (site, y) in
                sites
                    .into_iter()
                    .zip([rng.below(2) as u16, 2, 3 + rng.below(2) as u16])
            {
                let x = if rng.below(2) == 0 { inner } else { outer };
                let sector = orient(x, y);
                plan.at_mut(sector).landscape = Landscape::Building(site);
                plan.link(previous, sector, rng.below(2) == 0);
                previous = sector;
            }
            plan.link(previous, orient(inner, south), rng.below(2) == 0);
        }
        plan
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn sector(&self, pos: Point) -> Option<&Sector> {
        self.sectors
            .get(usize::from(pos.y))?
            .get(usize::from(pos.x))
    }

    pub fn sector_of(square: Point) -> Point {
        Point {
            x: square.x / SECTOR_SIZE,
            y: square.y / SECTOR_SIZE,
        }
    }

    /// Local-map center of a building. Cabins can appear in several sectors.
    pub fn landmark(&self, site: Site) -> Option<Point> {
        for (y, row) in self.sectors.iter().enumerate() {
            for (x, sector) in row.iter().enumerate() {
                if sector.landscape == Landscape::Building(site) {
                    let pos = Point {
                        x: x as u16,
                        y: y as u16,
                    };
                    return Some(sector.square(pos, 5, 5));
                }
            }
        }
        None
    }

    fn at_mut(&mut self, p: Point) -> &mut Sector {
        &mut self.sectors[usize::from(p.y)][usize::from(p.x)]
    }

    fn link(&mut self, mut from: Point, to: Point, horizontal_first: bool) {
        use Direction::*;
        while from != to {
            let (direction, index) = if from.y == to.y || (horizontal_first && from.x != to.x) {
                if from.x < to.x {
                    (East, 1)
                } else {
                    (West, 3)
                }
            } else if from.y < to.y {
                (South, 2)
            } else {
                (North, 0)
            };
            self.at_mut(from).roads[index] = true;
            from = from.neighbor(direction).expect("step between sectors");
            self.at_mut(from).roads[(index + 2) % 4] = true;
        }
    }
}
