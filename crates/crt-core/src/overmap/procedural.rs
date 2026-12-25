//! The underground that no map record describes: a plan made from the seed
//! alone, so every visit and every restore draws the same floors. One region is
//! one 24×24 section. Games before `W_MAPGEN_LEVELS` have none of it.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};

use super::{Building, Frontier, LevelCoord, RegionCoord, RegionKind, SECTOR_SIZE};
use crate::{
    mapgen::linear_id, random::Random, world::gates, Catalog, Direction, GeneratedMap, Map,
    MapLibrary, Point, World,
};

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];
pub(super) const SEWER: i8 = -1;

/// A floor of the plan. The sides are north, east, south and west.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tunnel {
    Sewer { sides: [bool; 4], manhole: bool },
}

impl Tunnel {
    pub fn sides(self) -> [bool; 4] {
        match self {
            Self::Sewer { sides, .. } => sides,
        }
    }

    pub fn map_id(self) -> String {
        match self {
            Self::Sewer { sides, .. } => linear_id("sewer", sides),
        }
    }

    /// The name the client shows for the floor.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sewer { .. } => "sewer",
        }
    }

    /// The square of each side through which the channel goes on. It is the
    /// same on both sides of a boundary.
    fn lane(self) -> u16 {
        match self {
            Self::Sewer { .. } => SECTOR_SIZE / 2 - 1,
        }
    }
}

/// The square at `lane` along one side of a section.
fn boundary(direction: Direction, lane: u16) -> Option<Point> {
    let last = SECTOR_SIZE - 1;
    Some(match direction {
        Direction::North => Point { x: lane, y: 0 },
        Direction::East => Point { x: last, y: lane },
        Direction::South => Point { x: lane, y: last },
        Direction::West => Point { x: 0, y: lane },
        _ => return None,
    })
}

/// The sewers of one city.
#[derive(Debug, Default)]
struct Sewers {
    sides: BTreeMap<RegionCoord, [bool; 4]>,
    manholes: BTreeSet<RegionCoord>,
}

impl Sewers {
    fn join(&mut self, a: RegionCoord, b: RegionCoord) {
        for (side, direction) in SIDES.into_iter().enumerate() {
            if a.neighbor(direction) == Some(b) {
                self.sides.entry(a).or_default()[side] = true;
                self.sides.entry(b).or_default()[(side + 2) % 4] = true;
            }
        }
    }
}

impl Frontier {
    /// BN lays sewers from the middle of a city to the manholes of its
    /// streets. A random tree over the city's regions keeps every section
    /// joined, and a quarter of the other boundaries close loops.
    fn sewers(&self, hub: RegionCoord) -> Sewers {
        let mut open = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let cell = RegionCoord::new(hub.x.saturating_add(dx), hub.y.saturating_add(dy));
                // The valley and the lot of a chosen building keep their
                // own floors, and a bridge has no ground to dig.
                if cell != RegionCoord::VALLEY
                    && cell != Building::REGION
                    && self.bridge(cell).is_none()
                {
                    open.push(cell);
                }
            }
        }
        let mut plan = Sewers::default();
        if open.len() < 2 {
            return plan;
        }
        let mut rng = Random(self.region_seed(hub) ^ 0x7365_7765_7273);
        let start = if open.contains(&hub) {
            hub
        } else {
            open[rng.below(open.len() as u64) as usize]
        };
        let beside = |a: RegionCoord, b: RegionCoord| a.x.abs_diff(b.x) + a.y.abs_diff(b.y) == 1;
        let smallest = open.len().min(4);
        let size = smallest + rng.below((open.len() - smallest) as u64 + 1) as usize;
        let mut tree = vec![start];
        while tree.len() < size {
            let mut edges = Vec::new();
            for &a in &tree {
                let next = open.iter().filter(|&&b| beside(a, b) && !tree.contains(&b));
                edges.extend(next.map(|&b| (a, b)));
            }
            if edges.is_empty() {
                break;
            }
            let (from, to) = edges[rng.below(edges.len() as u64) as usize];
            plan.join(from, to);
            tree.push(to);
        }
        for (n, &a) in tree.iter().enumerate() {
            for &b in &tree[n + 1..] {
                if beside(a, b) && rng.below(4) == 0 {
                    plan.join(a, b);
                }
            }
        }
        // BN: every city starts with an intersection and a manhole.
        plan.manholes.insert(start);
        for &cell in &tree[1..] {
            if rng.below(3) == 0 {
                plan.manholes.insert(cell);
            }
        }
        plan
    }

    /// The floor of the plan at `coord`, if the game has one there.
    pub fn tunnel(&self, coord: LevelCoord) -> Option<Tunnel> {
        if !self.reaches(gates::W_MAPGEN_LEVELS) || coord.region == RegionCoord::VALLEY {
            return None;
        }
        match coord.z {
            SEWER if self.kind(coord.region) == RegionKind::City => {
                let plan = self.sewers(self.city_center(coord.region));
                Some(Tunnel::Sewer {
                    sides: *plan.sides.get(&coord.region)?,
                    manhole: plan.manholes.contains(&coord.region),
                })
            }
            _ => None,
        }
    }

    /// The square on the edge of a floor where its passage leads on.
    pub fn tunnel_gate(&self, coord: LevelCoord, direction: Direction) -> Option<Point> {
        let tunnel = self.tunnel(coord)?;
        let side = SIDES.iter().position(|&d| d == direction)?;
        if !tunnel.sides()[side] {
            return None;
        }
        boundary(direction, tunnel.lane())
    }

    pub(super) fn tunnel_map<'a>(
        &self,
        data: &'a Catalog,
        coord: LevelCoord,
        tunnel: Tunnel,
    ) -> Result<(World<'a>, u64)> {
        let seed = Random(
            self.region_seed(coord.region) ^ 0x7475_6e6e_656c_0000 ^ u64::from(coord.z as u8),
        )
        .next();
        let mut generated: GeneratedMap<'a> = match tunnel {
            Tunnel::Sewer { sides, manhole } => MapLibrary::sewer(data, sides, manhole, seed)?,
        };
        generated.map.set_elevation(coord.z);
        let world = World::from_sector(generated, seed)
            .with_context(|| format!("placing {}", tunnel.map_id()))?;
        Ok((world, seed))
    }
}

impl Map<'_> {
    /// Whether this floor comes from the plan. Its passages lead sideways, so
    /// it needs no stairs of its own.
    pub(super) fn is_tunnel(&self) -> bool {
        self.section
            .as_ref()
            .is_some_and(|s| s.map.starts_with("sewer_"))
    }
}

impl World<'_> {
    /// BN `vertical_move`: the cover above a ladder gives way from below and
    /// is left beside the hole.
    pub(crate) fn push_off_manhole_cover(&mut self, at: Point) -> Result<()> {
        self.reshape(at, false, "t_manhole")?;
        let beside = Direction::ALL
            .into_iter()
            .filter_map(|d| at.neighbor(d))
            .find(|&p| {
                self.map()
                    .at(p)
                    .is_some_and(|c| c.move_cost().is_some() && c.furniture.is_none())
            });
        // A full square keeps no second cover.
        let _ = self.place_single_by_id(beside.unwrap_or(at), "manhole_cover");
        Ok(())
    }
}
