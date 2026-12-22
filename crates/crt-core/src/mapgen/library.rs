//! Index standalone BN maps and their supported nested dependencies.

mod collapsed;
mod levels;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::{nested, start, weights::Weighted, GeneratedMap, MapSpec, NamedPalette};
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Map, Point};

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Targets {
    Single(String),
    Shared(Vec<String>),
    Grid(Vec<Vec<String>>),
}

#[derive(Debug)]
struct Record {
    file: PathBuf,
    index: usize,
    spec: MapSpec,
}

impl Record {
    fn build<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<GeneratedMap<'a>> {
        self.spec
            .build_populated(catalog, seed)
            .with_context(|| format!("{}: mapgen entry {}", self.file.display(), self.index))
    }
}

#[derive(Clone, Copy, Debug)]
struct Section {
    record: usize,
    origin: Point,
}

#[derive(Debug)]
struct Extra {
    file: PathBuf,
    index: usize,
    spec: nested::Template,
    weight: u32,
    locations: Vec<(String, Point)>,
}

/// A record can describe several 24×24 sections, and an id can have several variants.
#[derive(Debug, Default)]
pub struct MapLibrary {
    records: Vec<Record>,
    sections: BTreeMap<String, Vec<(Section, u32)>>,
    extended: Index,
    starts: Option<Index>,
    pub(super) mission_chunks: BTreeMap<String, Value>,
    pub(crate) mission_updates: BTreeMap<String, Value>,
    lab_methods: std::collections::BTreeSet<String>,
    security: BTreeMap<String, Value>,
    pub(super) shifts: BTreeMap<String, Value>,
    levels: levels::Levels,
    collapsed: BTreeMap<i8, (Targets, Value)>,
}

#[derive(Default, Debug)]
struct Index {
    extra: Vec<Extra>,
    additional: BTreeMap<String, Vec<(Section, u32)>>,
    special: BTreeMap<String, Vec<(Section, u32)>>,
    nested: nested::Library,
}

