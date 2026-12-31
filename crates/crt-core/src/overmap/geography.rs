//! The overmap is planned before the survivor has a starting square. A local
//! map, its neighbors and every floor all consult the same terrain columns.
mod cities;
mod destinations;
use destinations::Destination;
mod landscape;
pub(crate) use landscape::Water;
mod mutable;
mod noise;
mod population;
mod practice;
pub use practice::PracticeGround;
mod rng;
mod roads;
mod select;
pub(crate) use select::spiral;
mod sites;
use sites::LandscapeRules;
mod specials;
mod underground;
mod unique;
mod walking;
pub use walking::walking_path;

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::Result;

use self::{rng::Rng, sites::Sites};
use super::{any_target, TerrainTarget};
use crate::{
    catalog::optional::{self, Layers, Selection},
    fingerprint::Fingerprint,
    mapgen::LabRules,
    Catalog,
};

pub(crate) const RECORDS: Selection = optional::all(&[
    "overmap_special",
    "city_building",
    "overmap_terrain",
    "overmap_location",
    "region_settings",
    "region_overlay",
    "start_location",
]);

pub(crate) const SIZE: i32 = 180;
type Pos = [i32; 2];
type Tile = [i32; 3];
const DIRS: [Pos; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

fn add([x, y]: Pos, [dx, dy]: Pos) -> Pos {
    [x + dx, y + dy]
}

/// Linear road IDs carry a shape, while manholes and bridges have
/// separate overmap terrain types.
pub(crate) fn is_road_terrain(id: &str) -> bool {
    id == "road"
        || id
            .strip_prefix("road")
            .is_some_and(|shape| sites::LINES.contains(&shape))
}

fn inside(p: Pos) -> bool {
    p.into_iter().all(|v| (0..SIZE).contains(&v))
}

fn points() -> impl Iterator<Item = Pos> {
    (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| [x, y]))
}

