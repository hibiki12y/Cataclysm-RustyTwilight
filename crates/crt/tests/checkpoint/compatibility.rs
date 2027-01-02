//! Exercise real data and separate clients. All save slots and modified
//! inputs live in the test's private directory.
use super::*;

/// Listing and inspecting manifests may read scripts, never execute them.
/// Check a transitive dependency and both views of the hidden test packages.
#[test]
fn queries_resolve_dependencies_and_hide_obsolete_mods() {
    let crt = Sandbox::new("");
    let visible = crt.success(&["--list-mods"]);
    assert!(visible.lines().any(|id| id == "speedydex"));
    assert!(!visible.lines().any(|id| id == "saveload_lua_test"));
    let all = crt.success(&["--include-obsolete", "--list-mods"]);
    assert_eq!(all.lines().count(), 76);
    assert!(all.lines().any(|id| id == "saveload_lua_test"));
    let info = crt.replay(&["--mod-info", "aftershock"]);
    assert_eq!(info["order"], json!(["bn", "exotic_ammo", "aftershock"]));
    assert!(info["audit"]["files"].as_u64().unwrap() > 100);
    assert!(info["audit"]["hash"].is_u64());
    for invalid in [
        "",
        "bn,",
        "bn,bn",
        "../../bn",
        "bn, speedydex",
        "No_Fungi,dangerous_fungi",
        "saveload_lua_test",
    ] {
        crt.reject(&["--mods", invalid, "--list-items"]);
    }
    crt.reject(&["--mod-info", "bn,aftershock"]);
    crt.reject(&["--mods", "bn", "--list-mods"]);
}

/// Character, recipe and monster queries must all see the selected layers.
/// Compare the alchemist's preview with the campaign and its saved equipment.
#[test]
fn selected_catalogs_reach_preview_and_campaign() {
    let crt = Sandbox::pinned("");
    let args = [
        "--mods",
        "Arcana",
        "--scenario",
        "surrounded",
        "--profession",
        "arcanist_alchemist",
        "--freeform",
    ];
    let profile = crt.replay(&[&args[..], &["--character-info"]].concat());
    assert_eq!(profile["skills"]["magic"], 2);
    let game = crt.replay(&[&args[..], &["--campaign", "--replay", "", "--save", SAVE]].concat());
    assert_eq!(game["character"], profile);
    assert_eq!(game["inventory"]["retort_copper"], 1);
    assert_eq!(game, crt.replay(&["--load", SAVE, "--replay", ""]));
    let recipe = crt.replay(&["--mods", "aftershock", "--recipe-info", "afs_titanium_vest"]);
    assert_eq!(recipe["result"], "afs_titanium_vest");
    let dinosaur = crt.replay(&["--mods", "DinoMod", "--monster-info", "mon_tyrannosaurus"]);
    assert_eq!(dinosaur["id"], "mon_tyrannosaurus");
}

fn write_survivor(crt: &Sandbox, name: &str) -> String {
    let source = json!({"turn":90062,"player":{
        "name":"BN Survivor","abs_pos":[-20,60,1],"str_max":8,"dex_max":14,"int_max":8,"per_max":8,
        "base_age":25,"thirst":30,"fatigue":90,"stamina":7654,"stored_calories":17500,
        "skills":{"melee":{"level":3},"survival":{"level":2}},
        "worn":[{"typeid":"jacket_leather"}],
        "inv":[{"typeid":"bandages","charges":3},{"typeid":"light_battery_cell",
            "contents":{"items":[{"typeid":"battery","charges":63}]}}]
    }});
    let bytes = format!("# version 30\n{source}");
    fs::write(crt.dir.join(name), &bytes).unwrap();
    bytes
}

/// The input may disappear once imported. Preserve seconds, inventory
/// and the original restart state across both manual and automatic slots.
#[test]
fn importing_a_survivor_does_not_create_a_source_file_dependency() {
    let crt = Sandbox::new("");
    let source = "source character.sav";
    let original = write_survivor(&crt, source);
    let preview = crt.replay(&["--import-bn", source, "--character-info"]);
    let start = crt.replay(&[
        "--import-bn",
        source,
        "--mods",
        "speedydex",
        "--replay",
        "",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["character"], preview["profile"]);
    assert!(start.get("manual_pickup").is_none());
    assert_eq!(start["bn_import"]["position"], json!([-20, 60, 1]));
    assert_eq!(start["survivor"]["stamina"], 7654);
    assert_eq!(start["training"]["skills"]["melee"], 3);
    assert_eq!(start["clock"]["minute"], 1);
    assert_eq!(start["clock"]["second"], 2);
    assert_eq!(start["inventory"]["bandages"], 3);
    assert_eq!(start["mods"]["ids"], json!(["bn", "speedydex"]));
    assert!(start["mods"]["lua_hash"].is_null());
    assert_eq!(start["load"]["speed"], 100);
    assert_eq!(original, fs::read_to_string(crt.dir.join(source)).unwrap());
    fs::remove_file(crt.dir.join(source)).unwrap();
    let bytes = fs::read_to_string(crt.dir.join(SAVE)).unwrap();
    assert!(!bytes.contains(source));
    assert!(!bytes.contains(crt.data.to_str().unwrap()));
    let resumed = crt.replay(&["--load", SAVE, "--replay", ".", "--autosave", "auto.json"]);
    assert_eq!(resumed["clock"]["second"], 3);
    assert_eq!(
        resumed,
        crt.replay(&["--load", "auto.json", "--replay", ""])
    );
    assert_eq!(start, crt.replay(&["--load", "auto.json", "--replay", "r"]));
    crt.reject(&["--load", SAVE, "--mods", "DinoMod", "--replay", ""]);
    crt.reject(&["--load", SAVE, "--lua-mods", "speedydex", "--replay", ""]);
}

/// Drop a battery and walk back over it in an imported world. BN's global
/// auto-pickup option is off by default. Compare an explicit manual start
/// and resume the default game after removing the source.
#[test]
fn bn_world_leaves_dropped_items_on_the_floor_by_default() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let source = "world/source.sav";
    write_survivor(&crt, source);
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let start = crt.replay(&["--import-bn-world", source, "--replay", ""]);
    let battery = start["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "light_battery_cell")
        .unwrap()["instance"]
        .as_u64()
        .unwrap();
    let keys = format!(";{battery}*1.ad");
    let returning = |options: &[&str], slot: &str| {
        let command = [
            "--import-bn-world",
            source,
            "--replay",
            &keys,
            "--save",
            slot,
        ];
        crt.replay(&[&command[..], options].concat())
    };
    let walk = returning(&[], SAVE);
    assert_eq!(walk["player"], start["player"]);
    assert_eq!(instance(&walk, battery)["position"], walk["player"]);
    assert_eq!(walk["manual_pickup"], true);
    assert_eq!(walk["dangerous_pickups"], false);
    let manual = returning(&["--manual-pickup"], "manual.json");
    assert_eq!(walk, manual);
    assert!(
        fs::read(crt.dir.join(SAVE)).unwrap() == fs::read(crt.dir.join("manual.json")).unwrap()
    );
    crt.reject(&[
        "--import-bn-world",
        source,
        "--dangerous-pickups",
        "--replay",
        "",
    ]);
    let dangerous = returning(
        &["--manual-pickup", "--dangerous-pickups"],
        "dangerous.json",
    );
    assert_eq!(dangerous["dangerous_pickups"], true);
    assert_eq!(instance(&dangerous, battery)["position"], walk["player"]);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(walk, crt.replay(&["--load", SAVE, "--replay", ""]));
    let take = format!(",{battery}.");
    let picked = crt.replay(&["--load", SAVE, "--replay", &take, "--save", "picked.json"]);
    assert_eq!(instance(&picked, battery), instance(&start, battery));
    assert_eq!(
        picked,
        crt.replay(&["--load", "picked.json", "--replay", ""])
    );
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// A v0.87 imported world has the spare shield selected and automatic
/// pickup enabled. Drop it, resave, then walk back onto its square.
#[test]
fn an_imported_world_keeps_automatic_pickup_across_an_upgrade() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/shield-087.json"),
    )
    .unwrap();
    let dropped = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "dropped.json"]);
    let shield = instance(&dropped, 4);
    assert_eq!(shield["id"], "shield_riot");
    assert_eq!(shield["position"], dropped["player"]);
    let returned = crt.replay(&["--load", "dropped.json", "--replay", "ws"]);
    assert_eq!(returned["player"], dropped["player"]);
    assert_eq!(instance(&returned, 4)["position"], Value::Null);
    assert_eq!(returned["inventory"]["shield_riot"], 1);
    assert_eq!(returned, crt.replay(&["--load", SAVE, "--replay", ".ws"]));
}

/// An original save must never serve as either output, even through
/// a parent alias or backup suffix. Reject competing character settings.
#[test]
fn import_rejects_overlapping_paths_and_start_options() {
    let crt = Sandbox::new("");
    let original = write_survivor(&crt, "source.bak");
    for pair in [
        ["--save", "./source.bak"],
        ["--autosave", "source"],
        ["--save", "source"],
        ["--load", "source.bak"],
        ["--profession", "soldier"],
        ["--start-hour", "1"],
        ["--dexterity", "8"],
        ["--ranged-kit", "glock_19"],
        ["--wound", "head:bash:1"],
    ] {
        crt.reject(&[
            "--import-bn",
            "source.bak",
            pair[0],
            pair[1],
            "--replay",
            "",
        ]);
        assert_eq!(
            original,
            fs::read_to_string(crt.dir.join("source.bak")).unwrap()
        );
    }
    assert!(!crt.dir.join("source").exists());
}

/// A valid BN header can precede the wrong kind of JSON. Both import
/// commands must report an ordinary input error and leave the source,
/// primary and last valid backup intact.
#[test]
fn non_object_bn_input_preserves_existing_saves() {
    let crt = Sandbox::new("");
    fs::create_dir(crt.dir.join("world")).unwrap();
    let source = "world/broken.sav";
    let backup = format!("{SAVE}.bak");
    let original = b"# version 30\n[]";
    let primary = include_bytes!("fixtures/meal-022.json");
    let previous = include_bytes!("fixtures/sunset-021.json");
    fs::write(crt.dir.join(source), original).unwrap();
    fs::write(crt.dir.join(SAVE), primary).unwrap();
    fs::write(crt.dir.join(&backup), previous).unwrap();
    for flag in ["--import-bn", "--import-bn-world"] {
        let out = crt.run(&[
            flag,
            source,
            "--save",
            SAVE,
            "--autosave",
            "auto.json",
            "--replay",
            "",
        ]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("BN save body must be a JSON object"),
            "{out:?}"
        );
        assert_eq!(fs::read(crt.dir.join(source)).unwrap(), original);
        assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), primary);
        assert_eq!(fs::read(crt.dir.join(&backup)).unwrap(), previous);
        assert!(!crt.dir.join("auto.json").exists());
    }
}

/// Use a private core and mod to check that changing data prevents resume,
/// moving the same files is harmless, and saves cannot pollute that mod.
#[test]
fn explicit_directories_are_checked_by_content() {
    let mut crt = Sandbox::with_local_tiles();
    let root = crt.dir.join("packs");
    fs::create_dir(&root).unwrap();
    fs::rename(&crt.data, root.join("core")).unwrap();
    crt.data = root.join("core");
    fs::write(
        crt.data.join("modinfo.json"),
        r#"[{"type":"MOD_INFO","id":"core","name":"test","core":true}]"#,
    )
    .unwrap();
    let addon = root.join("addon");
    fs::create_dir(&addon).unwrap();
    fs::write(
        addon.join("modinfo.json"),
        r#"[{"type":"MOD_INFO","id":"addon","name":"extra","dependencies":["core"]}]"#,
    )
    .unwrap();
    let start = crt.replay(&[
        "--mods-dir",
        "packs",
        "--mods",
        "addon",
        "--save",
        SAVE,
        "--replay",
        "d",
    ]);
    crt.reject(&[
        "--mods-dir",
        "packs",
        "--load",
        SAVE,
        "--save",
        "packs/addon/save.json",
        "--replay",
        "",
    ]);
    assert!(!addon.join("save.json").exists());
    fs::rename(&root, crt.dir.join("moved")).unwrap();
    crt.data = crt.dir.join("moved/core");
    let resume = ["--mods-dir", "moved", "--load", SAVE, "--replay", ""];
    assert_eq!(start, crt.replay(&resume));
    fs::write(crt.dir.join("moved/addon/changed.json"), "[]").unwrap();
    let error = crt.run(&resume);
    assert!(!error.status.success());
    let text = String::from_utf8_lossy(&error.stderr);
    assert!(text.contains("mod data fingerprint mismatch"));
    let reason = "Error: 저장한 뒤에 모드나 BN 데이터가 바뀌었습니다";
    assert!(text.starts_with(reason), "{text}");
    let error = crt.run(&[&["--lang", "en"], &resume[..]].concat());
    let text = String::from_utf8_lossy(&error.stderr);
    assert!(text.contains("changed after the game was saved"), "{text}");
}

/// A game that was started with --mods-dir needs the option again. The
/// refusal must name the missing mod and the option in both languages. With the
/// option, but without one of its mods, it must point at that directory.
#[test]
fn a_save_without_its_mod_directory_says_how_to_resume() {
    let mut crt = Sandbox::with_local_tiles();
    let root = crt.dir.join("packs");
    fs::create_dir(&root).unwrap();
    fs::rename(&crt.data, root.join("core")).unwrap();
    crt.data = root.join("core");
    for (id, needs) in [("core", ""), ("base", "core"), ("addon", "base")] {
        let info = json!([{"type":"MOD_INFO","id":id,"name":id,"core":id == "core",
            "dependencies": if needs.is_empty() { json!([]) } else { json!([needs]) }}]);
        fs::create_dir_all(root.join(id)).unwrap();
        fs::write(root.join(id).join("modinfo.json"), info.to_string()).unwrap();
    }
    let packs = ["--mods-dir", "packs"];
    let start = ["--mods", "addon", "--save", SAVE, "--replay", "d"];
    let game = crt.replay(&[&packs[..], &start].concat());
    let resume = ["--load", SAVE, "--replay", ""];
    assert_eq!(game, crt.replay(&[&packs[..], &resume].concat()));
    // The standard directory lies beside the core and lacks the two mods.
    let standard = root.join("mods");
    fs::create_dir_all(standard.join("core")).unwrap();
    let info = "core/modinfo.json";
    fs::copy(root.join(info), standard.join(info)).unwrap();
    let refused = |args: &[&str]| {
        let out = crt.run(args);
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        String::from_utf8(out.stderr).unwrap()
    };
    let english = refused(&[&["--lang", "en"], &resume[..]].concat());
    let both = "mods base, addon are not installed";
    assert!(english.contains(both), "{english}");
    assert!(
        english.contains("name the same directory again"),
        "{english}"
    );
    let korean = refused(&resume);
    for text in [&english, &korean] {
        assert!(text.contains("--mods-dir"), "{text}");
        assert!(!text.contains("dependency"), "{text}");
    }
    assert!(korean.contains("모드 base, addon이(가)"), "{korean}");
    assert!(
        korean.contains("같은 디렉터리를 다시 지정하세요"),
        "{korean}"
    );
    fs::remove_dir_all(standard).unwrap();
    fs::remove_dir_all(root.join("base")).unwrap();
    let resume = [&["--lang", "en"], &packs[..], &resume].concat();
    let broken = refused(&resume);
    assert!(
        broken.contains("packs must lie beside the BN JSON directory"),
        "{broken}"
    );
}

/// The default build reads mod JSON but cannot process Lua authorization.
#[cfg(not(feature = "lua"))]
#[test]
fn script_execution_requires_a_lua_build() {
    let crt = Sandbox::pinned("");
    let error = crt.run(&["--campaign", "--lua-mods", "speedydex", "--replay", ""]);
    assert!(!error.status.success());
    assert!(String::from_utf8_lossy(&error.stderr).contains("--features lua"));
}

/// SpeedyDex must affect the actual action cost. Loading a checkpoint can
/// only rerun the script after an explicit authorization in that process.
#[cfg(feature = "lua")]
#[test]
fn lua_stats_require_explicit_consent_on_each_load() {
    let crt = Sandbox::pinned("");
    let moved = crt.replay(&[
        "--campaign",
        "--dexterity",
        "14",
        "--lua-mods",
        "speedydex",
        "--replay",
        "d",
        "--save",
        SAVE,
    ]);
    assert_eq!(moved["load"]["speed"], 108);
    assert_eq!(moved["elapsed_moves"], 93);
    assert!(moved["mods"]["lua_hash"].is_u64());
    crt.reject(&["--load", SAVE, "--replay", ""]);
    crt.reject(&["--load", SAVE, "--lua-mods", "gunchair", "--replay", ""]);
    assert_eq!(
        moved,
        crt.replay(&["--load", SAVE, "--lua-mods", "speedydex", "--replay", ""])
    );
}

