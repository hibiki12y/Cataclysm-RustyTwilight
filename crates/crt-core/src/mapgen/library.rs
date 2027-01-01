//! Index standalone BN maps and their supported nested dependencies.

mod collapsed;
mod index;
mod levels;
mod source;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

pub(in crate::mapgen) use index::redirect_palette_rooms;
use index::Index;
pub(super) use source::Body;

use super::{extras, nested, weights::Weighted, GeneratedMap, MapSpec};
use crate::catalog::optional::Row;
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
pub(super) struct Section {
    record: usize,
    origin: Point,
}

/// A record can describe several 24×24 sections, and an id can have several variants.
/// Maps are checked on demand and the results are kept. Always pass the catalog
/// that was loaded together with this library.
#[derive(Debug, Default)]
pub struct MapLibrary {
    records: Vec<Record>,
    pub(super) sections: BTreeMap<String, Vec<(Section, u32)>>,
    pub(super) extended: Index,
    starts: Option<Index>,
    /// The same records as `starts`, read with the new rules.
    rules: Option<Index>,
    pub(super) mission_chunks: BTreeMap<String, Value>,
    pub(crate) mission_updates: BTreeMap<String, Value>,
    lab_methods: std::collections::BTreeSet<String>,
    security: BTreeMap<String, Value>,
    pub(super) shifts: BTreeMap<String, Value>,
    levels: levels::Levels,
    collapsed: BTreeMap<i8, (Targets, Value)>,
    pub(super) extras: extras::Extras,
    /// The `"method": "lua"` records: function and weight for each id.
    #[cfg(feature = "lua")]
    pub(super) lua_records: BTreeMap<String, Vec<(String, u32)>>,
    /// The functions of the approved mods, once a campaign allows them.
    #[cfg(feature = "lua")]
    pub(super) scripts: std::sync::Mutex<Option<std::sync::Arc<super::scripted::Scripts>>>,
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
    pub fn additional_record_count(&self, catalog: &Catalog) -> usize {
        self.extended.supported(catalog).count()
    }

