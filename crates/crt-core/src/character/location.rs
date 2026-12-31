//! The two random draws in BN select a scenario slot and then a terrain slot.
//! Keep their order and repetitions independent of the legacy map preview.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{gear, CharacterCatalog, Scenario};
use crate::{
    catalog::optional,
    overmap::{OterMatch, TerrainTarget},
};

/// Absolute overmap coordinates, before conversion to overmap terrain squares.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct OvermapOrigin {
    pub x: i32,
    pub y: i32,
}

/// Placement rules for one BN `start_location`, including inherited entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartLocation {
    pub flags: BTreeSet<String>,
    pub absolute_place_location: OvermapOrigin,
    /// Each occurrence is one chance to select this target.
    pub targets: Vec<TerrainTarget>,
}

impl StartLocation {
    /// BN otherwise requires the survivor's starting tile to be indoors.
    pub fn allows_outside(&self) -> bool {
        self.flags.contains("ALLOW_OUTSIDE")
    }
}

impl CharacterCatalog {
    /// Look up the complete placement rules without expanding terrain matches.
    pub fn start_location(&self, id: &str) -> Option<&StartLocation> {
        self.placement.get(id)
    }
}

impl Scenario {
    /// Each slot is equally likely, even when its ID appears more than once.
    pub fn weighted_start_locations(&self) -> &[String] {
        self.weighted_locs.as_deref().unwrap_or(&self.allowed_locs)
    }
}

/// An explicit match mode applies to the rest of this declaration until changed.
/// Each subsequent copy starts its own list in TYPE mode.
fn targets(entries: &[Value]) -> Result<Vec<TerrainTarget>> {
    let mut matching = OterMatch::Type;
    entries
        .iter()
        .map(|entry| {
            let name = if let Some(name) = entry.as_str() {
                name
            } else {
                if let Some(mode) = entry.get("om_terrain_match_type") {
                    matching = OterMatch::deserialize(mode)?;
                }
                entry["om_terrain"].as_str().context("missing om_terrain")?
            };
            Ok(TerrainTarget {
                name: name.to_owned(),
                matching,
            })
        })
        .collect()
}

/// BN appends the terrain of a copy to its parent's targets. The preview
/// historically replaces the parent list, so resolve these draws separately.
pub(super) fn load(table: &BTreeMap<String, Value>) -> Result<BTreeMap<String, StartLocation>> {
    let mut rows = table.clone();
    for (id, row) in &mut rows {
        if let Some(entries) = row.get_mut("terrain") {
            let raw = entries.as_array().context("expected terrain list")?;
            *entries = serde_json::to_value(
                targets(raw).with_context(|| format!("start_location {id}"))?,
            )?;
        }
    }
    let rows = optional::inherit(rows, |parent, child| {
        if let (Some(base), Some(own)) = (
            parent["terrain"].as_array(),
            child.get_mut("terrain").and_then(Value::as_array_mut),
        ) {
            own.splice(..0, base.iter().cloned());
        }
        gear::inherit(parent, child)
    })?;
    rows.into_iter()
        .filter(|(_, row)| row.get("abstract").is_none())
        .map(|(id, mut row)| {
            let location = StartLocation {
                flags: row
                    .get("flags")
                    .map(crate::catalog::string_set)
                    .transpose()?
                    .unwrap_or_default(),
                absolute_place_location: row
                    .get("absolute_place_location")
                    .map(OvermapOrigin::deserialize)
                    .transpose()?
                    .unwrap_or_default(),
                targets: serde_json::from_value(row["terrain"].take())?,
            };
            Ok((id, location))
        })
        .collect()
}

