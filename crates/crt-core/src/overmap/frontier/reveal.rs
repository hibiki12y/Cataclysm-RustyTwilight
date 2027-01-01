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

/// Overmap terrain rotation and linear connection suffixes ordered longest-first
/// so compound endings (e.g. `_end_piece_south`, `_end_north`) strip cleanly.
pub(crate) const OMT_SHAPE_SUFFIXES: &[&str] = &[
    "_end_piece_north",
    "_end_piece_south",
    "_end_piece_east",
    "_end_piece_west",
    "_end_north",
    "_end_south",
    "_end_piece",
    "_end_east",
    "_end_west",
    "_isolated",
    "_straight",
    "_four_way",
    "_curved",
    "_north",
    "_south",
    "_east",
    "_west",
    "_nesw",
    "_nes",
    "_new",
    "_nsw",
    "_esw",
    "_tee",
    "_ne",
    "_ns",
    "_nw",
    "_wn",
    "_es",
    "_ew",
    "_sw",
    "_n",
    "_e",
    "_s",
    "_w",
];

/// Strip the longest matching rotation or linear shape suffix from an OMT id.
pub(crate) fn strip_omt_shape_suffix(id: &str) -> Option<&str> {
    OMT_SHAPE_SUFFIXES
        .iter()
        .find_map(|suffix| id.strip_suffix(suffix))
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

    /// BN `is_ot_match` for `OterMatch::Type`, also accepting linear shape
    /// suffixes such as `subway_ns`, `subway_esw`, and `sewer_nesw` (#464).
    pub fn matches_with_linear(&self, id: &str) -> bool {
        if self.matching != OterMatch::Type {
            return self.matches(id);
        }
        id.strip_prefix(self.name.as_str())
            .is_some_and(|rest| rest.is_empty() || OMT_SHAPE_SUFFIXES.contains(&rest))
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
        if !self.allows_region(coord) {
            return self.is_rock_border(coord) && any_target(targets, super::ROCK_BORDER);
        }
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

    /// Evaluate [`Self::shows`] across a batch of coordinates, returning the
    /// matching coordinates in their exact input order.
    pub fn shows_batch(
        &self,
        catalog: &Catalog,
        maps: &MapLibrary,
        coords: &[RegionCoord],
        targets: &[TerrainTarget],
    ) -> Vec<RegionCoord> {
        self.shows_batch_with_options(
            catalog,
            maps,
            coords,
            targets,
            crate::parallel::Options::new(crate::parallel::PoolKind::Batch),
        )
    }

    #[doc(hidden)]
    pub fn shows_batch_with_options(
        &self,
        catalog: &Catalog,
        maps: &MapLibrary,
        coords: &[RegionCoord],
        targets: &[TerrainTarget],
        opts: crate::parallel::Options,
    ) -> Vec<RegionCoord> {
        if coords.len() < 4 || opts.threads <= 1 {
            return coords
                .iter()
                .copied()
                .filter(|&coord| self.shows(catalog, maps, coord, targets))
                .collect();
        }
        let hits = crate::parallel::par_map_indexed(coords, opts, |_, &coord| {
            self.shows(catalog, maps, coord, targets)
        });
        coords
            .iter()
            .copied()
            .zip(hits)
            .filter_map(|(coord, hit)| hit.then_some(coord))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parallel::{DispatchOrder, Options, PoolKind};
    use std::{path::Path, sync::OnceLock};

    fn data() -> (&'static Catalog, &'static MapLibrary) {
        static LOADED: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        let (catalog, maps) = LOADED.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_start_maps(&root).unwrap()
        });
        (catalog, maps)
    }

    /// Use the installed rock map to check that the wall can be charted
    /// but has no road, entry tile, map extra or wildlife placement.
    #[test]
    fn bordered_map_shows_solid_rock_instead_of_a_road() {
        let (catalog, maps) = data();
        let legacy = Frontier::new(42)
            .with_wave(Some(crate::Wave::CURRENT))
            .with_frontier_spawns(true);
        let plan = legacy.with_bordered(true);
        let wall = RegionCoord::new(89, 0);
        let rock = [target("rock_border", OterMatch::Exact)];
        let road = [target("road", OterMatch::Exact)];
        assert!(legacy.shows(catalog, maps, wall, &road));
        assert!(plan.shows(catalog, maps, wall, &rock));
        assert!(!plan.shows(catalog, maps, wall, &road));
        assert!(!plan.shows(catalog, maps, RegionCoord::new(90, 0), &rock));
        let last = RegionCoord::new(88, 0);
        let approach = plan.generate(catalog, maps, last).unwrap();
        let street = &approach.generated.map;
        assert!(plan.exit(last, street, crate::Direction::West).is_some());
        assert!(plan.exit(last, street, crate::Direction::East).is_none());
        let region = plan.generate(catalog, maps, wall).unwrap();
        assert_eq!(region.map_id, "rock_border");
        assert!(region.extra.is_none());
        assert!(region.generated.spawns.is_empty());
        let map = &region.generated.map;
        assert_eq!((map.width(), map.height()), (24, 24));
        for y in 0..24 {
            for x in 0..24 {
                assert_eq!(map.at(crate::Point { x, y }).unwrap().terrain.id, "t_rock");
            }
        }
        for dir in SIDES {
            assert!(plan.entry(wall, map, dir).is_none());
        }
    }

    /// What: parallel `shows_batch_with_options` returns the exact same ordered
    /// coordinates as sequential `shows` across `T in [1, 2, 7, 32]` and
    /// `DispatchOrder::Reverse`.
    /// Why: `[SAFE-PARALLEL-8]` evaluates region candidates concurrently while
    /// preserving canonical coordinate order.
    #[test]
    fn shows_batch_matches_single_thread_across_thread_counts() {
        let (catalog, maps) = data();
        let frontier = Frontier::new(42);
        let targets = [
            target("road", OterMatch::Contains),
            target("house", OterMatch::Contains),
            target("forest", OterMatch::Prefix),
        ];
        let mut coords = Vec::new();
        for y in -4..=4 {
            for x in -4..=4 {
                coords.push(RegionCoord { x, y });
            }
        }
        let baseline = frontier.shows_batch_with_options(
            catalog,
            maps,
            &coords,
            &targets,
            Options::new(PoolKind::Batch).with_threads(1),
        );
        assert!(!baseline.is_empty());
        for threads in [1, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let got = frontier.shows_batch_with_options(
                    catalog,
                    maps,
                    &coords,
                    &targets,
                    Options::new(PoolKind::Batch)
                        .with_threads(threads)
                        .with_order(order)
                        .with_grain(3),
                );
                assert_eq!(got, baseline, "threads={threads} order={order:?}");
            }
        }
    }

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

    /// Linear and compound end-piece suffixes strip to the base terrain id
    /// instead of leaving a truncated stem such as `subway_end` (#542).
    #[test]
    fn strip_omt_shape_suffix_prefers_longest_linear_ending() {
        assert_eq!(strip_omt_shape_suffix("subway_ne"), Some("subway"));
        assert_eq!(strip_omt_shape_suffix("subway_end_south"), Some("subway"));
        assert_eq!(
            strip_omt_shape_suffix("subway_end_piece_west"),
            Some("subway")
        );
        assert_eq!(strip_omt_shape_suffix("sewer_isolated"), Some("sewer"));
        assert_eq!(strip_omt_shape_suffix("sewer_end_north"), Some("sewer"));
        assert_eq!(strip_omt_shape_suffix("sewer_ns"), Some("sewer"));
        assert_eq!(strip_omt_shape_suffix("subway"), None);
    }
}
