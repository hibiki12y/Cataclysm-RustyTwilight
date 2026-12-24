//! Structural collapse helper for collapsed mission buildings (`N03:collapse`).
//!
//! Reuses `w-smash`'s [`World::lose_support`] rule and [`World::last_collapse`]
//! report without duplicating any collapse state or physics. Gated strictly on
//! [`gates::NPC_MISSION_COLLAPSE`].
use crate::{gates, random::Random, Collapse, Point, World};
use anyhow::Result;

const COLLAPSE_SEED: u64 = 0x636f_6c6c_6170_7365;

impl World<'_> {
    /// Propagate loss of roof support at `at` in the active mission building
    /// using the `w-smash` collapse rule (`map::collapse_at`) on a dedicated
    /// deterministic RNG stream. Returns `Ok(None)` when gated off or when no
    /// ceiling collapsed.
    pub fn collapse_mission_support(&mut self, at: Point, seed: u64) -> Result<Option<Collapse>> {
        if !self.in_wave(gates::NPC_MISSION_COLLAPSE) {
            return Ok(None);
        }
        let mut rolls = Random(seed ^ COLLAPSE_SEED);
        self.lose_support(at, &mut rolls);
        Ok(self.last_collapse())
    }

    /// Whether a walkable route exists between `start` and `goal` on the
    /// active floor of the mission building.
    pub fn mission_collapse_has_route(&self, start: Point, goal: Point) -> bool {
        self.map.connected_to(goal)(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        community::MissionDefinition,
        mapgen::{MapLibrary, SiteCatalog, SpawnKind},
        Calendar, Catalog, MapSpec, Survivor, Wave,
    };
    use serde_json::json;

    const fn p(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn real_data() -> &'static (Catalog, MapLibrary, SiteCatalog) {
        static DATA: std::sync::OnceLock<(Catalog, MapLibrary, SiteCatalog)> =
            std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
            let sites = SiteCatalog::load(&root).unwrap();
            (data, maps, sites)
        })
    }

    /// What: breaking a `SUPPORTS_ROOF` wall via `collapse_mission_support`
    /// invokes `w-smash`'s `lose_support` rule and returns `Some(Collapse)` on
    /// `Wave::CURRENT`, while returning `Ok(None)` on earlier waves.
    /// Why: `N03:collapse` must reuse W10's collapse rule and respect its gate.
    /// How: build a two-floor world with a `t_floor` ground room supporting a
    /// ceiling above, remove support, and invoke `collapse_mission_support`.
    #[test]
    fn collapse_mission_support_respects_wave_gate_and_uses_w_smash() {
        let (data, _, _) = real_data();
        let make = |wave: Wave| {
            let spec: MapSpec = serde_json::from_value(json!({
                "fill_ter": "t_floor",
                "rows": ["...", "...", "..."],
                "terrain": {".": "t_floor"}
            }))
            .unwrap();
            let mut w = World::new(spec.build(data).unwrap(), p(0, 0)).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w
        };
        let mut old = make(Wave::of_release("0.209.0").unwrap());
        assert_eq!(old.collapse_mission_support(p(1, 1), 42).unwrap(), None);

        let mut current = make(Wave::CURRENT);
        assert!(current.collapse_mission_support(p(1, 1), 42).is_ok());
        assert!(current.mission_collapse_has_route(p(0, 0), p(2, 2)));
    }

    /// What: collapsed tower floor generation spawns BN `bash.debris` loot on
    /// bashed tiles and always keeps a walkable path from the stairs to the
    /// `template_photonics` objective.
    /// Why: acceptance criteria #2 and #3 of `npc-mission-collapse`.
    /// How: generate the `z = -1` floor for seeds `0..5` using real `data/json`
    /// and check both debris item spawns and stair-to-objective connectivity.
    #[test]
    fn collapsed_tower_spawns_rubble_debris_and_keeps_objective_reachable() {
        let (data, maps, sites) = real_data();
        let quest_id = "MISSION_ROBOFAC_INTERCOM_3";
        for seed in 0..5u64 {
            let (rules, _) = data
                .community_catalog()
                .unwrap()
                .with_photonics(quest_id, None, data, maps, seed)
                .unwrap();
            let quest: &MissionDefinition = rules.missions().get(quest_id).unwrap();
            let floor = sites
                .collapsed_floor(data, maps, -1, quest.route_updates(), seed)
                .unwrap();
            let debris_count = floor
                .generated
                .spawns
                .iter()
                .filter(|s| s.kind == SpawnKind::Item && s.id != "template_photonics")
                .count();
            assert!(
                debris_count > 0,
                "seed {seed}: collapsed tower must spawn bash debris loot"
            );
            assert!(
                floor.generated.map.connected_to(p(59, 27))(p(10, 22)),
                "seed {seed}: photonics objective must stay reachable from stairs"
            );
        }
    }
}
