//! Vertical associations from city buildings and overmap specials. This
//! index never contributes variants to standalone maps or surface selection.
use super::{Catalog, Extra, GeneratedMap, MapLibrary, MapSpec, Random, Weighted};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct Levels {
    columns: BTreeMap<String, BTreeMap<i8, String>>,
    destinations: BTreeSet<String>,
    base: BTreeMap<String, Vec<(MapSpec, u32)>>,
}

impl Levels {
    /// Keep an explicit base projection only for a single 24×24 section.
    /// A fully supported variant in MapLibrary always takes precedence.
    pub(super) fn keep_base(&mut self, entry: Extra) {
        let [(id, _)] = entry.locations.as_slice() else {
            return;
        };
        if self.destinations.contains(id) {
            if let Some(spec) = entry.spec.into_base() {
                self.base
                    .entry(id.clone())
                    .or_default()
                    .push((spec, entry.weight));
            }
        }
    }
}

impl MapLibrary {
    /// Associate floors using each footprint's relative x and y rather
    /// than guessing from a name ending in "basement" or "roof".
    pub(crate) fn add_levels(&mut self, text: &str) -> Result<()> {
        let row: Value = serde_json::from_str(text)?;
        let mut columns = BTreeMap::<(i32, i32), BTreeMap<i8, String>>::new();
        for piece in row["overmaps"].as_array().into_iter().flatten() {
            let Some(name) = piece["overmap"].as_str() else {
                continue;
            };
            let Ok([x, y, z]) = serde_json::from_value::<[i32; 3]>(piece["point"].clone()) else {
                continue;
            };
            if !(-10..=10).contains(&z) {
                continue;
            }
            let name = name.strip_suffix("_north").unwrap_or(name);
            columns
                .entry((x, y))
                .or_default()
                .insert(z as i8, name.to_owned());
        }
        for mut layers in columns.into_values() {
            if let Some(surface) = layers.remove(&0) {
                if !layers.is_empty() {
                    self.levels.destinations.extend(layers.values().cloned());
                    // Preserve each column as a unit. Two specials may share
                    // the same ground floor but disagree about deeper levels.
                    self.levels.columns.entry(surface).or_insert(layers);
                }
            }
        }
        Ok(())
    }

    /// The BN terrain id for an off-surface member of this column.
    pub fn level_id(&self, surface: &str, z: i8) -> Option<&str> {
        self.levels
            .columns
            .get(surface)?
            .get(&z)
            .map(String::as_str)
    }

    pub(crate) fn build_level<'a>(
        &self,
        data: &'a Catalog,
        id: &str,
        seed: u64,
    ) -> Result<(GeneratedMap<'a>, bool)> {
        if self.sections.contains_key(id) || self.extended.additional.contains_key(id) {
            return Ok((self.build_populated(data, id, seed)?, false));
        }
        let variants = self
            .levels
            .base
            .get(id)
            .with_context(|| format!("unsupported floor {id}"))?;
        let choices = Weighted::from_counts(variants.iter().map(|(spec, w)| (spec, *w)))
            .map_err(anyhow::Error::msg)?;
        let selected = choices.pick(&mut Random(!seed));
        let mut floor = selected.build_populated(data, seed)?;
        floor.map.section_seed = Some(seed);
        floor.map.section = Some(crate::overmap::SiteSection {
            map: id.into(),
            origin: crate::Point { x: 0, y: 0 },
            turns: 0,
        });
        Ok((floor, true))
    }
}
