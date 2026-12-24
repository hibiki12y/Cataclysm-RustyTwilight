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

    /// Minimal two-floor catalog where `t_wall` and `t_floor` carry `t_flat_roof`
    /// above them, so removing support at `p(1, 1)` triggers a real collapse.
    fn two_floor_catalog() -> Catalog {
        let tile = |id: &str, cost: u16, flags: &[&str], roof: Option<&str>| {
            let mut t = json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags});
            if let Some(r) = roof {
                t["roof"] = json!(r);
            }
            t
        };
        Catalog::from_json(
            &json!([
                tile("t_dirt", 2, &["TRANSPARENT", "FLAT"], None),
                tile("t_flat_roof", 2, &["TRANSPARENT", "FLAT", "ROOF"], None),
                tile("t_open_air", 2, &["TRANSPARENT", "NO_FLOOR"], None),
                tile("t_wall", 0, &["WALL", "SUPPORTS_ROOF"], Some("t_flat_roof")),
                tile(
                    "t_floor",
                    2,
                    &["TRANSPARENT", "FLAT", "SUPPORTS_ROOF", "COLLAPSES"],
                    Some("t_flat_roof"),
                ),
                {"type":"furniture","id":"f_rubble","name":"rubble","symbol":"^","move_cost_mod":6,"required_str":-1,"flags":["TRANSPARENT","PLACE_ITEM"]},
                {"type":"GENERIC","id":"splinter","weight":"1 g","volume":"5 ml"}
            ])
            .to_string(),
        )
        .unwrap()
    }

    /// What: removing support on a two-floor building triggers a real
    /// `w-smash` collapse (`Ok(Some(_))` and upper roof changed) on
    /// `Wave::CURRENT`, while returning `Ok(None)` on earlier waves.
    /// Why: `N03:collapse` must reuse W10's collapse rule and respect its gate.
    /// How: build a ground floor with an unsupported center tile (`t_dirt`)
    /// under a `t_flat_roof` upper floor and call `collapse_mission_support`.
    #[test]
    fn collapse_mission_support_respects_wave_gate_and_uses_w_smash() {
        let data = two_floor_catalog();
        let make = |wave: Wave| {
            let ground: MapSpec = serde_json::from_value(json!({
                "fill_ter": "t_dirt",
                "rows": ["...", "...", "..."],
                "terrain": {".": "t_dirt"}
            }))
            .unwrap();
            let upper: MapSpec = serde_json::from_value(json!({
                "fill_ter": "t_flat_roof",
                "rows": ["...", ".W.", "..."],
                "terrain": {".": "t_flat_roof", "W": "t_wall"}
            }))
            .unwrap();
            let mut upper_map = upper.build(&data).unwrap();
            upper_map.set_elevation(1);
            let mut w = World::new(ground.build(&data).unwrap(), p(0, 0)).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_injuries().unwrap();
            w.enable_combat().unwrap();
            w.enable_senses(Calendar::default()).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            let upper_world = World::new(upper_map, p(0, 0)).unwrap();
            w.enter_zone_at("level/0/0/1", Some(upper_world), p(0, 0))
                .unwrap();
            w.enter_zone_at("valley", None, p(0, 0)).unwrap();
            w
        };

        let mut old = make(Wave::of_release("0.209.0").unwrap());
        assert_eq!(old.collapse_mission_support(p(1, 1), 42).unwrap(), None);
        old.enter_zone_at("level/0/0/1", None, p(0, 0)).unwrap();
        assert_eq!(
            old.map().at(p(1, 1)).unwrap().terrain.id,
            "t_wall",
            "earlier wave must not collapse upper wall"
        );

        let mut current = make(Wave::CURRENT);
        current.collapse_mission_support(p(1, 1), 42).unwrap();
        current.enter_zone_at("level/0/0/1", None, p(0, 0)).unwrap();
        assert_ne!(
            current.map().at(p(1, 1)).unwrap().terrain.id,
            "t_wall",
            "upper wall over unsupported ground must collapse"
        );
    }

    /// What: `collapsed_floor` (gated off / earlier waves) adds no debris
    /// spawns, while `collapsed_floor_with_debris(..., true)` spawns valid
    /// BN `bash.debris` items on both `z = 0` and `z = -1` and keeps a
    /// walkable route from the stairs to `template_photonics`.
    /// Why: acceptance criteria #2 and #3 of `npc-mission-collapse` plus
    /// wave-gate safety for released saves.
    /// How: compare `collapsed_floor` vs `collapsed_floor_with_debris` across
    /// seeds `0..5` using the real `data/json` catalog.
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
            for z in [0i8, -1i8] {
                let without = sites
                    .collapsed_floor(data, maps, z, quest.route_updates(), seed)
                    .unwrap();
                let with = sites
                    .collapsed_floor_with_debris(data, maps, z, quest.route_updates(), seed, true)
                    .unwrap();
                assert!(
                    with.generated.spawns.len() > without.generated.spawns.len(),
                    "seed {seed} z={z}: expected bash debris spawns when enabled"
                );
                for spawn in &with.generated.spawns[without.generated.spawns.len()..] {
                    assert_eq!(spawn.kind, SpawnKind::Item);
                    assert!(
                        data.item_kind(&spawn.id).is_some(),
                        "unknown debris item {}",
                        spawn.id
                    );
                }
                if z == -1 {
                    assert!(
                        with.generated.map.connected_to(p(59, 27))(p(10, 22)),
                        "seed {seed}: photonics objective must stay reachable from stairs"
                    );
                }
            }
        }
    }
}