/// BN's vector reader appends every extension and erases just the first
/// matching slot for each deletion. The saved scenario keeps its old list.
pub(super) fn inherited_weights(
    table: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Vec<String>>> {
    if !table.values().any(|row| row.get("copy-from").is_some()) {
        return Ok(BTreeMap::new());
    }
    let rows = optional::inherit(table.clone(), |parent, child| {
        if child.get("allowed_locs").is_some() {
            return Ok(());
        }
        let mut slots = parent["allowed_locs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(extra) = child["extend"].get("allowed_locs") {
            slots.extend(
                extra
                    .as_array()
                    .map_or(std::slice::from_ref(extra), Vec::as_slice)
                    .iter()
                    .cloned(),
            );
        }
        if let Some(remove) = child["delete"].get("allowed_locs") {
            for id in remove
                .as_array()
                .map_or(std::slice::from_ref(remove), Vec::as_slice)
            {
                if let Some(i) = slots.iter().position(|slot| slot == id) {
                    slots.remove(i);
                }
            }
        }
        if let Some(change) = child["replace"].get("allowed_locs") {
            let index = usize::deserialize(&change["idx"])?;
            *slots.get_mut(index).context("invalid allowed_locs index")? = change["val"].clone();
        }
        child["allowed_locs"] = Value::Array(slots);
        Ok(())
    })?;
    rows.into_iter()
        .filter(|(_, row)| row.get("copy-from").is_some() && row.get("abstract").is_none())
        .map(|(id, mut row)| Ok((id, serde_json::from_value(row["allowed_locs"].take())?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check the installed boarded copy and field against their parents so
    /// the placement API and the existing preview keep the same BN flags.
    #[test]
    fn installed_starts_retain_flags_and_origins() -> Result<()> {
        let data = CharacterCatalog::from_json(include_str!(
            "../../../../data/json/start_locations.json"
        ))?;
        let house = data.start_location("sloc_house").unwrap();
        assert_eq!(house.absolute_place_location, OvermapOrigin::default());
        assert!(!house.allows_outside());
        let boarded = data.start_location("sloc_house_boarded").unwrap();
        assert_eq!(house.targets, boarded.targets);
        assert!(boarded.flags.contains("BOARDED"));
        assert!(data.boarded_start("sloc_house_boarded"));
        assert!(data.start_location("sloc_field").unwrap().allows_outside());
        assert_eq!(
            data.start_location("sloc_hub_01")
                .unwrap()
                .absolute_place_location,
            OvermapOrigin { x: 0, y: 1 }
        );
        assert!(data.start_location("missing").is_none());
        Ok(())
    }

    /// A copy appends a new list in TYPE mode. Check signed inherited
    /// coordinates, repeated draws and the match mode of each original slot.
    #[test]
    fn copies_append_targets_and_keep_their_own_match_modes() -> Result<()> {
        let data = CharacterCatalog::from_json(
            r#"[
            {"type":"start_location","id":"copy","copy-from":"base","terrain":["house","house"],
             "extend":{"flags":"BOARDED"},"delete":{"flags":"ALLOW_OUTSIDE"}},
            {"type":"start_location","abstract":"base","name":"Base",
             "absolute_place_location":{"x":-7,"y":-3},"flags":["ALLOW_OUTSIDE","EXTRA"],
             "terrain":["river",{"om_terrain":"hospital","om_terrain_match_type":"PREFIX"},
                "ward",{"om_terrain":"unit"},{"om_terrain":"school","om_terrain_match_type":"CONTAINS"},
                {"om_terrain":"exact","om_terrain_match_type":"EXACT"}]}
        ]"#,
        )?;
        assert!(data.start_location("base").is_none());
        let copy = data.start_location("copy").unwrap();
        assert_eq!(copy.absolute_place_location, OvermapOrigin { x: -7, y: -3 });
        assert_eq!(
            copy.flags,
            BTreeSet::from(["BOARDED".into(), "EXTRA".into()])
        );
        assert!(!copy.allows_outside());
        assert_eq!(copy.targets.len(), 8);
        assert!(copy.targets[0].matches("river_north"));
        assert!(copy.targets[1].matches("hospital_ward"));
        assert!(!copy.targets[1].matches("hospitality"));
        assert_eq!(copy.targets[2].matching, OterMatch::Prefix);
        assert_eq!(copy.targets[3].matching, OterMatch::Prefix);
        assert!(copy.targets[4].matches("public_school_3"));
        assert!(!copy.targets[5].matches("exact_east"));
        assert_eq!(copy.targets[6].matching, OterMatch::Type);
        assert_eq!(copy.targets[6], copy.targets[7]);
        assert_eq!(data.locations["copy"], ["house", "house"]);
        Ok(())
    }

    /// Apply edits to actual draw slots, including repeated IDs in a mod's
    /// self-copy. Confirm the legacy scenario bytes still use its menu list.
    #[test]
    fn inherited_draws_keep_duplicates_out_of_legacy_serialization() -> Result<()> {
        let rows = optional::parse(
            r#"[
            {"type":"scenario","id":"home","name":"Home","points":0,"allowed_locs":["a","b","a"]},
            {"type":"scenario","id":"home","copy-from":"home","extend":{"allowed_locs":["b","c","c"]},"delete":{"allowed_locs":"a"}},
            {"type":"scenario","id":"second","copy-from":"home","replace":{"allowed_locs":{"idx":2,"val":"c"}}},
            {"type":"scenario","id":"other","copy-from":"second","allowed_locs":["d","d"]}
        ]"#,
            &["scenario"],
        )?;
        let data = CharacterCatalog::build_layers(rows, 1)?;
        let home = &data.scenarios["home"];
        assert_eq!(home.weighted_start_locations(), ["b", "a", "b", "c", "c"]);
        assert_eq!(
            data.scenarios["second"].weighted_start_locations(),
            ["b", "a", "c", "c", "c"]
        );
        assert_eq!(
            data.scenarios["other"].weighted_start_locations(),
            ["d", "d"]
        );
        assert_eq!(home.allowed_locs, ["b", "c"]);
        let baseline = CharacterCatalog::from_json(
            r#"{"type":"scenario","id":"home","name":"Home","points":0,"allowed_locs":["b","c"]}"#,
        )?;
        assert_eq!(
            serde_json::to_vec(home)?,
            serde_json::to_vec(&baseline.scenarios["home"])?
        );
        Ok(())
    }
}
