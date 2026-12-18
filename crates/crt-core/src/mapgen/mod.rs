//! Seeded terrain and furniture from a single-level JSON mapgen object.

mod palette;
mod region;
mod weights;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::{random::Random, Catalog, Map};
pub(crate) use palette::{validate_palettes, NamedPalette, Palette};
pub(crate) use region::{Region, RegionSettings};

/// Check every alternative before sampling, even one with a very small weight.
/// The caller verifies terminal ids. They need no outgoing edges here.
fn check_cycles<'a, T, I>(
    name: &str,
    entries: &'a BTreeMap<String, T>,
    edges: impl Fn(&'a T) -> I,
) -> Result<()>
where
    I: Iterator<Item = &'a String>,
{
    let mut complete = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    for root in entries.keys() {
        let mut pending = vec![(root, false)];
        while let Some((id, exit)) = pending.pop() {
            if exit {
                visiting.remove(id);
                complete.insert(id);
            } else if !complete.contains(id) {
                if let Some(entry) = entries.get(id) {
                    ensure!(visiting.insert(id), "{name} cycle involving {id}");
                    pending.push((id, true));
                    pending.extend(edges(entry).map(|id| (id, false)));
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapSpec {
    pub rows: Vec<String>,
    pub fill_ter: Option<String>,
    #[serde(flatten)]
    palette: Palette,
}

impl MapSpec {
    /// Do not silently certify objects needing unsupported placement or transformation rules.
    pub(crate) fn standalone(record: &str) -> Result<Option<Self>> {
        let mut entry: serde_json::Value = serde_json::from_str(record)?;
        if entry["method"] != "json" || entry["om_terrain"].is_null() {
            return Ok(None);
        }
        let Some(object) = entry["object"].as_object() else {
            return Ok(None);
        };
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
                )
            })
        {
            return Ok(None);
        }
        Ok(Some(serde_json::from_value(entry["object"].take())?))
    }

    /// Fixed maps and the original relay mission do not require a seed.
    pub fn build<'a>(&self, catalog: &'a Catalog) -> Result<Map<'a>> {
        self.build_seeded(catalog, 0)
    }

    pub fn build_seeded<'a>(&self, catalog: &'a Catalog, seed: u64) -> Result<Map<'a>> {
        let mut rng = Random(seed);
        let height = u16::try_from(self.rows.len()).context("map too tall")?;
        let first = self.rows.first().context("map has no rows")?;
        let width = u16::try_from(first.graphemes(true).count()).context("map too wide")?;
        ensure!(width > 0, "empty map row");
        let fill = self
            .fill_ter
            .as_deref()
            .map(|id| {
                catalog
                    .terrain(id)
                    .with_context(|| format!("unknown terrain {id}"))
            })
            .transpose()?;
        let placements = self.palette.prepare(catalog, &mut rng)?;
        let mut cells = Vec::new();
        for (y, row) in self.rows.iter().enumerate() {
            let start = cells.len();
            for (x, key) in row.graphemes(true).enumerate() {
                palette::check_key(key)?;
                cells.push(
                    placements
                        .cell(catalog, key, fill, &mut rng)
                        .with_context(|| format!("map key {key:?} at ({x}, {y})"))?,
                );
            }
            ensure!(
                cells.len() - start == usize::from(width),
                "uneven map row at y={y}"
            );
        }
        catalog.region.apply(catalog, &mut cells, &mut rng);
        Ok(Map::from_cells(catalog, width, height, cells))
    }
}
