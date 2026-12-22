//! Vertical associations from city buildings and overmap specials. This
//! index never contributes variants to standalone maps or surface selection.
use super::{Catalog, GeneratedMap, MapLibrary, Random, Weighted};
use anyhow::{ensure, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct Levels {
    columns: BTreeMap<String, BTreeMap<i8, String>>,
    destinations: BTreeSet<String>,
}

/// The sections of a special and their places. Anything unusual in it is left
/// to the general decoder, which skips just the invalid sections.
fn pieces(text: &str) -> Result<Vec<(String, [i32; 3])>> {
    #[derive(Deserialize)]
    struct Special {
        overmaps: Vec<Piece>,
    }
    #[derive(Deserialize)]
    struct Piece {
        overmap: String,
        point: [i32; 3],
    }
    if let Ok(row) = serde_json::from_str::<Special>(text) {
        let pieces = row.overmaps.into_iter();
        return Ok(pieces.map(|p| (p.overmap, p.point)).collect());
    }
    let row: Value = serde_json::from_str(text)?;
    Ok(row["overmaps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|piece| {
            Some((
                piece["overmap"].as_str()?.to_owned(),
                serde_json::from_value(piece["point"].clone()).ok()?,
            ))
        })
        .collect())
}

impl MapLibrary {
    /// Associate floors using each footprint's relative x and y rather
    /// than guessing from a name ending in "basement" or "roof".
    pub(crate) fn add_levels(&mut self, text: &str) -> Result<()> {
        let mut columns = BTreeMap::<(i32, i32), BTreeMap<i8, String>>::new();
        for (name, [x, y, z]) in pieces(text)? {
            if !(-10..=10).contains(&z) {
                continue;
            }
            let name = name.strip_suffix("_north").unwrap_or(&name);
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
        if self.has_map(data, id) {
            return Ok((self.build_populated(data, id, seed)?, false));
        }
        let mut variants = Vec::new();
        if self.levels.destinations.contains(id) {
            variants.extend(self.extended.base(data, id));
        }
        ensure!(!variants.is_empty(), "unsupported floor {id}");
        let choices = Weighted::from_counts(variants).map_err(anyhow::Error::msg)?;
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
