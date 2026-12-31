//! A connected, multi-section BN building can occupy the region east of
//! the valley. Use the original floor offsets when pairing its stairwells.
mod assignments;
mod hub;
mod laboratory;
mod lumbermill;
mod scenario;
mod shaft;
pub use scenario::BuildingStart;

use super::{
    levels::closest, Direction, LevelCoord, RegionCoord, SiteCatalog, SiteSection, Vertical,
    SECTOR_SIZE,
};
use crate::{Catalog, MapLibrary, Point, World, WorldSnapshot, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

const SIDES: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

struct Floor<'a> {
    offset: [i32; 2],
    sections: Vec<SiteSection>,
    initial: World<'a>,
}

impl Floor<'_> {
    fn project(&self, p: Point, other: &Self) -> Option<Point> {
        let shift = |n: u16, i: usize| {
            let offset = i64::from(self.offset[i]) - i64::from(other.offset[i]);
            u16::try_from(i64::from(n) + offset * i64::from(SECTOR_SIZE)).ok()
        };
        Some(Point {
            x: shift(p.x, 0)?,
            y: shift(p.y, 1)?,
        })
    }
}

/// Pristine maps are shared by mission clones. A second visit always uses
/// the parked world rather than generating another copy of the supplies.
pub struct Building<'a> {
    pub id: String,
    pub seed: u64,
    floors: BTreeMap<i8, Floor<'a>>,
    gates: [Option<Point>; 4],
    // Some route sites remain open without an active assignment.
    encounter: Option<(RegionCoord, Option<String>)>,
}

fn gate(world: &World<'_>, dir: Direction, connected: &impl Fn(Point) -> bool) -> Option<Point> {
    let map = world.map();
    let along_x = matches!(dir, Direction::North | Direction::South);
    let n = if along_x { map.width() } else { map.height() };
    gate_near(world, dir, n / 2, connected)
}

/// The free boundary square closest to a lane.
fn gate_near(
    world: &World<'_>,
    dir: Direction,
    lane: u16,
    connected: &impl Fn(Point) -> bool,
) -> Option<Point> {
    let map = world.map();
    let along_x = matches!(dir, Direction::North | Direction::South);
    let n = if along_x { map.width() } else { map.height() };
    let mut lanes = (1..n - 1).collect::<Vec<_>>();
    lanes.sort_by_key(|v| v.abs_diff(lane));
    lanes
        .into_iter()
        .map(|v| match dir {
            Direction::North => Point { x: v, y: 0 },
            Direction::South => Point {
                x: v,
                y: map.height() - 1,
            },
            Direction::West => Point { x: 0, y: v },
            Direction::East => Point {
                x: map.width() - 1,
                y: v,
            },
            _ => unreachable!("cardinal boundary"),
        })
        .find(|&p| {
            map.at(p).is_some_and(super::frontier::roads::safe)
                && world.items_at(p).is_empty()
                && world.monsters().iter().all(|m| m.position != p)
                && map.initial_fields().iter().all(|f| f.position != p)
                && connected(p)
        })
}

impl<'a> Building<'a> {
    pub const REGION: RegionCoord = RegionCoord::new(1, 0);

    pub fn new(
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        seed: u64,
    ) -> Result<Self> {
        Self::from_site(sites, data, maps, id, seed, false)
    }

