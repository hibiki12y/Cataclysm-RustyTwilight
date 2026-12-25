//! Vertical associations from city buildings and overmap specials. This
//! index never contributes variants to standalone maps or surface selection.
use super::{Catalog, GeneratedMap, MapLibrary, Random, Weighted};
use crate::catalog::{optional::Row, records::Object};
use anyhow::{ensure, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct Levels {
    columns: BTreeMap<String, BTreeMap<i8, String>>,
    destinations: BTreeSet<String>,
}

/// The sections of a special and their places. Anything unusual in it is left
/// to the general decoder, which skips just the invalid sections.
fn pieces(row: &Row) -> Result<Vec<(String, [i32; 3])>> {
    #[derive(Deserialize)]
    struct Piece {
        overmap: String,
        point: [i32; 3],
    }
    let usual = row.checked().and_then(|record| {
        serde_json::from_str::<Vec<Object<Piece>>>(record.get("overmaps")?).ok()
    });
    if let Some(pieces) = usual {
        let pieces = pieces.into_iter();
        return Ok(pieces.map(|Object(p)| (p.overmap, p.point)).collect());
    }
    let row = row.value_without(|key| key != "overmaps")?;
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
    pub(crate) fn add_levels(&mut self, row: &Row) -> Result<()> {
        let mut columns = BTreeMap::<(i32, i32), BTreeMap<i8, String>>::new();
        for (name, [x, y, z]) in pieces(row)? {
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
        // BN's mutable special has no list of places: its root is over one pit.
        if surface == "slimepit_down" {
            return (z == -1).then_some("slimepit");
        }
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
        around: &crate::Neighbors,
        z: i8,
    ) -> Result<(GeneratedMap<'a>, bool)> {
        #[cfg(feature = "lua")]
        if let Some(Ok(drawn)) = self.scripted_for(data, id, seed, around, z) {
            return Ok((drawn, false));
        }
        #[cfg(not(feature = "lua"))]
        let _ = (around, z);
        if id == "slimepit" {
            return Ok((Self::slime_pit_floor(data, seed)?, false));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::optional::DataFile;
    use serde_json::json;
    use std::sync::Arc;

    /// The short way through the text has to find the same sections as the
    /// general decoder. Read each list both ways. Only an object with an id
    /// and a point is a section, so an array with the same values is not.
    #[test]
    fn both_decoders_find_the_same_sections() {
        let cave = json!({"overmap": "cave_north", "point": [0, 0, -1], "locations": []});
        for (list, found) in [
            (json!([cave, cave]), 2),
            (json!([["cave", [0, 0, 0]], cave]), 1),
            (
                json!([{"overmap": "cave"}, {"point": [0, 0, 0]}, 7, cave]),
                1,
            ),
            (json!([{"overmap": "cave", "point": [0, 0]}]), 0),
            (json!({"overmap": "cave", "point": [0, 0, 0]}), 0),
            (json!(null), 0),
        ] {
            let text = json!({"type": "overmap_special", "overmaps": list}).to_string();
            let file = Arc::new(DataFile::new(text.clone()));
            assert!(matches!(*file, DataFile::Split(_)), "{text}");
            let split = pieces(&Row::Split(&file, 0)).unwrap();
            assert_eq!(split, pieces(&Row::Whole(&text)).unwrap(), "{text}");
            assert_eq!(split.len(), found, "{text}");
        }
    }
}
