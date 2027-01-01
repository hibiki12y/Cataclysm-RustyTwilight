//! Search whole overmaps for the terrain named by the selected start_location.
//! BN's search order is independent of the order in which local maps are drawn.

use super::{
    add, rng, sites::Plan, specials, Arc, BTreeMap, Fingerprint, Grid, Pos, Rng, ScenarioMap,
    TerrainTarget, Tile, SIZE,
};
use crate::{character::StartLocation, mapgen::LabRules, Catalog};
use anyhow::{bail, ensure, Result};

/// BN searches each square ring clockwise, beginning one step below its
/// northeast corner. Visit each position exactly once, including the origin.
pub(crate) fn spiral(center: Pos, radius: i32) -> Vec<Pos> {
    let mut result = Vec::with_capacity((2 * radius + 1).pow(2) as usize);
    result.push(center);
    for ring in 1..=radius {
        let mut p = [ring, -ring];
        for step in [[0, 1], [-1, 0], [0, -1], [1, 0]] {
            for _ in 0..2 * ring {
                p = add(p, step);
                result.push(add(center, p));
            }
        }
    }
    result
}

fn filter_start_candidates(
    grid: &Grid,
    target: &TerrainTarget,
    skip_roof: bool,
    candidates: &mut Vec<Tile>,
) {
    if skip_roof
        && !target.name.contains("roof")
        && candidates.iter().any(|&p| !grid.label(p).contains("_roof"))
    {
        candidates.retain(|&p| !grid.label(p).contains("_roof"));
    }
}

impl ScenarioMap {
    #[cfg(test)]
    pub(crate) fn find(
        data: &Catalog,
        seed: u64,
        location: &StartLocation,
        bordered: bool,
        region_rules: bool,
    ) -> Result<Self> {
        Self::find_for_wave(
            data,
            seed,
            location,
            bordered,
            crate::Wave::CURRENT,
            region_rules,
        )
    }

