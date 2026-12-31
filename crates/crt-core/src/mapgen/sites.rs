//! Assemble connected BN city buildings and overmap specials one floor at a time.
//! Floor plans come from relative overmap coordinates, never from suffixes on names.
mod anomaly;
mod expedition;
pub(super) mod lab;
pub(super) mod laboratory;
mod office;
mod ranch;
mod scenario;
mod starts;
pub(super) mod temple;
mod terrain;

use super::{nested, paint};
use crate::{
    catalog::optional::{self, Layers, Selection},
    overmap::SECTOR_SIZE,
    Catalog, GeneratedMap, Map, MapLibrary, Point,
};
use anyhow::{ensure, Context, Result};
pub use starts::{SiteStairs, SiteStart};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone)]
struct Part {
    map: String,
    facing: u16,
}

#[derive(Debug, Default)]
struct Plan {
    cells: BTreeMap<(i32, i32), Part>,
    duplicate: bool,
    rooms: bool,
    ruled: bool,
    // Only sparse upper floors of the Tacoma construction site may use
    // open air between the actual roofs. Never fill a ground-floor hole.
    open_air: bool,
}

#[derive(Debug, Default)]
pub struct SiteCatalog {
    plans: BTreeMap<String, BTreeMap<i8, Plan>>,
    terrain: terrain::Builtins,
}

/// Placement metadata for local NPC, vehicle and staircase coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteSection {
    pub map: String,
    pub origin: Point,
    /// Clockwise quarter turns, including the JSON rotation and the OMT facing.
    pub turns: u16,
}

impl SiteSection {
    /// Translate an unrotated section-local placement to the assembled floor.
    pub fn translate(&self, local: Point) -> Option<Point> {
        if local.x >= SECTOR_SIZE || local.y >= SECTOR_SIZE {
            return None;
        }
        let p = paint::rotate(local, (SECTOR_SIZE, SECTOR_SIZE), self.turns);
        Some(Point {
            x: self.origin.x.checked_add(p.x)?,
            y: self.origin.y.checked_add(p.y)?,
        })
    }
}

#[derive(Debug)]
pub struct SiteFloor<'a> {
    pub sections: Vec<SiteSection>,
    /// Relative OMT coordinates of the top-left corner, for stair matching across floors.
    pub offset: [i32; 2],
    pub generated: GeneratedMap<'a>,
}

impl SiteFloor<'_> {
    pub fn section_at(&self, at: Point) -> Option<&SiteSection> {
        self.sections.iter().find(|s| {
            at.x / SECTOR_SIZE == s.origin.x / SECTOR_SIZE
                && at.y / SECTOR_SIZE == s.origin.y / SECTOR_SIZE
        })
    }
}

impl Part {
    fn parse(id: &str) -> Self {
        for (turns, suffix) in ["_north", "_east", "_south", "_west"].iter().enumerate() {
            if let Some(map) = id.strip_suffix(suffix) {
                return Self {
                    map: map.to_owned(),
                    facing: turns as u16,
                };
            }
        }
        Self {
            map: id.to_owned(),
            facing: 0,
        }
    }
}

pub(crate) const RECORDS: Selection = optional::all(&[
    "overmap_special",
    "city_building",
    "region_settings",
    "overmap_terrain",
    "start_location",
]);

