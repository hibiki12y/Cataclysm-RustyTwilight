//! A coordinate selects one reproducible map. Planning and generation never
//! depend on how many other regions have already been visited.

mod bridges;
mod manholes;
mod reveal;
pub(super) mod roads;
mod spawns;

pub use bridges::BridgePart;
pub(crate) use reveal::strip_omt_shape_suffix;
pub use reveal::{any_target, OterMatch, TerrainTarget};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{levels::closest, LevelCoord, Overmap, Vertical, REGION_SIZE, SECTOR_SIZE};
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
/// BN's `world` special occupies the perimeter of a 180×180 overmap.
/// Generated games have no absolute BN coordinates. Put their origin at (90, 90).
const OVERMAP_SIZE: i32 = 180;
const FIRST: i32 = -OVERMAP_SIZE / 2;
const LAST: i32 = FIRST + OVERMAP_SIZE - 1;
const ROCK_BORDER: &str = "rock_border";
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
    /// Opt-in flag enabling outer frontier wildlife/city spawns and safe
    /// road-connected vehicle preservation without breaking pre-flag `0.210.0`
    /// saves that regenerate visited frontier zones on restore.
    frontier_spawns: bool,
    /// Only a new scenario that requests BN's rock wall opts in.
    bordered: bool,
}

impl Frontier {
    pub const fn new(seed: u64) -> Self {
        Self {
            seed,
            wave: None,
            frontier_spawns: false,
            bordered: false,
        }
    }

    /// The rules decide whether a new region rolls a map extra.
    pub const fn with_wave(self, wave: Option<Wave>) -> Self {
        Self { wave, ..self }
    }

    /// Surround the starting overmap on all floors without changing the starting map.
    pub const fn with_bordered(self, bordered: bool) -> Self {
        Self { bordered, ..self }
    }

    /// Whether a region can host a traveler or a restored floor.
    pub fn allows_region(&self, coord: RegionCoord) -> bool {
        !self.bordered || (coord.x > FIRST && coord.x < LAST && coord.y > FIRST && coord.y < LAST)
    }

    /// The wall itself is one overmap tile thick. Coordinates beyond it remain hidden.
    pub fn is_rock_border(&self, coord: RegionCoord) -> bool {
        !self.allows_region(coord)
            && (FIRST..=LAST).contains(&coord.x)
            && (FIRST..=LAST).contains(&coord.y)
    }

    /// A cardinal neighbor inside the same boundary. Each route checks its own gates.
    pub fn neighbor(&self, coord: RegionCoord, direction: Direction) -> Option<RegionCoord> {
        let other = coord.neighbor(direction)?;
        (self.allows_region(coord) && self.allows_region(other)).then_some(other)
    }

    /// Enable opt-in outer frontier wildlife/city spawns and safe road-connected
    /// vehicle note preservation for new `Wave::CURRENT` campaigns.
    pub const fn with_frontier_spawns(self, frontier_spawns: bool) -> Self {
        Self {
            frontier_spawns,
            ..self
        }
    }

    pub const fn frontier_spawns(&self) -> bool {
        self.frontier_spawns
    }

    /// Whether campaigns on `wave` may opt into outer frontier wildlife/city
    /// spawns and road-connected vehicle preservation.
    pub fn supports_frontier_spawns(wave: Option<Wave>) -> bool {
        wave.is_some_and(|w| w.reaches(gates::W_MAPGEN_RULES))
    }