/// The real hidden Lua test package writes a Tripoint and a number at save.
/// Check the typed disk state and visible hook results after another launch.
#[cfg(feature = "lua")]
#[test]
fn lua_save_and_load_hooks_round_trip() {
    let crt = Sandbox::pinned("");
    let id = "saveload_lua_test";
    crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        ".",
        "--save",
        SAVE,
    ]);
    let saved: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    let state = &saved["game"]["state"]["world"]["lua_storage"][id];
    assert_eq!(state["num"]["number"], 12.3);
    assert_eq!(state["tri"]["tripoint"], json!([3, 4, 5]));
    let restored = crt.replay(&["--load", SAVE, "--lua-mods", id, "--replay", ""]);
    let messages = restored["lua_messages"].as_array().unwrap();
    assert!(messages
        .iter()
        .any(|s| s.as_str().unwrap().ends_with("num = 12.3")));
    assert!(messages
        .iter()
        .any(|s| s.as_str().unwrap().ends_with("tri = (3,4,5)")));
}

/// Import at a real building and resume in a separate process. The starting
/// floor, learned martial art and exact installed magazine must survive both
/// a load and a restart, even when the original BN file has gone away.
#[test]
fn imported_loadout_and_style_follow_the_selected_start() {
    let crt = Sandbox::new("");
    let file = "boxer.sav";
    let source = write_survivor(&crt, file);
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["martial_arts_data"] = json!({
        "ma_styles":["style_none","style_kicks","style_boxing"],"style_selected":"style_boxing"
    });
    data["player"]["weapon"] = json!({
        "typeid":"glock_19","contents":{"items":[{"typeid":"glockmag",
            "contents":{"items":[{"typeid":"9mm","charges":7}]}}]}
    });
    fs::write(crt.dir.join(file), format!("# version 30\n{data}")).unwrap();
    let start = crt.replay(&[
        "--import-bn",
        file,
        "--mods",
        "speedydex",
        "--site",
        "hospital",
        "--save",
        SAVE,
        "--replay",
        "",
    ]);
    assert_eq!(start["tactics"]["style"], "style_boxing");
    assert_eq!(
        start["tactics"]["styles"],
        json!(["style_boxing", "style_brawling", "style_kicks"])
    );
    let gun = &start["equipment"]["ranged"];
    assert_eq!(gun["magazine"], "glockmag");
    assert_eq!(gun["rounds"], 7);
    assert_eq!(gun["ammo"], "9mm");
    assert!(gun["magazine_instance"].is_u64());
    assert_eq!(start["mods"]["ids"], json!(["bn", "speedydex"]));
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ".r"]));
}

/// A guarded Lua activation must apply to the initial surface and the
/// selected building when starting away from the valley and restoring there.
#[cfg(feature = "lua")]
#[test]
fn lua_speed_reaches_non_valley_starts_and_their_saves() {
    let crt = Sandbox::pinned("");
    let args = ["--lua-mods", "speedydex"];
    let start = crt.replay(
        &[
            &args[..],
            &[
                "--campaign",
                "--site",
                "hospital",
                "--dexterity",
                "14",
                "--replay",
                ".",
                "--save",
                SAVE,
            ],
        ]
        .concat(),
    );
    assert_eq!(start["load"]["speed"], 108);
    assert_eq!(
        start,
        crt.replay(&[&args[..], &["--load", SAVE, "--replay", ""]].concat())
    );
    crt.reject(&["--load", SAVE, "--replay", ""]);
}