fn index([x, y]: Pos) -> usize {
    debug_assert!(inside([x, y]));
    (y * SIZE + x) as usize
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Land {
    Field,
    Forest,
    Thick,
    Swamp,
    River,
    Lake,
    Shore,
    Road,
    Bridge,
    Trail,
    Building,
}
impl Land {
    fn water(self) -> bool {
        matches!(self, Self::River | Self::Lake | Self::Shore)
    }
    fn forest(self) -> bool {
        matches!(self, Self::Forest | Self::Thick | Self::Swamp)
    }
    fn road(self) -> bool {
        matches!(self, Self::Road | Self::Bridge)
    }
}

#[derive(Clone, Copy, Debug)]
struct City {
    at: Pos,
    size: i32,
}

/// Ground is dense. Buildings and their additional floors are sparse.
#[derive(Clone, Debug)]
struct Grid {
    seed: u64,
    om: Pos,
    special_spacing: i32,
    special_density: f64,
    landscape: Arc<LandscapeRules>,
    legacy_region: bool,
    codex_links: bool,
    codex_w2_b1: bool,
    codex_w2_b2: bool,
    mutable_roots: Vec<(Pos, usize, String)>,
    land: Vec<Land>,
    cities: Vec<City>,
    tiles: BTreeMap<Tile, String>,
    /// Floating globally unique specials that actually fit on this grid.
    unique: Vec<String>,
}

impl Grid {
    fn new(seed: u64, om: Pos) -> Self {
        Self::with_landscape(seed, om, Arc::default(), false)
    }

    fn with_landscape(
        seed: u64,
        om: Pos,
        landscape: Arc<LandscapeRules>,
        legacy_region: bool,
    ) -> Self {
        Self {
            seed,
            om,
            special_spacing: 6,
            special_density: 1.0,
            landscape,
            legacy_region,
            codex_links: false,
            codex_w2_b1: false,
            codex_w2_b2: false,
            mutable_roots: Vec::new(),
            land: vec![Land::Field; (SIZE * SIZE) as usize],
            cities: Vec::new(),
            tiles: BTreeMap::new(),
            unique: Vec::new(),
        }
    }

    fn get(&self, p: Pos) -> Land {
        if inside(p) {
            self.land[index(p)]
        } else {
            Land::Field
        }
    }

    fn set(&mut self, p: Pos, land: Land) {
        self.land[index(p)] = land;
    }

    fn abs(&self, [x, y]: Pos) -> Pos {
        [self.om[0] * SIZE + x, self.om[1] * SIZE + y]
    }

    fn put(&mut self, [x, y, z]: Tile, id: String) {
        if z == 0 {
            self.set([x, y], Land::Building);
        }
        self.tiles.insert([x, y, z], id);
    }

    fn connections(&self, p: Pos, joins: impl Fn(Land) -> bool) -> usize {
        let mut shape = 0;
        for (n, d) in DIRS.into_iter().enumerate() {
            let q = add(p, d);
            if !inside(q) || joins(self.get(q)) {
                shape |= 1 << n;
            }
        }
        shape
    }

    fn label(&self, [x, y, z]: Tile) -> &str {
        let p = [x, y];
        let land = self.get(p);
        if z != 0 || land == Land::Building {
            if let Some(id) = self.tiles.get(&[x, y, z]) {
                return id;
            }
            if z != 0 {
                return match z {
                    1.. => "open_air",
                    -10..=-1 => landscape::lake_column(self, p, z),
                    _ => "empty_rock",
                };
            }
        }
        const ROADS: [&str; 16] = [
            "road_isolated",
            "road_end_south",
            "road_end_west",
            "road_ne",
            "road_end_north",
            "road_ns",
            "road_es",
            "road_nes",
            "road_end_east",
            "road_wn",
            "road_ew",
            "road_new",
            "road_sw",
            "road_nsw",
            "road_esw",
            "road_nesw",
        ];
        const TRAILS: [&str; 16] = [
            "forest_trail_isolated",
            "forest_trail_end_south",
            "forest_trail_end_west",
            "forest_trail_ne",
            "forest_trail_end_north",
            "forest_trail_ns",
            "forest_trail_es",
            "forest_trail_nes",
            "forest_trail_end_east",
            "forest_trail_wn",
            "forest_trail_ew",
            "forest_trail_new",
            "forest_trail_sw",
            "forest_trail_nsw",
            "forest_trail_esw",
            "forest_trail_nesw",
        ];
        match land {
            Land::Field | Land::Building => self.landscape.default_oter.as_str(),
            Land::Forest => "forest",
            Land::Thick => "forest_thick",
            Land::Swamp => "forest_water",
            Land::River => landscape::river_id(self, p),
            Land::Lake => "lake_surface",
            Land::Shore => "lake_shore",
            Land::Road => {
                let shape = self.connections(p, Land::road);
                if shape == 15
                    && self
                        .tiles
                        .get(&[x, y, -1])
                        .is_some_and(|id| id.starts_with("sewer_"))
                {
                    "road_nesw_manhole"
                } else {
                    ROADS[shape]
                }
            }
            Land::Bridge if self.connections(p, Land::road) & 5 == 5 => "bridge_north",
            Land::Bridge => "bridge_east",
            Land::Trail => TRAILS[self.connections(p, |other| other == Land::Trail)],
        }
    }

    /// The native random OMT search visits x, then y, then z. Only natural
    /// surface terrains need a second pass outside the sparse building table.
    fn matching(&self, targets: &[TerrainTarget]) -> Vec<Tile> {
        let mut selected = self
            .tiles
            .iter()
            .filter(|(_, id)| {
                any_target(targets, id)
                    || ["subway", "sewer"].iter().any(|base| {
                        id.strip_prefix(base).is_some_and(|suffix| {
                            suffix.starts_with('_') && !suffix.starts_with("_station")
                        }) && any_target(targets, base)
                    })
            })
            .map(|(p, _)| *p)
            .collect::<Vec<_>>();
        if [
            "field",
            self.landscape.default_oter.as_str(),
            "forest",
            "forest_water",
            "forest_thick",
            "lake_surface",
            "lake_shore",
            "road_ns",
            "river_center",
        ]
        .iter()
        .any(|id| any_target(targets, id))
        {
            selected.extend(points().filter_map(|[x, y]| {
                let p = [x, y, 0];
                (self.get([x, y]) != Land::Building && any_target(targets, self.label(p)))
                    .then_some(p)
            }));
            selected.sort_unstable();
        }
        selected
    }

    fn fingerprint(&self, hash: &mut Fingerprint) {
        for &tile in &self.land {
            hash.update(&[tile as u8]);
        }
        for (at, id) in &self.tiles {
            for n in at {
                hash.update(&n.to_le_bytes());
            }
            hash.update(id.as_bytes());
            hash.update(&[0]);
        }
    }
}

/// Claiming a special in a different overmap cannot affect the earlier
/// landscape, towns or highways. Resume the same RNG stream for each variant.
#[derive(Clone, Debug)]
struct PreparedGrid {
    grid: Grid,
    rng: Rng,
    trailheads: bool,
}

/// The options of the world that shape an overmap. Worlds that share the data
/// must not share overmaps when these differ.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    city_size: i32,
    city_spacing: i32,
    special_spacing: i32,
    special_density: f64,
    region_rules: bool,
    codex_links: bool,
    codex_w2_b1: bool,
    codex_w2_b2: bool,
}

