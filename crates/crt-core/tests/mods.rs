//! Exercise real BN packages as well as isolated invalid manifests.
use crt_core::{
    character::CharacterOptions,
    mods::{Misfit, ModIndex},
    Catalog, DamageType, MapSpec, Point, SpawnKind, World,
};
use serde_json::json;
use std::{fs, path::Path, sync::OnceLock};

fn index() -> &'static ModIndex {
    static INDEX: OnceLock<ModIndex> = OnceLock::new();
    INDEX.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods")).unwrap()
    })
}

fn world(data: &Catalog) -> World<'_> {
    let map: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    World::new(map.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap()
}

/// Check each shipped manifest's transitive closure, then audit the JSON and
/// JSONC files without running any scripts or silently skipping hidden mods.
#[test]
fn bundled_packages_are_discoverable() {
    let index = index();
    let mut totals = (0, 0, 0);
    for (id, info) in index.entries() {
        let plan = index.resolve_existing(&[id]).unwrap();
        assert_eq!(plan.ids().next(), Some("bn"));
        assert_eq!(plan.ids().last(), Some(id.as_str()));
        if !info.core {
            let audit = info.audit().unwrap();
            totals.0 += audit.records.values().sum::<usize>();
            totals.1 += audit.files;
            totals.2 += audit.scripts.len();
        }
    }
    assert_eq!(index.entries().len(), 76);
    assert_eq!(totals, (14296, 1029, 42));
    let plan = index
        .resolve(&["rocky_zombies", "aftershock", "lethal_zeds"])
        .unwrap();
    assert_eq!(
        plan.ids().collect::<Vec<_>>(),
        [
            "bn",
            "lethal_zeds",
            "rocky_zombies",
            "exotic_ammo",
            "aftershock"
        ]
    );
    assert!(index.resolve(&["test_data"]).is_err());
    assert!(index.resolve(&["missing"]).is_err());
    assert!(index.resolve(&["No_Fungi", "dangerous_fungi"]).is_err());
    assert!(index.resolve(&["dangerous_fungi", "No_Fungi"]).is_err());
}