/// The real wildlife-only mod forbids fixed valley zombies as well as
/// generated monsters. Keep the empty start reproducible across a reload.
#[test]
fn wildlife_only_removes_zombies_without_preventing_campaign_creation() {
    let crt = Sandbox::pinned("");
    let state = crt.replay(&[
        "--mods",
        "Only_Wildlife",
        "--campaign",
        "--save",
        SAVE,
        "--replay",
        ".",
    ]);
    assert_eq!(state["monsters"], json!([]));
    assert_eq!(state, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// The scenario flag and an explicit pack can point to the same book.
/// A single copy and its learned spell must survive a fresh process.
#[test]
fn magical_nights_overlay_keeps_one_starter_book() {
    let crt = Sandbox::pinned("");
    let start = crt.replay(&[
        "--campaign",
        "--mods",
        "MagicalNights",
        "--magical-nights",
        "--replay",
        "w0m.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["inventory"]["wizard_beginner"], 1);
    assert_eq!(start["powers"]["magic"]["known"]["magic_missile"], 0);
    assert_eq!(start["mods"]["ids"], json!(["bn", "MagicalNights"]));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Import files can have any suffix. Both the slot and its backup must
/// be rejected before an SDL window opens or either path is touched.
#[test]
#[cfg(feature = "graphics")]
fn alternate_graphics_slots_cannot_overwrite_the_import() {
    let crt = Sandbox::new("");
    for path in ["player.json.slot2", "player.json.slot4.bak"] {
        let original = write_survivor(&crt, path);
        let result = crt.run(&["--graphics", "--import-bn", path, "--save", "player.json"]);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("conflicts with the BN import"), "{error}");
        assert_eq!(fs::read_to_string(crt.dir.join(path)).unwrap(), original);
        assert!(!crt.dir.join("player.json").exists());
    }
}

/// Run the original skill callback and storm in one campaign. A CLI
/// restart must restore the selected skill and the next charge boundary.
#[cfg(feature = "lua")]
#[test]
fn weather_and_skill_scripts_resume_together() {
    let crt = Sandbox::pinned("");
    let ids = "weather_variants,skills_through_kills";
    let first = crt.replay(&[
        "--campaign",
        "--lua-mods",
        ids,
        "--augmentation-kit",
        "--start-day",
        "105",
        "--start-hour",
        "0",
        "--seed",
        "155",
        "--replay",
        "~2%]",
        "--save",
        SAVE,
    ]);
    assert_eq!(first["weather"]["id"], "geomagnetic_storm");
    assert_eq!(first["powers"]["power_j"], 5000);
    assert_eq!(first["lua_skill"]["widget"], json!(["XP: 0", "Total: 0"]));
    assert!(first["lua_skill"]["popup"]
        .as_str()
        .unwrap()
        .contains("Needed XP: 12"));
    let load = ["--load", SAVE, "--lua-mods", ids, "--replay"];
    assert_eq!(first, crt.replay(&[&load[..], &[""]].concat()));
    let next = crt.replay(&[&load[..], &["%~2"]].concat());
    assert_eq!(next["powers"]["power_j"], 10000);
    for key in ["y", "."] {
        crt.reject(&[&load[..], &[key]].concat());
    }
    crt.reject(&[
        "--load",
        SAVE,
        "--lua-mods",
        "weather_variants",
        "--replay",
        "",
    ]);
}

/// Resolve a real resident before a mod allows interaction. The prompt
/// must survive a save without showing the inventory or costing any moves.
#[cfg(feature = "lua")]
#[test]
fn npc_script_must_allow_the_interaction_before_trade() {
    let crt = Sandbox::pinned("");
    let id = "npc_lua_hook_test";
    let args = [
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
    ];
    let pending = crt.replay(&[&args[..], &["2\"", "--save", SAVE]].concat());
    assert_eq!(
        pending["community"]["lua"]["question"],
        "Allow Interaction?"
    );
    assert!(pending["community"].get("conversation").is_none());
    let load = ["--load", SAVE, "--lua-mods", id, "--replay"];
    crt.reject(&[&load[..], &["b"]].concat());
    let no = crt.replay(&[&load[..], &["n"]].concat());
    assert!(no.get("community").is_none());
    assert_eq!(no["elapsed_moves"], 0);
    let yes = crt.replay(&[&load[..], &["yb"]].concat());
    assert!(yes["community"]["goods"]
        .as_array()
        .is_some_and(|g| !g.is_empty()));
    let chat = crt.replay(&[&args[..], &["1\"m", "--save", "talk.json"]].concat());
    assert_eq!(
        chat["community"]["conversation"]["greeting"],
        "I'm on watch."
    );
    let restored = crt.replay(&["--load", "talk.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(chat["community"], restored["community"]);
}

/// Import a real inventory id, resume the original Lua menu in a second
/// process, then verify the cosmetic trait and item after a third launch.
#[cfg(feature = "lua")]
#[test]
fn haircut_menu_resumes_on_the_same_tool_and_color() {
    let crt = Sandbox::new("");
    let source = write_survivor(&crt, "hair.sav");
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["inv"] = json!([{"typeid":"survivor_hairtrimmer"}]);
    fs::write(crt.dir.join("hair.sav"), format!("# version 30\n{data}")).unwrap();
    let id = "change_hairstyle";
    let opened = crt.replay(&[
        "--import-bn",
        "hair.sav",
        "--lua-mods",
        id,
        "--replay",
        "0h1.2.",
        "--save",
        SAVE,
    ]);
    assert_eq!(opened["powers_menu"]["title"], "Select Color:");
    assert_eq!(opened["powers_menu"]["matches"], 8);
    assert_eq!(opened["elapsed_moves"], 0);
    let load = ["--load", SAVE, "--lua-mods", id, "--replay"];
    assert_eq!(opened, crt.replay(&[&load[..], &[""]].concat()));
    let cancel = crt.replay(&[&load[..], &["0"]].concat());
    assert_eq!(cancel["elapsed_moves"], 0);
    // Typed 1 then 0 cancels the eight colors. On the longer style list
    // the same keys must still select row ten, without using the tool.
    let style = crt.replay(&[&load[..], &["100h1.1.10"]].concat());
    assert_eq!(style["powers_menu"]["title"], "Select Style:");
    assert_eq!(style["powers_menu"]["index"], 9);
    assert_eq!(style["elapsed_moves"], 0);
    let done = crt.replay(&[&load[..], &["1.", "--save", "changed.json"]].concat());
    assert_eq!(done["inventory"]["survivor_hairtrimmer"], 1);
    assert!(done["powers"]["mutations"]
        .as_array()
        .unwrap()
        .contains(&json!("hair_black")));
    assert!(done["elapsed_moves"].as_u64().unwrap() > 0);
    let next = crt.replay(&["--load", "changed.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(done["powers"], next["powers"]);
    crt.reject(&["--load", "changed.json", "--replay", ""]);
}

/// Real robots must stay opt-in and use their own saved attack clocks.
/// Compare a resumed turn with a fresh campaign at the same turn.
#[cfg(feature = "lua")]
#[test]
fn explicit_training_robots_resume_their_separate_cooldowns() {
    let crt = Sandbox::pinned("");
    let id = "lua_special_attack_demo";
    let setup = ["--campaign", "--lua-mods", id, "--lua-training", "--replay"];
    crt.reject(&["--campaign", "--mods", id, "--lua-training", "--replay", ""]);
    let inert = crt.replay(&["--campaign", "--lua-mods", id, "--replay", "."]);
    assert_eq!(inert["lua_messages"], json!([]));
    let started = crt.replay(&[&setup[..], &[".", "--save", SAVE]].concat());
    assert_eq!(
        started["monsters"].as_array().unwrap().len(),
        inert["monsters"].as_array().unwrap().len() + 2
    );
    let messages = started["lua_messages"].to_string();
    assert!(
        messages.contains("#1] USED") && messages.contains("OPENING"),
        "{messages}"
    );
    let next = crt.replay(&["--load", SAVE, "--lua-mods", id, "--replay", "."]);
    assert!(next["lua_messages"].to_string().contains("#2] WAIT"));
    let both = crt.replay(&[&setup[..], &[".."]].concat());
    assert_eq!(next["monsters"], both["monsters"]);
    assert_eq!(next["elapsed_moves"], both["elapsed_moves"]);
    crt.reject(&["--load", SAVE, "--replay", ""]);
}

/// A v30 import can select a new martial technique by row. After the
/// input file is removed, the saved survivor must still own that technique.
#[test]
fn imported_judo_disarm_resumes_after_removing_the_source() {
    let crt = Sandbox::new("");
    let file = "judoka.sav";
    let source = write_survivor(&crt, file);
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    let player = &mut data["player"];
    player["skills"]["unarmed"] = json!({"level":8});
    player["martial_arts_data"] = json!({"ma_styles":["style_judo"],"style_selected":"style_judo"});
    fs::write(crt.dir.join(file), format!("# version 30\n{data}")).unwrap();
    let start = crt.replay(&["--import-bn", file, "--replay", "", "--save", SAVE]);
    let n = start["tactics"]["techniques"]
        .as_array()
        .unwrap()
        .iter()
        .position(|id| id == "tec_judo_disarm")
        .unwrap()
        + 2;
    fs::remove_file(crt.dir.join(file)).unwrap();
    let selected = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!("@t{n}."),
        "--save",
        SAVE,
    ]);
    assert_eq!(selected["tactics"]["technique"], "tec_judo_disarm");
    assert_eq!(selected["elapsed_moves"], start["elapsed_moves"]);
    assert_eq!(selected, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Convert a saved neighborhood using the real client, then delete BN and
/// restart from a later checkpoint. No starter residents or supplies may leak in.
#[test]
fn bn_world_resumes_without_source_or_generated_neighbors() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "world/source.sav";
    let source = write_survivor(&crt, path);
    let sm = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]],"items":[5,0,[{"typeid":"hammer"}]],
        "furniture":[[4,1,"f_battery"]],
        "active_furniture":[[4,1],["battery",{"max_stored":10000,"stored":734}]],
        "fields":[5,0,["fd_fire",2,-13,"fd_smoke",1,15]]}]);
    let map = dir.join("maps/-1.0.1/-1.2.1.map");
    fs::write(&map, sm.to_string()).unwrap();
    for flag in ["--save", "--autosave"] {
        crt.reject(&[
            "--import-bn-world",
            path,
            "--replay",
            "",
            flag,
            "world/alternate.json",
        ]);
        assert!(!dir.join("alternate.json").exists());
    }
    crt.reject(&[
        "--import-bn-world",
        path,
        "--import-bn",
        path,
        "--replay",
        "",
    ]);
    crt.reject(&[
        "--import-bn-world",
        path,
        "--site",
        "water_tower",
        "--replay",
        "",
    ]);
    let preview = crt.replay(&["--import-bn-world", path, "--character-info"]);
    let start = crt.replay(&["--import-bn-world", path, "--replay", "", "--save", SAVE]);
    assert_eq!(start["bn_import"]["world"], preview["nearby"]);
    assert_eq!(start["player"], json!([52, 60]));
    assert_eq!(preview["nearby"]["fields"], 2);
    assert_eq!(preview["nearby"]["batteries"], 1);
    assert_eq!(start["grid"]["stored_kj"], 734);
    let direct = crt.replay(&["--import-bn-world", path, "--replay", "d."]);
    assert_eq!(start["region"]["z"], 1);
    assert_eq!(start["exits"], json!([]));
    assert_eq!(start["vehicles"], json!([]));
    assert_eq!(start["npcs"], json!([]));
    assert_eq!(start["monsters"], json!([]));
    assert_eq!(fs::read_to_string(crt.dir.join(path)).unwrap(), source);
    assert_eq!(fs::read_to_string(map).unwrap(), sm.to_string());
    fs::remove_dir_all(dir).unwrap();
    let moved = crt.replay(&["--load", SAVE, "--replay", "d", "--save", "moved.json"]);
    assert_eq!(moved["fields"], json!({"fd_fire":2,"fd_smoke":1}));
    // Walking into the fire leaves the hammer there. Its fuel offsets 25
    // seconds of age on top of the floor's usual 10 per level plus one.
    assert_eq!(instance(&moved, 1)["id"], "hammer");
    assert_eq!(instance(&moved, 1)["position"], moved["player"]);
    assert_eq!(moved["field_ages"], json!({"fd_fire":-17,"fd_smoke":15}));
    assert_eq!(moved["grid"]["stored_kj"], 734);
    assert_eq!(
        direct,
        crt.replay(&["--load", "moved.json", "--replay", "."])
    );
    assert_ne!(direct["hp"], start["hp"]);
    assert_eq!(moved["bn_import"]["current_position"], json!([-19, 60, 1]));
    assert_eq!(moved, crt.replay(&["--load", "moved.json", "--replay", ""]));
    assert_eq!(
        start,
        crt.replay(&["--load", "moved.json", "--replay", "r"])
    );
}

/// Selecting a native light source a second time must not convert it to
/// an inborn trait. Remove it by injection after reopening the live switch.
#[test]
fn a_native_power_stays_acquired_when_requested_again() {
    let crt = Sandbox::new("");
    let path = "luminous.sav";
    let mut input: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    input["player"]["traits"] = json!(["QUICK"]);
    input["player"]["mutations"] = json!({"QUICK":{}, "BIOLUM1":{}});
    fs::write(crt.dir.join(path), format!("# version 30\n{input}")).unwrap();
    let options = [
        "--import-bn",
        path,
        "--mutation-kit",
        "--active-mutation",
        "BIOLUM1",
    ];
    let on = crt.replay(&[&options[..], &["--replay", "0a.", "--save", SAVE]].concat());
    assert_eq!(on["powers"]["abilities"][0]["powered"], true);
    assert_eq!(on["powers"]["mutations"], json!(["BIOLUM1", "QUICK"]));
    crt.reject(&[
        "--import-bn",
        path,
        "--active-mutation",
        "BIOLUM2",
        "--replay",
        "",
    ]);
    fs::remove_file(crt.dir.join(path)).unwrap();
    assert_eq!(on, crt.replay(&["--load", SAVE, "--replay", ""]));
    let clean = crt.replay(&["--load", SAVE, "--replay", "0dk.", "--save", SAVE]);
    assert_eq!(clean["powers"]["mutations"], json!(["QUICK"]));
    assert_eq!(clean["powers"]["abilities"], json!([]));
    assert_eq!(clean, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(on, crt.replay(&["--load", SAVE, "--replay", "r0a."]));
}

/// Project a native v30 character into both preview and play. A partial
/// level is already earned, so gaining XP does not require reading a new
/// starter book. Check the zero-move slot, advance, delete the original
/// file and restart from a different process.
#[test]
fn imported_spell_experience_and_knowledge_survive_without_source() {
    let crt = Sandbox::new("");
    let path = "spellcaster.sav";
    let mut input: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    let p = &mut input["player"];
    p["traits"] = json!(["QUICK"]);
    p["mutations"] = json!({"QUICK":{},"NIGHTVISION":{}});
    p["my_bionics"] = json!([{"id":"bio_power_storage"},{"id":"bio_power_storage"},
        {"id":"bio_batteries"}, {"id":"bio_flashlight","powered":true,"charge":1}]);
    p["power_level"] = json!("12 kJ");
    p["max_power_level"] = json!("200 kJ");
    p["magic"] = json!({"mana":613,"spellbook":[{"id":"magic_missile","xp":5332}]});
    p["learned_recipes"] = json!(["cattail_jelly"]);
    fs::write(crt.dir.join(path), format!("# version 30\n{input}")).unwrap();
    let plain = crt.replay(&["--import-bn", path, "--replay", ""]);
    assert!(plain["powers"].get("magic").is_none());
    assert!(plain["bn_import"]["warnings"]
        .to_string()
        .contains("--magical-nights"));
    let options = ["--import-bn", path, "--magical-nights"];
    let preview = crt.replay(&[&options[..], &["--character-info"]].concat());
    assert_eq!(preview["progress"]["spells"], json!({"magic_missile":5332}));
    let start = crt.replay(&[&options[..], &["--replay", "", "--save", SAVE]].concat());
    let abilities = &start["powers"];
    assert_eq!(abilities["magic"]["known"], json!({"magic_missile":1}));
    assert_eq!(abilities["magic"]["progress"]["magic_missile"]["xp"], 5332);
    assert_eq!(abilities["magic"]["mana"], 613);
    assert_eq!(abilities["mutations"], json!(["NIGHTVISION", "QUICK"]));
    assert_eq!(abilities["power_j"], 12_000);
    assert_eq!(abilities["capacity_j"], 200_000);
    assert!(abilities["installed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["id"] == "bio_flashlight" && b["active"] == true));
    assert_eq!(start["learned_recipes"], json!(["cattail_jelly"]));
    assert!(start["inventory"].get("wizard_beginner").is_none());
    // The flashlight came with a timer of one second, which it runs for free.
    let direct = crt.replay(&[&options[..], &["--replay", "..."]].concat());
    fs::remove_file(crt.dir.join(path)).unwrap();
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    let later = crt.replay(&["--load", SAVE, "--replay", "...", "--save", SAVE]);
    assert_eq!(later, direct);
    assert!(later["powers"]["power_j"].as_u64().unwrap() < 12_000);
    assert_eq!(later, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// A selected BN controller and its submenu must survive a separate process.
/// No charge is consumed for preview, and loading still requires permission.
#[cfg(feature = "lua")]
#[test]
fn device_menu_and_battery_survive_resume() {
    let crt = Sandbox::new("");
    let source = write_survivor(&crt, "devices.sav");
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["inv"][0] = json!({"typeid":"teleporter_controller"});
    data["player"]["worn"] = json!([{"typeid":"backpack"}]);
    fs::write(crt.dir.join("devices.sav"), format!("# version 30\n{data}")).unwrap();
    let id = "teleportation_tech";
    let opened = crt.replay(&[
        "--import-bn",
        "devices.sav",
        "--lua-mods",
        id,
        "--replay",
        "0u1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(opened["powers_menu"]["title"], "Do what?");
    assert_eq!(opened["elapsed_moves"], 0);
    let load = ["--load", SAVE, "--lua-mods", id, "--replay"];
    assert_eq!(opened, crt.replay(&[&load[..], &[""]].concat()));
    let status = crt.replay(&[&load[..], &["3.", "--save", "status.json"]].concat());
    assert!(status["elapsed_moves"].as_u64().unwrap() > 0);
    assert!(status["lua_messages"].to_string().contains("Stations"));
    let next = crt.replay(&["--load", "status.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(status["elapsed_moves"], next["elapsed_moves"]);
    assert_eq!(status["inventory"], next["inventory"]);
    crt.reject(&["--load", "status.json", "--replay", ""]);
}

/// Resume an unfinished config dialogue in a new process. Both free
/// choices must appear in the replay tail and the script's live manual.
#[cfg(feature = "lua")]
#[test]
fn controller_config_and_manual_resume_without_a_battery() {
    let crt = Sandbox::new("");
    let source = write_survivor(&crt, "controller.sav");
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["inv"] = json!([{"typeid":"teleporter_controller"}]);
    data["player"]["worn"] = json!([{"typeid":"backpack"}]);
    fs::write(
        crt.dir.join("controller.sav"),
        format!("# version 30\n{data}"),
    )
    .unwrap();
    let id = "teleportation_tech";
    let menu = crt.replay(&[
        "--import-bn",
        "controller.sav",
        "--lua-mods",
        id,
        "--replay",
        "0u1.6.1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(
        menu["powers_menu"]["options"],
        json!(["Default: 1", "Half: 0.5", "Double: 2"])
    );
    assert_eq!(menu["elapsed_moves"], 0);
    fs::remove_file(crt.dir.join("controller.sav")).unwrap();
    let manual = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "3.0u1.6.2.2.0u1.5.",
        "--save",
        "guide.json",
    ]);
    let text = manual["powers_menu"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        text.contains("2 charge per hour") && text.contains("500 kJ"),
        "{text}"
    );
    assert_eq!(manual["elapsed_moves"], 0);
    let slot: Value =
        serde_json::from_slice(&fs::read(crt.dir.join("guide.json")).unwrap()).unwrap();
    assert_eq!(slot["game"]["actions"], "0u1.6.1.3.0u1.6.2.2.");
    assert_eq!(
        manual,
        crt.replay(&["--load", "guide.json", "--lua-mods", id, "--replay", ""])
    );
    crt.reject(&["--load", "guide.json", "--replay", ""]);
}

/// Import a physical reader and a book, stop at confirmation, then verify
/// that a second process reads the scanned title from that same device.
#[cfg(feature = "lua")]
#[test]
fn tablet_scan_and_library_follow_the_imported_device() {
    let crt = Sandbox::new("");
    let source = write_survivor(&crt, "reader.sav");
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["worn"] = json!([{"typeid":"backpack"}]);
    data["player"]["inv"] = json!([{"typeid":"eink_tablet_pc"},{"typeid":"phonebook"}]);
    fs::write(crt.dir.join("reader.sav"), format!("# version 30\n{data}")).unwrap();
    let id = "tablet_ebook";
    // A BN tool with no stored count is empty, even if a newly spawned
    // tablet starts at 160. Merely opening its menu cannot recharge it.
    let empty = crt.replay(&[
        "--import-bn",
        "reader.sav",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.",
        "--save",
        "empty.json",
    ]);
    let reader = empty["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "eink_tablet_pc")
        .unwrap()["instance"]
        .as_u64()
        .unwrap();
    assert_eq!(instance(&empty, reader)["tool_charges"], 0);
    crt.reject(&["--load", "empty.json", "--lua-mods", id, "--replay", "1."]);
    assert_eq!(
        empty,
        crt.replay(&["--load", "empty.json", "--lua-mods", id, "--replay", ""])
    );

    data["player"]["inv"][0]["charges"] = json!(60);
    fs::write(crt.dir.join("reader.sav"), format!("# version 30\n{data}")).unwrap();
    let opened = crt.replay(&[
        "--import-bn",
        "reader.sav",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(opened["powers_menu"]["options"][0], "Scan all");
    assert_eq!(instance(&opened, reader)["tool_charges"], 60);
    let scanned = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "1.",
        "--save",
        "scanned.json",
    ]);
    assert!(scanned["lua_messages"].to_string().contains("scanned 1"));
    let listed = crt.replay(&[
        "--load",
        "scanned.json",
        "--lua-mods",
        id,
        "--replay",
        "0u1.4.1.",
    ]);
    assert!(listed["lua_messages"].to_string().contains("phone book"));
    assert_eq!(scanned["inventory"], listed["inventory"]);
    assert_eq!(instance(&scanned, reader)["tool_charges"], 50);
    assert_eq!(instance(&listed, reader)["tool_charges"], 50);
    assert_eq!(scanned["elapsed_moves"], listed["elapsed_moves"]);
    crt.reject(&["--load", "scanned.json", "--replay", ""]);
}

/// Toggle the original mod option and resume a generated campaign twice.
/// Saving the choice must neither advance the clock nor respawn civilians.
#[cfg(feature = "lua")]
#[test]
fn civilian_options_persist_across_replay() {
    let crt = Sandbox::pinned("");
    let flags = ["--lua-mods", "civilians"];
    let start = crt.replay(
        &[
            &flags[..],
            &["--campaign", "--replay", "0c0", "--save", SAVE],
        ]
        .concat(),
    );
    assert_eq!(start["powers_menu"]["civilian_pulping"], false);
    assert_eq!(start["elapsed_moves"], 0);
    let load = [&flags[..], &["--load", SAVE, "--replay"]].concat();
    assert_eq!(start, crt.replay(&[&load[..], &[""]].concat()));
    let enabled = crt.replay(&[&load[..], &["c0"]].concat());
    assert_eq!(enabled["powers_menu"]["civilian_pulping"], true);
    assert_eq!(start["monsters"], enabled["monsters"]);
}

/// Ask the real script about one physical stick. Resume mid-prompt, reject
/// without spending a turn, then accept and confirm the same weapon survives.
#[cfg(feature = "lua")]
#[test]
fn callback_questions_resume_without_granting_items_twice() {
    let crt = Sandbox::pinned("");
    let id = "callback_lua_test";
    let first = crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "",
        "--save",
        "kit.json",
    ]);
    let stick = first["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["id"] == "stick_long" && it["position"].is_null())
        .unwrap()["instance"]
        .as_u64()
        .unwrap();
    let prompt = crt.replay(&[
        "--load",
        "kit.json",
        "--lua-mods",
        id,
        "--replay",
        &format!(";{stick}e"),
        "--save",
        SAVE,
    ]);
    assert_eq!(
        prompt["lua_item_prompt"]["question"],
        "TEST | Equip this item?"
    );
    assert_eq!(prompt["elapsed_moves"], 0);
    let load = ["--load", SAVE, "--lua-mods", id, "--replay"];
    let rejected = crt.replay(&[&load[..], &["n"]].concat());
    assert_eq!(rejected["elapsed_moves"], 0);
    assert_eq!(rejected["inventory"], first["inventory"]);
    assert!(rejected["equipment"]["weapon"].is_null());
    let allowed = crt.replay(&[&load[..], &["y", "--save", "held.json"]].concat());
    assert_eq!(allowed["equipment"]["weapon"], "stick_long");
    assert!(allowed["lua_messages"].to_string().contains("You wield"));
    let drop = crt.replay(&[
        "--load",
        "held.json",
        "--lua-mods",
        id,
        "--replay",
        &format!(";{stick}."),
        "--save",
        "drop.json",
    ]);
    assert_eq!(drop["lua_item_prompt"]["yes_allows"], false);
    let done = crt.replay(&["--load", "drop.json", "--lua-mods", id, "--replay", "n"]);
    assert!(done["equipment"]["weapon"].is_null());
    assert!(done["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|it| it["instance"] == stick && !it["position"].is_null()));
    crt.reject(&["--load", "held.json", "--replay", ""]);
}

/// Import both real controllers, stop at the mode list and resume twice.
/// The second controller must switch the first drone without cloning it.
#[cfg(feature = "lua")]
#[test]
fn drone_controller_and_actor_survive_resume() {
    let crt = Sandbox::new("");
    let source = write_survivor(&crt, "drones.sav");
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["inv"] =
        json!([{"typeid":"lua_ai_debug_remote"},{"typeid":"lua_ai_debug_selector"}]);
    data["player"]["worn"] = json!([{"typeid":"backpack"}]);
    fs::write(crt.dir.join("drones.sav"), format!("# version 30\n{data}")).unwrap();
    let id = "lua_ai_attitude_debug";
    let menu = crt.replay(&[
        "--import-bn",
        "drones.sav",
        "--lua-mods",
        id,
        "--replay",
        "0u1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["powers_menu"]["title"], "Select Lua AI debug mode");
    assert_eq!(menu["elapsed_moves"], 0);
    let idle = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "3.",
        "--save",
        "idle.json",
    ]);
    assert!(idle["lua_messages"].to_string().contains("mode 'ignore'"));
    let follow = crt.replay(&[
        "--load",
        "idle.json",
        "--lua-mods",
        id,
        "--replay",
        "0u2.2.",
        "--save",
        "follow.json",
    ]);
    assert!(follow["lua_messages"].to_string().contains("to 'follow'"));
    assert_eq!(
        idle["monsters"].as_array().unwrap().len(),
        follow["monsters"].as_array().unwrap().len()
    );
    let next = crt.replay(&["--load", "follow.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(next["monsters"], follow["monsters"]);
    crt.reject(&["--load", "follow.json", "--replay", ""]);
}

/// Replay an open class list in a different process. The Lua hash order
/// must not change which row selects the scout or issue a second interface.
#[cfg(feature = "lua")]
#[test]
fn rpg_class_menu_survives_a_process_boundary() {
    let crt = Sandbox::pinned("");
    let id = "rpg_system";
    let pending = crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.",
        "--save",
        SAVE,
    ]);
    assert_eq!(pending["powers_menu"]["title"], "=== Select Class ===");
    assert_eq!(pending["elapsed_moves"], 0);
    assert_eq!(pending["lua_rpg"]["level"], 0);
    let before = crt.replay(&["--load", SAVE, "--lua-mods", id, "--replay", ""]);
    assert_eq!(before["powers_menu"], pending["powers_menu"]);
    let chosen = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "4.",
        "--save",
        "class.json",
    ]);
    assert_eq!(chosen["lua_rpg"]["class"], "RPG_SCOUT");
    assert!(chosen["elapsed_moves"].as_u64().unwrap() > 0);
    let after = crt.replay(&["--load", "class.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(chosen["lua_rpg"], after["lua_rpg"]);
    assert_eq!(
        after["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|it| it["id"] == "system_interface")
            .count(),
        1
    );
    crt.reject(&["--load", "class.json", "--replay", ""]);
    let promotion = crt.replay(&[
        "--load",
        "class.json",
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.",
        "--save",
        "promotion.json",
    ]);
    let options = &promotion["powers_menu"]["options"];
    assert!(options[0].as_str().unwrap().contains("Ranger"));
    assert!(options[0].as_str().unwrap().contains("Lv 0/10"));
    assert!(options[1].as_str().unwrap().contains("Craftsman"));
    let reopened = crt.replay(&["--load", "promotion.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(reopened["powers_menu"], promotion["powers_menu"]);
    let blocked = crt.replay(&[
        "--load",
        "promotion.json",
        "--lua-mods",
        id,
        "--replay",
        "1.",
    ]);
    assert_eq!(blocked["lua_rpg"], after["lua_rpg"]);
    assert_eq!(blocked["elapsed_moves"], after["elapsed_moves"]);
    assert!(blocked["lua_messages"]
        .to_string()
        .contains("don't meet the requirements"));
    let abandoned = crt.replay(&[
        "--load",
        "promotion.json",
        "--lua-mods",
        id,
        "--replay",
        "3.",
        "--save",
        "abandoned.json",
    ]);
    assert!(abandoned["lua_rpg"]["class"].is_null());
    assert_eq!(
        abandoned["lua_rpg"]["damaged_soul_until"],
        after["elapsed_moves"].as_u64().unwrap() + 25920000
    );
    assert_eq!(
        abandoned["elapsed_moves"],
        after["elapsed_moves"].as_u64().unwrap() + 100
    );
    assert_eq!(abandoned["training"]["morale"], -20);
    assert!(abandoned["injuries"]["pain"].as_u64().unwrap() >= 2);
    assert!(abandoned["speed"].as_u64().unwrap() <= 75);
    let restored = crt.replay(&["--load", "abandoned.json", "--lua-mods", id, "--replay", ""]);
    for field in ["lua_rpg", "training", "speed", "injuries", "elapsed_moves"] {
        assert_eq!(restored[field], abandoned[field], "{field}");
    }
}

/// Start below ground and delete the source. A trip to the surface and
/// back in separate clients must keep signed coordinates and the restart.
#[test]
fn bn_world_keeps_a_below_ground_start_and_connected_surface() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(&dir).unwrap();
    let path = "world/source.sav";
    let source = write_survivor(&crt, path);
    let mut player: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    player["player"]["abs_pos"][2] = json!(-1);
    fs::write(crt.dir.join(path), format!("# version 30\n{player}")).unwrap();
    for (z, stair) in [(-1, "t_stairs_up"), (0, "t_stairs_down")] {
        let sm = json!([{"coordinates":[-2,5,z],"version":30,
            "terrain":[["t_floor",4],stair,["t_floor",139]]}]);
        let maps = dir.join(format!("maps/-1.0.{z}"));
        fs::create_dir_all(&maps).unwrap();
        fs::write(maps.join(format!("-1.2.{z}.map")), sm.to_string()).unwrap();
    }
    let start = crt.replay(&["--import-bn-world", path, "--replay", "", "--save", SAVE]);
    assert_eq!(start["bn_import"]["world"]["floors"], json!([-1, 0]));
    assert_eq!(start["bn_import"]["current_position"], json!([-20, 60, -1]));
    assert_eq!(start["region"]["z"], -1);
    assert_eq!(
        start["stairs"],
        json!({"up":true,"down":false,"animals_staying":0})
    );
    assert_eq!(start["local_temperature_c"], 6.);
    assert_eq!(start["senses"]["ambient_light"], 0);
    fs::remove_dir_all(dir).unwrap();
    let above = crt.replay(&["--load", SAVE, "--replay", "]", "--save", "above.json"]);
    assert_eq!(above["region"]["z"], 0);
    assert_eq!(above["bn_import"]["current_position"], json!([-20, 60, 0]));
    assert_eq!(
        above["stairs"],
        json!({"up":false,"down":true,"animals_staying":0})
    );
    assert_eq!(above["elapsed_moves"], 100);
    assert_eq!(above, crt.replay(&["--load", "above.json", "--replay", ""]));
    let back = crt.replay(&[
        "--load",
        "above.json",
        "--replay",
        "[",
        "--save",
        "back.json",
    ]);
    assert_eq!(
        back["bn_import"]["current_position"],
        start["bn_import"]["current_position"]
    );
    assert_eq!(back["elapsed_moves"], 200);
    assert_eq!(start, crt.replay(&["--load", "back.json", "--replay", "r"]));
}

/// Pay once for each type of reading across process boundaries. The BN
/// source may be deleted, and a failed scan must leave the last slot intact.
#[test]
fn radiation_scans_resume_with_the_physical_cell_and_initial_body_dose() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("world");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "world/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    let p = &mut source["player"];
    p["radiation"] = json!(37);
    p["my_bionics"] = json!([{"id":"bio_power_storage"},{"id":"bio_geiger"}]);
    p["power_level"] = json!("100 J");
    p["max_power_level"] = json!("100 kJ");
    p["worn"] = json!([{"typeid":"hazmat_suit"},{"typeid":"backpack"}]);
    p["inv"] = json!([{"typeid":"geiger_off"},{"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":2}]}},{"typeid":"cobalt_60"}]);
    let bytes = format!("# version 30\n{source}");
    fs::write(crt.dir.join(path), &bytes).unwrap();
    let map = json!([{"version":30,"coordinates":[-2,5,1],"terrain":[["t_floor",144]],"radiation":[0,4,88,1,0,139]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let original = crt.replay(&["--import-bn-world", path, "--replay", ""]);
    assert_eq!(original["radiation"]["ground"], 88);
    assert_eq!(original["radiation"]["protection"], "immune");
    assert_eq!(original["exposure"]["radiation"], 37);
    let all = crt.replay(&[
        "--import-bn-world",
        path,
        "--replay",
        "#gsb#",
        "--save",
        "all.json",
    ]);
    let g = crt.replay(&["--import-bn-world", path, "--replay", "#g", "--save", SAVE]);
    assert_eq!(g["radiation"]["reading"]["level"], 88);
    assert_eq!(g["radiation"]["reading"]["spent"], 1);
    // Under BN's `irradiated` effect, 37 rad applies no speed penalty (speed 100).
    // Each handheld reading costs 100 moves.
    assert_eq!(g["elapsed_moves"], 100);
    assert_eq!(fs::read_to_string(crt.dir.join(path)).unwrap(), bytes);
    fs::remove_dir_all(dir).unwrap();
    // The ground scan saved the open weather panel. Continue in it.
    let s = crt.replay(&["--load", SAVE, "--replay", "s#", "--save", SAVE]);
    assert_eq!(s["radiation"]["reading"]["level"], 37);
    assert_eq!(s["radiation"]["reading"]["items"], 1);
    assert!(s["radiation"]["meter_cost"].is_null());
    let b = crt.replay(&["--load", SAVE, "--replay", "#b#", "--save", SAVE]);
    assert_eq!(b["elapsed_moves"], 200);
    assert_eq!(b["powers"]["power_j"], 0);
    assert_eq!(b["radiation"]["reading"]["scan"], "implant");
    assert_eq!(b, all);
    let slot = fs::read(crt.dir.join(SAVE)).unwrap();
    assert_eq!(slot, fs::read(crt.dir.join("all.json")).unwrap());
    for scan in ["#g", "#s", "#b", "#x"] {
        crt.reject(&["--load", SAVE, "--replay", scan, "--save", SAVE]);
        assert_eq!(slot, fs::read(crt.dir.join(SAVE)).unwrap());
    }
    assert_eq!(all, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(original, crt.replay(&["--load", SAVE, "--replay", "r"]));
}

/// Both native entry points must start with the same wound, practice and
/// equipment. After BN disappears, a paid turn must advance the saved clocks.
#[test]
fn native_actor_clocks_resume_from_both_import_modes() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("injured");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let file = "injured/source.sav";
    let original = write_survivor(&crt, file);
    let mut raw: Value = serde_json::from_str(original.split_once('\n').unwrap().1).unwrap();
    let p = &mut raw["player"];
    p["focus_pool"] = json!(73);
    p["skills"]["electronics"] = json!({"level":2,"exercise":232});
    p["weapon"] = json!({"typeid":"bat","damaged":3000});
    p["worn"][0]["damaged"] = json!(2000);
    p["effects"] = json!({
        "bleed":{"4":{"eff_type":"bleed","bp":"arm_l","intensity":2,"duration":123}},
        "bite":{"8":{"eff_type":"bite","bp":"leg_l","intensity":1,"duration":543}},
        "downed":{"12":{"eff_type":"downed","bp":"num_bp","intensity":1,"duration":2}}
    });
    raw["active_monsters"] = json!([{
        "typeid":"mon_zombie","pos_abs":[-20,61,1],"hp":41,"speed":73,
        "effects":{"stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":7}},
        "bleed":{"12":{"eff_type":"bleed","bp":"num_bp","intensity":2,"duration":303}}},
        "special_attacks":{"GRAB":{"cooldown":0,"enabled":false},"bite":{"cooldown":4,"enabled":true}},
        "inv":[{"typeid":"bat","damaged":2000}],"no_extra_death_drops":true
    }]);
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]],
        "items":[5,0,[{"typeid":"bat","damaged":1000}]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let mut starts = vec![];
    for (flag, slot) in [
        ("--import-bn", "actor.json"),
        ("--import-bn-world", "world.json"),
    ] {
        let start = crt.replay(&[flag, file, "--replay", "", "--save", slot]);
        assert_eq!(start["training"]["focus"], 73);
        assert_eq!(start["training"]["practice"]["electronics"], 232);
        assert_eq!(start["injuries"]["parts"]["leg_l"]["wound_seconds"], 543);
        assert_eq!(start["injuries"]["parts"]["arm_l"]["bleed_seconds"], 123);
        assert_eq!(start["tactics"]["conditions"]["downed"], 200);
        let items = start["item_instances"].as_array().unwrap();
        assert!(items.iter().any(|it| it["armor"]["damage"] == 2));
        assert!(items.iter().any(|it| it["weapon_condition"]["damage"] == 3));
        if flag == "--import-bn-world" {
            let mon = &start["monsters"][0];
            assert_eq!(mon["base_speed"], 73);
            assert_eq!(mon["disabled_attacks"], json!(["grab"]));
            assert_eq!(mon["combat_status"]["stun_moves"], 700);
            assert_eq!(mon["special_cooldowns"]["bite"], 400);
            assert_eq!(mon["bleed_seconds"], 303);
            assert!(!items.iter().any(|it| it["weapon_condition"]["damage"] == 2));
            assert!(items.iter().any(
                |it| it["weapon_condition"]["damage"] == 1 && it["position"] == json!([53, 60])
            ));
        }
        starts.push((slot, start));
    }
    fs::remove_dir_all(dir).unwrap();
    for (slot, start) in starts {
        let next = crt.replay(&["--load", slot, "--replay", ".", "--save", "after.json"]);
        let seconds = next["elapsed_moves"].as_u64().unwrap() / 100;
        assert!(seconds > 0);
        if slot == "world.json" {
            let mon = &next["monsters"][0];
            let moves = next["elapsed_moves"].as_u64().unwrap();
            assert_eq!(mon["combat_status"]["stun_moves"], 700 - moves);
            assert_eq!(mon["special_cooldowns"]["bite"], 400 - moves);
            assert_eq!(mon["bleed_seconds"], 303 - seconds);
        }
        assert_eq!(
            next["injuries"]["parts"]["leg_l"]["wound_seconds"],
            543 + seconds
        );
        assert_eq!(
            next["injuries"]["parts"]["arm_l"]["bleed_seconds"],
            123 - seconds
        );
        assert_eq!(next, crt.replay(&["--load", "after.json", "--replay", ""]));
        assert_eq!(
            start,
            crt.replay(&["--load", "after.json", "--replay", "r"])
        );
    }
}

/// Two accepted jobs and one unaccepted offer share a single resident.
/// A paused choice, its physical hand-in and a restart must work in separate
/// processes after the original BN directory has been removed.
#[test]
fn bn_mission_selection_and_payment_survive_source_deletion() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("jobs");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "jobs/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    let player = &mut source["player"];
    player["id"] = json!(1);
    player["active_missions"] = json!([7, 8]);
    player["active_mission"] = json!(7);
    player["completed_missions"] = json!([10]);
    let master = json!({"active_missions":[
        {"uid":7,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":92062},
        {"uid":8,"type_id":"MISSION_GET_DEPUTY_BADGE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0},
        {"uid":9,"type_id":"MISSION_LEARN_ABOUT_CATTAIL_JELLY","npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0},
        {"uid":10,"type_id":"MISSION_GET_BLACK_BOX","npc_id":2,"player_id":1,"status":"success","deadline":0}
    ]});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-21,60,1],"name":"Neighbor","my_fac":"no_faction","myclass":"NC_SCAVENGER",
            "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
            "missions":[9],"missions_assigned":[7,8],"mission_selected":8},"inv":[],
            "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    for (file, data) in [
        ("source.sav", source),
        ("master.gsav", master),
        ("o.-1.0", region),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{data}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]],
        "items":[4,1,[{"typeid":"badge_deputy"}]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let preview = crt.replay(&["--import-bn-world", path, "--character-info"]);
    let selected = crt.replay(&[
        "--import-bn-world",
        path,
        "--replay",
        "\"mn",
        "--save",
        SAVE,
    ]);
    assert_eq!(selected["bn_import"]["missions"], preview["missions"]);
    assert_eq!(selected["community"]["quest"]["native_uid"], 8);
    assert_eq!(
        selected["community"]["mission"]["id"],
        "MISSION_GET_DEPUTY_BADGE"
    );
    assert_eq!(
        selected["community"]["mission"]["offer"],
        selected["community"]["conversation"]["offer"]
    );
    assert_eq!(selected["community"]["quest_count"], 3);
    assert_eq!(selected["elapsed_moves"], 0);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(selected, crt.replay(&["--load", SAVE, "--replay", ""]));
    let done = crt.replay(&["--load", SAVE, "--replay", "c.", "--save", "paid.json"]);
    assert_eq!(done["npcs"][0]["credit"], 150000);
    assert_eq!(done["npcs"][0]["quest"]["status"], "active");
    assert_eq!(done["npcs"][0]["other_quests"][0]["status"], "completed");
    assert_eq!(done["npcs"][0]["other_quests"][1]["status"], "offered");
    assert!(!done["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "badge_deputy"));
    crt.reject(&[
        "--load",
        "paid.json",
        "--replay",
        "\"nc.",
        "--save",
        "paid.json",
    ]);
    assert_eq!(done, crt.replay(&["--load", "paid.json", "--replay", ""]));
    let accepted = crt.replay(&[
        "--load",
        "paid.json",
        "--replay",
        "\"nna.",
        "--save",
        "accepted.json",
    ]);
    assert_eq!(accepted["community_report"]["received"], 1);
    assert_eq!(accepted["npcs"][0]["other_quests"][1]["status"], "active");
    assert_eq!(
        accepted,
        crt.replay(&["--load", "accepted.json", "--replay", ""])
    );
    assert_eq!(
        selected,
        crt.replay(&["--load", "accepted.json", "--replay", "r\"n"])
    );
}

/// A disconnected charger cannot borrow power from the next OMT. Remove
/// the BN files before confirming the wire, charging a cell, disconnecting
/// again and checking that reconnecting without supplies leaves no changes.
#[test]
fn bn_power_wiring_and_bank_charge_survive_source_deletion() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("power");
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let source = json!({"turn":43200,"player":{
        "name":"Lin","abs_pos":[24,24,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"worn":[{"typeid":"backpack"}],"inv":[
        {"typeid":"light_battery_cell","contents":{"items":[{"typeid":"battery","charges":7}]}},
        {"typeid":"voltmeter"},{"typeid":"cable","charges":4},
        {"typeid":"soldering_ethanol","charges":60}]}});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "electric_grid_connections":[[[1,1,0]],[[0,1,0]]]});
    for (file, data) in [("source.sav", source), ("o.0.0", region)] {
        fs::write(dir.join(file), format!("# version 30\n{data}")).unwrap();
    }
    let local = json!([{"coordinates":[2,2,0],"version":30,"terrain":[["t_floor",144]],
        "furniture":[[1,0,"f_recharge_station"]]}]);
    let west = json!([{"coordinates":[1,2,0],"version":30,"terrain":[["t_floor",144]],
        "furniture":[[11,1,"f_battery"]],
        "active_furniture":[[11,1],["battery",{"stored":734,"max_stored":10000}]]}]);
    for (file, data) in [("1.1.0.map", local), ("0.1.0.map", west)] {
        fs::write(dir.join("maps/0.0.0").join(file), data.to_string()).unwrap();
    }
    let menu = crt.replay(&[
        "--import-bn-world",
        "power/source.sav",
        "--replay",
        "|w*4",
        "--save",
        SAVE,
    ]);
    assert_eq!(menu["elapsed_moves"], 0);
    assert_eq!(menu["grid"]["stored_kj"], 0);
    assert_eq!(menu["homestead"]["network"]["node"], json!([1, 1, 0]));
    assert_eq!(
        menu["homestead"]["wire"],
        json!({"from":[1,1,0],"to":[0,1,0],
        "meter":true,"connected":false,"units":2})
    );
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(menu, crt.replay(&["--load", SAVE, "--replay", ""]));
    let connected = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "connected.json"]);
    assert_eq!(
        connected["network"]["links"],
        json!([[[0, 1, 0], [1, 1, 0]]])
    );
    assert_eq!(connected["grid"]["stored_kj"], 734);
    assert_eq!(connected["grid"]["capacity_kj"], 10000);
    let id = connected["item_instances"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "light_battery_cell")
        .unwrap()["instance"]
        .as_u64()
        .unwrap();
    let charged = crt.replay(&[
        "--load",
        "connected.json",
        "--replay",
        &format!(";{id}c27."),
        "--save",
        "charged.json",
    ]);
    assert_eq!(charged["grid"]["stored_kj"], 707);
    let split = crt.replay(&[
        "--load",
        "charged.json",
        "--replay",
        "|w*4.",
        "--save",
        "split.json",
    ]);
    assert_eq!(split["grid"]["stored_kj"], 0);
    assert_eq!(split["network"]["links"], json!([]));
    crt.reject(&[
        "--load",
        "split.json",
        "--replay",
        "|w*4.",
        "--save",
        "split.json",
    ]);
    assert_eq!(split, crt.replay(&["--load", "split.json", "--replay", ""]));
    assert_eq!(
        menu,
        crt.replay(&["--load", "split.json", "--replay", "r|w*4"])
    );
}

/// Ride an imported bicycle over BN's two-barrel trap. Once the source
/// directory is gone, the same tire, cargo and loaded barrel must remain.
#[test]
fn imported_bicycle_puncture_and_remaining_barrel_survive_reload() {
    let crt = Sandbox::new("");
    let root = crt.dir.join("wheel");
    fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let player = json!({"turn":123,"player":{"id":1,"name":"Kai","abs_pos":[-7,-7,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000}});
    fs::write(root.join("test.sav"), format!("# version 30\n{player}")).unwrap();
    let mount = |id: &str, item: &str, dx: i16| json!({"id":id,"base":{"typeid":item},"mount_dx":dx,"mount_dy":0});
    let mut basket = mount("basketsm_bike_rear", "bike_basket", -1);
    basket["items"] = json!([{"typeid":"rock","charges":1}]);
    let map = json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_pavement",144]],
        "traps":[[7,6,"tr_shotgun_2"]],
        "vehicles":[{"type":"bicycle","posx":5,"posy":6,"faceDir":0,"parts":[
           mount("xlframe_vertical_2","xlframe",0),mount("saddle_pedal","saddle",0),
           mount("foot_pedals","foot_crank",0),mount("wheel_bicycle","wheel_bicycle",1),
           mount("wheel_bicycle_rear","wheel_bicycle",-1), basket
        ]}]
    }]);
    fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let after = crt.replay(&[
        "--import-bn-world",
        "wheel/test.sav",
        "--seed",
        "8",
        "--replay",
        "$b$ew.",
        "--save",
        SAVE,
    ]);
    assert_eq!(after["elapsed_moves"], 300);
    assert_eq!(after["wheel_hit"]["before"], 40);
    assert_eq!(after["wheel_hit"]["after"], 0);
    assert_eq!(after["wheel_speed_limit"], 0);
    assert_eq!(after["vehicles"][0]["engine_on"], false);
    assert_eq!(after["vehicles"][0]["cargo"], json!([1]));
    assert_eq!(after["traps"]["visible"][0]["id"], "tr_shotgun_2_1");
    fs::remove_dir_all(root).unwrap();
    assert_eq!(after, crt.replay(&["--load", SAVE, "--replay", ""]));
    let left = crt.replay(&["--load", SAVE, "--replay", "$b"]);
    assert!(left["boarded_vehicle"].is_null());
    assert!(left["wheel_hit"].is_null());
    assert_eq!(left["vehicles"][0]["cargo"], after["vehicles"][0]["cargo"]);
}

/// Open an imported sealed drink only after the original survivor file is
/// gone. Restart must recover the sealed jar and the original spoiled food.
#[test]
fn bn_inventory_seals_and_rot_survive_source_deletion() {
    let crt = Sandbox::new("");
    let file = "provisions.sav";
    let mut raw: Value =
        serde_json::from_str(write_survivor(&crt, file).split_once('\n').unwrap().1).unwrap();
    raw["player"]["worn"] = json!([{"typeid":"backpack"}]);
    raw["player"]["inv"] = json!([
        {"typeid":"apple","rot":579600},
        {"typeid":"jar_glass_sealed","contents":{"items":[{"typeid":"milk","charges":2,"rot":25200}]}},
        {"typeid":"aspirin","charges":7}
    ]);
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let start = crt.replay(&["--import-bn", file, "--replay", "", "--save", SAVE]);
    let find = |name: &str| {
        start["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == name && it["position"].is_null())
            .unwrap()
    };
    let fruit = find("apple");
    let jar = find("jar_glass_sealed");
    assert_eq!(fruit["food"]["freshness"], "rotten");
    // A rotten meal is possible after a question.
    assert_eq!(fruit["food"]["consume_moves"], 250);
    assert_eq!(find("aspirin")["pack_charges"], 7);
    assert_eq!(jar["food"]["preserved"], true);
    assert_eq!(jar["food"]["age_seconds"], 25200);
    assert_eq!(jar["food"]["temperature"]["rot_per_hour"], 0);
    assert!(jar["food"]["remaining_seconds"].is_null());
    let id = jar["instance"].as_u64().unwrap();
    fs::remove_file(crt.dir.join(file)).unwrap();
    let opened = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &format!(";{id}!."),
        "--save",
        "opened.json",
    ]);
    let after = instance(&opened, id);
    assert_eq!(after["id"], "jar_glass");
    assert_eq!(after["contents"]["charges"], 1);
    assert_eq!(after["contents"]["instance"], jar["contents"]["instance"]);
    let rate = after["food"]["temperature"]["rot_per_hour"]
        .as_u64()
        .unwrap();
    assert_eq!(
        after["food"]["age_seconds"],
        25200 + opened["elapsed_moves"].as_u64().unwrap() * rate / 360000
    );
    assert_eq!(
        opened,
        crt.replay(&["--load", "opened.json", "--replay", ""])
    );
    assert_eq!(
        start,
        crt.replay(&["--load", "opened.json", "--replay", "r"])
    );
    // BN keeps poison and signed rot separately, even inside a sealed jar.
    raw["player"]["inv"][1]["contents"]["items"][0]["poison"] = json!(9);
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let tainted = crt.replay(&["--import-bn", file, "--replay", ""]);
    assert_eq!(
        tainted["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == "jar_glass_sealed" && it["position"].is_null())
            .unwrap()["contents"]["poison"],
        9
    );
    raw["player"]["inv"][1]["contents"]["items"][0]["rot"] = json!(-1);
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let fresh = crt.replay(&["--import-bn", file, "--replay", "", "--save", "fresh.json"]);
    let milk = instance(&fresh, id);
    assert_eq!(milk["food"]["age_seconds"], 0);
    assert_eq!(milk["food"]["preserved"], true);
    assert_eq!(milk["contents"]["poison"], 9);
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(fresh, crt.replay(&["--load", "fresh.json", "--replay", ""]));

    // A value below BN's signed range must still leave the old slot intact.
    raw["player"]["inv"][1]["contents"]["items"][0]["rot"] = json!(i64::from(i32::MIN) - 1);
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    crt.reject(&["--import-bn", file, "--replay", "", "--save", SAVE]);
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A level-zero Mage gains the reserve without a free refill. Cross the
/// process boundary before abandoning and verify both caps after reloading.
#[cfg(feature = "lua")]
#[test]
fn rpg_mage_uses_the_same_mana_rules_across_processes() {
    let crt = Sandbox::pinned("");
    let id = "rpg_system";
    let chosen = crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--magical-nights",
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.2.",
        "--save",
        SAVE,
    ]);
    assert_eq!(chosen["lua_rpg"]["class"], "RPG_MAGE");
    let magic = &chosen["powers"]["magic"];
    assert_eq!(magic["max_mana"], 2000);
    assert_eq!(magic["mana"], 1000);
    let abandoned = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "0u1.1.3.",
        "--save",
        "former.json",
    ]);
    assert!(abandoned["lua_rpg"]["class"].is_null());
    let magic = &abandoned["powers"]["magic"];
    assert_eq!(magic["max_mana"], 600);
    assert_eq!(magic["mana"], 600);
    let restored = crt.replay(&["--load", "former.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(&restored["powers"]["magic"], magic);
    assert_eq!(restored["lua_rpg"], abandoned["lua_rpg"]);
}

/// Save with the trait list open, select a row in another process and
/// reset it through a two-digit choice. Restore requires the same mod grant.
#[cfg(feature = "lua")]
#[test]
fn rpg_trait_selection_is_stable_across_restarts() {
    let crt = Sandbox::pinned("");
    let id = "rpg_system";
    let initial = crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "0u1.2.",
        "--save",
        SAVE,
    ]);
    let menu = &initial["powers_menu"];
    assert_eq!(menu["title"], "=== Select Trait (0/1) ===");
    assert_eq!(menu["options"].as_array().unwrap().len(), 29);
    assert!(menu["options"][7]
        .as_str()
        .unwrap()
        .contains("Efficient Metabolism"));
    let restored = crt.replay(&["--load", SAVE, "--lua-mods", id, "--replay", ""]);
    assert_eq!(restored["powers_menu"], *menu);
    let chosen = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "8.",
        "--save",
        "trait.json",
    ]);
    assert_eq!(
        chosen["lua_rpg"]["traits"][0]["id"],
        "RPG_TRAIT_EFFICIENT_METABOLISM"
    );
    let reopened = crt.replay(&[
        "--load",
        "trait.json",
        "--lua-mods",
        id,
        "--replay",
        "0u1.2.",
    ]);
    assert!(reopened["powers_menu"]["options"][7]
        .as_str()
        .unwrap()
        .contains("(Owned)"));
    let reset = crt.replay(&[
        "--load",
        "trait.json",
        "--lua-mods",
        id,
        "--replay",
        "0u1.2.28.",
        "--save",
        "reset.json",
    ]);
    assert_eq!(reset["lua_rpg"]["traits"], json!([]));
    assert_eq!(reset["lua_rpg"]["slots"], 1);
    assert_eq!(
        reset["lua_rpg"]["damaged_soul_until"].as_u64().unwrap(),
        chosen["elapsed_moves"].as_u64().unwrap() + 25_920_000
    );
    let restored = crt.replay(&["--load", "reset.json", "--lua-mods", id, "--replay", ""]);
    assert_eq!(restored["lua_rpg"], reset["lua_rpg"]);
    crt.reject(&["--load", "reset.json", "--replay", ""]);
}

