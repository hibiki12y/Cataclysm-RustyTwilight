//! An opt-in index of standalone BN row maps. List and preview only the supported variants.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use super::{weights::Weighted, GeneratedMap, MapSpec};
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

/// A record can describe several 24×24 sections, and an id can have several variants.
#[derive(Debug, Default)]
pub struct MapLibrary {
    records: Vec<Record>,
    sections: BTreeMap<String, Vec<(Section, u32)>>,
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

    pub fn validate(&self, catalog: &Catalog) -> Result<()> {
        for record in &self.records {
            record.build(catalog, 0)?;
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
            .with_context(|| format!("unknown or unsupported mapgen id {id:?}"))?;
        let choices =
            Weighted::from_counts(variants.iter().copied()).map_err(anyhow::Error::msg)?;
        // Variant selection must not consume the first tile roll of the map itself.
        let section = choices.pick(&mut Random(!seed));
        let mut result = self.records[section.record].build(catalog, seed)?;
        let map = &result.map;
        if map.width() == SECTOR_SIZE && map.height() == SECTOR_SIZE {
            return Ok(result);
        }
        let mut cells = Vec::with_capacity(usize::from(SECTOR_SIZE).pow(2));
        for y in 0..SECTOR_SIZE {
            for x in 0..SECTOR_SIZE {
                let p = Point {
                    x: section.origin.x + x,
                    y: section.origin.y + y,
                };
                cells.push(map.at(p).context("section outside mapgen rows")?);
            }
        }
        result.map = Map::from_cells(catalog, SECTOR_SIZE, SECTOR_SIZE, cells);
        result.spawns.retain_mut(|spawn| {
            let point = &mut spawn.position;
            if point.x / SECTOR_SIZE != section.origin.x / SECTOR_SIZE
                || point.y / SECTOR_SIZE != section.origin.y / SECTOR_SIZE
            {
                return false;
            }
            point.x -= section.origin.x;
            point.y -= section.origin.y;
            true
        });
        Ok(result)
    }

    pub(crate) fn add(&mut self, text: &str, file: &Path, index: usize) -> Result<()> {
        let mut entry: Value = serde_json::from_str(text)?;
        if entry["method"] != "json" || entry["om_terrain"].is_null() || entry["disabled"] == true {
            return Ok(());
        }
        let Some(object) = entry["object"].as_object() else {
            return Ok(());
        };
        // Do not silently certify objects needing other placement or transformation rules.
        if !object.contains_key("rows")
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
        let targets: Targets = serde_json::from_value(entry["om_terrain"].take())
            .context("invalid om_terrain id, list or grid")?;
        let spec: MapSpec = serde_json::from_value(entry["object"].take())?;
        let (width, height) = spec.dimensions()?;
        let locations = targets.locations(width, height)?;
        for (id, origin) in locations {
            ensure!(
                !id.is_empty() && !id.chars().any(char::is_control),
                "invalid mapgen id {id:?}"
            );
            if id != "null" {
                let section = Section {
                    record: self.records.len(),
                    origin,
                };
                self.sections
                    .entry(id)
                    .or_default()
                    .push((section, weight as u32));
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
        Ok(locations)
    }
}