impl SiteCatalog {
    /// Optional pass for campaign sites. Legacy previews do not load these layouts.
    pub fn load(root: &Path) -> Result<Self> {
        Self::load_layers(Layers::Disk(root, &[]))
    }

    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let mut sites = Self::default();
        let (rows, base_len) = data.rows_and_base_len(&RECORDS)?;
        for (index, row) in rows.into_iter().enumerate() {
            if !matches!(
                row["type"].as_str(),
                Some("overmap_special" | "city_building")
            ) {
                sites.terrain.add(&row)?;
                continue;
            }
            let Some(id) = row["id"].as_str() else {
                continue;
            };
            let mut floors = BTreeMap::<i8, Plan>::new();
            for entry in row["overmaps"].as_array().into_iter().flatten() {
                let Some(map) = entry["overmap"].as_str() else {
                    continue;
                };
                let Ok([x, y, z]) = serde_json::from_value::<[i32; 3]>(entry["point"].clone())
                else {
                    continue;
                };
                if !(-10..=10).contains(&z) {
                    continue;
                }
                let plan = floors.entry(z as i8).or_default();
                plan.duplicate |= plan.cells.insert((x, y), Part::parse(map)).is_some();
            }
            if id == "Occupied Lumbermill" {
                for entry in row["connections"].as_array().into_iter().flatten() {
                    if entry["connection"] == "local_road" {
                        if let Ok([x @ 0..=1, -1, 0]) =
                            serde_json::from_value::<[i32; 3]>(entry["point"].clone())
                        {
                            let plan = floors.entry(0).or_default();
                            plan.duplicate |=
                                plan.cells.insert((x, -1), Part::parse("road_ew")).is_some();
                        }
                    }
                }
            }
            if !floors.is_empty() {
                if index < base_len {
                    sites.plans.entry(id.to_owned()).or_insert(floors);
                } else {
                    sites.plans.insert(id.to_owned(), floors);
                }
            }
        }
        Ok(sites)
    }

    /// The stairwells are inside the fence. Keep the full approach
    /// from the sidewalk to the southern entrance (sections 17 and 18),
    /// leaving the separately assigned back bay in its own region.
    pub(crate) fn solar_center(&self) -> Result<Self> {
        self.refugee_sections("evac_center_8", &[(0, 2, ""), (1, 3, "_z1")])
    }

    /// The assigned guard in 19 and the hunter in 7 share one ground
    /// floor. Preserve their original offsets without adding a route stop.
    pub(crate) fn guard_post(&self) -> Result<Self> {
        self.refugee_sections("evac_center_19", &[(0, 3, "")])
    }

    fn refugee_sections(&self, id: &str, layers: &[(i8, i32, &str)]) -> Result<Self> {
        let source = self
            .plans
            .get("evac_center")
            .context("missing refugee center")?;
        let mut floors = BTreeMap::new();
        for &(z, width, suffix) in layers {
            let raw = source
                .get(&z)
                .filter(|layer| !layer.duplicate)
                .context("invalid center floor")?;
            let mut layer = Plan::default();
            for y in 0..3 {
                for x in 0..width {
                    let at = (6 + x, 6 + y);
                    let number = 7 + x + 5 * y;
                    let part = raw
                        .cells
                        .get(&at)
                        .filter(|part| {
                            part.map == format!("evac_center_{number}{suffix}") && part.facing == 0
                        })
                        .context("invalid center section")?;
                    layer.cells.insert(at, part.clone());
                }
            }
            floors.insert(z, layer);
        }
        Ok(Self {
            plans: BTreeMap::from([(id.into(), floors)]),
            ..Self::default()
        })
    }

    /// The logging clearings form an incomplete outer ring. Keep the four
    /// occupied sections, the matching roof and both local road connections.
    pub(crate) fn occupied_lumbermill(&self) -> Result<Self> {
        let id = "Occupied Lumbermill";
        let source = self.plans.get(id).context("missing occupied mill")?;
        let mut layers = BTreeMap::new();
        for (z, suffix) in [(0, "ocu"), (1, "roof")] {
            let raw = source
                .get(&z)
                .filter(|p| !p.duplicate)
                .context("invalid lumbermill floor")?;
            let mut layer = Plan::default();
            for x in 0..=1 {
                for y in 0..=1 {
                    let part = raw
                        .cells
                        .get(&(x, y))
                        .filter(|p| p.map == format!("lumbermill_{x}_{y}_{suffix}"))
                        .context("invalid lumbermill section")?;
                    layer.cells.insert((x, y), part.clone());
                }
                if z == 0 {
                    let road = raw
                        .cells
                        .get(&(x, -1))
                        .filter(|p| p.map == "road_ew")
                        .context("missing mill road")?;
                    layer.cells.insert((x, -1), road.clone());
                }
            }
            layers.insert(z, layer);
        }
        Ok(Self {
            plans: BTreeMap::from([(id.into(), layers)]),
            ..Self::default()
        })
    }

    /// The Hub's detached radio tower is ten sectors away. Assemble only
    /// the contiguous eight surface sections for the intercom route.
    pub(crate) fn hub_surface(&self) -> Result<Self> {
        let full = self
            .plans
            .get("hub_01")
            .and_then(|f| f.get(&0))
            .context("missing factory surface")?;
        let cells: BTreeMap<_, _> = full
            .cells
            .iter()
            .filter(|(_, p)| p.map.starts_with("robofachq_surface_"))
            .map(|(at, p)| (*at, p.clone()))
            .collect();
        ensure!(
            cells.len() == 8 && !full.duplicate,
            "invalid factory footprint"
        );
        Ok(Self {
            plans: BTreeMap::from([(
                "hub_01".into(),
                BTreeMap::from([(
                    0,
                    Plan {
                        cells,
                        ..Plan::default()
                    },
                )]),
            )]),
            ..Self::default()
        })
    }

    /// Keep the rectangular Hub wings in their original OMT positions.
    /// The two station rows touch the main building. The separate rail
    /// connector beyond them belongs to the microlab network.
    pub(crate) fn hub_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let source = self
            .plans
            .get("hub_01")
            .and_then(|levels| levels.get(&z))
            .context("missing Hub floor")?;
        let mut plan = Plan::default();
        let top = if matches!(z, -2 | -4) { -1 } else { 0 };
        ensure!(!source.duplicate, "ambiguous Hub floor");
        for y in top..=1 {
            for x in 0..4 {
                let section = source.cells.get(&(x, y)).context("incomplete Hub floor")?;
                ensure!(
                    section.map.starts_with("robofachq_") && section.facing == 0,
                    "unexpected Hub section"
                );
                plan.cells.insert((x, y), section.clone());
            }
        }
        plan.assemble(data, maps, "hub_01", z, seed)
    }

    /// Match the two complete source grids to the overmap special before
    /// applying the mission-only nested update in the basement.
    pub(crate) fn collapsed_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        z: i8,
        updates: &[serde_json::Value],
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        self.collapsed_floor_with_debris(data, maps, z, updates, seed, false)
    }

    pub(crate) fn collapsed_floor_with_debris<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        z: i8,
        updates: &[serde_json::Value],
        seed: u64,
        with_debris: bool,
    ) -> Result<SiteFloor<'a>> {
        let plan = self
            .plans
            .get("office_tower_collapsed")
            .and_then(|floors| floors.get(&z))
            .context("missing collapsed tower")?;
        let floor = maps.tower_floor(data, z, updates, seed, with_debris)?;
        ensure!(
            !plan.duplicate
                && plan.cells.len() == floor.sections.len()
                && floor.sections.iter().all(|s| {
                    let pos = (
                        i32::from(s.origin.x / SECTOR_SIZE),
                        i32::from(s.origin.y / SECTOR_SIZE),
                    );
                    plan.cells
                        .get(&pos)
                        .is_some_and(|p| p.map == s.map && p.facing == 0)
                }),
            "unexpected collapsed tower footprint"
        );
        Ok(floor)
    }

    /// Candidate building IDs. Actual entrances depend on the generated ground floor.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.plans
            .iter()
            .filter(|(_, floors)| floors.contains_key(&0))
            .map(|(id, _)| id.as_str())
    }

    /// Assemble only complete rectangular floors. A missing sibling or a hole must not
    /// become invented walkable ground. Reuse the same seed for all sibling crops.
    pub fn build_floor<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let plan = self
            .plans
            .get(id)
            .and_then(|floors| floors.get(&z))
            .with_context(|| format!("unknown floor {id} {z}"))?;
        plan.assemble(data, maps, id, z, seed)
    }
}