/// A v0.46 BN neighborhood predates map traps. Do not publish a count
/// for a field the original import did not read, even after resaving.
#[test]
fn imported_neighborhood_before_traps_omits_the_count() {
    let crt = Sandbox::new("");
    fs::write(
        crt.dir.join(SAVE),
        include_bytes!("fixtures/import-046.json"),
    )
    .unwrap();
    let original = crt.replay(&["--load", SAVE, "--replay", "", "--save", "upgraded.json"]);
    let world = &original["bn_import"]["world"];
    assert_eq!(world["submaps"], 1);
    assert!(world.get("traps").is_none());
    assert_eq!(
        original,
        crt.replay(&["--load", "upgraded.json", "--replay", ""])
    );
    let restart = crt.replay(&["--load", "upgraded.json", "--replay", "r"]);
    assert_eq!(restart["bn_import"], original["bn_import"]);
}

/// Save on the checked row and change the scaling after a process restart.
/// The new value must be present in both the restored RPG state and menu.
#[cfg(feature = "lua")]
#[test]
fn rpg_scaling_survives_a_saved_nested_menu() {
    let crt = Sandbox::pinned("");
    let id = "rpg_system";
    let open = crt.replay(&[
        "--campaign",
        "--include-obsolete",
        "--lua-mods",
        id,
        "--replay",
        "0u1.3.2.",
        "--save",
        SAVE,
    ]);
    assert_eq!(open["powers_menu"]["title"], "=== Adjust Level Scaling ===");
    assert_eq!(open["powers_menu"]["options"][2], "✓ 100% (Full power)");
    assert_eq!(open["lua_rpg"]["level_scaling"], 100);
    assert_eq!(open["elapsed_moves"], 0);
    let half = crt.replay(&[
        "--load",
        SAVE,
        "--lua-mods",
        id,
        "--replay",
        "2.0u1.3.2.",
        "--save",
        "half.json",
    ]);
    assert_eq!(half["lua_rpg"]["level_scaling"], 50);
    assert_eq!(half["elapsed_moves"], 100);
    assert_eq!(half["powers_menu"]["options"][1], "✓ 50% (Half power)");
    let resumed = crt.replay(&["--load", "half.json", "--lua-mods", id, "--replay", ""]);
    for field in ["lua_rpg", "powers_menu", "elapsed_moves"] {
        assert_eq!(resumed[field], half[field], "{field}");
    }
    let off = crt.replay(&[
        "--load",
        "half.json",
        "--lua-mods",
        id,
        "--replay",
        "1.",
        "--save",
        "off.json",
    ]);
    assert_eq!(off["lua_rpg"]["level_scaling"], 0);
    assert_eq!(off["elapsed_moves"], 200);
    crt.reject(&["--load", "off.json", "--replay", ""]);
    let resumed = crt.replay(&[
        "--load",
        "off.json",
        "--lua-mods",
        id,
        "--replay",
        "0u1.3.2.",
    ]);
    assert_eq!(
        resumed["powers_menu"]["options"][0],
        "✓ 0% (Disable scaling)"
    );
    assert_eq!(resumed["lua_rpg"], off["lua_rpg"]);
}

