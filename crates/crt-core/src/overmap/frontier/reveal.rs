//! Which regions a map item shows (BN `reveal_map_actor::reveal_targets`).
//!
//! BN asks the generated overmap for the terrain of each tile in a square. CRT does
//! not generate regions ahead of the walk, so the answer comes from the seed and the
//! coordinate. Only a target that names one BN site needs the map of that one region.

use serde::{Deserialize, Serialize};

use super::{Frontier, RegionCoord, RegionKind, SIDES};
use crate::{Catalog, MapLibrary};

/// BN `ot_match_type`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum OterMatch {
    Exact,
    Type,
    Prefix,
    #[default]
    Contains,
}

/// One entry of the `terrain` list of a `reveal_map` action.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainTarget {
    pub name: String,
    pub matching: OterMatch,
}

impl TerrainTarget {
    /// BN `is_ot_match` on the id of an overmap terrain.
    pub fn matches(&self, id: &str) -> bool {
        let name = self.name.as_str();
        match self.matching {
            OterMatch::Exact => id == name,
            // The type of a terrain leaves out its rotation.
            OterMatch::Type => id
                .strip_prefix(name)
                .is_some_and(|rest| matches!(rest, "" | "_north" | "_east" | "_south" | "_west")),
            OterMatch::Prefix => id
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('_')),
            OterMatch::Contains => id.contains(name),
        }
    }
}

/// Whether one of the targets names the terrain `id`.
pub fn any_target(targets: &[TerrainTarget], id: &str) -> bool {
    targets.iter().any(|target| target.matches(id))
}

impl Frontier {
    /// Whether a map with these targets shows the region at `coord`. The valley is
    /// where every campaign starts, so no map adds it.
    pub fn shows(
        &self,
        catalog: &Catalog,
        maps: &MapLibrary,
        coord: RegionCoord,
        targets: &[TerrainTarget],
    ) -> bool {
        let kind = self.kind(coord);
        if kind == RegionKind::Valley {
            return false;
        }
        if let Some(part) = self.bridge(coord) {
            // The road of a bridgehead is on the map; the water under the span is not.
            let road = SIDES.iter().any(|&side| self.gate(coord, side).is_some());
            return any_target(targets, part.id()) || road && any_target(targets, "road");
        }
        // What the neighbor conditions of BN's maps see here, and the arterial road.
        if any_target(targets, self.terrain(coord))
            || SIDES.iter().any(|&side| self.road(coord, side)) && any_target(targets, "road")
        {
            return true;
        }
        // A target may name the site itself. Build the region only if it can be one.
        kind.candidates()
            .iter()
            .chain(&["4way_road"])
            .any(|id| any_target(targets, id))
            && self
                .select_base(catalog, maps, coord)
                .is_ok_and(|region| any_target(targets, &region.map_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(name: &str, matching: OterMatch) -> TerrainTarget {
        TerrainTarget {
            name: name.into(),
            matching,
        }
    }

    /// What: the four ways a map names terrain. Why: BN's `silo` must not show a
    /// `missile_silo`, and its `road` must show every road piece. How: ids from BN.
    #[test]
    fn targets_match_like_bn() {
        use OterMatch::*;
        assert!(target("road", Contains).matches("road_nesw"));
        assert!(target("silo", Type).matches("silo_north"));
        assert!(!target("silo", Type).matches("silo_entrance"));
        assert!(!target("silo", Type).matches("missile_silo"));
        assert!(target("mine", Prefix).matches("mine_down"));
        assert!(!target("mine", Prefix).matches("minefield"));
        assert!(!target("road", Exact).matches("road_ns"));
    }
}