impl MapLibrary {
    /// Count source objects once, regardless of how many ids each one supplies.
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// Sorted, unique overmap terrain ids. The "null" hole in a region is not a map.
    pub fn ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.sections.keys().map(String::as_str)
    }

    /// Additional records that supply at least one id absent from the original index.
    pub fn additional_record_count(&self) -> usize {
        self.extended.extra.len()
    }

    /// Keep the original list and variant weights stable for saves and seeded selection.
    pub fn additional_ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.extended.additional.keys().map(String::as_str)
    }

    pub(crate) fn with_start_maps() -> Self {
        let mut index = Index::default();
        index.nested.palettes = Some(BTreeMap::new());
        Self {
            starts: Some(index),
            ..Self::default()
        }
    }

    pub(crate) fn add_start_palette(&mut self, text: &str) -> Result<()> {
        if let Some(index) = &mut self.starts {
            let mut value = serde_json::from_str(text)?;
            let Some(fixtures) = start::project(&mut value).filter(|f| f.coordinates.is_empty())
            else {
                return Ok(());
            };
            if let Ok(palette) = serde_json::from_value::<NamedPalette>(value) {
                let (id, mut palette) = palette.into_parts();
                palette.fixtures = fixtures.symbols;
                palette.placed = fixtures.placed.symbols;
                if let Some(palettes) = &mut index.nested.palettes {
                    palettes.insert(id, palette);
                }
            }
        }
        Ok(())
    }

    /// Only the projected index keeps the text of signs.
    pub(crate) fn add_snippets(&mut self, text: &str) -> Result<()> {
        if let Some(index) = &mut self.starts {
            index.nested.snippets.add(&serde_json::from_str(text)?);
        }
        Ok(())
    }

    pub(crate) fn finish(&mut self, catalog: &Catalog) {
        self.extended.finish(catalog, &self.sections, |record| {
            self.levels.keep_base(record)
        });
        if let Some(index) = &mut self.starts {
            index.finish(catalog, &BTreeMap::new(), |_| {});
        }
    }

    /// Scenario-only JSON projections. These may omit e.g. vehicles and NPCs.
    pub fn start_ids(&self) -> impl Iterator<Item = &str> {
        self.starts
            .iter()
            .flat_map(|s| s.additional.keys().map(String::as_str))
    }

    /// Generate a scenario map from the separate index and crop its selected footprint.
    pub fn build_start<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        self.oriented_start(catalog, id, seed).map(|(map, _)| map)
    }

    pub(super) fn oriented_start<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        self.projected(catalog, id, seed, false)
    }

    pub(super) fn special_section<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        self.projected(catalog, id, seed, true)
    }

    pub(super) fn lab_method(&self, id: &str) -> bool {
        self.lab_methods.contains(id)
    }

    pub(super) fn security_floor<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
        rooms: bool,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let Some(source) = self.security.get(id) else {
            return self.special_section(data, id, seed);
        };
        if let Ok(room) = self.special_section(data, id, seed) {
            return Ok(room);
        }
        let mut body = source.clone();
        let training = id == "lab_security_z-5";
        if training {
            body.as_object_mut()
                .context("invalid training floor")?
                .remove("set");
        }
        let nested = &self
            .starts
            .as_ref()
            .context("start map index not loaded")?
            .nested;
        let mut template = nested::Template::read(body, Some((SECTOR_SIZE, SECTOR_SIZE)), true)
            .context("invalid laboratory wing")?;
        if rooms && !training {
            return nested.generate_wing(template, data, seed);
        }
        nested.security_projection(&mut template);
        ensure!(
            nested.supports(data, &template),
            "missing security wing dependencies"
        );
        let (mut g, turns) = nested.generate(&template, data, seed)?;
        if training {
            super::sites::laboratory::training_floor(&mut g, source, seed)?;
        }
        Ok((g, turns))
    }

    pub(super) fn projected_template<'a>(
        &self,
        data: &'a Catalog,
        body: Value,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let index = self.starts.as_ref().context("start map index not loaded")?;
        let template = nested::Template::read(body, Some((SECTOR_SIZE, SECTOR_SIZE)), true)
            .context("invalid procedural template")?;
        ensure!(
            index.nested.supports(data, &template),
            "missing procedural map dependencies"
        );
        index.nested.generate(&template, data, seed).map(|(g, _)| g)
    }

    fn projected<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
        special: bool,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        let index = self.starts.as_ref().context("start map index not loaded")?;
        let variants = index
            .additional
            .get(id)
            .or_else(|| if special { index.special.get(id) } else { None })
            .with_context(|| format!("unknown or unsupported start map {id:?}"))?;
        let choices =
            Weighted::from_counts(variants.iter().copied()).map_err(anyhow::Error::msg)?;
        let section = choices.pick(&mut Random(!seed));
        let (mut generated, turns) =
            index.generate_extra(&index.extra[section.record], catalog, seed)?;
        Self::crop(&mut generated, section.origin)?;
        nested::rotate_section(&mut generated, turns)?;
        generated.map.section_seed = Some(seed);
        generated.map.section = Some(super::SiteSection {
            map: id.into(),
            origin: Point { x: 0, y: 0 },
            turns: turns % 4,
        });
        Ok((generated, turns % 4))
    }

    pub fn validate(&self, catalog: &Catalog) -> Result<()> {
        for record in &self.records {
            record.build(catalog, 0)?;
        }
        for record in &self.extended.extra {
            self.extended.generate_extra(record, catalog, 0)?;
        }
        Ok(())
    }

    /// Return the terrain and furniture projection used by the plain preview.
    pub fn build<'a>(&self, catalog: &'a Catalog, id: &str, seed: u64) -> Result<Map<'a>> {
        Ok(self.build_populated(catalog, id, seed)?.map)
    }

    /// Generate one record before cropping. Sibling sections share the same terrain, palette
    /// and spawn rolls. Return placement coordinates relative to the requested section.
    pub fn build_populated<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let variants = self
            .sections
            .get(id)
            .or_else(|| self.extended.additional.get(id))
            .with_context(|| format!("unknown or unsupported mapgen id {id:?}"))?;
        let choices =
            Weighted::from_counts(variants.iter().copied()).map_err(anyhow::Error::msg)?;
        // Variant selection must not consume the first tile roll of the map itself.
        let section = choices.pick(&mut Random(!seed));
        let (mut result, turns) = if self.sections.contains_key(id) {
            (self.records[section.record].build(catalog, seed)?, 0)
        } else {
            self.extended
                .generate_extra(&self.extended.extra[section.record], catalog, seed)?
        };
        Self::crop(&mut result, section.origin)?;
        nested::rotate_section(&mut result, turns)?;
        result.map.section_seed = Some(seed);
        result.map.section = Some(super::SiteSection {
            map: id.into(),
            origin: Point { x: 0, y: 0 },
            turns: turns % 4,
        });
        Ok(result)
    }

    fn crop(result: &mut GeneratedMap, origin: Point) -> Result<()> {
        let map = &result.map;
        if map.width() == SECTOR_SIZE && map.height() == SECTOR_SIZE {
            return Ok(());
        }
        let mut cells = Vec::with_capacity(usize::from(SECTOR_SIZE).pow(2));
        for y in 0..SECTOR_SIZE {
            for x in 0..SECTOR_SIZE {
                let p = Point {
                    x: origin.x + x,
                    y: origin.y + y,
                };
                cells.push(map.at(p).context("section outside mapgen rows")?);
            }
        }
        let mut cropped = Map::from_cells(map.catalog(), SECTOR_SIZE, SECTOR_SIZE, cells);
        let inside = |point: &mut Point| {
            if point.x / SECTOR_SIZE != origin.x / SECTOR_SIZE
                || point.y / SECTOR_SIZE != origin.y / SECTOR_SIZE
            {
                return false;
            }
            point.x -= origin.x;
            point.y -= origin.y;
            true
        };
        result
            .spawns
            .retain_mut(|spawn| inside(&mut spawn.position));
        cropped.initial_traps = std::mem::take(&mut result.map.initial_traps);
        cropped
            .initial_traps
            .retain_mut(|t| inside(&mut t.position));
        cropped.radiation = result
            .map
            .radiation
            .transform(|mut p| inside(&mut p).then_some(p));
        cropped.initial_fields = std::mem::take(&mut result.map.initial_fields);
        cropped
            .initial_fields
            .retain_mut(|field| inside(&mut field.position));
        cropped.annotations = std::mem::take(&mut result.map.annotations)
            .relocate(|mut p| inside(&mut p).then_some(p));
        result.map = cropped;
        Ok(())
    }

    pub(crate) fn add(&mut self, text: &str, file: &Path, index: usize) -> Result<()> {
        let mut entry: Value = serde_json::from_str(text)?;
        if self.starts.is_some() && entry["method"] == "lua" && entry["disabled"] != true {
            for id in entry["om_terrain"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if matches!(
                    (entry["luamethod"].as_str(), id),
                    (Some("lab"), "lab_stairs" | "lab_finale")
                        | (Some("lab_ice"), "ice_lab_stairs" | "ice_lab_finale")
                ) {
                    self.lab_methods.insert(id.to_owned());
                }
            }
        }
        if entry["method"] != "json" || entry["disabled"] == true {
            return Ok(());
        }
        if self.starts.is_some() {
            if let Some(
                id @ ("refcenter_unlock_roofstairs"
                | "cardboard_castle_1_main"
                | "cardboard_castle_1_roof"),
            ) = entry["update_mapgen_id"].as_str()
            {
                self.mission_updates
                    .insert(id.into(), entry["object"].clone());
            }
            if let Some(
                id @ ("microlab_portal_elevator_physics_shift" | "microlab_nether_glass_shift"),
            ) = entry["update_mapgen_id"].as_str()
            {
                self.shifts.insert(id.to_owned(), entry["object"].clone());
            }
        }
        if entry["om_terrain"].is_null() && !entry["nested_mapgen_id"].is_string() {
            return Ok(());
        }
        let weight: i32 = entry
            .get("weight")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or(1000);
        if weight <= 0 {
            return Ok(());
        }
        let weight = weight as u32;
        if entry["om_terrain"].is_null() {
            if let Some(id) = entry["nested_mapgen_id"].take().as_str() {
                if let Some(index) = &mut self.starts {
                    let mut body = entry["object"].clone();
                    // The start projection omits NPC and vehicle placement. Retain
                    // the matching source for mission-triggered placements.
                    if matches!(
                        id,
                        "robofac_mi2_convoy_ambush_chunk"
                            | "robofac_hq_surface_freemerchant_camp"
                            | "robofac_hq_surface_merc_1"
                            | "homeless_camp_refurb_1"
                            | "homeless_camp_refurb_2"
                            | "homeless_camp_refurb_3"
                            | "homeless_camp_refurb_4"
                            | "homeless_camp_refurb_5"
                            | "isherwood_outbuilding_kilns"
                            | "cabin_isherwood_update"
                            | "occupied_lum_wall_0_0"
                            | "occupied_lum_wall_0_1"
                            | "occupied_lum_wall_1_0"
                            | "occupied_lum_wall_1_1"
                            | "occupied_lum_hotel_1_1"
                            | "occupied_lum_hotel_roof_1_1"
                            | "cardboard_castle_1_main"
                            | "cardboard_castle_1_roof"
                            | "robofac_radio_leech"
                    ) || id.starts_with("tacoma_commune_")
                    {
                        self.mission_chunks.insert(id.to_owned(), body.clone());
                    }
                    // This one palette puts the battery's state on an item group rule.
                    // Keep its physical battery in the same id/count model as other loot.
                    if id == "lab_finale_loot_ice" {
                        if let Some(rules) = body
                            .pointer_mut("/mapping/R/items")
                            .and_then(Value::as_array_mut)
                        {
                            for rule in rules {
                                if rule["item"] == "heavy_atomic_battery_cell" {
                                    if let Some(row) = rule.as_object_mut() {
                                        row.remove("charges");
                                    }
                                }
                            }
                        }
                    }
                    index.nested.add(id, body, weight);
                }
                self.extended.nested.add(id, entry["object"].take(), weight);
            }
            return Ok(());
        }
        if self.starts.is_some() {
            let id = entry["om_terrain"]
                .as_str()
                .or_else(|| entry["om_terrain"][0].as_str());
            if let Some(id) = id.filter(|id| {
                matches!(
                    *id,
                    "lab_security_z0"
                        | "lab_security_z-1"
                        | "lab_security_z-2"
                        | "lab_security_z-3"
                        | "lab_security_z-4"
                        | "lab_security_z-5"
                        | "underground_lab_central_-5W"
                        | "underground_lab_central_-5E"
                )
            }) {
                self.security.insert(id.to_owned(), entry["object"].clone());
            }
        }
        let targets: Targets = serde_json::from_value(entry["om_terrain"].take())
            .context("invalid om_terrain id, list or grid")?;
        if self.starts.is_some() {
            if let Targets::Grid(rows) = &targets {
                let z = match rows.first().and_then(|row| row.first()).map(String::as_str) {
                    Some("office_tower_collapse_a0") => Some(0),
                    Some("office_tower_collapse_b_a0") => Some(-1),
                    _ => None,
                };
                if let Some(z) = z {
                    self.collapsed
                        .insert(z, (targets.clone(), entry["object"].clone()));
                }
            }
        }
        let Some(object) = entry["object"].as_object() else {
            return Ok(());
        };
        if let Some(starts) = &mut self.starts {
            let value = entry["object"].clone();
            // Skip invalid projections without making strictly supported maps unloadable.
            if let Ok(Some(record)) = Extra::read(value, targets.clone(), file, index, weight, true)
            {
                starts.extra.push(record);
            }
        }
        // Keep this list frozen: previously indexed row maps use the
        // original variant weights and random stream even if new variants exist.
        if !object.contains_key("rows")
            || object
                .get("mapping")
                .and_then(Value::as_object)
                .is_some_and(|keys| keys.values().any(|pieces| pieces.get("nested").is_some()))
            || object.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "rows"
                        | "fill_ter"
                        | "palettes"
                        | "parameters"
                        | "terrain"
                        | "furniture"
                        | "mapping"
                        | "item"
                        | "monster"
                        | "place_item"
                        | "place_monster"
                        | "items"
                        | "monsters"
                        | "place_items"
                        | "place_loot"
                        | "place_monsters"
                )
            })
        {
            if let Some(record) =
                Extra::read(entry["object"].take(), targets, file, index, weight, false)?
            {
                self.extended.extra.push(record);
            }
            return Ok(());
        }
        let spec: MapSpec = serde_json::from_value(entry["object"].take())?;
        let (width, height) = spec.dimensions()?;
        let locations = targets.locations(width, height)?;
        for (id, origin) in locations {
            if id != "null" {
                let section = Section {
                    record: self.records.len(),
                    origin,
                };
                self.sections.entry(id).or_default().push((section, weight));
            }
        }
        self.records.push(Record {
            file: file.to_owned(),
            index,
            spec,
        });
        Ok(())
    }
}