/// Import the same blinded actor with and without a BN world. Check both
/// live clocks after a paid escape and restart without the original files.
#[test]
fn imported_effects_resume_and_restart_after_removing_the_world() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("effects");
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let file = "effects/test.sav";
    let raw = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "effects":{
            "webbed":{"12":{"eff_type":"webbed","bp":"num_bp","intensity":1,"duration":1}},
            "blind":{"12":{"eff_type":"blind","bp":"num_bp","intensity":1,"duration":2}},
            "invisibility":{"12":{"eff_type":"invisibility","bp":"num_bp","intensity":1,"duration":4}}
        }
    },"active_monsters":[{
        "typeid":"mon_zombie","pos_abs":[4,2,0],"hp":41,
        "effects":{
            "stunned":{"12":{"eff_type":"stunned","bp":"num_bp","intensity":1,"duration":20}},
            "blind":{"12":{"eff_type":"blind","bp":12,"intensity":1,"duration":5}},
            "webbed":{"12":{"eff_type":"webbed","bp":12,"intensity":3,"duration":1}}
        }
    }]});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"coordinates":[0,0,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let mut runs = vec![];
    for (flag, slot) in [
        ("--import-bn", "player.json"),
        ("--import-bn-world", "world.json"),
    ] {
        let start = crt.replay(&[flag, file, "--seed", "9", "--replay", "", "--save", slot]);
        assert_eq!(start["tactics"]["webbed"], 1);
        assert_eq!(start["tactics"]["blind_moves"], 200);
        assert_eq!(start["tactics"]["invisible_moves"], 400);
        if flag == "--import-bn-world" {
            let m = &start["monsters"][0];
            assert_eq!(m["visible"], false);
            assert!(m.get("blind_moves").is_none() && m.get("webbed").is_none());
        }
        let direct = crt.replay(&[flag, file, "--seed", "9", "--replay", ".."]);
        runs.push((slot, start, direct));
    }
    fs::remove_dir_all(dir).unwrap();
    for (slot, start, direct) in runs {
        let after = crt.replay(&["--load", slot, "--replay", ".", "--save", "after.json"]);
        assert!(after["tactics"].get("webbed").is_none());
        let elapsed = after["elapsed_moves"].as_u64().unwrap();
        assert!(elapsed > 0 && elapsed < 200);
        assert_eq!(after["tactics"]["blind_moves"], 200 - elapsed);
        assert_eq!(after["tactics"]["invisible_moves"], 400 - elapsed);
        assert_eq!(after, crt.replay(&["--load", "after.json", "--replay", ""]));
        assert_eq!(
            start,
            crt.replay(&["--load", "after.json", "--replay", "r"])
        );
        let next = crt.replay(&["--load", "after.json", "--replay", "."]);
        assert_eq!(next, direct);
        assert!(next["tactics"].get("blind_moves").is_none());
        if slot == "world.json" {
            assert!(
                next["senses"]["known_tiles"].as_u64().unwrap()
                    > start["senses"]["known_tiles"].as_u64().unwrap()
            );
            let moves = next["elapsed_moves"].as_u64().unwrap();
            let monster = &next["monsters"][0];
            assert_eq!(monster["visible"], true);
            assert_eq!(monster["blind_moves"], 500 - moves);
            assert_eq!(monster["webbed"], 3);
        }
    }
}