    /// Keep the original list and variant weights stable for saves and seeded selection.
    /// This checks every additional map, so ask `has_map` about a single id.
    pub fn additional_ids<'a>(
        &'a self,
        catalog: &'a Catalog,
    ) -> impl ExactSizeIterator<Item = &'a str> {
        self.extended.ids(catalog).collect::<Vec<_>>().into_iter()
    }

    /// Whether `build` can generate this id.
    pub fn has_map(&self, catalog: &Catalog, id: &str) -> bool {
        #[cfg(feature = "lua")]
        if self.has_script_map(id) {
            return true;
        }
        self.sections.contains_key(id) || self.extended.variants(catalog, id).next().is_some()
    }

    /// All ids that `has_map` could accept, in the order of the two lists.
    pub(crate) fn candidates(&self) -> impl Iterator<Item = &str> {
        self.ids().chain(self.extended.candidates())
    }

    pub(crate) fn start_candidates(&self) -> impl Iterator<Item = &str> {
        self.starts.iter().flat_map(Index::candidates)
    }

    /// Whether `build_start` can generate this id.
    pub fn has_start(&self, catalog: &Catalog, id: &str) -> bool {
        self.starts
            .as_ref()
            .is_some_and(|starts| starts.variants(catalog, id).next().is_some())
    }

    pub(crate) fn with_start_maps() -> Self {
        Self {
            starts: Some(Index::projection()),
            rules: Some(Index::ruled()),
            ..Self::default()
        }
    }

    /// The nested maps and palettes of the start index, which extras draw with.
    /// The nested maps of the new rules, for an extra that draws them.
    pub(super) fn ruled_maps(&self) -> Option<&nested::Library> {
        self.rules.as_ref().map(|index| &index.nested)
    }

    pub(super) fn nested_maps(&self) -> Option<&nested::Library> {
        self.starts.as_ref().map(|index| &index.nested)
    }

    pub(crate) fn add_start_palette(&mut self, row: &Row) -> Result<()> {
        if let Some(index) = &mut self.starts {
            index.nested.add_palette(Body::palette(row)?);
        }
        if let Some(index) = &mut self.rules {
            index.nested.add_palette(Body::palette(row)?);
        }
        Ok(())
    }

    /// Only the projected index keeps the text of signs.
    pub(crate) fn add_snippets(&mut self, text: &str) -> Result<()> {
        if let Some(index) = &mut self.starts {
            let snippets = serde_json::from_str(text)?;
            index.nested.snippets.add(&snippets);
            self.extras.add_snippet(&snippets);
            if let Some(rules) = &mut self.rules {
                rules.nested.snippets.add(&snippets);
            }
        }
        Ok(())
    }

    /// All files are read. The maps themselves are checked when they are used.
    pub(crate) fn finish(&mut self, catalog: &Catalog) {
        self.extended.finish(catalog, &self.sections);
        for index in [&mut self.starts, &mut self.rules].into_iter().flatten() {
            index.finish(catalog, &BTreeMap::<String, ()>::new());
        }
    }

    /// Scenario-only JSON projections. These may omit e.g. vehicles and NPCs.
    /// This checks every projection, so ask `has_start` about a single id.
    pub fn start_ids<'a>(&'a self, catalog: &'a Catalog) -> impl Iterator<Item = &'a str> {
        self.starts.iter().flat_map(|index| index.ids(catalog))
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

    /// Whether the maps of the new rules were loaded. They come with the start maps.
    pub fn has_rules(&self) -> bool {
        self.rules.is_some()
    }

    /// Whether `build_on` draws this id from a record of the new rules or an
    /// attached Lua `mapgen_functions` record.
    pub fn has_ruled(&self, catalog: &Catalog, id: &str) -> bool {
        #[cfg(feature = "lua")]
        if self.has_script_map(id) {
            return true;
        }
        self.rules
            .as_ref()
            .is_some_and(|rules| rules.variants(catalog, id).next().is_some())
    }

    /// All ids that have a record of the new rules. This checks every record.
    pub fn ruled_ids<'a>(&'a self, catalog: &'a Catalog) -> impl Iterator<Item = &'a str> {
        self.rules.iter().flat_map(|rules| rules.ids(catalog))
    }

    /// Whether the new rules draw `id` from a record that `build_populated` cannot read.
    /// Any other id keeps the map that it has there.
    pub fn redraws(&self, catalog: &Catalog, id: &str) -> bool {
        let older = self
            .sections
            .get(id)
            .map_or_else(|| self.extended.variants(catalog, id).count(), Vec::len);
        self.rules
            .as_ref()
            .is_some_and(|rules| rules.variants(catalog, id).count() > older)
    }

    /// Generate a map by the new rules of `W_MAPGEN_RULES`: conditions on nested maps ask
    /// `around`, `predecessor_mapgen` draws its ground first, and the map lies `turns`
    /// quarter turns from the way it was written. An id without a record that needs these
    /// rules is built as `build_populated` builds it, unless it has to turn. The games
    /// without the rules must keep to `build_populated` and `build_start`.
    pub fn build_on<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
        around: &super::Neighbors,
        turns: u16,
    ) -> Result<GeneratedMap<'a>> {
        self.build_on_with_rotation(catalog, id, seed, around, turns, true)
    }

    /// Build a record with optional BN neighbor rotation into the unrotated
    /// record frame, preserving pre-gate saves when `rotate_neighbors` is false.
    pub(crate) fn build_on_with_rotation<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
        around: &super::Neighbors,
        turns: u16,
        rotate_neighbors: bool,
    ) -> Result<GeneratedMap<'a>> {
        #[cfg(feature = "lua")]
        if let Some(drawn) = self.scripted_for(catalog, id, seed, around, 0) {
            return drawn;
        }
        let index = self.rules.as_ref().context("start map index not loaded")?;
        if turns % 4 == 0 && !self.redraws(catalog, id) {
            return self.build_populated(catalog, id, seed);
        }
        self.draw_terrain(
            index.variants(catalog, id).collect(),
            catalog,
            id,
            seed,
            around,
            turns,
            rotate_neighbors,
            false,
            false,
            false,
            false,
        )
    }

    /// In a new world the neighboring terrain is known even when the JSON
    /// record faces north. Include boundary-crossing room templates, and
    /// evaluate nested conditions at every orientation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn scenario_record<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
        around: &super::Neighbors,
        turns: u16,
        wave28: bool,
        rotate_neighbors: bool,
        codex_fixes: bool,
        codex_b2: bool,
        codex_w2_b1: bool,
        codex_w2_b2: bool,
    ) -> Result<GeneratedMap<'a>> {
        #[cfg(feature = "lua")]
        if let Some(drawn) = self.scripted_for(catalog, id, seed, around, 0) {
            return drawn;
        }
        let index = self.rules.as_ref().context("start map index not loaded")?;
        let mut variants: Vec<_> = index.variants(catalog, id).collect();
        if wave28 {
            variants.extend(index.special(catalog, id));
            variants.extend(index.wave28(catalog, id));
        } else if variants.is_empty() {
            variants.extend(index.special(catalog, id));
        }
        if codex_fixes {
            variants.extend(index.codex_only(catalog, id, codex_b2, codex_w2_b1));
        }
        self.draw_terrain(
            variants,
            catalog,
            id,
            seed,
            around,
            turns,
            rotate_neighbors,
            codex_fixes,
            codex_b2,
            codex_w2_b1,
            codex_w2_b2,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_terrain<'a>(
        &self,
        variants: Vec<(Section, u32)>,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
        around: &super::Neighbors,
        turns: u16,
        rotate_neighbors: bool,
        codex_fixes: bool,
        codex_b2: bool,
        codex_w2_b1: bool,
        codex_w2_b2: bool,
    ) -> Result<GeneratedMap<'a>> {
        let index = self.rules.as_ref().context("start map index not loaded")?;
        ensure!(!variants.is_empty(), "no record of {id:?} can turn");
        let choices = Weighted::from_counts(variants).map_err(anyhow::Error::msg)?;
        let section = choices.pick(&mut Random(!seed));
        let (mut generated, turns) = index.generate_ruled(
            section.record,
            catalog,
            seed,
            around,
            turns,
            rotate_neighbors,
            codex_fixes,
            codex_b2,
            codex_w2_b1,
            codex_w2_b2,
        )?;
        Self::crop(&mut generated, section.origin)?;
        nested::rotate_section(&mut generated, turns)?;
        generated.map.section_seed = Some(seed);
        generated.map.section = Some(super::SiteSection {
            map: id.into(),
            origin: Point { x: 0, y: 0 },
            turns: turns % 4,
        });
        Ok(generated)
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
        nested.security_projection(data, &mut template);
        ensure!(
            nested.supports(data.into(), &template),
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
            index.nested.supports(data.into(), &template),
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
        #[cfg(feature = "lua")]
        if let Some(drawn) = self.scripted_for(catalog, id, seed, &Default::default(), 0) {
            return Ok((drawn?, 0));
        }
        let index = self.starts.as_ref().context("start map index not loaded")?;
        let mut variants: Vec<_> = index.variants(catalog, id).collect();
        if variants.is_empty() && special {
            variants.extend(index.special(catalog, id));
        }
        ensure!(
            !variants.is_empty(),
            "unknown or unsupported start map {id:?}"
        );
        let choices = Weighted::from_counts(variants).map_err(anyhow::Error::msg)?;
        let section = choices.pick(&mut Random(!seed));
        let (mut generated, turns) = index.generate(section.record, catalog, seed)?;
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
        for record in self.extended.supported(catalog) {
            self.extended.generate(record, catalog, 0)?;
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
        #[cfg(feature = "lua")]
        if let Some(drawn) = self.scripted_for(catalog, id, seed, &Default::default(), 0) {
            return drawn;
        }
        self.build_populated_json(catalog, id, seed)
    }

    /// Generate one JSON record without invoking Lua `mapgen_functions`.
    pub(super) fn build_populated_json<'a>(
        &self,
        catalog: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let strict = self.sections.get(id);
        let variants = strict.map_or_else(
            || self.extended.variants(catalog, id).collect(),
            Clone::clone,
        );
        ensure!(
            !variants.is_empty(),
            "unknown or unsupported mapgen id {id:?}"
        );
        let choices = Weighted::from_counts(variants).map_err(anyhow::Error::msg)?;
        // Variant selection must not consume the first tile roll of the map itself.
        let section = choices.pick(&mut Random(!seed));
        let (mut result, turns) = if strict.is_some() {
            (self.records[section.record].build(catalog, seed)?, 0)
        } else {
            self.extended.generate(section.record, catalog, seed)?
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

    pub(crate) fn add(&mut self, row: &Row, file: &Path, index: usize) -> Result<()> {
        let (mut entry, body) = Body::split(row)?;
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
        #[cfg(feature = "lua")]
        if entry["method"] == "lua" && entry["disabled"] != true {
            self.add_script_record(&entry);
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
                self.mission_updates.insert(id.into(), body.value());
            }
            if let Some(
                id @ ("microlab_portal_elevator_physics_shift" | "microlab_nether_glass_shift"),
            ) = entry["update_mapgen_id"].as_str()
            {
                self.shifts.insert(id.to_owned(), body.value());
            }
        }
        if let Some(id) = entry["update_mapgen_id"].as_str() {
            if entry["om_terrain"].is_null() && !entry["nested_mapgen_id"].is_string() {
                self.add_update(id, body.share());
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
                        self.mission_chunks.insert(id.to_owned(), body.value());
                    }
                    // This one palette puts the battery's state on an item group rule.
                    // Keep its physical battery in the same id/count model as other loot.
                    let mut projected = body.share();
                    if id == "lab_finale_loot_ice" {
                        let mut value = body.value();
                        if let Some(rules) = value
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
                        projected = Body::Value(value);
                    }
                    index.nested.add_wing(id, projected.share(), weight);
                    if let Some(rules) = &mut self.rules {
                        rules.add_ruled_chunk(id, projected.share(), weight);
                    }
                    index.nested.add(id, projected, weight);
                }
                self.extended.nested.add(id, body, weight);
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
                self.security.insert(id.to_owned(), body.value());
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
                    self.collapsed.insert(z, (targets.clone(), body.value()));
                }
            }
        }
        if !body.is_object() {
            return Ok(());
        }
        if let Some(starts) = &mut self.starts {
            // Skip invalid projections without making strictly supported maps unloadable.
            if let Some(size) = targets.size().ok().filter(|&s| targets.check(s).is_ok()) {
                let source = (file, index);
                starts.add(body.share(), targets.clone(), size, weight, source);
                if let Some(rules) = &mut self.rules {
                    rules.add(body.share(), targets.clone(), size, weight, source);
                }
            }
        }
        // Keep this list frozen: previously indexed row maps use the
        // original variant weights and random stream even if new variants exist.
        if !body.is_strict() {
            let size = targets.size()?;
            if targets.check(size).is_err() || !body.has_size(size) {
                // Only a readable map reports targets that do not match it.
                let Some(spec) = nested::Template::read(body.value(), Some(size), false) else {
                    return Ok(());
                };
                targets.check(spec.size())?;
            }
            let source = (file, index);
            self.extended.add(body, targets, size, weight, source);
            return Ok(());
        }
        let spec = body.spec()?;
        let size = spec.dimensions()?;
        targets.check(size)?;
        for (id, origin) in targets.origins() {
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

    fn check(&self, (width, height): (u16, u16)) -> Result<()> {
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
            }
            Self::Single(_) | Self::Shared(_) => {
                ensure!(self.ids().next().is_some(), "empty om_terrain list");
                ensure!(
                    width == SECTOR_SIZE && height == SECTOR_SIZE,
                    "expected a 24x24 mapgen object, got {width}x{height}"
                );
            }
        }
        for id in self.ids() {
            ensure!(
                !id.is_empty() && !id.chars().any(char::is_control),
                "invalid mapgen id {id:?}"
            );
        }
        Ok(())
    }

    fn ids(&self) -> impl Iterator<Item = &String> {
        let (single, shared, grid) = match self {
            Self::Single(id) => (Some(id), None, None),
            Self::Shared(ids) => (None, Some(ids), None),
            Self::Grid(rows) => (None, None, Some(rows)),
        };
        let grid = grid.into_iter().flatten().flatten();
        single
            .into_iter()
            .chain(shared.into_iter().flatten())
            .chain(grid)
    }

    /// The section of each id. The grid must have passed `check`.
    fn origins(self) -> Vec<(String, Point)> {
        let origin = Point { x: 0, y: 0 };
        match self {
            Self::Single(id) => vec![(id, origin)],
            Self::Shared(ids) => ids.into_iter().map(|id| (id, origin)).collect(),
            Self::Grid(rows) => rows
                .into_iter()
                .enumerate()
                .flat_map(|(y, row)| {
                    row.into_iter().enumerate().map(move |(x, id)| {
                        let origin = Point {
                            x: x as u16 * SECTOR_SIZE,
                            y: y as u16 * SECTOR_SIZE,
                        };
                        (id, origin)
                    })
                })
                .collect(),
        }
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
        #[cfg(feature = "lua")]
        if let Some(drawn) = self.scripted_for(data, id, seed, &Default::default(), 0) {
            return drawn;
        }
        if self.lab_method(id) {
            return super::sites::lab::underground(data, self, id, seed);
        }
        self.special_section(data, id, seed).map(|(g, _)| g)
    }
}

#[cfg(test)]
mod tests;