impl Extra {
    fn read(
        value: Value,
        targets: Targets,
        file: &Path,
        index: usize,
        weight: u32,
        projected: bool,
    ) -> Result<Option<Self>> {
        let Some(spec) = nested::Template::read(value, Some(targets.size()?), projected) else {
            return Ok(None);
        };
        let (width, height) = spec.size();
        let locations = targets.locations(width, height)?;
        Ok(Some(Self {
            file: file.to_owned(),
            index,
            spec,
            weight,
            locations,
        }))
    }
}

impl Index {
    fn finish(
        &mut self,
        catalog: &Catalog,
        excluded: &BTreeMap<String, Vec<(Section, u32)>>,
        mut unsupported: impl FnMut(Extra),
    ) {
        self.nested.finish(catalog);
        for mut record in std::mem::take(&mut self.extra) {
            record
                .locations
                .retain(|(id, _)| id != "null" && !excluded.contains_key(id));
            if record.locations.is_empty() {
                continue;
            }
            let projected = self.nested.palettes.is_some();
            let ice = projected
                && record
                    .locations
                    .iter()
                    .all(|(id, _)| id == "lab_finale_1level_ice");
            // Two Necropolis templates contain markers wholly below the
            // declared OMT grid. BN loads only placements inside a sibling.
            let vault = projected
                && record.locations.iter().all(|(id, _)| {
                    matches!(
                        id.as_str(),
                        "necropolis_a_1"
                            | "necropolis_a_2"
                            | "necropolis_a_3"
                            | "necropolis_a_10"
                            | "necropolis_a_11"
                            | "necropolis_a_12"
                            | "necropolis_d_79"
                            | "necropolis_d_80"
                            | "necropolis_d_81"
                    )
                });
            if !ice && self.nested.supports(catalog, &record.spec) {
                self.extra.push(record);
            } else if ice
                || vault
                || projected
                    && record.locations.iter().all(|(id, _)| {
                        matches!(
                            id.as_str(),
                            "island_sand"
                                | "mi-go_camp1"
                                | "mi-go_camp2"
                                | "loffice_tower_13"
                                | "loffice_tower_14"
                                | "loffice_tower_15"
                                | "loffice_tower_16"
                        )
                    })
            {
                if vault {
                    record.spec.omit_external_rows();
                }
                record.spec.clip = !ice && !vault;
                if self.nested.supports(catalog, &record.spec) {
                    for (id, origin) in record.locations.drain(..) {
                        self.special.entry(id).or_default().push((
                            Section {
                                record: self.extra.len(),
                                origin,
                            },
                            record.weight,
                        ));
                    }
                    self.extra.push(record);
                }
            } else {
                unsupported(record);
            }
        }
        for (record, entry) in self.extra.iter_mut().enumerate() {
            for (id, origin) in entry.locations.drain(..) {
                self.additional
                    .entry(id)
                    .or_default()
                    .push((Section { record, origin }, entry.weight));
            }
        }
    }