impl Shape {
    fn of(
        data: &Catalog,
        region_rules: bool,
        codex_links: bool,
        codex_w2_b1: bool,
        codex_w2_b2: bool,
    ) -> Self {
        let options = data.options();
        let int =
            |name, default, low, high| options.int(name).unwrap_or(default).clamp(low, high) as i32;
        Self {
            city_size: int("CITY_SIZE", 8, 0, 16),
            city_spacing: int("CITY_SPACING", 4, 0, 8),
            special_spacing: int("SPECIALS_SPACING", 6, -1, 72),
            special_density: options
                .number("SPECIALS_DENSITY")
                .unwrap_or(1.0)
                .clamp(0.01, 10.0),
            region_rules,
            codex_links,
            codex_w2_b1,
            codex_w2_b2,
        }
    }
}

/// A rare location can inspect up to 49 overmaps before making a choice.
/// Share in-flight draws for identical world seeds, including parallel
/// starts, and release the cache lock before doing any terrain generation.
#[derive(Debug)]
struct CachedGrid {
    shape: Shape,
    seed: u64,
    om: Pos,
    excluded: Vec<String>,
    base: Arc<OnceLock<PreparedGrid>>,
    layout: OnceLock<Arc<Grid>>,
}

/// A bounded cache of immutable overmaps belongs to the loaded data, so games
/// using different mod stacks never share a layout. No character is cached.
#[derive(Debug)]
pub(crate) struct Geography {
    sites: Sites,
    rules: u64,
    recent: Mutex<VecDeque<Arc<CachedGrid>>>,
    /// Pre-`W_FLOATING_CARGO_SHIP` projection when ship records are present.
    legacy: Option<Box<Geography>>,
}

fn is_floating_cargo_ship_id(id: &str) -> bool {
    id == "floating_cargo_ship" || id.starts_with("floating_cargo_ship_")
}

fn is_floating_cargo_ship_row(row: &serde_json::Value) -> bool {
    if !matches!(
        row["type"].as_str(),
        Some("overmap_special" | "overmap_terrain")
    ) {
        return false;
    }
    let id = &row["id"];
    id.as_str().is_some_and(is_floating_cargo_ship_id)
        || id.as_array().is_some_and(|list| {
            list.iter()
                .filter_map(serde_json::Value::as_str)
                .any(is_floating_cargo_ship_id)
        })
}

impl Geography {
    pub(crate) fn is_linear(&self, id: &str) -> bool {
        self.sites.line_type(id).is_some()
    }

    pub(crate) fn load(data: Layers) -> Result<Self> {
        let (rows, _) = data.rows_and_base_len(&RECORDS)?;
        Self::from_rows(rows)
    }

