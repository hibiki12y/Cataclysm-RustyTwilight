//! Roof and ceiling support rules for construction sites, matching BN
//! `construct::check_support` and `construct::check_ceiling`.

use super::{has_flag, Stage, World};
use crate::{world::gates, Cell, Point};
use anyhow::{ensure, Context, Result};

const ORTHOGONAL: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

impl World<'_> {
    pub(super) fn support_rules_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_SUPPORT)
    }

    /// Count orthogonally adjacent tiles carrying BN's `SUPPORTS_ROOF` flag.
    pub(super) fn orthogonal_supports(&self, p: Point) -> usize {
        ORTHOGONAL
            .into_iter()
            .filter_map(|(dx, dy)| {
                let x = u16::try_from(i32::from(p.x) + dx).ok()?;
                let y = u16::try_from(i32::from(p.y) + dy).ok()?;
                self.map.at(Point { x, y })
            })
            .filter(|cell| has_flag(*cell, "SUPPORTS_ROOF"))
            .count()
    }

    /// BN `construct::check_support`: the tile must be passable and have at
    /// least two orthogonally adjacent tiles with `SUPPORTS_ROOF`.
    #[allow(dead_code)] // Called by tests and once catalog loads `check_support` plans.
    pub(super) fn check_support(&self, p: Point) -> Result<()> {
        if !self.support_rules_enabled() {
            return Ok(());
        }
        let cell = self.map.at(p).context("missing construction site")?;
        ensure!(cell.move_cost().is_some(), "construction site is blocked");
        ensure!(
            self.orthogonal_supports(p) >= 2,
            "construction needs at least two supports"
        );
        Ok(())
    }

    /// BN `construct::check_ceiling`: the tile must be empty (`check_empty`)
    /// and have a ceiling/floor overhead (`!outdoors`).
    #[allow(dead_code)] // Called by tests and once catalog loads `check_ceiling` plans.
    pub(super) fn check_ceiling(&self, p: Point, cell: Cell<'_>, stage: Stage) -> Result<()> {
        if !self.support_rules_enabled() || stage != Stage::Start {
            return Ok(());
        }
        self.check_empty_site(p, cell)?;
        ensure!(
            !self.map.outdoors(p),
            "construction requires a roof overhead"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;
    use std::sync::OnceLock;

    fn catalog() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::from_json(
                &json!([
                    {"type": "terrain", "id": "t_floor", "name": "floor", "move_cost": 2,
                     "symbol": ".", "flags": ["TRANSPARENT", "FLAT", "INDOORS"]},
                    {"type": "terrain", "id": "t_grass", "name": "grass", "move_cost": 2,
                     "symbol": ",", "flags": ["TRANSPARENT", "FLAT"]},
                    {"type": "terrain", "id": "t_wall", "name": "wall", "move_cost": 0,
                     "symbol": "#", "flags": ["SUPPORTS_ROOF", "NOITEM"]},
                    {"type": "furniture", "id": "f_chair", "name": "chair", "move_cost_mod": 1,
                     "symbol": "h"}
                ])
                .to_string(),
            )
            .unwrap()
        })
    }

    fn world_with(rows: &[&str], wave: Wave) -> World<'static> {
        let data = catalog();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "terrain": { ".": "t_floor", ",": "t_grass", "#": "t_wall" },
            "fill_ter": "t_grass"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// Checks: `check_support` requires a passable site and at least two
    /// orthogonal `SUPPORTS_ROOF` neighbors (diagonals do not count). Why: BN
    /// `construct::check_support` prevents unsupported roofs and floors. How:
    /// test 0, 1, 2 orthogonal, 2 diagonal-only, impassable, and map-edge sites.
    #[test]
    fn check_support_counts_only_orthogonal_roof_supports() {
        let w = world_with(
            &[
                ".....", // row 0: (0,0) has 0; (2,0) has 1 south
                ".#.#.", // row 1: walls at (1,1) and (3,1)
                "..#..", // row 2: wall at (2,2)
                ".....",
            ],
            Wave::CURRENT,
        );
        // 0 supports
        assert!(w.check_support(Point { x: 0, y: 0 }).is_err());
        // 1 orthogonal support (south at (1,1))
        assert!(w.check_support(Point { x: 1, y: 0 }).is_err());
        // 2 diagonal-only supports ((1,1) and (3,1), 0 orthogonal)
        assert!(w.check_support(Point { x: 2, y: 0 }).is_err());
        // 3 orthogonal supports ((1,1), (3,1), (2,2))
        assert!(w.check_support(Point { x: 2, y: 1 }).is_ok());
        // Impassable site itself fails even with neighbors
        assert!(w.check_support(Point { x: 1, y: 1 }).is_err());
        // Exactly 2 orthogonal supports ((1,1) and (2,2))
        assert!(w.check_support(Point { x: 1, y: 2 }).is_ok());
    }

    /// Checks: `check_ceiling` accepts an empty flat tile with a roof/ceiling
    /// overhead and rejects outdoor sites. Why: BN `construct::check_ceiling`
    /// checks `check_empty` and a floor/roof overhead. How: run `check_ceiling`
    /// on an underground `t_floor` tile (`!outdoors`) and an outdoor `t_grass`
    /// tile (`outdoors`).
    #[test]
    fn check_ceiling_requires_empty_indoor_tile() {
        let mut under = world_with(&["..."], Wave::CURRENT);
        under.map.set_elevation(-1);
        let p = Point { x: 1, y: 0 };
        assert!(under
            .check_ceiling(p, under.map.at(p).unwrap(), Stage::Start)
            .is_ok());

        let surface = world_with(&[",,,"], Wave::CURRENT);
        assert!(surface
            .check_ceiling(p, surface.map.at(p).unwrap(), Stage::Start)
            .is_err());
    }

    /// Checks: released wave `0.209.0` leaves support and ceiling checks
    /// gated off. Why: new rules stay behind
    /// `gates::ITEMS_CONSTRUCTION_LEVELS_SUPPORT`. How: run both checks on an
    /// unsupported outdoor tile in `0.209.0` and expect `Ok(())`.
    #[test]
    fn released_wave_skips_support_and_ceiling_checks() {
        let w = world_with(&[",,,"], Wave::of_release("0.209.0").unwrap());
        let p = Point { x: 1, y: 0 };
        assert!(w.check_support(p).is_ok());
        assert!(w
            .check_ceiling(p, w.map.at(p).unwrap(), Stage::Start)
            .is_ok());
    }
}