    fn generate_extra<'a>(
        &self,
        record: &Extra,
        catalog: &'a Catalog,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, u16)> {
        self.nested
            .generate(&record.spec, catalog, seed)
            .with_context(|| format!("{}: mapgen entry {}", record.file.display(), record.index))
    }
}

impl Targets {
    /// A fill-only map has no rows from which to infer the size of its grid.
    fn size(&self) -> Result<(u16, u16)> {
        let Self::Grid(rows) = self else {
            return Ok((SECTOR_SIZE, SECTOR_SIZE));
        };
        let span = |count| {
            u16::try_from(count)
                .ok()
                .and_then(|n| n.checked_mul(SECTOR_SIZE))
                .filter(|n| *n > 0)
                .context("invalid om_terrain grid size")
        };
        Ok((span(rows.first().map_or(0, Vec::len))?, span(rows.len())?))
    }

    fn locations(self, width: u16, height: u16) -> Result<Vec<(String, Point)>> {
        let mut locations = Vec::new();
        match self {
            Self::Grid(rows) => {
                let side = usize::from(SECTOR_SIZE);
                ensure!(
                    rows.len() * side == usize::from(height)
                        && rows
                            .iter()
                            .all(|row| row.len() * side == usize::from(width)),
                    "om_terrain grid does not match {width}x{height} rows"
                );
                for (y, row) in rows.into_iter().enumerate() {
                    for (x, id) in row.into_iter().enumerate() {
                        locations.push((
                            id,
                            Point {
                                x: x as u16 * SECTOR_SIZE,
                                y: y as u16 * SECTOR_SIZE,
                            },
                        ));
                    }
                }
            }
            Self::Single(id) => return Self::Shared(vec![id]).locations(width, height),
            Self::Shared(ids) => {
                ensure!(!ids.is_empty(), "empty om_terrain list");
                ensure!(
                    width == SECTOR_SIZE && height == SECTOR_SIZE,
                    "expected a 24x24 mapgen object, got {width}x{height}"
                );
                locations.extend(ids.into_iter().map(|id| (id, Point { x: 0, y: 0 })));
            }
        }
        for (id, _) in &locations {
            ensure!(
                !id.is_empty() && !id.chars().any(char::is_control),
                "invalid mapgen id {id:?}"
            );
        }
        Ok(locations)
    }
}

impl MapLibrary {
    /// Playable sector projections including complete boundary-crossing room layouts.
    pub fn build_expedition<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        if self.lab_method(id) {
            return super::sites::lab::underground(data, self, id, seed);
        }
        self.special_section(data, id, seed).map(|(g, _)| g)
    }
}