    fn from_site(
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        seed: u64,
        outside: bool,
    ) -> Result<Self> {
        let make = |z| -> Result<Floor<'a>> {
            let layer = sites.build_floor(data, maps, id, z, seed)?;
            Ok(Floor {
                initial: if id == "Necropolis" {
                    World::from_vault(layer.generated, seed)?
                } else if outside && z == 0 {
                    // A sealed building must be approached from its outside
                    // gates. Keep all boarded windows and interior locks.
                    let y = if id == "Occupied Lumbermill" { 12 } else { 0 };
                    World::from_frontier(layer.generated, seed, Point { x: 0, y })?
                } else {
                    shaft::initial(layer.generated, id, z, seed)?
                },
                sections: layer.sections,
                offset: layer.offset,
            })
        };
        let ground = make(0)?;
        // A complete outside wall is common in the hospital. Only expose
        // edges connected to the actual walkable part of the ground floor.
        let gates = {
            let origin = if id == "Necropolis" {
                gate(&ground.initial, Direction::West, &|_| true).context("no vault approach")?
            } else {
                ground.initial.player()
            };
            let connected = ground.initial.map().connected_to(origin);
            SIDES.map(|dir| gate(&ground.initial, dir, &connected))
        };
        ensure!(gates[3].is_some(), "no connected west entrance to {id}");
        let mut floors = BTreeMap::from([(0, ground)]);
        for sign in [-1, 1] {
            for depth in 1..=10 {
                let z = sign * depth;
                let floor = match make(z) {
                    Ok(floor) => floor,
                    Err(e) if id == "Necropolis" && (-3..=-1).contains(&z) => {
                        return Err(e).with_context(|| format!("missing vault floor {z}"))
                    }
                    Err(_) => break,
                };
                floors.insert(z, floor);
            }
        }
        Ok(Self {
            id: id.to_owned(),
            seed,
            floors,
            gates,
            encounter: None,
        })
    }

    /// Place a single mapgen section requested by a shelter contact east of
    /// the valley. A closed western edge must never trap a visiting player.
    pub fn quest_section(
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        seed: u64,
    ) -> Result<Self> {
        let generated = maps.build_start(data, id, seed)?;
        let section = generated
            .map
            .section
            .clone()
            .context("missing quest section")?;
        let initial = World::from_sector(generated, seed)?;
        let gates = {
            let connected = initial.map().connected_to(initial.player());
            SIDES.map(|dir| gate(&initial, dir, &connected))
        };
        ensure!(
            gates[3].is_some(),
            "no western entrance to quest section {id}"
        );
        let ground = Floor {
            initial,
            sections: vec![section],
            offset: [0, 0],
        };
        Ok(Self {
            id: id.to_owned(),
            seed,
            floors: BTreeMap::from([(0, ground)]),
            gates,
            encounter: None,
        })
    }

    /// A start update belongs to its accepted job. A visited map remains
    /// open after the job is abandoned, reported or its resident dies.
    pub fn available(&self, world: &World<'_>) -> bool {
        self.encounter.as_ref().map_or(true, |(at, job)| {
            let Some(job) = job else { return true };
            world.zone_map(&at.zone_id()).is_some()
                || world.npcs().any(|n| {
                    n.quests()
                        .any(|q| q.id == *job && q.status == crate::community::QuestStatus::Active)
                })
        })
    }

    pub fn gate(&self, dir: Direction) -> Option<Point> {
        self.gates[SIDES.iter().position(|&d| d == dir)?]
    }

    pub fn fresh(&self, z: i8) -> Result<World<'a>> {
        Ok(self
            .floors
            .get(&z)
            .context("missing building floor")?
            .initial
            .clone())
    }

    /// A floor as somebody finds it who comes from the rest of `world`.
    pub fn unvisited(&self, world: &mut World<'a>, z: i8) -> Result<World<'a>> {
        let mut floor = self.fresh(z)?;
        if self.id == "Occupied Lumbermill" && z == 1 {
            world.prepare_mill_roof(&mut floor)?;
        }
        Ok(floor)
    }

    pub fn sections(&self, z: i8) -> Option<&[SiteSection]> {
        Some(&self.floors.get(&z)?.sections)
    }

    pub fn elevations(&self) -> impl Iterator<Item = i8> + '_ {
        self.floors.keys().copied()
    }

    fn destination(&self, world: &World<'a>, dir: Vertical) -> Option<(LevelCoord, Point, u32)> {
        let at = world.level_coord()?;
        let region = self.encounter.as_ref().map_or(Self::REGION, |(at, _)| *at);
        if at.region != region || (self.id == "hub_01" && !world.hub_clearance()) {
            return None;
        }
        let mill = self.id == "Occupied Lumbermill";
        if !mill && !world.can_travel_vertical(dir) {
            return self
                .elevator(world, at, dir)
                .map(|(to, p)| (to, p, MOVES_PER_TURN));
        }
        let to = at.neighbor(dir)?;
        let source = self.floors.get(&at.z)?;
        let dest = self.floors.get(&to.z)?;
        let origin = source.project(world.player(), dest)?;
        let map = world
            .zone_map(&to.zone_id())
            .unwrap_or_else(|| dest.initial.map());
        map.at(origin)?;
        if mill {
            let (landing, cost) = self.mill_climb(world, map, dir, origin)?;
            if world.zone_map(&to.zone_id()).is_some() {
                map.standing_cost(landing)?;
            }
            return Some((to, landing, cost));
        }
        let landing = closest(map, origin, dir.opposite(), world.distance)?;
        Some((to, landing, MOVES_PER_TURN))
    }

    pub fn can_travel(&self, world: &World<'a>, dir: Vertical) -> bool {
        self.destination(world, dir).is_some()
    }

    pub fn travel(&self, world: &mut World<'a>, dir: Vertical) -> Result<()> {
        let (to, p, moves) = self
            .destination(world, dir)
            .context("no matching building stairs")?;
        #[cfg(feature = "lua")]
        if !world.lua_elevator_try_use(dir) {
            // As BN: nothing happens, and only the mod may say why.
            return Ok(());
        }
        let id = to.zone_id();
        let fresh = if world.zone_map(&id).is_none() {
            ensure!(
                world.visited_zones().count() < WorldSnapshot::MAX_ZONES,
                "visited region limit reached"
            );
            Some(self.unvisited(world, to.z)?)
        } else {
            None
        };
        let cost = world.elapsed_cost(moves);
        if self.id == "hub_01" && !world.can_travel_vertical(dir) {
            world.enter_by_lift(&id, fresh, p)?;
        } else {
            world.enter_zone_at(&id, fresh, p)?;
        }
        world.advance_travel(cost)
    }
}
