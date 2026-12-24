//! Collapsed mission buildings. A lost support falls by the one rule of
//! `settlement/smash.rs`, which bashing and blasts already use.

#[cfg(test)]
mod tests {
    use crate::{
        community::MissionDefinition,
        mapgen::{MapLibrary, SiteCatalog, SpawnKind},
        Catalog, Point,
    };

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