/// Import an entangled follower and an immune guard. Remove the BN world
/// after a failed roll, then compare the next two turns with a single replay.
#[test]
fn resident_webs_resume_after_a_failed_move_without_the_native_world() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("webs");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "webs/source.sav";
    write_survivor(&crt, path);
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[
        {"id":2,"abs_pos":[-23,60,1],"name":"Neighbor","my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":3,"str_max":8,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "body":{"torso":{"hp_cur":83,"hp_max":87}},
        "effects":{"webbed":{"12":{"bp":12,"eff_type":"webbed","duration":1,"intensity":3}}}},
        {"id":3,"abs_pos":[-22,62,1],"name":"Walker","my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":8,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "body":{"torso":{"hp_cur":83,"hp_max":87}},"mutations":{"WEB_WALKER":{}}}
    ]});
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]],
        "fields":[2,2,["fd_web",3,0]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let write_region =
        |data: &Value| fs::write(dir.join("o.-1.0"), format!("# version 30\n{data}")).unwrap();
    write_region(&region);
    let args = ["--seed", "2", "--import-bn-world", path, "--replay"];
    let direct = crt.replay(&[&args[..], &["...."]].concat());
    let failed = crt.replay(&[&args[..], &["..", "--save", SAVE]].concat());
    let npc = &failed["npcs"][0];
    assert_eq!(npc["position"], json!({"x":49,"y":60}));
    assert_eq!(npc["webbed"], 3);
    assert_eq!(npc["moves"], 40);
    assert_eq!(failed["npcs"][1]["web_walker"], true);
    assert!(failed["npcs"][1].get("webbed").is_none());
    let slot: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    let fields = &slot["game"]["state"]["world"]["environment"]["here"];
    assert_eq!(fields["7490"]["fd_web"]["intensity"], 3);
    region["npcs"][0]["effects"]["webbed"]["12"]["intensity"] = json!(4);
    write_region(&region);
    crt.reject(&[&args[..], &[""]].concat());
    fs::remove_dir_all(&dir).unwrap();
    let free = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(free["npcs"][0]["position"], npc["position"]);
    assert!(free["npcs"][0].get("webbed").is_none());
    assert_eq!(free["npcs"][0]["moves"], 10);
    let stepped = crt.replay(&["--load", SAVE, "--replay", ".", "--save", SAVE]);
    assert_eq!(stepped["npcs"][0]["position"]["x"], 50);
    assert_eq!(stepped, direct);
    assert_eq!(stepped, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Save while selecting a fitted part on an imported, loaded weapon. Resume
/// without the BN file and put the exact same part back using its physical ID.
#[test]
fn gun_mod_selection_and_loaded_magazine_resume_without_source() {
    let crt = Sandbox::new("");
    let file = "gun.sav";
    let source = write_survivor(&crt, file);
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    data["player"]["weapon"] = json!({"typeid":"glock_19","contents":{"items":[
        {"typeid":"glockmag","contents":{"items":[{"typeid":"9mm","charges":7}]}},
        {"typeid":"red_dot_sight"}]}});
    data["player"]["inv"] = json!([{"typeid":"suppressor"}]);
    fs::write(crt.dir.join(file), format!("# version 30\n{data}")).unwrap();
    let start = crt.replay(&["--import-bn", file, "--save", SAVE, "--replay", ""]);
    let id = |name: &str| {
        start["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == name)
            .unwrap()["instance"]
            .as_u64()
            .unwrap()
    };
    let weapon = id("glock_19");
    let suppressor = id("suppressor");
    let gun = &start["equipment"]["ranged"];
    assert_eq!(gun["rounds"], 7);
    assert_eq!(gun["sight_dispersion"], 26);
    assert_eq!(gun["shot"]["recoil"], 333);
    assert_eq!(gun["gun_mods"][0]["item"], "red_dot_sight");
    fs::remove_file(crt.dir.join(file)).unwrap();
    let keys = format!(";{suppressor}g;{weapon}g{suppressor}");
    let fitted = crt.replay(&["--load", SAVE, "--save", SAVE, "--replay", &keys]);
    let updated = &fitted["equipment"]["ranged"];
    assert_eq!(updated["gun_mods"][1]["instance"], suppressor);
    assert_eq!(updated["shot"]["recoil"], 250);
    assert_eq!(updated["magazine_instance"], gun["magazine_instance"]);
    assert_eq!(updated["rounds"], 7);
    let removed = crt.replay(&["--load", SAVE, "--save", SAVE, "--replay", "g"]);
    assert_eq!(removed["equipment"]["ranged"], *gun);
    assert_eq!(instance(&removed, suppressor)["id"], "suppressor");
    assert_eq!(removed["elapsed_moves"], start["elapsed_moves"]);
    assert_eq!(removed, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Stop on the upper floor with a selected dose. Removing the BN source
/// must not change the next cure, reverse the wrong wound or refill a pack.
#[test]
fn disease_and_selected_treatments_survive_native_floor_travel() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("clinic");
    let path = "clinic/test.sav";
    let raw = json!({"turn":43202, "player":{
        "name":"Patient","abs_pos":[2,2,-1],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"healthy":14,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"antiparasitic","charges":2},{"typeid":"strong_antibiotic","charges":2}],
        "effects":{
            "bite":{"4":{"eff_type":"bite","bp":"arm_l","duration":57,"intensity":1}},
            "foodpoison":{"12":{"eff_type":"foodpoison","bp":"num_bp","duration":25,"intensity":1}},
            "tapeworm":{"12":{"eff_type":"tapeworm","bp":"num_bp","duration":1,"intensity":1}},
            "weak_antibiotic":{"12":{"eff_type":"weak_antibiotic","bp":12,"duration":100,"intensity":1}},
            "antibiotic":{"12":{"eff_type":"antibiotic","bp":12,"duration":7,"intensity":1}},
            "strong_antibiotic":{"12":{"eff_type":"strong_antibiotic","bp":12,"duration":2,"intensity":1}},
            "recover":{"12":{"eff_type":"recover","bp":"num_bp","duration":1000,"intensity":1}}
        }
    }});
    for (z, stair) in [(-1, "t_stairs_up"), (0, "t_stairs_down")] {
        let maps = dir.join(format!("maps/0.0.{z}"));
        fs::create_dir_all(&maps).unwrap();
        let map = json!([{"version":30,"coordinates":[0,0,z],"terrain":[["t_floor",26],stair,["t_floor",117]]}]);
        fs::write(maps.join(format!("0.0.{z}.map")), map.to_string()).unwrap();
    }
    fs::write(crt.dir.join(path), format!("# version 30\n{raw}")).unwrap();
    let mut sessions = Vec::new();
    for (mode, slot, up, down) in [
        ("--import-bn", "patient.json", "", "."),
        ("--import-bn-world", "clinic.json", "]", "["),
    ] {
        let run = |keys: &str, dst: &str| {
            crt.replay(&[mode, path, "--seed", "42", "--replay", keys, "--save", dst])
        };
        let original = run("", "init.json");
        let dose = |name: &str| {
            original["item_instances"]
                .as_array()
                .unwrap()
                .iter()
                .find(|it| it["id"] == name && it["position"].is_null())
                .unwrap()["instance"]
                .as_u64()
                .unwrap()
        };
        let pills = dose("antiparasitic");
        let strong = dose("strong_antibiotic");
        let first = format!("{up};{pills}");
        let second = format!("!;{strong}!{down}");
        let start = run(&first, slot);
        let direct = run(&format!("{first}{second}"), "expected.json");
        let expected = fs::read(crt.dir.join("expected.json")).unwrap();
        assert_eq!(start["needs"]["health"], 14);
        assert_eq!(start["needs"]["parasites"], true);
        assert_eq!(start["needs"]["speed_penalty"], 20);
        let pill = &instance(&start, pills)["food"];
        assert_eq!(pill["medicine"], "antiparasitic");
        assert_eq!(pill["portions"], 2);
        assert_eq!(pill["after_dose"]["parasites"], false);
        assert_eq!(pill["after_dose"]["health"], 9);
        if mode == "--import-bn-world" {
            assert_eq!(start["region"]["z"], 0);
            assert_eq!(start["needs"]["disease"]["strong_antibiotic_seconds"], 1);
            assert_eq!(start["injuries"]["parts"]["arm_l"]["wound_seconds"], 56);
            assert_eq!(direct["region"]["z"], -1);
        }
        sessions.push((
            slot,
            second,
            original,
            start,
            direct,
            expected,
            [pills, strong],
        ));
    }
    fs::remove_dir_all(dir).unwrap();
    for (slot, second, original, start, direct, expected, doses) in sessions {
        assert_eq!(start, crt.replay(&["--load", slot, "--replay", ""]));
        let after = crt.replay(&["--load", slot, "--replay", &second, "--save", "after.json"]);
        assert_eq!(after, direct);
        assert_eq!(fs::read(crt.dir.join("after.json")).unwrap(), expected);
        let elapsed = after["elapsed_moves"].as_u64().unwrap() / 100;
        assert_eq!(after["needs"]["health"], 4);
        assert_eq!(after["needs"]["parasites"], false);
        assert_eq!(after["needs"]["sickness_seconds"], 25 - elapsed);
        let d = &after["needs"]["disease"];
        assert_eq!(d["weak_antibiotic_seconds"], 100 - elapsed);
        assert_eq!(d["antibiotic_seconds"], 7u64.saturating_sub(elapsed));
        assert_eq!(d["recover_seconds"], 1000 - elapsed);
        assert!(d["strong_antibiotic_seconds"].as_u64().unwrap() > 43190);
        assert!(
            after["injuries"]["parts"]["arm_l"]["wound_seconds"]
                .as_u64()
                .unwrap()
                < 55
        );
        for id in doses {
            assert_eq!(instance(&after, id)["food"]["portions"], 1);
        }
        assert_eq!(
            original,
            crt.replay(&["--load", "after.json", "--replay", "r"])
        );
    }
}

/// Import Uyen's active supply job. Remove the source and finish it in a
/// new process, then accept the freshly unlocked local slot exactly once.
#[test]
fn mission_events_resume_native_followups_without_the_source() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("events");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "events/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    let player = &mut source["player"];
    player["id"] = json!(1);
    player["active_missions"] = json!([7]);
    player["values"] = json!({"npctalk_var_counter_refugee_center_refugee_happiness":"5"});
    player["inv"] = json!([{"typeid":"bandages","charges":30}]);
    let master = json!({"active_missions":[{"uid":7,"type_id":"MISSION_REFUGEE_Uyen_2",
        "npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"follow_up":"MISSION_REFUGEE_Uyen_3"}]});
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-21,60,1],"name":"Uyen","my_fac":"no_faction","myclass":"NC_SCAVENGER",
            "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
            "inv":[],"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    for (file, data) in [
        ("source.sav", source),
        ("master.gsav", master),
        ("o.-1.0", region),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{data}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let original = crt.replay(&["--import-bn-world", path, "--replay", "\"c", "--save", SAVE]);
    fs::remove_dir_all(dir).unwrap();
    let next = crt.replay(&["--load", SAVE, "--replay", ".\"n", "--save", "offered.json"]);
    assert_eq!(
        next["bn_import"]["missions"],
        original["bn_import"]["missions"]
    );
    assert_eq!(
        next["mission_variables"]["player"]["npctalk_var_counter_refugee_center_refugee_happiness"],
        "6"
    );
    assert_eq!(next["npcs"][0]["quest"]["native_uid"], 7);
    assert_eq!(next["community"]["quest"]["id"], "MISSION_REFUGEE_Uyen_3");
    assert_eq!(next["community"]["quest_count"], 2);
    assert_eq!(next["community"]["quest"]["status"], "offered");
    let active = crt.replay(&[
        "--load",
        "offered.json",
        "--replay",
        "a.",
        "--save",
        "active.json",
    ]);
    assert_eq!(active["npcs"][0]["other_quests"][0]["status"], "active");
    assert!(active["community_report"]["message"]
        .as_str()
        .unwrap()
        .starts_with("Thanks"));
    crt.reject(&[
        "--load",
        "active.json",
        "--replay",
        "\"na.",
        "--save",
        "active.json",
    ]);
    assert_eq!(
        active,
        crt.replay(&["--load", "active.json", "--replay", ""])
    );
    assert_eq!(
        original,
        crt.replay(&["--load", "active.json", "--replay", "r\"c"])
    );
}

/// Save after the ridden horse consumes a web and the exit menu is open.
/// Remove the source world, then compare a resumed escape with uninterrupted play.
#[test]
fn animal_mount_resume_preserves_the_pending_exit_and_escape() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("riding");
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let file = "riding/test.sav";
    let raw = json!({"turn":43200,"player":{
        "name":"Scout","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
        "skills":{"survival":4}
    },"active_monsters":[{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":61,"friendly":-1}]});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"coordinates":[0,0,0],"version":30,"terrain":[["t_floor",144]],"fields":[4,2,["fd_web",3,0]]}]);
    fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let args = ["--import-bn-world", file, "--seed", "42", "--replay"];
    let held = crt.replay(&[&args[..], &["_6md_2", "--save", SAVE]].concat());
    assert_eq!(held["movement"]["mode"], "ride");
    let horse = &held["movement"]["mount"];
    assert_eq!(horse["id"], "mon_horse");
    assert_eq!(horse["speed"], 270);
    assert_eq!(horse["webbed"], 3);
    assert_eq!(horse["saddled"], false);
    assert_eq!(held["monsters"][0]["ridden"], true);
    assert!(held["tactics"].get("webbed").is_none());
    let direct = crt.replay(&[&args[..], &["_6md_2_@gd_2d", "--save", "direct.json"]].concat());
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), held);
    let resumed = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        "_@gd_2d",
        "--save",
        "resumed.json",
    ]);
    assert_eq!(resumed, direct);
    assert_eq!(resumed["monsters"][0]["ridden"], false);
    assert!(resumed["movement"].get("mount").is_none());
    assert!(resumed["monsters"][0].get("webbed").is_none());
    assert_eq!(
        fs::read(crt.dir.join("resumed.json")).unwrap(),
        fs::read(crt.dir.join("direct.json")).unwrap()
    );
}

/// Import a skilled survivor, save before the kit choice and finish in a
/// new process. Keep the actual cell charge, conversion ID and new magazine.
#[test]
fn advanced_gun_mod_kit_resumes_before_converting_the_carbine() {
    let crt = Sandbox::new("");
    let file = "carbine.sav";
    let source = write_survivor(&crt, file);
    let mut data: Value = serde_json::from_str(source.split_once('\n').unwrap().1).unwrap();
    let player = &mut data["player"];
    player["skills"] = json!({"rifle":{"level":6},"mechanics":{"level":3}});
    player["weapon"] = json!({"typeid":"handmade_carbine"});
    player["worn"] = json!([{"typeid":"backpack"}]);
    player["inv"] = json!([{"typeid":"retool_hc_223"},{"typeid":"large_repairkit"},
        {"typeid":"medium_battery_cell","contents":{"items":[{"typeid":"battery","charges":100}]}},
        {"typeid":"stanag30","contents":{"items":[{"typeid":"556","charges":7}]}}]);
    fs::write(crt.dir.join(file), format!("# version 30\n{data}")).unwrap();
    let start = crt.replay(&[
        "--import-bn",
        file,
        "--replay",
        ";/retool_hc_223.",
        "--save",
        SAVE,
    ]);
    let get = |name: &str| {
        start["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == name && it["position"].is_null())
            .unwrap()
    };
    let mod_id = &get("retool_hc_223")["instance"];
    let cell = get("medium_battery_cell")["instance"].as_u64().unwrap();
    let mag = &get("stanag30")["instance"];
    let odds = &get("retool_hc_223")["installation"]["gunsmith"];
    assert_eq!(odds["success"], 100);
    assert_eq!(odds["source"], cell);
    fs::remove_file(crt.dir.join(file)).unwrap();
    let end = crt.replay(&["--load", SAVE, "--replay", "n:", "--save", SAVE]);
    let gun = &end["equipment"]["ranged"];
    assert_eq!(gun["gun_mods"][0]["instance"], *mod_id);
    assert_eq!(gun["magazine_instance"], *mag);
    assert_eq!(gun["rounds"], 7);
    assert_eq!(instance(&end, cell)["battery"]["charges"], 75);
    assert_eq!(end, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Restore the selected effect from a snapshot without the source. Wait
/// for the antidote to expire, then compare the initial state on restart.
#[test]
fn native_modifiers_survive_pending_selection_and_restart() {
    let crt = Sandbox::new("");
    let file = "resistance.sav";
    let mut raw: Value =
        serde_json::from_str(write_survivor(&crt, file).split_once('\n').unwrap().1).unwrap();
    for (id, seconds) in [("antitoxin", 1), ("badpoison", 6)] {
        raw["player"]["effects"][id]["12"] =
            json!({"bp":12,"eff_type":id,"duration":seconds,"intensity":1});
    }
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let start = crt.replay(&[
        "--import-bn",
        file,
        "--seed",
        "42",
        "--replay",
        "@e2",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["tactics_menu"]["page"], "effects");
    assert_eq!(start["tactics_menu"]["index"], 1);
    assert_eq!(start["tactics"]["native_modifiers"][1]["resisted"], true);
    assert_eq!(start["tactics"]["native_modifiers"][1]["strength"], -1);
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", ""]));
    let expired = crt.replay(&["--load", SAVE, "--replay", "@..@e", "--save", SAVE]);
    let row = &expired["tactics"]["native_modifiers"][0];
    assert_eq!(row["id"], "badpoison");
    assert_eq!(row["strength"], -3);
    assert_eq!(row["resisted"], false);
    assert_eq!(
        row["remaining_moves"].as_u64().unwrap() + expired["elapsed_moves"].as_u64().unwrap(),
        600
    );
    assert_eq!(expired, crt.replay(&["--load", SAVE, "--replay", ""]));
    assert_eq!(start, crt.replay(&["--load", SAVE, "--replay", "r@e2"]));
}

/// Save four live parasites just before the next bloodworm thirst tick.
/// Remove BN's file and compare the cure, meal and RNG state to direct play.
#[test]
fn parasites_resume_mixed_treatment_without_the_bn_source() {
    let crt = Sandbox::new("");
    let path = "parasites.sav";
    let mut raw = json!({"turn":43199,"player":{"name":"Sam","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"thirst":30,"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"antiparasitic","charges":2},{"typeid":"apple"}]}});
    let names = ["tapeworm", "bloodworms", "brainworms", "paincysts"];
    for id in names {
        raw["player"]["effects"][id]["12"] =
            json!({"eff_type":id,"bp":12,"duration":1,"intensity":1});
    }
    fs::write(crt.dir.join(path), format!("# version 30\n{raw}")).unwrap();
    let run = |keys: &str, dst: &str| {
        crt.replay(&[
            "--import-bn",
            path,
            "--seed",
            "42",
            "--replay",
            keys,
            "--save",
            dst,
        ])
    };
    let original = run("", "initial.json");
    let item = |name: &str| {
        original["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|it| it["id"] == name && it["position"].is_null())
            .unwrap()["instance"]
            .as_u64()
            .unwrap()
    };
    let (pills, apple) = (item("antiparasitic"), item("apple"));
    let first = format!(".;{pills}");
    let second = format!("!;{apple}!.");
    let start = run(&first, "pending.json");
    let direct = run(&format!("{first}{second}"), "expected.json");
    fs::remove_file(crt.dir.join(path)).unwrap();
    let pre = &start["needs"]["infestation"];
    assert!(names.iter().all(|id| pre[id] == true));
    assert!(pre.get("rolls").is_none());
    assert_eq!(start["needs"]["thirst"], 31);
    assert_eq!(
        instance(&start, pills)["food"]["after_dose"]["pain_range"],
        json!([16, 48])
    );
    assert_eq!(
        start,
        crt.replay(&["--load", "pending.json", "--replay", ""])
    );
    let after = crt.replay(&[
        "--load",
        "pending.json",
        "--replay",
        &second,
        "--save",
        "after.json",
    ]);
    assert_eq!(direct, after);
    assert_eq!(
        fs::read(crt.dir.join("expected.json")).unwrap(),
        fs::read(crt.dir.join("after.json")).unwrap()
    );
    assert!(names
        .iter()
        .all(|id| after["needs"]["infestation"][id] == false));
    assert_eq!(after["needs"]["parasites"], false);
    assert_eq!(after["needs"]["stomach_kcal"], 95);
    assert_eq!(instance(&after, pills)["food"]["portions"], 1);
    assert!((16..=48).contains(&after["injuries"]["pain"].as_u64().unwrap()));
}

/// Remove the native world while the dismounted horse is selected. Retrieve
/// its tack, equip it again and compare the final report and checkpoint bytes.
#[test]
fn animal_care_resume_preserves_the_horse_and_tack_without_the_bn_files() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("paddock");
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let file = "paddock/test.sav";
    let raw = json!({"turn":43200,"player":{"name":"Rider","abs_pos":[2,2,0],"str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"skills":{"survival":1},"worn":[{"typeid":"backpack"}],
        "inv":[{"typeid":"cattlefodder"},{"typeid":"horse_tack"}]},
        "active_monsters":[{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":60,"friendly":0}]});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let map = json!([{"coordinates":[0,0,0],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let args = ["--import-bn-world", file, "--seed", "42", "--replay"];
    let held = crt.replay(&[&args[..], &["_6t_6h_6m_2d_8", "--save", SAVE]].concat());
    let horse = &held["monsters"][0];
    assert_eq!(horse["ridden"], false);
    assert_eq!(horse["saddled"], true);
    let care = &horse["animal_care"];
    assert_eq!(care["tame"], true);
    assert!(care["tack_id"].is_number() && care["food_id"].is_null());
    let direct = crt.replay(
        &[
            &args[..],
            &["_6t_6h_6m_2d_8h_8h_8m", "--save", "direct.json"],
        ]
        .concat(),
    );
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(crt.replay(&["--load", SAVE, "--replay", ""]), held);
    let resumed = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        "h_8h_8m",
        "--save",
        "resumed.json",
    ]);
    assert_eq!(resumed, direct);
    assert_eq!(resumed["movement"]["mount"]["saddled"], true);
    assert_eq!(
        resumed["monsters"][0]["animal_care"]["tack_id"],
        care["tack_id"]
    );
    assert_eq!(
        fs::read(crt.dir.join("resumed.json")).unwrap(),
        fs::read(crt.dir.join("direct.json")).unwrap()
    );
}

/// Stop after the medicine suppressed the first cough. A new process
/// must roll the second one identically without consulting the BN file.
#[test]
fn symptom_checkpoint_keeps_the_last_smoke_turn_and_roll() {
    let crt = Sandbox::new("");
    let file = "smoke.sav";
    let mut raw = json!({"turn":43198,"player":{"name":"Kim","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000}});
    for (id, turns) in [("cough_suppress", 1), ("smoke", 2)] {
        raw["player"]["effects"][id]["12"] =
            json!({"bp":12,"eff_type":id,"duration":turns,"intensity":1});
    }
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let run = |keys: &str, save: &str| {
        crt.replay(&[
            "--import-bn",
            file,
            "--seed",
            "36",
            "--replay",
            keys,
            "--save",
            save,
        ])
    };
    let paused = run(".@e", SAVE);
    assert_eq!(
        paused["tactics"]["possible_symptoms"],
        json!([
            {"id":"smoke","part":"num_bp","kinds":["cough"]}
        ])
    );
    assert_eq!(paused["needs"]["infestation"]["cough_suppress_seconds"], 0);
    assert_eq!(paused["needs"]["effect_symptoms"]["last_harmful_cough"], 0);
    assert!(paused["needs"]["effect_symptoms"].get("rolls").is_none());
    let direct = run(".@e@.", "direct.json");
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(paused, crt.replay(&["--load", SAVE, "--replay", ""]));
    let after = crt.replay(&["--load", SAVE, "--replay", "@.", "--save", "resumed.json"]);
    assert_eq!(after["needs"]["effect_symptoms"]["last_harmful_cough"], 2);
    assert_eq!(after["needs"]["infestation"]["last_cough_turn"], 2);
    assert_eq!(after["elapsed_moves"], 280);
    assert_eq!(after, direct);
    assert_eq!(
        fs::read(crt.dir.join("direct.json")).unwrap(),
        fs::read(crt.dir.join("resumed.json")).unwrap()
    );
}

/// The campaign must resolve a blackout before writing the checkpoint.
/// Reopening the saved game cannot spend a second night asleep.
#[test]
fn symptom_blackout_settles_once_before_save() {
    let crt = Sandbox::new("");
    let file = "blackout.sav";
    let raw = json!({"turn":43200,"player":{"name":"Kim","str_max":8,"dex_max":8,
        "int_max":8,"per_max":8,"stamina":8000,"fatigue":90,
        "effects":{"drunk":{"12":{"bp":12,"eff_type":"drunk","duration":1,"intensity":4}}}}});
    fs::write(crt.dir.join(file), format!("# version 30\n{raw}")).unwrap();
    let report = crt.replay(&[
        "--import-bn",
        file,
        "--seed",
        "197",
        "--replay",
        ".",
        "--save",
        SAVE,
    ]);
    let s = &report["needs"]["effect_symptoms"];
    assert_eq!(s["last_sleep_turn"], 1);
    assert_eq!(s["pending_sleep_seconds"], 0);
    assert!(report["elapsed_moves"].as_u64().unwrap() > 100);
    fs::remove_file(crt.dir.join(file)).unwrap();
    assert_eq!(report, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// Fire once from a BN load, remove the original file and resume in a
/// second process. The spent casing must cost 50 moves exactly once.
#[test]
fn gun_reliability_resumes_a_spent_case_without_the_bn_source() {
    let crt = Sandbox::new("");
    let file = "blackpowder.sav";
    let raw = write_survivor(&crt, file);
    let mut source: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    source["player"]["weapon"] = json!({"typeid":"m4a1","item_vars":{"item::mode":"AUTO","dirt":"0"},
        "contents":{"items":[{"typeid":"stanag30","contents":[{"typeid":"bp_223","charges":12}]}]}});
    fs::write(crt.dir.join(file), format!("# version 30\n{source}")).unwrap();
    let start = crt.replay(&[
        "--import-bn",
        file,
        "--seed",
        "1",
        "--replay",
        "*d.",
        "--save",
        SAVE,
    ]);
    assert_eq!(start["gun_event"]["failure"], "spent_chamber");
    assert_eq!(start["gun_event"]["cycled"], false);
    assert_eq!(start["equipment"]["ranged"]["rounds"], 11);
    assert_eq!(start["equipment"]["ranged"]["condition"]["dirt"], 185);
    let direct = crt.replay(&["--import-bn", file, "--seed", "1", "--replay", "*d.*d."]);
    fs::remove_file(crt.dir.join(file)).unwrap();
    let resumed = crt.replay(&["--load", SAVE, "--replay", "*d."]);
    assert_eq!(resumed, direct);
    assert_eq!(resumed["gun_event"]["cycled"], true);
    assert_eq!(resumed["equipment"]["ranged"]["condition"]["dirt"], 370);
    assert_eq!(resumed["equipment"]["ranged"]["rounds"], 10);
    assert_eq!(resumed["elapsed_moves"], 200);
}

/// Start the 55-minute combined job, reopen the requirements menu and
/// save. After deleting the import, finish at the bench with the same bottles.
#[test]
fn gun_maintenance_resumes_a_partially_cleaned_rifle_and_its_menu() {
    let crt = Sandbox::new("");
    let file = "workbench.sav";
    let raw = write_survivor(&crt, file);
    let mut source: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    let player = &mut source["player"];
    player["skills"] = json!({"mechanics":1});
    player["weapon"] = json!({"typeid":"m4a1","item_vars":{"dirt":"185"},"faults":["fault_gun_blackpowder","fault_gun_unlubricated"],
        "contents":[{"typeid":"stanag30","contents":[{"typeid":"bp_223","charges":11}]}]});
    player["worn"] = json!([{"typeid":"backpack"}]);
    player["inv"] = json!([{"typeid":"screwdriver"},{"typeid":"pipe_cleaner"},{"typeid":"rag"},
        {"typeid":"bottle_plastic","contents":[{"typeid":"vinegar","charges":5}]},
        {"typeid":"bottle_plastic","contents":[{"typeid":"cooking_oil","charges":2}]}]);
    fs::write(crt.dir.join(file), format!("# version 30\n{source}")).unwrap();
    let prefix = ";/m4a1.ls.;/m4a1.la";
    let suffix = format!(".{}", ";/m4a1.l.".repeat(4));
    let args = ["--import-bn", file, "--seed", "42", "--replay"];
    let paused = crt.replay(&[&args[..], &[prefix, "--save", SAVE]].concat());
    assert_eq!(paused["work_report"]["remaining"], 270000);
    assert_eq!(
        paused["work_report"]["consumption"]["components"],
        json!([])
    );
    let gun = &paused["equipment"]["ranged"];
    assert_eq!(gun["maintenance"][1]["remaining"], 270000);
    assert_eq!(gun["condition"]["dirt"], 185);
    let direct = crt.replay(
        &[
            &args[..],
            &[&format!("{prefix}{suffix}"), "--save", "direct.json"],
        ]
        .concat(),
    );
    fs::remove_file(crt.dir.join(file)).unwrap();
    let resumed = crt.replay(&[
        "--load",
        SAVE,
        "--replay",
        &suffix,
        "--save",
        "resumed.json",
    ]);
    assert_eq!(direct, resumed);
    assert_eq!(
        fs::read(crt.dir.join("direct.json")).unwrap(),
        fs::read(crt.dir.join("resumed.json")).unwrap()
    );
    assert_eq!(resumed["elapsed_moves"], 330000);
    let gun = &resumed["equipment"]["ranged"];
    assert_eq!(gun["condition"]["unlubricated"], false);
    assert_eq!(gun["condition"]["dirt"], 0);
    assert_eq!(gun["rounds"], 11);
    assert_eq!(gun["maintenance"], json!([]));
    let report = &resumed["work_report"];
    assert_eq!(report["completed"], true);
    assert_eq!(
        report["action"]["maintain"],
        "mend_fault_gun_blackpowder_clean_and_lube"
    );
    assert_eq!(
        report["consumption"]["components"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        resumed,
        crt.replay(&["--load", "resumed.json", "--replay", ""])
    );
}

/// A search for the cleaning tool does not hide the gun that it opens, so
/// the game that is saved with that list on screen loads again.
#[test]
fn gun_list_of_a_searched_cleaning_tool_survives_a_save() {
    let crt = Sandbox::new("");
    let file = "searched.sav";
    let raw = write_survivor(&crt, file);
    let mut source: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    let player = &mut source["player"];
    player["weapon"] = json!({"typeid":"m4a1","item_vars":{"dirt":"185"}});
    player["worn"] = json!([{"typeid":"backpack"}]);
    player["inv"] = json!([{"typeid":"pipe_cleaner"}]);
    fs::write(crt.dir.join(file), format!("# version 30\n{source}")).unwrap();
    let args = ["--import-bn", file, "--seed", "42", "--replay"];
    let opened = crt.replay(&[&args[..], &[";/pipe_cleaner.l", "--save", SAVE]].concat());
    assert_eq!(opened, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A gun repair that a kit paid from its own charges saves and loads again.
#[test]
fn gun_repair_from_a_charged_kit_survives_a_save() {
    let crt = Sandbox::new("");
    let file = "charged.sav";
    let raw = write_survivor(&crt, file);
    let mut source: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
    let player = &mut source["player"];
    player["skills"] = json!({"mechanics":2});
    player["weapon"] = json!({"typeid":"m4a1","damaged":1000});
    player["worn"] = json!([{"typeid":"duffelbag"}]);
    player["inv"] = json!([{"typeid":"fake_gridsmallgunkit","charges":1000}]);
    fs::write(crt.dir.join(file), format!("# version 30\n{source}")).unwrap();
    let args = ["--import-bn", file, "--seed", "42", "--replay"];
    let repaired = crt.replay(&[&args[..], &[";/m4a1.m", "--save", SAVE]].concat());
    assert_eq!(repaired["work_report"]["completed"], true);
    assert_eq!(repaired, crt.replay(&["--load", SAVE, "--replay", ""]));
}

/// A plain mission has no recipes and does not read them, so a record that
/// the recipe loader refuses does not keep it from starting.
#[test]
fn a_plain_mission_does_not_read_the_recipes() {
    let crt = Sandbox::with_local_tiles();
    fs::write(
        crt.data.join("broken_recipe.json"),
        r#"[{"type":"requirement","components":7}]"#,
    )
    .unwrap();
    crt.success(&["--replay", ""]);
}

/// BN redirects the completed hunt to its giver and writes -1 for the
/// unused kill counter. Report once, reload without the source, and verify
/// that the local follow-up has its own slot and cannot pay a second time.
#[test]
fn native_progress_hunt_returns_to_the_giver_after_source_deletion() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("native-progress");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "native-progress/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    source["player"]["id"] = json!(1);
    source["player"]["active_mission"] = json!(7);
    source["player"]["active_missions"] = json!([7]);
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-21,60,1],"name":"Neighbor","my_fac":"no_faction","myclass":"NC_SCAVENGER",
            "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
            "missions_assigned":[7],"mission_selected":7},"inv":[],
            "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    let master = json!({"active_missions":[{"uid":7,"type_id":"MISSION_KILL_JABBERWOCK",
        "npc_id":2,"player_id":1,"status":"in_progress","value":200000,"monster_kill_goal":-1,
        "kill_count_to_reach":0,"deadline":0,"target":[-1,2,1],"step":1,"follow_up":"MISSION_KILL_100_Z"}]});
    for (file, row) in [
        ("source.sav", source),
        ("o.-1.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{row}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let waiting = crt.replay(&["--import-bn-world", path, "--replay", "\"m", "--save", SAVE]);
    assert_eq!(waiting["community"]["quest"]["native_uid"], 7);
    assert_eq!(waiting["community"]["quest"]["status"], "active");
    assert_eq!(waiting["npcs"][0]["credit"], 0);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(waiting, crt.replay(&["--load", SAVE, "--replay", ""]));
    let paid = crt.replay(&["--load", SAVE, "--replay", "c.", "--save", "paid.json"]);
    let n = &paid["npcs"][0];
    assert_eq!(n["credit"], 200000);
    assert_eq!(n["quest"]["status"], "completed");
    assert_eq!(n["other_quests"][0]["id"], "MISSION_KILL_100_Z");
    assert_eq!(n["other_quests"][0]["status"], "offered");
    crt.reject(&[
        "--load",
        "paid.json",
        "--replay",
        "\"c.",
        "--save",
        "paid.json",
    ]);
    assert_eq!(paid, crt.replay(&["--load", "paid.json", "--replay", ""]));
}

/// Use the native workstation through the live field menu. Remove the BN
/// sources while the menu is open, then download and report in new processes.
#[test]
fn native_targets_the_original_console_issues_a_single_software_file() {
    let crt = Sandbox::new("");
    let path = "workstation/source.sav";
    let dir = crt.dir.join("workstation");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    source["player"]["id"] = json!(1);
    source["player"]["active_missions"] = json!([7]);
    source["player"]["inv"] = json!([{"typeid":"usb_drive"}]);
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-21,60,1],"name":"Neighbor","my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},"inv":[],
        "body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    let master = json!({"active_missions":[{"uid":7,"type_id":"MISSION_GET_SOFTWARE","item_id":"software_useless",
        "npc_id":2,"player_id":1,"status":"in_progress","value":80000,"monster_kill_goal":-1,
        "deadline":0,"target":[-1,2,1],"step":0}]});
    for (file, val) in [
        ("source.sav", source),
        ("o.-1.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{val}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",5],"t_console",["t_floor",138]],
        "computers":[[5,0],{"name":"Workstation","security":0,"mission":7,"options":[{"name":"Download Software","action":"download_software","security":0}]}]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    let panel = crt.replay(&["--import-bn-world", path, "--replay", "\"e", "--save", SAVE]);
    assert_eq!(panel["elapsed_moves"], 0);
    assert_eq!(panel["field_target"]["native_uid"], 7);
    fs::remove_dir_all(dir).unwrap();
    assert_eq!(panel, crt.replay(&["--load", SAVE, "--replay", ""]));
    let file = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "download.json"]);
    assert_eq!(file["native_mission_files"][0]["file"], "software_useless");
    assert_eq!(file["native_mission_files"][0]["mission_uid"], 7);
    assert_eq!(file["inventory"]["usb_drive"], 1);
    assert_eq!(file["npcs"][0]["credit"], 0);
    let paid = crt.replay(&[
        "--load",
        "download.json",
        "--replay",
        "\"c.",
        "--save",
        "paid.json",
    ]);
    assert_eq!(paid["npcs"][0]["credit"], 80000);
    assert_eq!(paid["npcs"][0]["quest"]["status"], "completed");
    assert!(paid.get("native_mission_files").is_none());
    assert_eq!(paid["inventory"]["usb_drive"], 1);
    assert_eq!(paid, crt.replay(&["--load", "paid.json", "--replay", ""]));
    crt.reject(&["--load", "paid.json", "--replay", "\"c."]);
}

fn doctor_source(crt: &Sandbox) -> &'static str {
    let dir = crt.dir.join("doctor");
    fs::create_dir_all(dir.join("maps/-1.0.1")).unwrap();
    let path = "doctor/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(crt, path).split_once('\n').unwrap().1).unwrap();
    source["player"]["id"] = json!(1);
    source["player"]["active_missions"] = json!([7]);
    source["player"]["inv"] = json!([{"typeid":"usb_drive","contents":{"items":[
            {"typeid":"software_medical","mission_id":7},{"typeid":"software_blood_data"}]}}]);
    let region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-21,60,1],"name":"Kim","my_fac":"no_faction","myclass":"NC_DOCTOR",
            "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
            "worn":[{"typeid":"pants_cargo","item_tags":["FIT"]}],
            "inv":[],"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    let master = json!({"next_mission_id":51,"active_missions":[{"uid":7,
        "type_id":"MISSION_GET_SOFTWARE","item_id":"software_medical","npc_id":2,
        "player_id":1,"status":"in_progress","deadline":0,"target":[-1,2,1],
        "follow_up":"MISSION_GET_ZOMBIE_BLOOD_ANAL"}]});
    for (file, value) in [
        ("source.sav", source),
        ("o.-1.0", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    let map = json!([{"coordinates":[-2,5,1],"version":30,"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/-1.0.1/-1.2.1.map"), map.to_string()).unwrap();
    path
}

/// A doctor can reserve a follow-up not present in the static software
/// definition. Resume the conversation after deleting BN, accept the new
/// UID in another process and hand over only the actual analysis result.
#[test]
fn native_followups_resume_the_doctors_saved_offer_and_rewards() {
    let crt = Sandbox::new("");
    let path = doctor_source(&crt);
    let dir = crt.dir.join("doctor");
    let original = crt.replay(&[
        "--import-bn-world",
        path,
        "--seed",
        "317",
        "--replay",
        "\"c",
        "--save",
        SAVE,
    ]);
    // A real evac NPC wears FIT-tagged clothes before assignment. The
    // preview must not replace the campaign's workshop seed.
    let saved: Value = serde_json::from_slice(&fs::read(crt.dir.join(SAVE)).unwrap()).unwrap();
    let inventory = &saved["game"]["state"]["world"]["inventory"];
    assert_eq!(inventory["workshop"]["seed"], 317);
    let pants = &inventory["cargo"][0]["object"];
    let worn = &original["npc_items"][0];
    assert_eq!(worn["instance"], pants["id"]);
    assert_eq!(worn["id"], "pants_cargo");
    assert_eq!(worn["alterations"], pants["alterations"]);
    assert_eq!(pants["kind"], "pants_cargo");
    assert_eq!(pants["alterations"]["fitted"], true);
    fs::remove_dir_all(dir).unwrap();
    let offer = crt.replay(&["--load", SAVE, "--replay", ".\"n", "--save", "offer.json"]);
    let q = &offer["community"]["quest"];
    assert_eq!(q["native_uid"], 51);
    assert_eq!(q["followup_of"], 7);
    assert_eq!(q["status"], "offered");
    assert_eq!(offer["npcs"][0]["credit"], 80000);
    assert_eq!(offer["inventory"]["usb_drive"], 1);
    assert!(offer["inventory"].get("vacutainer").is_none());
    assert!(offer["community"]["conversation"]["offer"]
        .as_str()
        .unwrap()
        .contains("hospital"));
    let accepted = crt.replay(&[
        "--load",
        "offer.json",
        "--replay",
        "a.\"n",
        "--save",
        "active.json",
    ]);
    assert_eq!(accepted["community"]["quest"]["status"], "active");
    assert_eq!(accepted["community"]["native_objective"], "ready");
    assert_eq!(accepted["community_report"]["received"], 2);
    assert_eq!(accepted["npcs"][0]["credit"], 80000);
    assert_eq!(accepted["inventory"]["usb_drive"], 2);
    assert_eq!(accepted["inventory"]["vacutainer"], 1);
    let supplies = |state: &Value| {
        state["item_instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["id"] == "usb_drive" || item["id"] == "vacutainer")
            .map(|item| {
                assert!(item["position"].is_null());
                (item["id"].clone(), item["instance"].clone())
            })
            .collect::<Vec<_>>()
    };
    let issued = supplies(&accepted);
    assert_eq!(issued.len(), 3);
    assert_eq!(
        issued,
        supplies(&crt.replay(&["--load", "active.json", "--replay", ""]))
    );
    let done = crt.replay(&[
        "--load",
        "active.json",
        "--replay",
        "c.",
        "--save",
        "done.json",
    ]);
    assert_eq!(done["npcs"][0]["credit"], 330000);
    assert_eq!(issued, supplies(&done));
    assert_eq!(done["npcs"][0]["other_quests"][0]["status"], "completed");
    assert!(done["inventory"].get("software_blood_data").is_none());
    assert_eq!(
        done["bn_import"]["missions"],
        original["bn_import"]["missions"]
    );
    let bytes = fs::read(crt.dir.join("done.json")).unwrap();
    crt.reject(&[
        "--load",
        "done.json",
        "--replay",
        "\"nc.",
        "--save",
        "done.json",
    ]);
    assert_eq!(bytes, fs::read(crt.dir.join("done.json")).unwrap());
    assert_eq!(done, crt.replay(&["--load", "done.json", "--replay", ""]));
}

/// Decline the second job's credit without losing the first job's balance.
/// The same mission number, files and medical supplies must survive a reload.
#[test]
fn mission_payment_can_waive_a_selected_native_followup() {
    let crt = Sandbox::new("");
    let path = doctor_source(&crt);
    let pending = crt.replay(&[
        "--import-bn-world",
        path,
        "--seed",
        "317",
        "--replay",
        "\"c.\"na.\"nu",
        "--save",
        SAVE,
    ]);
    assert_eq!(pending["community"]["quest"]["native_uid"], 51);
    assert_eq!(pending["community"]["input"], "volunteer");
    assert_eq!(pending["community"]["can_decline_payment"], true);
    assert_eq!(pending["npcs"][0]["credit"], 80_000);
    fs::remove_dir_all(crt.dir.join("doctor")).unwrap();
    let unpaid = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "helped.json"]);
    let paid = crt.replay(&["--load", SAVE, "--replay", "c."]);
    assert_eq!(unpaid["npcs"][0]["credit"], 80_000);
    assert_eq!(paid["npcs"][0]["credit"], 330_000);
    // Measured with BN's doctor. Reporting the second task adds six
    // points to all three scores before the choice of payment.
    assert_eq!(
        pending["reputation"]["no_faction"],
        json!({"likes":3,"respect":3,"power":4})
    );
    assert_eq!(
        unpaid["reputation"]["no_faction"],
        json!({"likes":9,"respect":9,"power":10})
    );
    assert_eq!(
        unpaid["mission_opinions"]["1"],
        json!({"value":17,"anger":-2})
    );
    assert_eq!(unpaid["mission_opinions"], paid["mission_opinions"]);
    let opinion = &unpaid["volunteer_opinions"]["1"];
    assert_eq!(opinion["waived_credit"], 250_000);
    assert_eq!(opinion["trust"], 12);
    assert_eq!(opinion["value"], 16);
    assert!(paid.get("volunteer_opinions").is_none());
    for key in [
        "elapsed_moves",
        "item_instances",
        "inventory",
        "mission_rewards",
        "reputation",
        "bn_import",
    ] {
        assert_eq!(unpaid[key], paid[key], "{key}");
    }
    assert_eq!(unpaid["npcs"][0]["other_quests"][0]["status"], "completed");
    assert_eq!(unpaid["inventory"]["vacutainer"], 1);
    assert_eq!(unpaid["inventory"]["usb_drive"], 2);
    assert_eq!(
        unpaid,
        crt.replay(&["--load", "helped.json", "--replay", ""])
    );
}

/// Report the doctor's second assignment for tuition after removing BN.
/// Resuming from the default slot must finish only the selected lesson.
#[test]
fn mission_training_resumes_the_second_native_job_without_its_source() {
    let crt = Sandbox::new("");
    let path = doctor_source(&crt);
    let dir = crt.dir.join("doctor");
    let file = dir.join("o.-1.0");
    let text = fs::read_to_string(&file).unwrap();
    let mut region: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    region["npcs"][0]["skills"] = json!({"speech":{"level":5}});
    fs::write(file, format!("# version 30\n{region}")).unwrap();
    let selected = crt.replay(&[
        "--import-bn-world",
        path,
        "--seed",
        "317",
        "--replay",
        "\"c.\"na.\"nz",
        "--save",
        SAVE,
    ]);
    assert_eq!(selected["community"]["selected_skill"], "speech");
    assert_eq!(selected["community"]["quest"]["native_uid"], 51);
    assert_eq!(selected["npcs"][0]["credit"], 80_000);
    fs::remove_dir_all(dir).unwrap();
    let first = crt.replay(&["--load", SAVE, "--replay", ".", "--save", "lesson.json"]);
    assert_eq!(first["npcs"][0]["other_quests"][0]["status"], "completed");
    assert_eq!(
        first["community_report"]["completed"],
        "MISSION_GET_ZOMBIE_BLOOD_ANAL"
    );
    assert_eq!(first["mission_lessons"]["1"]["xp"], 0);
    assert_eq!(first["mission_lessons"]["1"]["required"], 5_500);
    assert!(first["inventory"].get("software_blood_data").is_none());
    assert_eq!(first["inventory"]["usb_drive"], 2);
    let done = crt.replay(&[
        "--load",
        "lesson.json",
        "--replay",
        "\"z.\"l",
        "--save",
        "graduated.json",
    ]);
    let lesson = &done["mission_lessons"]["1"];
    assert_eq!(lesson["worked"], 5_500);
    assert_eq!(lesson["xp"], 100);
    assert_eq!(done["training"]["skills"]["speech"], 1);
    assert_eq!(
        done["community"]["dialogue"]["mission"],
        "MISSION_GET_ZOMBIE_BLOOD_ANAL"
    );
    assert_eq!(done["community"]["dialogue"]["topic"], "success");
    assert!(done["community_report"]["completed"].is_null());
    assert!(done.get("volunteer_opinions").is_none());
    assert_eq!(done["npcs"][0]["credit"], 80_000);
    for key in ["reputation", "mission_opinions", "inventory", "bn_import"] {
        assert_eq!(first[key], done[key], "{key}");
    }
    assert_eq!(
        done,
        crt.replay(&["--load", "graduated.json", "--replay", ""])
    );
    let bytes = fs::read(crt.dir.join("graduated.json")).unwrap();
    crt.reject(&[
        "--load",
        "graduated.json",
        "--replay",
        ".\"nz.",
        "--save",
        "graduated.json",
    ]);
    assert_eq!(fs::read(crt.dir.join("graduated.json")).unwrap(), bytes);
}

/// Cross a saved farm boundary in both directions after deleting the BN
/// directory. A previously visited tile must not authorize a later report.
#[test]
fn native_mission_world_tracks_the_current_farm_after_source_deletion() {
    let crt = Sandbox::new("");
    let dir = crt.dir.join("farm");
    fs::create_dir_all(dir.join("maps/-1.-1.0")).unwrap();
    let path = "farm/source.sav";
    let mut source: Value =
        serde_json::from_str(write_survivor(&crt, path).split_once('\n').unwrap().1).unwrap();
    source["player"]["id"] = json!(1);
    source["player"]["abs_pos"] = json!([-24, -7, 0]);
    source["player"]["active_missions"] = json!([7]);
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],
        "npcs":[{"id":2,"abs_pos":[-24,-6,0],"name":"Kim","my_fac":"no_faction","myclass":"NC_SCAVENGER",
            "attitude":1,"str_max":9,"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR","missions_assigned":[7]},
            "inv":[],"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    region["layers"][10] = json!([["field", 32398], ["farm_2_east", 1], ["field", 1]]);
    let master = json!({"active_missions":[{"uid":7,"npc_id":2,"player_id":1,
        "status":"in_progress","deadline":0,"type_id":"MISSION_REACH_FARM_HOUSE"}]});
    for (file, value) in [
        ("source.sav", source),
        ("o.-1.-1", region),
        ("master.gsav", master),
    ] {
        fs::write(dir.join(file), format!("# version 30\n{value}")).unwrap();
    }
    for x in [-2i32, -3] {
        let row = json!([{"coordinates":[x,-1,0],"version":30,"terrain":[["t_floor",144]]}]);
        let file = format!("maps/-1.-1.0/{}.-1.0.map", x.div_euclid(2));
        fs::write(dir.join(file), row.to_string()).unwrap();
    }
    let start = crt.replay(&["--import-bn-world", path, "--replay", "\"", "--save", SAVE]);
    assert_eq!(
        start["community"]["native_objective"],
        json!({"travel":{"terrain":"farm_2"}})
    );
    fs::remove_dir_all(dir).unwrap();
    let west = crt.replay(&["--load", SAVE, "--replay", "\"a\"", "--save", "inside.json"]);
    assert_eq!(west["bn_import"]["current_position"], json!([-25, -7, 0]));
    assert_eq!(west["community"]["native_objective"], "ready");
    let east = crt.replay(&[
        "--load",
        "inside.json",
        "--replay",
        "\"d\"",
        "--save",
        "outside.json",
    ]);
    assert_eq!(
        east["community"]["native_objective"],
        start["community"]["native_objective"]
    );
    let original = fs::read(crt.dir.join("outside.json")).unwrap();
    crt.reject(&[
        "--load",
        "outside.json",
        "--replay",
        "c.",
        "--save",
        "outside.json",
    ]);
    assert_eq!(fs::read(crt.dir.join("outside.json")).unwrap(), original);
    let done = crt.replay(&[
        "--load",
        "outside.json",
        "--replay",
        "\"a\"c.",
        "--save",
        "done.json",
    ]);
    assert_eq!(done["npcs"][0]["quest"]["status"], "completed");
    assert_eq!(done["npcs"][0]["credit"], 60000);
    assert_eq!(done, crt.replay(&["--load", "done.json", "--replay", ""]));
}

/// A genuine v0.206 save of an imported world, two seconds into a fire. That
/// client burned the gasoline zombie eleven turns later and left the other
/// one with 17 health. Resaving may only change the version, and the resaved
/// game must end like the original.
#[test]
fn the_last_save_before_the_waves_burns_as_it_did() {
    let crt = Sandbox::new("");
    let original = include_bytes!("fixtures/blaze-206.json");
    fs::write(crt.dir.join(SAVE), original).unwrap();
    crt.replay(&["--load", SAVE, "--replay", "", "--save", "new.json"]);
    let mut prior: Value = serde_json::from_slice(original).unwrap();
    let current: Value =
        serde_json::from_slice(&fs::read(crt.dir.join("new.json")).unwrap()).unwrap();
    prior["game"]["version"] = json!(env!("CARGO_PKG_VERSION"));
    assert_eq!(current["game"], prior["game"]);
    assert_eq!(current["game"]["campaign_rules"], "death_blasts");
    assert!(current["game"]["state"]["world"].get("wave").is_none());

    let turns = ".".repeat(11);
    let end = crt.replay(&["--load", SAVE, "--replay", &turns]);
    assert_eq!(end["elapsed_moves"], 1300);
    assert_eq!(end["hp"], 100);
    assert_eq!(
        end["flame_deaths"],
        json!([{"monster":"mon_gas_zombie","outcome":"exploded"}])
    );
    let actors = end["monsters"].as_array().unwrap();
    assert_eq!(actors.len(), 1);
    assert_eq!(actors[0]["id"], "mon_zombie");
    assert_eq!(actors[0]["hp"], 17);
    assert_eq!(actors[0]["burning_moves"], 2700);
    assert_eq!(end, crt.replay(&["--load", "new.json", "--replay", &turns]));
    assert_eq!(fs::read(crt.dir.join(SAVE)).unwrap(), original);
}