    fn from_rows(rows: Vec<serde_json::Value>) -> Result<Self> {
        let has_ship = rows.iter().any(is_floating_cargo_ship_row);
        let mut sites = Sites::default();
        let mut hash = Fingerprint::new();
        let mut legacy_sites = has_ship.then(Sites::default);
        let mut legacy_hash = has_ship.then(Fingerprint::new);
        for row in rows {
            if !is_floating_cargo_ship_row(&row) {
                if let (Some(sites), Some(hash)) = (&mut legacy_sites, &mut legacy_hash) {
                    sites.add(&row);
                    hash.record(&row)?;
                }
            }
            sites.add(&row);
            hash.record(&row)?;
        }
        let legacy = legacy_sites.zip(legacy_hash).map(|(sites, hash)| {
            Box::new(Self {
                sites,
                rules: hash.finish(),
                recent: Mutex::default(),
                legacy: None,
            })
        });
        Ok(Self {
            sites,
            rules: hash.finish(),
            recent: Mutex::default(),
            legacy,
        })
    }

    /// Geography view visible to `wave`. Saves started before
    /// `W_FLOATING_CARGO_SHIP` exclude `floating_cargo_ship` and its
    /// `floating_cargo_ship_*` terrain rows so `rules` and grids stay identical.
    pub(crate) fn of_wave(&self, wave: Option<crate::Wave>) -> &Self {
        if wave.is_some_and(|w| w.reaches(crate::world::gates::W_FLOATING_CARGO_SHIP)) {
            return self;
        }
        self.legacy.as_deref().unwrap_or(self)
    }