    pub(super) fn reaches(&self, number: u16) -> bool {
        self.wave.is_some_and(|w| w.reaches(number))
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
        if !self.allows_region(coord) {
            return RegionKind::Special;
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
        let Some(other) = self.neighbor(coord, direction) else {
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
        self.neighbor(coord, direction)?;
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

    /// Choose and validate a region's base map without rolling map extras or
    /// entrances, neither of which can change `region.map_id`.
    pub(super) fn select_base<'a>(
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
        let border = self.is_rock_border(coord);
        ensure!(
            border || self.allows_region(coord),
            "outside the starting overmap"
        );
        let bridge = self.bridge(coord);
        // Without the tables a restore would build other maps than the game did.
        ensure!(
            !self.wave.is_some_and(|w| w.reaches(gates::W_MAPGEN_RULES)) || maps.has_rules(),
            "the maps of this game need the start maps"
        );
        // Water under a bridge and solid rock have no entrances to join.
        let closed = match bridge {
            Some(part @ BridgePart::Under { .. }) => Some(part.id()),
            _ if border => Some(ROCK_BORDER),
            _ => None,
        };
        if let Some(id) = closed {
            return Ok(FrontierRegion {
                coord,
                seed,
                kind,
                map_id: id.to_owned(),
                generated: self.site_map(catalog, maps, coord, id)?,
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
        // BN's slime pit is a rare special out of town. Its own roll keeps the
        // order of the other sites.
        if kind == RegionKind::Special
            && self
                .wave
                .is_some_and(|w| w.reaches(gates::LUA_CORE_EVENTS_OTHERS))
            && Random(seed ^ 0x0073_6c69_6d65_7069).below(10) == 0
        {
            candidates.insert(0, "slimepit_down");
        }
        if let Some(part) = bridge {
            candidates = vec![part.id()];
        }
        // Keep a cellar from replacing a sewer or cavern below when non-cellar sites exist.
        let below = LevelCoord {
            region: coord,
            z: -1,
        };
        if self.tunnel(below).is_some() {
            let without_cellar: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|id| maps.level_id(id, -1).is_none())
                .collect();
            if !without_cellar.is_empty() {
                candidates = without_cellar;
            }
        }
        let mut failure = None;
        for id in candidates {
            let attempt = || -> Result<_> {
                let mut generated = self.site_map(catalog, maps, coord, id)?;
                let gates = SIDES.map(|d| self.gate(coord, d));
                let preserve_notes = self.frontier_spawns && self.reaches(gates::W_MAPGEN_VEHICLES);
                // BN's bridgehead brings its own road to the edge.
                let modified = match bridge {
                    Some(_) => Vec::new(),
                    None => roads::connect(&mut generated, gates, roads, preserve_notes)?,
                };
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
                Ok(region) => return Ok(region),
                Err(e) => failure = Some(e),
            }
        }
        bail!(
            "no suitable BN site at {coord:?}: {:#}",
            failure.context("empty site list")?
        )
    }

    pub fn generate<'a>(
        &self,
        catalog: &'a Catalog,
        maps: &MapLibrary,
        coord: RegionCoord,
    ) -> Result<FrontierRegion<'a>> {
        let region = self.select_base(catalog, maps, coord)?;
        if region.kind == RegionKind::Valley
            || self.is_rock_border(coord)
            || self
                .bridge(coord)
                .is_some_and(|b| matches!(b, BridgePart::Under { .. }))
        {
            return Ok(region);
        }
        let region = self.add_extra(catalog, maps, region)?;
        let region = self.add_entrance(catalog, maps, region)?;
        Ok(self.add_frontier_spawns(catalog, region))
    }

    /// What a function extra may ask about the neighbors of a region.
    fn surroundings(&self, coord: RegionCoord) -> Surroundings {
        Surroundings {
            roads: SIDES.map(|d| self.road(coord, d)),
            forest: SIDES.map(|d| {
                let other = coord.neighbor(d);
                other.is_some_and(|c| self.kind(c) == RegionKind::Wilderness)
            }),
            gates: SIDES.map(|d| self.gate(coord, d)),
        }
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
        let density = catalog
            .options()
            .asked_number("EXTRAS_DENSITY", wave.reaches(gates::UI_WORLD_SETUP));
        let density = density.map_or(1.0, |density| density as f32);
        let extra = maps.choose_dense_extra(&region.map_id, region.seed, density);
        let Some(mut extra) = extra else {
            return Ok(region);
        };
        let around = self.surroundings(region.coord);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MapSpec;

    /// Compare every wall tile with BN's special so a missing corner or a
    /// misplaced origin cannot close an extra row of playable regions.
    #[test]
    fn bordered_perimeter_matches_the_world_special() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/json/overmap/overmap_special/bordered_world.json");
        let rows: serde_json::Value =
            serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
        let special = &rows[0];
        assert_eq!(special["id"], "world");
        let expected = special["overmaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                assert_eq!(entry["overmap"], "rock_border");
                let [x, y, z]: [i32; 3] = serde_json::from_value(entry["point"].clone()).unwrap();
                assert_eq!(z, 0);
                RegionCoord::new(x - 90, y - 90)
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(expected.len(), 716);
        let plan = Frontier::new(42).with_bordered(true);
        for y in -91..=90 {
            for x in -91..=90 {
                let at = RegionCoord::new(x, y);
                assert_eq!(plan.is_rock_border(at), expected.contains(&at), "{at:?}");
            }
        }
    }

    /// Check both sides of a road on each edge and all possible tunnel
    /// depths. Legacy games still cross these same edges in both directions.
    #[test]
    fn bordered_roads_and_tunnels_stop_at_the_outer_wall() {
        let legacy = Frontier::new(42).with_wave(Some(Wave::CURRENT));
        let plan = legacy.with_bordered(true);
        for (at, outward, inward) in [
            (RegionCoord::new(0, -89), Direction::North, Direction::South),
            (RegionCoord::new(88, 0), Direction::East, Direction::West),
            (RegionCoord::new(0, 88), Direction::South, Direction::North),
            (RegionCoord::new(-89, 0), Direction::West, Direction::East),
        ] {
            let wall = at.neighbor(outward).unwrap();
            assert!(plan.allows_region(at));
            assert!(plan.is_rock_border(wall));
            assert!(plan.gate(at, inward).is_some());
            for (from, dir) in [(at, outward), (wall, inward)] {
                assert!(legacy.road(from, dir));
                assert!(legacy.gate(from, dir).is_some());
                assert!(!plan.road(from, dir));
                assert!(plan.gate(from, dir).is_none());
            }
            let beyond = wall.neighbor(outward).unwrap();
            assert!(!plan.allows_region(beyond));
            assert!(!plan.is_rock_border(beyond));
            assert!(legacy.allows_region(beyond));
            for z in -10..=10 {
                assert!(plan.tunnel(LevelCoord { region: wall, z }).is_none());
                assert!(plan
                    .tunnel_gate(LevelCoord { region: at, z }, outward)
                    .is_none());
            }
        }
        // Seed 0 has a cavern whose east passage crosses the future wall.
        let cave = LevelCoord {
            region: RegionCoord::new(88, -34),
            z: -1,
        };
        let open = Frontier::new(0).with_wave(Some(Wave::CURRENT));
        assert!(open.tunnel_gate(cave, Direction::East).is_some());
        let bounded = open.with_bordered(true);
        assert!(bounded.tunnel(cave).is_some());
        assert!(bounded.tunnel_gate(cave, Direction::East).is_none());
    }

    /// What: the check after an extra walks in eight directions. Why: CRT and BN both step
    /// between two diagonal squares, and `mx_roadworks` closes the road for a walker of four.
    /// How: a diagonal wall across the whole map lets through, a straight one does not.
    #[test]
    fn an_extra_may_leave_a_diagonal_way() {
        let data = Catalog::from_json(
            r##"[{"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
                {"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0}]"##,
        )
        .unwrap();
        let map = |wall: fn(usize, usize) -> bool| {
            let rows: Vec<String> = (0..24)
                .map(|y| {
                    (0..24)
                        .map(|x| if wall(x, y) { '#' } else { '.' })
                        .collect()
                })
                .collect();
            let spec: MapSpec = serde_json::from_value(serde_json::json!({
                "rows": rows, "terrain": {".": "floor", "#": "wall"}
            }))
            .unwrap();
            spec.build(&data).unwrap()
        };
        let gates = [
            Some(Point { x: 10, y: 0 }),
            None,
            Some(Point { x: 10, y: 23 }),
            None,
        ];
        assert!(roads::open(&map(|x, y| x + y == 23), gates));
        assert!(!roads::open(&map(|_, y| y == 12), gates));
        assert!(!roads::open(&map(|x, y| x == 10 && y == 23), gates));
    }

    /// What: a builder can read the roads, the wilderness and the gates around a region. Why:
    /// BN's road blocks and crashes ask their neighbor tiles. How: compare with the plan for a
    /// block of regions, which has roads and wilderness.
    #[test]
    fn a_builder_sees_the_neighbors() {
        let plan = Frontier::new(42);
        let mut seen = (false, false);
        for x in -5..=5 {
            for y in -5..=5 {
                let coord = RegionCoord::new(x, y);
                let around = plan.surroundings(coord);
                for (index, side) in SIDES.into_iter().enumerate() {
                    let other = coord.neighbor(side).unwrap();
                    assert_eq!(around.roads[index], plan.road(coord, side));
                    let wild = plan.kind(other) == RegionKind::Wilderness;
                    assert_eq!(around.forest[index], wild);
                    assert_eq!(around.gates[index], plan.gate(coord, side));
                    seen = (seen.0 || around.roads[index], seen.1 || wild);
                }
            }
        }
        assert_eq!(seen, (true, true));
    }
}