    pub(crate) fn find_for_wave(
        data: &Catalog,
        seed: u64,
        location: &StartLocation,
        bordered: bool,
        wave: crate::Wave,
        region_rules: bool,
    ) -> Result<Self> {
        let source = data.geography()?.of_wave(Some(wave));
        let codex_links = wave.reaches(crate::world::gates::W_CODEX_MAPGEN_B2);
        let codex_w2_b1 = wave.reaches(crate::world::gates::W_CODEX_MAPGEN_W2_B1);
        let codex_w2_b2 = wave.reaches(crate::world::gates::W_CODEX_MAPGEN_W2_B2);
        let skip_roof = wave.reaches(crate::world::gates::W_START_SKIP_ROOF);
        let origin = location.absolute_place_location;
        let center = [origin.x, origin.y];
        ensure!(!location.targets.is_empty(), "missing starting terrain");
        ensure!(
            center.iter().all(|v| v.unsigned_abs() < 450_000),
            "starting overmap out of bounds"
        );
        let mut rng = Rng::new(rng::rng_seed(seed, 0, "", [origin.x, origin.y, 0], 1));
        let mut order = spiral(center, 3);
        rng.shuffle(&mut order[1..8]);
        let choose = |grid: Arc<Grid>, [x, y, z]: Tile| -> Result<Self> {
            let [ax, ay] = grid.abs([x, y]);
            let start = [ax, ay, z];
            let mut hash = Fingerprint::new();
            hash.update(&source.rules.to_le_bytes());
            hash.update(&seed.to_le_bytes());
            hash.record(&start)?;
            hash.record(&bordered)?;
            // Only scenario games use the BN curtain and peephole definitions.
            for terrain in data.terrains() {
                let site = &terrain.site;
                if matches!(site.examine.as_deref(), Some("curtains" | "door_peephole")) {
                    hash.record(&(&terrain.id, &site.examine, &site.curtain_transform))?;
                }
            }
            grid.fingerprint(&mut hash);
            let mut result = Self {
                start,
                fingerprint: hash.finish(),
                bordered,
                seed,
                wave: Some(wave),
                extra: None,
                labs: LabRules::Plain,
                region_rules,
                ownership: super::unique::Ownership::from_start(&grid),
                grids: BTreeMap::from([(grid.om, grid)]),
                destinations: BTreeMap::new(),
                practice: None,
            };
            result.cover(data, start, data.options().initial_visibility() as i32)?;
            Ok(result)
        };
        let usable =
            |p: &Tile| !bordered || (1..SIZE - 1).contains(&p[0]) && (1..SIZE - 1).contains(&p[1]);
        for &om in &order {
            let mut grid = source.grid_excluding(
                data,
                seed,
                om,
                &[],
                region_rules,
                codex_links,
                codex_w2_b1,
                codex_w2_b2,
            );
            let target = &location.targets[rng.index(location.targets.len())];
            // BN ships the hidden basement terrain without a standalone
            // special. It needs the matching above-ground house and lab below.
            if target.name == "basement_hidden_lab_stairs" {
                super::underground::hidden_lab(Arc::make_mut(&mut grid), &mut rng, &source.sites);
            }
            let mut candidates = grid.matching(std::slice::from_ref(target));
            candidates.retain(usable);
            filter_start_candidates(&grid, target, skip_roof, &mut candidates);
            if !candidates.is_empty() {
                let selected = candidates[rng.index(candidates.len())];
                return choose(grid, selected);
            }
        }

        // A rare special can be absent from the entire search area. Place its
        // complete plan, including its connections and other floors, in a
        // private copy. Never leak that change into another character's world.
        let place = |om, target: &TerrainTarget, plan: &Plan, rng: &mut Rng| {
            let mut grid = source.grid_excluding(
                data,
                seed,
                om,
                &[],
                region_rules,
                codex_links,
                codex_w2_b1,
                codex_w2_b2,
            );
            if !specials::place(Arc::make_mut(&mut grid), rng, plan, &source.sites) {
                return None;
            }
            let mut candidates = grid.matching(std::slice::from_ref(target));
            candidates.retain(usable);
            filter_start_candidates(&grid, target, skip_roof, &mut candidates);
            let at = candidates
                .into_iter()
                .min_by_key(|[x, y, z]| (x - SIZE / 2).pow(2) + (y - SIZE / 2).pow(2) + z.pow(2))?;
            Some((grid, at))
        };
        let mut retry = Vec::new();
        for target in &location.targets {
            for plan in source.sites.start_plans().filter(|p| {
                p.cells.iter().any(|cell| target.matches(&cell.id))
                    || super::underground::can_generate(p, target, &source.sites)
            }) {
                let om = plan
                    .absolute
                    .unwrap_or_else(|| order[rng.index(order.len())]);
                if !order.contains(&om) {
                    continue;
                }
                if let Some((grid, at)) = place(om, target, plan, &mut rng) {
                    return choose(grid, at);
                }
                if plan.absolute.is_none() {
                    retry.push((om, target, plan));
                }
            }
        }
        // A randomly chosen overmap may have no lake at all. Keep every
        // successful first draw, then try the remaining maps with the same
        // terrain constraints. Fixed-location plans must stay at home.
        for (first, target, plan) in retry {
            for &om in order.iter().filter(|&&om| om != first) {
                if let Some((grid, at)) = place(om, target, plan, &mut rng) {
                    return choose(grid, at);
                }
            }
        }
        // When a regional mod such as desertpack replaces `default_oter`
        // (`"field"` -> `"desert"`) and no matching `"field"` tile exists in
        // the search area, start on `default_oter` instead of failing (#548).
        let default_oter = source.sites.landscape().default_oter.clone();
        if region_rules
            && wave.reaches(crate::world::gates::W_START_DEFAULT_OTER_FALLBACK)
            && default_oter != "field"
            && location
                .targets
                .iter()
                .any(|t| t.name == "field" && t.matching == crate::overmap::OterMatch::Type)
        {
            let fallback = TerrainTarget {
                name: default_oter,
                matching: crate::overmap::OterMatch::Type,
            };
            for &om in &order {
                let grid = source.grid_excluding(
                    data,
                    seed,
                    om,
                    &[],
                    region_rules,
                    codex_links,
                    codex_w2_b1,
                    codex_w2_b2,
                );
                let mut candidates = grid.matching(std::slice::from_ref(&fallback));
                candidates.retain(usable);
                filter_start_candidates(&grid, &fallback, skip_roof, &mut candidates);
                if !candidates.is_empty() {
                    let selected = candidates[rng.index(candidates.len())];
                    return choose(grid, selected);
                }
            }
        }
        bail!("no matching starting terrain for {:?}", location.targets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first placement roll can land on dry land. Retry a complete
    /// water site in the searched area and preserve its vertical footprint.
    #[test]
    fn rare_lake_starts_find_water_after_a_dry_roll() -> Result<()> {
        let (data, _) = crate::catalog::checkout::checkout();
        let characters = data.character_catalog()?;
        for (seed, id, expected, level) in [
            (10, "sloc_oil_platform", "oil_platform_2c_2", 2),
            (22, "sloc_cabin_lake", "cabin_lake", 0),
        ] {
            let location = characters.start_location(id).unwrap();
            let plan = ScenarioMap::find(data, seed, location, false, true)?;
            let [x, y, z] = plan.start;
            assert_eq!(z, level);
            assert!(plan.label(plan.start).unwrap().starts_with(expected));
            if level == 2 {
                for (floor, name) in [(0, "oil_platform_2c_0"), (-5, "oil_platform_2c_z-9")] {
                    assert!(plan.label([x, y, floor]).unwrap().starts_with(name));
                }
            }
        }
        Ok(())
    }

    /// BN starts to the east, then walks each square ring clockwise. A
    /// negative start center must not truncate the search at the origin.
    #[test]
    fn start_search_visits_each_overmap_once() {
        let order = spiral([-1, 1], 3);
        assert_eq!(
            &order[..10],
            &[
                [-1, 1],
                [0, 1],
                [0, 2],
                [-1, 2],
                [-2, 2],
                [-2, 1],
                [-2, 0],
                [-1, 0],
                [0, 0],
                [1, 0]
            ]
        );
        assert_eq!(order.len(), 49);
        assert_eq!(
            order
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            49
        );
        assert_eq!(order.last(), Some(&[2, -2]));
    }

    /// `sloc_hospital` (`PREFIX: "hospital"`) must land on a ground-floor
    /// hospital ward rather than `hospital_*_roof` on current waves, while
    /// preserving pre-gate seed 42 placement and explicit roof starts (#545).
    #[test]
    fn hospital_start_skips_roof_tiles_and_respects_wave() -> Result<()> {
        let (data, _) = crate::catalog::checkout::checkout();
        let characters = data.character_catalog()?;
        let hospital = characters.start_location("sloc_hospital").unwrap();
        let pre = ScenarioMap::find_for_wave(
            data,
            42,
            hospital,
            false,
            crate::Wave::of_release("0.267.0").unwrap(),
            true,
        )?;
        assert_eq!(pre.start[2], 1);
        assert!(pre.label(pre.start).unwrap().contains("_roof"));

        let cur =
            ScenarioMap::find_for_wave(data, 42, hospital, false, crate::Wave::CURRENT, true)?;
        assert_eq!(cur.start[2], 0);
        assert!(cur.label(cur.start).unwrap().starts_with("hospital_"));
        assert!(!cur.label(cur.start).unwrap().contains("_roof"));

        let roof = characters
            .start_location("sloc_mall_loading_area_roof")
            .unwrap();
        let roof_plan =
            ScenarioMap::find_for_wave(data, 42, roof, false, crate::Wave::CURRENT, true)?;
        assert!(roof_plan.label(roof_plan.start).unwrap().contains("_roof"));
        Ok(())
    }

    /// What: `sloc_field` falls back to regional `default_oter` (`"desert"`)
    /// when a mod stack like `innawoods` + `desertpack` has no `"field"` tiles
    /// (#548). Why: `desertpack` overrides `default_oter: "desert"` while
    /// `innawoods` keeps only `sloc_field` for `wilderness`, causing HTTP 422.
    /// How: load `bn,exotic_ammo,innawoods,CheesyInnaWoodFixes,desertpack` and
    /// compare `Wave::of_release("0.270.0")` (fails) with `Wave::CURRENT`.
    #[test]
    fn field_start_falls_back_to_desert_default_oter_and_respects_wave() -> Result<()> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let index = crate::mods::ModIndex::discover(&root)?;
        let data = index
            .resolve_existing(&[
                "bn",
                "exotic_ammo",
                "innawoods",
                "CheesyInnaWoodFixes",
                "desertpack",
            ])?
            .load_for_mission()?;
        let characters = data.character_catalog()?;
        let field = characters.start_location("sloc_field").unwrap();
        let pre = ScenarioMap::find_for_wave(
            &data,
            112,
            field,
            false,
            crate::Wave::of_release("0.270.0").unwrap(),
            true,
        );
        assert!(
            pre.is_err(),
            "expected pre-gate wave to fail missing field terrain"
        );
        let cur = ScenarioMap::find_for_wave(&data, 112, field, false, crate::Wave::CURRENT, true)?;
        assert_eq!(cur.start[2], 0);
        assert_eq!(cur.label(cur.start), Some("desert"));
        Ok(())
    }
}
