//! Resolve the default region's placeholders after all row and palette placements.
//! See region_terrain_and_furniture_settings::resolve in src/regional_settings.cpp.

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::{check_cycles, weights::Weighted};
use crate::{random::Random, Catalog, Cell, Definition};

type Templates = BTreeMap<String, BTreeMap<String, u32>>;
type Table = BTreeMap<String, Weighted<String>>;

#[derive(Deserialize)]
pub(crate) struct RegionSettings {
    terrain: Templates,
    furniture: Templates,
}

#[derive(Debug, Default)]
pub(crate) struct Region {
    terrain: Table,
    furniture: Table,
}

impl RegionSettings {
    /// Ignore other regions and fields such as city placement, forest biomes and weather.
    pub fn read(text: &str) -> Result<Option<Self>> {
        #[derive(Deserialize)]
        struct Entry<'a> {
            id: String,
            #[serde(borrow)]
            region_terrain_and_furniture: Option<&'a serde_json::value::RawValue>,
        }

        let entry: Entry = serde_json::from_str(text)?;
        if entry.id != "default" {
            return Ok(None);
        }
        let rules = entry
            .region_terrain_and_furniture
            .context("default region requires region_terrain_and_furniture")?;
        Ok(Some(serde_json::from_str(rules.get())?))
    }

    pub fn compile(self, catalog: &Catalog) -> Result<Region> {
        Ok(Region {
            terrain: compile("terrain", self.terrain, |id| catalog.terrain(id))?,
            furniture: compile("furniture", self.furniture, |id| catalog.furniture(id))?,
        })
    }
}

/// Canonicalize both ends before checking cycles so aliases cannot hide a loop.
fn compile<'a>(
    layer: &str,
    templates: Templates,
    lookup: impl Fn(&str) -> Option<&'a Definition>,
) -> Result<Table> {
    let canonical = |id: &str| {
        lookup(id)
            .map(|def| def.id.clone())
            .with_context(|| format!("unknown regional {layer} {id}"))
    };
    let mut table = Table::new();
    for (name, options) in templates {
        let name = canonical(&name)?;
        let mut choices = Vec::with_capacity(options.len());
        for (id, count) in options {
            let target = if layer == "furniture" && id == "f_null" {
                id
            } else {
                canonical(&id).with_context(|| format!("template {name}"))?
            };
            choices.push((target, count));
        }
        let weights = Weighted::from_counts(choices)
            .map_err(|e| anyhow::anyhow!("regional {layer} {name}: {e}"))?;
        ensure!(
            table.insert(name.clone(), weights).is_none(),
            "duplicate regional {layer} {name}"
        );
    }
    check_cycles("regional template", &table, Weighted::values)?;
    Ok(table)
}

impl Region {
    pub fn len(&self) -> usize {
        self.terrain.len() + self.furniture.len()
    }

    pub fn apply<'a>(&self, catalog: &'a Catalog, cells: &mut [Cell<'a>], rng: &mut Random) {
        for cell in cells {
            while let Some(choices) = self.terrain.get(&cell.terrain.id) {
                cell.terrain = catalog
                    .terrain(choices.pick(rng))
                    .expect("validated terrain");
            }
            while let Some(choices) = cell.furniture.and_then(|f| self.furniture.get(&f.id)) {
                // Only f_null has no definition. Unlike a palette no-op it removes the furniture.
                cell.furniture = catalog.furniture(choices.pick(rng));
            }
        }
    }
}