    #[cfg(test)]
    fn grid(&self, data: &Catalog, seed: u64, om: Pos) -> Arc<Grid> {
        self.grid_excluding(data, seed, om, &[], true, true, true, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn grid_excluding(
        &self,
        data: &Catalog,
        seed: u64,
        om: Pos,
        excluded: &[String],
        region_rules: bool,
        codex_links: bool,
        codex_w2_b1: bool,
        codex_w2_b2: bool,
    ) -> Arc<Grid> {
        let shape = Shape::of(data, region_rules, codex_links, codex_w2_b1, codex_w2_b2);
        self.cached(shape, seed, om, excluded, |base| {
            let prepared = base.get_or_init(|| self.prepare(shape, seed, om));
            self.draw(prepared.clone(), excluded)
        })
    }

    fn cached(
        &self,
        shape: Shape,
        seed: u64,
        om: Pos,
        excluded: &[String],
        draw: impl FnOnce(&OnceLock<PreparedGrid>) -> Grid,
    ) -> Arc<Grid> {
        let same = |grid: &CachedGrid| grid.seed == seed && grid.om == om && grid.shape == shape;
        let slot = {
            let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            let slot = if let Some(i) = recent
                .iter()
                .position(|grid| same(grid) && grid.excluded == excluded)
            {
                recent.remove(i).expect("cached overmap")
            } else {
                let base = recent
                    .iter()
                    .find(|grid| same(grid))
                    .map(|grid| grid.base.clone())
                    .unwrap_or_default();
                // A slow draw may still have callers waiting on its OnceLock.
                // Only trim completed entries, including after a burst.
                while recent.len() >= 49 {
                    let Some(i) = recent.iter().position(|slot| slot.layout.get().is_some()) else {
                        break;
                    };
                    recent.remove(i);
                }
                Arc::new(CachedGrid {
                    shape,
                    seed,
                    om,
                    excluded: excluded.to_vec(),
                    base,
                    layout: OnceLock::new(),
                })
            };
            recent.push_back(slot.clone());
            slot
        };
        slot.layout
            .get_or_init(|| Arc::new(draw(&slot.base)))
            .clone()
    }

    fn prepare(&self, shape: Shape, seed: u64, om: Pos) -> PreparedGrid {
        let legacy_region = !shape.region_rules;
        let landscape = if legacy_region {
            Arc::default()
        } else {
            self.sites.landscape()
        };
        let mut grid = Grid::with_landscape(seed, om, landscape, legacy_region);
        grid.codex_links = shape.codex_links;
        grid.codex_w2_b1 = shape.codex_w2_b1;
        grid.codex_w2_b2 = shape.codex_w2_b2;
        let mut rng = Rng::overmap(seed, om[0], om[1]);
        let (size, spacing) = (shape.city_size, shape.city_spacing);
        grid.special_spacing = shape.special_spacing;
        grid.special_density = shape.special_density;
        landscape::generate(&mut grid, &mut rng);
        cities::generate(&mut grid, &mut rng, size, spacing, &self.sites);
        roads::trails(&mut grid, &mut rng);
        roads::highways(&mut grid, &mut rng);
        cities::isolated(&mut grid, &mut rng, size, spacing, &self.sites);
        PreparedGrid {
            grid,
            rng,
            trailheads: size > 0,
        }
    }

    fn draw(&self, base: PreparedGrid, excluded: &[String]) -> Grid {
        let PreparedGrid {
            mut grid,
            mut rng,
            trailheads,
        } = base;
        specials::generate(&mut grid, &mut rng, &self.sites, excluded);
        underground::generate(&mut grid, &mut rng, &self.sites);
        cities::underground(&mut grid);
        if trailheads {
            roads::trailheads(&mut grid, &mut rng, &self.sites);
        }
        grid
    }
}

fn overmap([x, y, _]: Tile) -> Pos {
    [x.div_euclid(SIZE), y.div_euclid(SIZE)]
}

fn local([x, y, z]: Tile) -> Tile {
    [x.rem_euclid(SIZE), y.rem_euclid(SIZE), z]
}

/// BN world parameters resolved from the chosen character and scenario.
pub struct ScenarioStart<'a> {
    pub seed: u64,
    pub location: &'a crate::character::StartLocation,
    pub bordered: bool,
    pub map_extra: Option<&'a str>,
    pub survivor: crate::Survivor,
    pub wave: crate::Wave,
}

/// A generated world and the exact overmap square chosen by start_location.
/// Visiting an adjacent overmap leaves existing plans and the start hash alone.
#[derive(Clone, Debug)]
pub(crate) struct ScenarioMap {
    pub(crate) start: Tile,
    pub(crate) fingerprint: u64,
    bordered: bool,
    pub(crate) seed: u64,
    pub(crate) wave: Option<crate::Wave>,
    pub(crate) extra: Option<(String, crate::Wave)>,
    /// The rooms that the laboratories of this game have.
    pub(crate) labs: LabRules,
    region_rules: bool,
    ownership: unique::Ownership,
    grids: BTreeMap<Pos, Arc<Grid>>,
    pub(crate) destinations: BTreeMap<String, Destination>,
    /// A place that was drawn by hand instead of a searched one.
    practice: Option<Arc<PracticeGround>>,
}

impl ScenarioMap {
    /// Travel and mission searches consult the same world, even when a
    /// search discards a grid and the cache evicts its original draw.
    fn grid_at(&mut self, data: &Catalog, source: &Geography, om: Pos) -> Arc<Grid> {
        if let Some(grid) = self.grids.get(&om) {
            return grid.clone();
        }
        let seed = self.seed;
        let region_rules = self.region_rules;
        let codex_links = self
            .wave
            .is_some_and(|w| w.reaches(crate::world::gates::W_CODEX_MAPGEN_B2));
        let codex_w2_b1 = self
            .wave
            .is_some_and(|w| w.reaches(crate::world::gates::W_CODEX_MAPGEN_W2_B1));
        let codex_w2_b2 = self
            .wave
            .is_some_and(|w| w.reaches(crate::world::gates::W_CODEX_MAPGEN_W2_B2));
        self.ownership
            .resolve(overmap(self.start), om, |at, excluded| {
                source.grid_excluding(
                    data,
                    seed,
                    at,
                    excluded,
                    region_rules,
                    codex_links,
                    codex_w2_b1,
                    codex_w2_b2,
                )
            })
    }

