//! Index standalone BN maps and their supported nested dependencies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::{nested, weights::Weighted, GeneratedMap, MapSpec};
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Map, Point};

#[derive(Deserialize)]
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
    extra: Vec<Extra>,
    additional: BTreeMap<String, Vec<(Section, u32)>>,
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
        self.extra.len()
    }

    /// Keep the original list and variant weights stable for saves and seeded selection.
    pub fn additional_ids(&self) -> impl ExactSizeIterator<Item = &str> {
        self.additional.keys().map(String::as_str)
    }

    pub(crate) fn finish(&mut self, catalog: &Catalog) {
        self.nested.finish(catalog);
        self.extra.retain_mut(|record| {
            record
                .locations
                .retain(|(id, _)| id != "null" && !self.sections.contains_key(id));
            !record.locations.is_empty() && self.nested.supports(catalog, &record.spec)
        });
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

    pub fn validate(&self, catalog: &Catalog) -> Result<()> {
        for record in &self.records {
            record.build(catalog, 0)?;
        }
        for record in &self.extra {
            self.generate_extra(record, catalog, 0)?;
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
            .or_else(|| self.additional.get(id))
            .with_context(|| format!("unknown or unsupported mapgen id {id:?}"))?;
        let choices =
            Weighted::from_counts(variants.iter().copied()).map_err(anyhow::Error::msg)?;
        // Variant selection must not consume the first tile roll of the map itself.
        let section = choices.pick(&mut Random(!seed));
        let (mut result, turns) = if self.sections.contains_key(id) {
            (self.records[section.record].build(catalog, seed)?, 0)
        } else {
            self.generate_extra(&self.extra[section.record], catalog, seed)?
        };
        Self::crop(&mut result, section.origin)?;
        nested::rotate_section(&mut result, turns)?;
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
        result.map = Map::from_cells(map.catalog(), SECTOR_SIZE, SECTOR_SIZE, cells);
        result.spawns.retain_mut(|spawn| {
            let point = &mut spawn.position;
            if point.x / SECTOR_SIZE != origin.x / SECTOR_SIZE
                || point.y / SECTOR_SIZE != origin.y / SECTOR_SIZE
            {
                return false;
            }
            point.x -= origin.x;
            point.y -= origin.y;
            true
        });
        Ok(())
    }

    pub(crate) fn add(&mut self, text: &str, file: &Path, index: usize) -> Result<()> {
        let mut entry: Value = serde_json::from_str(text)?;
        if entry["method"] != "json" || entry["disabled"] == true {
            return Ok(());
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
                self.nested.add(id, entry["object"].take(), weight);
            }
            return Ok(());
        }
        let targets: Targets = serde_json::from_value(entry["om_terrain"].take())
            .context("invalid om_terrain id, list or grid")?;
        let Some(object) = entry["object"].as_object() else {
            return Ok(());
        };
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
            let Some(spec) = nested::Template::read(entry["object"].take(), Some(targets.size()?))
            else {
                return Ok(());
            };
            let (width, height) = spec.size();
            let locations = targets.locations(width, height)?;
            self.extra.push(Extra {
                file: file.to_owned(),
                index,
                spec,
                weight,
                locations,
            });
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