/// A player should learn about all missing mods at once, not one per start.
/// Name two unknown mods and a mod whose dependency is gone. The refusal must
/// list what the player asked for first and say which mod needs the rest.
#[test]
fn every_missing_mod_is_named_at_once() {
    let dir = std::env::temp_dir().join(format!("crt-mods-missing-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let infos = json!([
        {"type":"MOD_INFO","id":"a","name":"core","core":true},
        {"type":"MOD_INFO","id":"b","name":"b","dependencies":["a","gone","c"]},
        {"type":"MOD_INFO","id":"c","name":"c","dependencies":["b","lost","nope"]},
    ]);
    fs::write(dir.join("modinfo.json"), infos.to_string()).unwrap();
    let graph = ModIndex::discover(&dir).unwrap();
    fs::remove_dir_all(dir).unwrap();
    let missing = |ids: &[&str]| match graph.resolve(ids).unwrap_err() {
        Misfit::Missing(mods) => mods
            .into_iter()
            .map(|m| (m.id, m.needed_by.unwrap_or_default()))
            .collect::<Vec<_>>(),
        other => panic!("{other}"),
    };
    let named = |rows: &[(&str, &str)]| {
        rows.iter()
            .map(|(id, by)| ((*id).to_owned(), (*by).to_owned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        missing(&["b", "nope", "nada"]),
        named(&[("nope", ""), ("nada", ""), ("gone", "b"), ("lost", "c")])
    );
    assert_eq!(
        graph
            .resolve(&["nope", "nada", "b"])
            .unwrap_err()
            .to_string(),
        "mods nope, nada are not installed; mod b needs gone, which is not installed; \
         mod c needs lost, which is not installed"
    );
    assert_eq!(missing(&["a", "nope"]), named(&[("nope", "")]));
}

/// A broken graph or a path leaving a mod must fail before loading any
/// data. Check legacy ident, comments and trailing commas in the valid core.
#[test]
fn invalid_graphs_and_paths_are_rejected() {
    let dir = std::env::temp_dir().join(format!("crt-mod-plans-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let core = dir.join("base");
    fs::create_dir(&core).unwrap();
    let file = core.join("modinfo.jsonc");
    fs::write(
        &file,
        r#"[
        // Legacy core.
        {"type":"MOD_INFO","ident":"a","core":true,"name":"core",},
        {"type":"MOD_INFO","id":"b","name":"broken","dependencies":["a","c"]},
        {"type":"MOD_INFO","id":"c","name":"cycle","dependencies":["b"]},
        {"type":"MOD_INFO","id":"other","name":"other","core":true},
        {"type":"MOD_INFO","id":"missing","name":"orphan","dependencies":["bad"]},
    ]"#,
    )
    .unwrap();
    let graph = ModIndex::discover(&dir).unwrap();
    assert_eq!(graph.resolve(&["a"]).unwrap().ids().next(), Some("a"));
    assert!(graph.resolve(&["a", "other"]).is_err());
    assert!(graph
        .resolve(&["b"])
        .unwrap_err()
        .to_string()
        .contains("cycle"));
    assert!(graph.resolve(&["missing"]).is_err());
    for text in [
        r#"[{"type":"MOD_INFO","id":"m","name":"m","path":".."}]"#,
        r#"[{"type":"MOD_INFO","id":"m","name":"m"},{"type":"MOD_INFO","id":"m","name":"again"}]"#,
    ] {
        fs::write(&file, text).unwrap();
        assert!(ModIndex::discover(&dir).is_err());
    }
    fs::remove_dir_all(dir).unwrap();
}

/// The zombie overhaul replaces an existing monster, Rocky Zombies adds a gun
/// and independent exclusions suppress direct spawns and inherited revival flags.
#[test]
fn ordered_overrides_and_exclusions_apply_in_game() {
    let (cat, _) = index()
        .resolve(&[
            "rocky_zombies",
            "No_Acid_Zombies",
            "no_reviving_zombies",
            "No_Fungi",
        ])
        .unwrap()
        .load_with_maps()
        .unwrap();
    let zombie = cat.monster_definition("mon_zombie").unwrap();
    assert_eq!(zombie.hp, 90);
    assert_eq!(zombie.combat.melee_armor_percent[&DamageType::Bash], 20);
    assert!(!zombie.flags.contains("REVIVES"));
    assert!(cat.has_item("zombie_thrown_rock"));
    assert!(cat.furniture("f_flower_fungal").is_some());
    assert!(cat.spawn_enabled(SpawnKind::Monster, "mon_zombie"));
    for id in ["mon_zombie_spitter", "mon_fungaloid", "mon_zombie_necro"] {
        assert!(!cat.spawn_enabled(SpawnKind::Monster, id));
        assert!(world(&cat).spawn_monster(Point { x: 0, y: 0 }, id).is_err());
    }
    assert!(cat
        .recipe_catalog()
        .unwrap()
        .get("brew_mycus_wine")
        .is_none());
    assert!(std::ptr::eq(
        cat.recipe_catalog().unwrap(),
        cat.recipe_catalog().unwrap()
    ));
}

/// Real dinosaur additions change both map and creature counts. Save checks
/// must distinguish the original package from a wildlife-only new world.
#[test]
fn new_monsters_and_snapshots_use_the_same_plan() {
    let (cat, maps) = index()
        .resolve(&["DinoMod"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    assert!(cat.has_monster("mon_tyrannosaurus"));
    assert!(cat
        .mutation("STRONGBACKDINO")
        .unwrap()
        .prereqs
        .contains("STRONGBACK"));
    assert!(cat.mutation("DEFT").unwrap().category.contains("TYRANT"));
    let chars = cat.character_catalog().unwrap();
    assert!(chars.traits["STRONGBACKDINO"]
        .prereqs
        .contains("STRONGBACK"));
    assert!(chars.traits["THICKSKIN3"].cancels.contains("THINSKIN"));
    assert_eq!(maps.record_count(), 1315);
    let save = world(&cat).snapshot().unwrap();
    world(&cat)
        .restore_snapshot(&save, |_| unreachable!())
        .unwrap();
    let (wild, _) = index()
        .resolve(&["Only_Wildlife"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    assert!(wild.spawn_enabled(SpawnKind::Monster, "mon_deer"));
    assert!(!wild.spawn_enabled(SpawnKind::Monster, "mon_zombie"));
    assert_ne!(wild.mod_hash(), cat.mod_hash());
    let error = world(&wild)
        .restore_snapshot(&save, |_| unreachable!())
        .unwrap_err();
    assert!(error.to_string().contains("changed BN mod"));
}

/// Arcana's dinosaur patch belongs to the conditional pass after all normal
/// definitions. Check both orders and issue Arcana's own alchemist kit without DinoMod.
#[test]
fn interactions_run_only_for_active_targets() {
    let (alone, _) = index()
        .resolve(&["Arcana"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    assert!(!alone.has_monster("mon_silophosaurus"));
    let chars = alone.character_catalog().unwrap();
    assert!(chars.permits("surrounded", "arcanist_alchemist"));
    assert!(chars.permits("surrounded", "unemployed"));
    let options = CharacterOptions {
        scenario: "surrounded".into(),
        profession: "arcanist_alchemist".into(),
        freeform: true,
        ..Default::default()
    };
    let profile = chars.create(&alone, &options, 42).unwrap();
    assert_eq!(profile.skills["magic"], 2);
    assert!(profile.traits.contains("PROF_ARCANIST"));
    let mut game = world(&alone);
    game.set_manual_pickup(true);
    game.equip_profile(&profile).unwrap();
    assert!(game
        .instances()
        .any(|item| game.item_id(item.kind) == "retort_copper"));
    for ids in [["Arcana", "DinoMod"], ["DinoMod", "Arcana"]] {
        let (together, _) = index().resolve(&ids).unwrap().load_with_maps().unwrap();
        assert_eq!(
            together
                .monster_definition("mon_silophosaurus")
                .unwrap()
                .death_drops
                .as_deref(),
            Some("zombie_dino_skeletal_death_drops")
        );
    }
}

/// The BN regression mod uses two successive migrations and a nested group.
/// Both draws must pick the final id and an empty death_drops must clear its base.
#[test]
fn regression_mod_applies_ordered_migrations() {
    let (data, _) = index()
        .resolve_existing(&["test_data"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    let source: crt_core::ItemSource =
        serde_json::from_value(json!("test_migration_group")).unwrap();
    let items = source.generate(&data, 42).unwrap();
    assert_eq!(items, vec![("test_migration_final".to_owned(), 1); 2]);
    assert_eq!(
        data.monster_definition("mon_test_death_drops_clear")
            .unwrap()
            .death_drops,
        None
    );
}

/// Building every independent plan also checks optional and obsolete packages.
/// Keep this full release audit separate from the normal test suite.
#[test]
#[ignore = "load each shipped BN mod individually with its dependencies"]
fn all_bundled_mod_catalogs() {
    for id in index().entries().keys() {
        let plan = index().resolve_existing(&[id]).unwrap();
        let (catalog, maps) = plan
            .load_with_maps()
            .unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert!(
            catalog.mod_hash().is_some() && maps.record_count() > 0,
            "{id}"
        );
    }
}

/// Check that a repeated Aftershock NPC class, inherited trunk size and a
/// mod-only sewing recipe are all visible through the same selected plan.
#[test]
fn aftershock_overlays_reach_all_optional_catalogs() {
    let (data, _) = index()
        .resolve(&["aftershock"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    // Exotic Ammo uses BN's legacy damage_modifier: 3 on a barrel,
    // inherited by the heavy-duty variant. Both must reach actual shots.
    for id in ["lead_barrel_big", "lead_barrel_heavy_duty"] {
        let part = data.gun_mod_stats(data.item_kind(id).unwrap()).unwrap();
        let stats = serde_json::to_value(part).unwrap();
        assert_eq!(stats["damage"][0]["kind"], "stab");
        assert_eq!(stats["damage"][0]["amount"], 3.0);
    }
    assert!(data.has_item("afs_titanium_vest"));
    let vest = data
        .recipe_catalog()
        .unwrap()
        .get("afs_titanium_vest")
        .unwrap();
    assert_eq!(vest.result, "afs_titanium_vest");
    assert!(vest
        .requirements
        .components
        .iter()
        .flatten()
        .any(|part| part.id == "afs_scrap_titanium" && part.count == 8));
    let npcs = data.community_catalog().unwrap();
    assert_eq!(npcs.classes()["NC_NPC_MUTANT_LIZARD"].name, "Lizard Mutant");
    let vehicles = data.vehicle_catalog().unwrap();
    let trough = &vehicles.parts()["afs_cargo_trough"];
    assert_eq!(trough.size_ml, 150_000);
    assert!(trough.flags.contains("CARGO"));
}

/// Two self-copies edit the preceding revision in order. A fresh list on
/// a descendant must not replay those edits or relax core duplicate checks.
#[test]
fn character_overlays_apply_once_and_preserve_core_validation() {
    let dir = std::env::temp_dir().join(format!("crt-mod-characters-{}", std::process::id()));
    let base = dir.join("base");
    let extra = dir.join("extra");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir(&extra).unwrap();
    fs::write(
        base.join("modinfo.json"),
        r#"[
        {"type":"MOD_INFO","id":"core","name":"base","core":true},
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"scenario","id":"s","name":"home","points":0,"allowed_locs":["b","a"]}
    ]"#,
    )
    .unwrap();
    fs::write(extra.join("modinfo.json"), r#"[
        {"type":"MOD_INFO","id":"extra","name":"extra","dependencies":["core"]},
        {"type":"scenario","id":"s","copy-from":"s","extend":{"allowed_locs":["a","c"]},"delete":{"allowed_locs":["b"]}},
        {"type":"scenario","id":"s","copy-from":"s","extend":{"allowed_locs":"z"}},
        {"type":"scenario","id":"next","copy-from":"s","allowed_locs":["b"]}
    ]"#).unwrap();
    let plan = ModIndex::discover(&dir)
        .unwrap()
        .resolve(&["extra"])
        .unwrap();
    let (data, _) = plan.load_with_maps().unwrap();
    let chars = data.character_catalog().unwrap();
    assert_eq!(chars.scenarios["s"].allowed_locs, ["a", "c", "z"]);
    assert_eq!(chars.scenarios["next"].allowed_locs, ["b"]);
    assert_eq!(chars.scenarios.len(), 2);
    fs::write(
        base.join("repeat.json"),
        r#"{"type":"scenario","id":"s","copy-from":"s"}"#,
    )
    .unwrap();
    let (bad, _) = plan.load_with_maps().unwrap();
    assert!(bad
        .character_catalog()
        .unwrap_err()
        .to_string()
        .contains("duplicate scenario s"));
    fs::remove_dir_all(dir).unwrap();
}

/// A ban must also apply to stored loot and aging in a parked area.
/// Reuse the same mod to exercise a self-copy of a construction plan.
#[test]
fn mod_filters_reach_loot_growth_and_inherited_construction() {
    let dir = std::env::temp_dir().join(format!("crt-mod-growth-{}", std::process::id()));
    let base = dir.join("base");
    let extra = dir.join("extra");
    fs::create_dir_all(&base).unwrap();
    fs::create_dir(&extra).unwrap();
    fs::write(base.join("modinfo.json"),r#"[
        {"type":"MOD_INFO","id":"core","name":"base","core":true},
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
        {"type":"construction","id":"test","post_terrain":"t_floor","time":"5 m"},
        {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
        {"type":"item_group","id":"stash","subtype":"collection","entries":[{"item":"coin","count":2}]},
        {"type":"MONSTER","id":"adult","hp":20,"speed":0,"flags":["IMMOBILE"]},
        {"type":"MONSTER","id":"kit","copy-from":"adult","death_drops":"stash","upgrades":{"age_grow":1,"into":"adult"}}
    ]"#).unwrap();
    fs::write(
        extra.join("modinfo.json"),
        r#"[
        {"type":"MOD_INFO","id":"extra","name":"extra","dependencies":["core"]},
        {"type":"construction","id":"test","copy-from":"test","time":"1 m"},
        {"type":"ITEM_BLACKLIST","items":["coin"]},
        {"type":"MONSTER_BLACKLIST","monsters":["adult"]}
    ]"#,
    )
    .unwrap();
    let index = ModIndex::discover(&dir).unwrap();
    for (id, expected, count, duration) in
        [("core", "adult", 1, 30_000), ("extra", "kit", 0, 6_000)]
    {
        let (data, _) = index.resolve(&[id]).unwrap().load_with_maps().unwrap();
        let mut w = world(&data);
        w.enable_lifecycle(42).unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, "kit").unwrap();
        assert_eq!(w.monsters()[0].death_loot().len(), count);
        w.enter_zone("away", Some(world(&data))).unwrap();
        w.advance_time(25 * 360_000).unwrap();
        w.enter_zone("valley", None).unwrap();
        assert_eq!(w.monsters()[0].kind.id(), expected);
        assert_eq!(data.construction("test").unwrap().duration_moves, duration);
        assert_eq!(data.constructions().count(), 1);
    }
    fs::remove_dir_all(dir).unwrap();
}

/// Aftershock uses a single string for a threshold while neighboring
/// mutations use arrays. Both representations gate live mutation choices.
#[test]
fn a_single_mutation_threshold_survives_the_mod_overlay() {
    let (cat, _) = index()
        .resolve(&["aftershock"])
        .unwrap()
        .load_with_maps()
        .unwrap();
    assert!(cat
        .mutation("OTHERWORLDLY_GRACE")
        .unwrap()
        .threshreq
        .contains("THRESH_YUGGOTH"));
}