impl Plan {
    fn assemble<'a>(
        &self,
        data: &'a Catalog,
        maps: &MapLibrary,
        id: &str,
        z: i8,
        seed: u64,
    ) -> Result<SiteFloor<'a>> {
        let plan = self;
        ensure!(!plan.duplicate, "ambiguous footprint for {id} {z}");
        let bounds = |axis: fn(&(i32, i32)) -> i32| -> Result<(i32, u16)> {
            let lo = plan.cells.keys().map(axis).min().context("empty floor")?;
            let hi = plan.cells.keys().map(axis).max().context("empty floor")?;
            let count =
                u16::try_from(i64::from(hi) - i64::from(lo) + 1).context("oversized floor")?;
            Ok((
                lo,
                count.checked_mul(SECTOR_SIZE).context("oversized floor")?,
            ))
        };
        let (left, width) = bounds(|p| p.0)?;
        let (top, height) = bounds(|p| p.1)?;
        let area = usize::from(width) * usize::from(height);
        ensure!(
            area <= 1 << 20
                && ((plan.open_air && z > 0)
                    || area == plan.cells.len() * usize::from(SECTOR_SIZE).pow(2)),
            "incomplete or oversized footprint for {id} {z}"
        );
        let office = (id == "office_tower")
            .then(|| office::Office::read(plan, z, [left, top]))
            .transpose()?;
        let gap = if plan.open_air && z > 0 {
            Some(crate::Cell {
                terrain: data.terrain("t_open_air").context("missing open air")?,
                furniture: None,
            })
        } else {
            None
        };
        let mut tiles = vec![gap; area];
        let mut sections = Vec::new();
        let mut spawns = Vec::new();
        let mut radiation = crate::map::radiation::Radiation::default();
        let mut fields = Vec::new();
        let mut traps = Vec::new();
        let mut blood = Vec::new();
        let mut notes = Vec::new();
        for (&(x, y), part) in &plan.cells {
            let origin = Point {
                x: (x - left) as u16 * SECTOR_SIZE,
                y: (y - top) as u16 * SECTOR_SIZE,
            };
            let (mut local, rotation) = if id == "Occupied Lumbermill" && part.map == "road_ew" {
                maps.country_road(data, &serde_json::json!([]), seed)
                    .map(|g| (g, 0))
            } else if let Some(office) = &office {
                office.section(data, origin, seed)
            } else if id == "lab_mutagen_6_level" {
                maps.security_floor(data, &part.map, seed, plan.rooms)
            } else if plan.ruled {
                maps.build_on(data, &part.map, seed, &Default::default(), 0)
                    .map(|g| {
                        let rotation = g.map.section.as_ref().map_or(0, |s| s.turns);
                        (g, rotation)
                    })
            } else {
                maps.special_section(data, &part.map, seed)
            }
            .with_context(|| format!("{id} {z} at ({x},{y})"))?;
            nested::rotate_section(&mut local, part.facing)?;
            for p in paint::points((SECTOR_SIZE, SECTOR_SIZE)) {
                let at = Point {
                    x: origin.x + p.x,
                    y: origin.y + p.y,
                };
                tiles[paint::index(at, width)] = local.map.at(p);
            }
            ensure!(
                spawns.len() + local.spawns.len() <= 1 << 20,
                "too many floor placements"
            );
            ensure!(
                fields.len() + local.map.initial_fields.len() <= 1 << 20,
                "too many floor fields"
            );
            blood.extend(local.map.blood_stains().map(|(p, level)| {
                (
                    Point {
                        x: origin.x + p.x,
                        y: origin.y + p.y,
                    },
                    level,
                )
            }));
            radiation.append(origin, &local.map);
            notes.push((origin, std::mem::take(&mut local.map.annotations)));
            traps.extend(
                local
                    .map
                    .initial_traps
                    .into_iter()
                    .map(|t| t.offset(origin)),
            );
            fields.extend(
                local
                    .map
                    .initial_fields
                    .into_iter()
                    .map(|f| f.offset(origin)),
            );
            for mut spawn in local.spawns {
                spawn.position.x += origin.x;
                spawn.position.y += origin.y;
                spawns.push(spawn);
            }
            sections.push(SiteSection {
                map: part.map.clone(),
                origin,
                turns: (part.facing + rotation) % 4,
            });
        }
        let tiles = tiles
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .context("missing floor cell")?;
        let mut map = Map::from_cells(data, width, height, tiles);
        for (p, level) in blood {
            map.mark_blood(p, level);
        }
        map.radiation = radiation;
        map.initial_fields = fields;
        map.initial_traps = traps;
        for (origin, room) in notes {
            map.annotate(origin, room);
        }
        map.floor_sections = sections.clone().into();
        map.set_elevation(z);
        Ok(SiteFloor {
            sections,
            offset: [left, top],
            generated: GeneratedMap { map, spawns },
        })
    }
}