    pub(crate) fn label(&self, at: Tile) -> Option<&str> {
        let om = overmap(at);
        let [x, y, z] = local(at);
        if self.bordered
            && (om != overmap(self.start) || x == 0 || y == 0 || x == SIZE - 1 || y == SIZE - 1)
        {
            return Some("rock_border");
        }
        Some(self.grids.get(&om)?.label([x, y, z]))
    }

    /// Every building at the surface of the overmaps that a square of side
    /// `2 * radius + 1` touches, in a fixed order.
    pub(crate) fn landmarks(
        &self,
        [x, y]: Pos,
        radius: i32,
    ) -> impl Iterator<Item = (Pos, &str)> + '_ {
        let span = |n: i32| (n - radius).div_euclid(SIZE)..=(n + radius).div_euclid(SIZE);
        let (wide, high) = (span(x), span(y));
        self.grids
            .iter()
            .filter(move |(om, _)| wide.contains(&om[0]) && high.contains(&om[1]))
            .flat_map(|(_, grid)| {
                let surface = grid.tiles.iter().filter(|(tile, _)| tile[2] == 0);
                surface.map(|(&[x, y, _], id)| (grid.abs([x, y]), id.as_str()))
            })
    }

    /// The middle of every city on these overmaps, with a number of its own.
    pub(crate) fn cities(&self) -> impl Iterator<Item = (Pos, u64)> + '_ {
        self.grids.values().flat_map(move |grid| {
            let middles = grid.cities.iter().map(|city| grid.abs(city.at));
            middles.map(|at @ [x, y]| {
                let roll = rng::rng_seed(self.seed, 0, "", [x, y, 0], 3);
                (at, u64::from(roll))
            })
        })
    }

    /// Every non-default generated tile across covered overmaps, in absolute
    /// OMT coordinates `(x, y, z)` with its raw terrain id. Under
    /// `W_CODEX_MAPGEN_W2_B2`, includes surface bridges (`#480`).
    pub(crate) fn indexed_tiles(&self) -> impl Iterator<Item = (Tile, &str)> + '_ {
        let include_bridges = self
            .wave
            .is_some_and(|w| w.reaches(crate::world::gates::W_CODEX_MAPGEN_W2_B2));
        self.grids.values().flat_map(move |grid| {
            let sparse = grid.tiles.iter().map(move |(&[x, y, z], id)| {
                let [ax, ay] = grid.abs([x, y]);
                ([ax, ay, z], id.as_str())
            });
            let bridges = include_bridges
                .then(move || {
                    points()
                        .filter(move |&[x, y]| {
                            grid.get([x, y]) == Land::Bridge && !grid.tiles.contains_key(&[x, y, 0])
                        })
                        .map(move |[x, y]| {
                            let [ax, ay] = grid.abs([x, y]);
                            ([ax, ay, 0], grid.label([x, y, 0]))
                        })
                })
                .into_iter()
                .flatten();
            sparse.chain(bridges)
        })
    }

    pub(crate) fn section_seed(&self, mut at: Tile) -> u64 {
        // Every submerged shore follows the waterline drawn at the surface.
        if self.label(at) == Some("lake_underwater_shore") {
            at[2] = 0;
        }
        u64::from(rng::rng_seed(self.seed, 0, "", at, 2))
    }

    pub(crate) fn cover(&mut self, data: &Catalog, [x, y, _]: Tile, radius: i32) -> Result<()> {
        let catalog = data.geography()?.of_wave(self.wave);
        for my in (y - radius).div_euclid(SIZE)..=(y + radius).div_euclid(SIZE) {
            for mx in (x - radius).div_euclid(SIZE)..=(x + radius).div_euclid(SIZE) {
                let om = [mx, my];
                if (!self.bordered || om == overmap(self.start)) && !self.grids.contains_key(&om) {
                    let grid = self.grid_at(data, catalog, om);
                    self.grids.insert(om, grid);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Why: pre-`W_FLOATING_CARGO_SHIP` saves (`0.234.0`) must keep the exact
    /// same `Geography.rules` hash and omit `floating_cargo_ship` specials and
    /// terrains from their sites table. How: build `Geography` with and without
    /// the ship rows and compare `of_wave(0.234.0)` against the baseline.
    #[test]
    fn pre_wave_geography_matches_hash_without_floating_cargo_ship() {
        let base_rows = vec![
            json!({"type":"overmap_terrain","id":"lake_surface","name":"lake","sym":"#","flags":["NO_ROTATE","LAKE"]}),
            json!({"type":"overmap_location","id":"lake_surface","terrains":["lake_surface"]}),
            json!({"type":"overmap_special","id":"cabin_lake","overmaps":[{"point":[0,0,0],"overmap":"lake_surface"}],
                "locations":["lake_surface"],"occurrences":[0,1],"flags":["LAKE"]}),
        ];
        let mut with_ship_rows = base_rows.clone();
        with_ship_rows.extend([
            json!({"type":"overmap_terrain","id":["floating_cargo_ship_a","floating_cargo_ship_b","floating_cargo_ship_c"],
                "copy-from":"lake_surface","name":"cargo ship","sym":"S","delete":{"flags":["NO_ROTATE"]}}),
            json!({"type":"overmap_special","id":"floating_cargo_ship",
                "overmaps":[
                    {"point":[0,0,0],"overmap":"floating_cargo_ship_a_east"},
                    {"point":[1,0,0],"overmap":"floating_cargo_ship_b_east"},
                    {"point":[2,0,0],"overmap":"floating_cargo_ship_c_east"}
                ],
                "locations":["lake_surface"],"occurrences":[0,2],"flags":["LAKE"]}),
        ]);
        let base = Geography::from_rows(base_rows).unwrap();
        let with_ship = Geography::from_rows(with_ship_rows).unwrap();
        let pre = with_ship
            .of_wave(crate::Wave::try_from(crate::world::gates::W_FLOATING_CARGO_SHIP - 1).ok());
        assert_eq!(pre.rules, base.rules);
        assert_ne!(with_ship.rules, base.rules);
        assert!(pre.sites.plan("floating_cargo_ship").is_none());
        assert!(with_ship.sites.plan("floating_cargo_ship").is_some());
        assert_eq!(
            with_ship.of_wave(Some(crate::Wave::CURRENT)).rules,
            with_ship.rules
        );
    }

    /// `ScenarioMap::indexed_tiles` includes surface `bridge_north` and
    /// `bridge_east` tiles under `W_CODEX_MAPGEN_W2_B2` (`#480`), while pre-gate
    /// waves omit them.
    #[test]
    fn codex_480_indexed_tiles_includes_bridges_only_when_gated() {
        let mut grid = Grid::new(42, [0, 0]);
        grid.set([10, 10], Land::Bridge);
        grid.set([10, 9], Land::Road);
        grid.set([10, 11], Land::Road);
        grid.set([20, 20], Land::Bridge);
        grid.set([19, 20], Land::Road);
        grid.set([21, 20], Land::Road);
        let grid = Arc::new(grid);
        let make = |wave| ScenarioMap {
            start: [0, 0, 0],
            fingerprint: 0,
            bordered: false,
            seed: 42,
            wave,
            extra: None,
            labs: LabRules::Plain,
            region_rules: true,
            ownership: unique::Ownership::from_start(&grid),
            grids: BTreeMap::from([([0, 0], grid.clone())]),
            destinations: BTreeMap::new(),
            practice: None,
        };
        let old = make(crate::Wave::try_from(crate::world::gates::W_CODEX_MAPGEN_W2_B2 - 1).ok());
        let new = make(Some(crate::Wave::CURRENT));
        let old_tiles: Vec<_> = old.indexed_tiles().collect();
        let new_tiles: Vec<_> = new.indexed_tiles().collect();
        assert!(!old_tiles.iter().any(|(_, id)| id.starts_with("bridge_")));
        assert!(new_tiles.contains(&([10, 10, 0], "bridge_north")));
        assert!(new_tiles.contains(&([20, 20, 0], "bridge_east")));
    }
}
