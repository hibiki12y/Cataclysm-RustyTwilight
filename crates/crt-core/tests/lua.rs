#![cfg(feature = "lua")]
//! Exercise the actual BN entry points and the engine boundary.
use crt_core::{
    mods::ModIndex, Action, Catalog, Direction, MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
};

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        ModIndex::discover(&root)
            .unwrap()
            .resolve_existing(&[
                "speedydex",
                "test_lua_conditions",
                "No_Fungi",
                "gunchair",
                "test_lua_hooks",
                "spawn_hook_test",
                "saveload_lua_test",
            ])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn world(data: &Catalog, dexterity: u8) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor {
        dexterity,
        ..Survivor::new(data)
    })
    .unwrap();
    w
}
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("base")).unwrap();
        fs::create_dir(dir.join("test")).unwrap();
        fs::write(
            dir.join("base/modinfo.json"),
            r#"[
            {"type":"MOD_INFO","id":"base","name":"base","core":true},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}
        ]"#,
        )
        .unwrap();
        fs::write(dir.join("test/modinfo.json"),r#"[
            {"type":"MOD_INFO","id":"test","name":"test","dependencies":["base"],"lua_api_version":2}
        ]"#).unwrap();
        Self(dir)
    }
    fn script(&self, text: &str) {
        fs::write(self.0.join("test/main.lua"), text).unwrap();
    }
    fn data(&self) -> Catalog {
        ModIndex::discover(&self.0)
            .unwrap()
            .resolve(&["test"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run the unmodified SpeedyDex preload and main scripts with a real survivor.
/// Verify a walk, a clone and a reloaded checkpoint all use the same speed.
#[test]
fn speedy_dex_changes_elapsed_cost_and_persists() {
    let data = checkout();
    let runtime = data.start_lua(&["speedydex"]).unwrap();
    assert_eq!(
        runtime.startup_log(),
        [
            "speedydex: SpeedyDex: Preload",
            "speedydex: SpeedyDex: main"
        ]
    );
    assert_eq!(runtime.speed_bonus(8).unwrap(), 0);
    assert_eq!(runtime.speed_bonus(10).unwrap(), 0);
    assert_eq!(runtime.speed_bonus(14).unwrap(), 8);
    let mut w = world(data, 14);
    assert_eq!(w.speed(), 100);
    w.enable_lua(&runtime).unwrap();
    assert!(w.enable_lua(&runtime).is_err());
    assert!(w.set_survivor(Survivor::new(data)).is_err());
    assert_eq!(w.speed(), 108);
    assert_eq!(w.navigation_copy().elapsed_cost(100), 93);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.elapsed_moves(), 93);
    let save = w.snapshot().unwrap();
    let mut copy = world(data, 14);
    assert!(copy.restore_snapshot(&save, |_| unreachable!()).is_err());
    copy.enable_lua(&runtime).unwrap();
    copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
    assert_eq!((copy.speed(), copy.elapsed_moves()), (108, 93));
    let other = data
        .start_lua(&["test_lua_conditions", "speedydex"])
        .unwrap();
    let mut mismatch = world(data, 14);
    mismatch.enable_lua(&other).unwrap();
    assert_eq!(mismatch.speed(), 108);
    assert!(mismatch
        .restore_snapshot(&save, |_| unreachable!())
        .is_err());
}

/// The BN condition module receives weather updates in its own VM. A
/// missing condition, inactive package or unsupported API must stay unavailable.
#[test]
fn weather_updates_precede_the_selected_condition() {
    let data = checkout();
    for ids in [
        vec![],
        vec!["not_active"],
        vec!["speedydex", "speedydex"],
        vec!["No_Fungi"],
        vec!["bn"],
    ] {
        assert!(data.start_lua(&ids).is_err());
    }
    let id = "test_lua_conditions";
    let runtime = data.start_lua(&[id, "speedydex"]).unwrap();
    assert!(runtime.weather_condition(id, "rain", "rain").unwrap());
    assert!(!runtime.weather_condition(id, "rain", "clear").unwrap());
    assert!(runtime
        .weather_condition("speedydex", "rain", "rain")
        .is_err());
    assert!(runtime.weather_condition(id, "missing", "rain").is_err());
    assert_eq!(runtime.speed_bonus(14).unwrap(), 8);
}

/// Data discovery must not execute any scripts. Explicit starts must reject
/// unsupported capabilities, runaway code, oversized files and exhausted memory.
#[test]
fn scripts_require_authorization_and_a_bounded_vm() {
    let fixture = Fixture::new();
    fixture.script("error('never run on discovery')");
    let data = fixture.data();
    assert!(data.start_lua(&["test"]).is_err());
    fixture.script(
        r#"
        assert(io == nil and os == nil and debug == nil and package == nil)
        assert(require == nil and loadfile == nil and dofile == nil and load == nil)
        assert(pcall == nil and xpcall == nil and coroutine == nil and string.dump == nil)
        assert(math.random == nil and math.randomseed == nil)
    "#,
    );
    data.start_lua(&["test"]).unwrap();
    for (script, message) in [
        ("while true do end", "instruction budget"),
        ("local x = string.rep('x', 12000000)", "memory"),
        (
            "game.add_hook('unknown', function() end)",
            "unsupported Lua hook",
        ),
    ] {
        fixture.script(script);
        let error = data.start_lua(&["test"]).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
    }
    fixture.script(&" ".repeat(1024 * 1024 + 1));
    assert!(data.start_lua(&["test"]).is_err());
}

/// A Lua callback can fail after applying a partial bonus. The player must
/// remain unchanged, and changing the code without changing its effect must
/// still invalidate a snapshot. Files are read only during explicit startup.
#[test]
fn script_errors_are_atomic_and_programs_are_frozen() {
    let fixture = Fixture::new();
    let hook = r#"
        ---@param params OnCharacterResetStatsParams
        local function boost(params)
            params.character:mod_speed_bonus(4)
            ERROR_HERE
        end
        game.add_hook("on_character_reset_stats",boost)
    "#;
    fixture.script(&hook.replace("ERROR_HERE", "error('stop')"));
    let data = fixture.data();
    let mut w = world(&data, 8);
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let bad = data.start_lua(&["test"]).unwrap();
    assert!(w.enable_lua(&bad).is_err());
    assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    fixture.script(&hook.replace("ERROR_HERE", ""));
    let first = data.start_lua(&["test"]).unwrap();
    fixture.script(&hook.replace("ERROR_HERE", "-- modified"));
    let second = data.start_lua(&["test"]).unwrap();
    assert_ne!(first.hash(), second.hash());
    assert!(bad.speed_bonus(8).is_err());
    w.enable_lua(&first).unwrap();
    assert_eq!(w.speed(), 104);
    let mut copy = world(&data, 8);
    copy.enable_lua(&second).unwrap();
    assert!(copy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(world(checkout(), 8).enable_lua(&first).is_err());
}

/// A symbolic link cannot authorize a script outside its own package.
#[cfg(unix)]
#[test]
fn entry_point_symlinks_are_refused() {
    let fixture = Fixture::new();
    let path = fixture.0.join("other.lua");
    fs::write(&path, "return true").unwrap();
    std::os::unix::fs::symlink(path, fixture.0.join("test/main.lua")).unwrap();
    assert!(fixture.data().start_lua(&["test"]).is_err());
}

/// Exercise the real GunChair map hook on a generated car. Both the shortened
/// footprint and the mounted minigun must survive a fresh reconstruction.
#[test]
fn gunchair_replaces_a_real_vehicle_and_survives_restore() {
    let data = checkout();
    let runtime = data.start_lua(&["gunchair"]).unwrap();
    let vehicles = data.vehicle_catalog().unwrap();
    assert_eq!(vehicles.prototypes()["swivel_chair"].name, "GunChair™");
    let new = || {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_vehicles(vehicles, crt_core::Calendar::default())
            .unwrap();
        let id = w
            .spawn_vehicle("car", Point { x: 12, y: 12 }, Direction::South, 65)
            .unwrap();
        assert!(w.vehicle(id).unwrap().parts.len() > 8);
        w.enable_lua(&runtime).unwrap();
        w
    };
    let w = new();
    let chair = w.vehicle(1).unwrap();
    assert_eq!(chair.prototype, "swivel_chair");
    assert_eq!(chair.facing, Direction::South);
    assert_eq!(chair.parts.len(), 8);
    assert!(chair.parts.iter().any(|p| p.part == "mounted_m134"));
    assert_eq!(w.vehicle_at(Point { x: 12, y: 13 }).unwrap().id, 1);
    assert!(w.vehicle_at(Point { x: 13, y: 12 }).is_none());
    let mut copy = new();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.vehicle(1), Some(chair));
}

/// Actual NPC names and monster types reach the shipped spawn and load
/// handlers. Reload must clear setup messages before reporting live actors.
#[test]
fn spawn_and_load_hooks_see_real_actors() {
    let data = checkout();
    let runtime = data.start_lua(&["spawn_hook_test"]).unwrap();
    let community = data.community_catalog().unwrap();
    let new = || {
        let mut w = world(data, 8);
        w.enable_community(community).unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_chicken")
            .unwrap();
        w.enable_lua(&runtime).unwrap();
        w.spawn_npc("NPC_evac_shelter_survivor", Point { x: 3, y: 0 })
            .unwrap();
        w
    };
    let w = new();
    let name = &w.npc(1).unwrap().name;
    let lines = w.lua_messages().collect::<Vec<_>>();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].ends_with("mon_chicken Spawned"));
    assert!(lines[3].ends_with(&format!("{name} Spawned")));
    let mut copy = new();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let loaded = copy.lua_messages().collect::<Vec<_>>();
    assert_eq!(loaded.len(), 4);
    assert!(loaded[1].ends_with("mon_chicken Loaded"));
    assert!(loaded[3].ends_with(&format!("{name} Loaded")));
}

/// Let the avatar kill a real chicken. Its death hook posts exactly one
/// gameplay message and reloading the resulting empty tile cannot repeat it.
#[test]
fn chicken_death_runs_after_a_successful_player_kill() {
    let data = checkout();
    let runtime = data.start_lua(&["test_lua_hooks"]).unwrap();
    let new = || {
        let mut w = world(data, 8);
        w.enable_lua(&runtime).unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "mon_chicken")
            .unwrap();
        w
    };
    let mut w = new();
    assert_eq!(w.lua_messages().count(), 0);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Killed);
    assert_eq!(w.kills(), 1);
    assert_eq!(
        w.lua_messages()
            .filter(|s| s.contains("killing a chicken might be illegal"))
            .count(),
        1
    );
    let mut copy = new();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.kills(), 1);
    assert_eq!(copy.lua_messages().count(), 0);
}

/// The shipped save/load test stores a number, a Tripoint and its string.
/// Change saved values to prove that load reads them before calling the hook.
#[test]
fn save_load_hooks_restore_typed_storage_in_place() {
    let data = checkout();
    let runtime = data.start_lua(&["saveload_lua_test"]).unwrap();
    assert!(runtime
        .startup_log()
        .last()
        .unwrap()
        .ends_with("SLT: finalize"));
    let mut w = world(data, 8);
    w.enable_lua(&runtime).unwrap();
    let mut save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let storage = &mut save["lua_storage"]["saveload_lua_test"];
    assert_eq!(storage["num"]["number"], 12.3);
    assert_eq!(storage["tri"]["tripoint"], json!([3, 4, 5]));
    assert_eq!(storage["tri_as_str"]["text"], "(3,4,5)");
    storage["num"]["number"] = json!(77.5);
    storage["tri"]["tripoint"] = json!([-20, 44, 6]);
    let mut copy = world(data, 8);
    copy.enable_lua(&runtime).unwrap();
    copy.restore_snapshot(
        &serde_json::from_value(save.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert!(copy.lua_messages().any(|s| s.ends_with("num = 77.5")));
    assert!(copy.lua_messages().any(|s| s.ends_with("tri = (-20,44,6)")));
    assert_eq!(
        serde_json::to_value(copy.snapshot().unwrap()).unwrap()["lua_storage"],
        save["lua_storage"]
    );
    save["lua_storage"]["extra"] = json!({});
    let before = serde_json::to_vec(&copy.snapshot().unwrap()).unwrap();
    assert!(copy
        .restore_snapshot(&serde_json::from_value(save).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(
        before,
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
}

/// A save hook may compute a value without changing the live game. Failed
/// serialization of recursive tables is rejected for that mod while snapshot
/// saving still completes with the last committed valid storage.
#[test]
fn save_hook_is_atomic_and_rejects_unsupported_values() {
    let fixture = Fixture::new();
    let script = r#"
        local store=game.mod_storage[game.current_mod]
        store.counter=5
        game.add_hook("on_game_save",function() store.counter=store.counter+1 end)
    "#;
    fixture.script(script);
    let data = fixture.data();
    let mut w = world(&data, 8);
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    for _ in 0..2 {
        let save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert_eq!(save["lua_storage"]["test"]["counter"]["integer"], 6);
    }
    fixture.script(&script.replace("store.counter+1", "store"));
    let mut other = world(&data, 8);
    other
        .enable_lua(&data.start_lua(&["test"]).unwrap())
        .unwrap();
    let save = serde_json::to_value(other.snapshot().unwrap()).unwrap();
    assert_eq!(save["lua_storage"]["test"]["counter"]["integer"], 5);
    assert_eq!(other.elapsed_moves(), 0);
}

/// After starting Lua, the next generated vehicle group runs the hook once.
/// A bad replacement must roll back the entire generated fleet and zone flag.
#[test]
fn mapgen_hooks_apply_to_new_placements_and_fail_atomically() {
    let data = checkout();
    let runtime = data.start_lua(&["gunchair"]).unwrap();
    let mut w = world(data, 8);
    assert!(w.enable_lua(&runtime).is_err());
    let custom = |long: bool| {
        let parts = if long {
            json!([{"x":0,"y":0,"part":"frame"},{"x":1,"y":0,"part":"frame"}])
        } else {
            json!([{"x":0,"y":0,"part":"frame"}])
        };
        crt_core::vehicles::VehicleCatalog::from_json(&json!([
            {"type":"vehicle_part","id":"frame","item":"rock","durability":40,"symbol":"#"},
            {"type":"vehicle","id":"sample","parts":[{"x":0,"y":0,"part":"frame"}]},
            {"type":"vehicle","id":"swivel_chair","parts":parts},
            {"type":"mapgen","om_terrain":"house","object":{"place_vehicles":[{"vehicle":"sample","x":3,"y":0,"chance":100,"status":1}]}}
        ]).to_string()).unwrap()
    };
    w.enable_vehicles(&custom(true), crt_core::Calendar::default())
        .unwrap();
    w.enable_lua(&runtime).unwrap();
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    for _ in 0..2 {
        assert!(w.populate_vehicles("house", 42).is_err());
        assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    }
    let mut ok = world(data, 8);
    ok.enable_vehicles(&custom(false), crt_core::Calendar::default())
        .unwrap();
    ok.enable_lua(&runtime).unwrap();
    assert_eq!(ok.populate_vehicles("house", 42).unwrap(), vec![1]);
    assert_eq!(ok.vehicle(1).unwrap().prototype, "swivel_chair");
    assert_eq!(ok.vehicle(1).unwrap().parts[0].hp, 40);
    assert!(ok.populate_vehicles("house", 43).unwrap().is_empty());
}

/// A changed script cannot run before its fingerprint is checked. Use a
/// deliberate startup error to distinguish early rejection from execution.
#[test]
fn changed_lua_sources_are_rejected_before_startup() {
    let fixture = Fixture::new();
    fixture.script("gdebug.log_info('original')");
    let data = fixture.data();
    let expected = data.start_lua(&["test"]).unwrap().hash();
    fixture.script("error('unexpected startup')");
    let error = data
        .start_lua_checked(&["test"], Some(expected))
        .unwrap_err();
    assert_eq!(error.to_string(), "Lua source fingerprint mismatch");
}

/// A prebuilt destination has no Lua runtime of its own. Fire the host
/// world's spawn hooks on entry once, with no repeats on a round trip.
#[test]
fn new_zone_monsters_are_announced_only_on_first_entry() {
    let data = checkout();
    let runtime = data.start_lua(&["spawn_hook_test"]).unwrap();
    let mut base = world(data, 8);
    base.enable_lua(&runtime).unwrap();
    let mut destination = world(data, 8);
    destination
        .spawn_monster(Point { x: 0, y: 0 }, "mon_chicken")
        .unwrap();
    base.enter_zone("coop", Some(destination)).unwrap();
    assert_eq!(
        base.lua_messages()
            .filter(|s| s.ends_with("mon_chicken Spawned"))
            .count(),
        1
    );
    base.enter_zone("valley", None).unwrap();
    base.enter_zone("coop", None).unwrap();
    assert_eq!(
        base.lua_messages()
            .filter(|s| s.ends_with("mon_chicken Spawned"))
            .count(),
        1
    );
}

/// A menu mod only receives the in-memory lib.ui adapter. It cannot load
/// other files or silently install an unconnected interaction callback.
#[test]
fn lua_ui_does_not_open_a_general_module_loader() {
    let fixture = Fixture::new();
    fs::write(
        fixture.0.join("test/preload.lua"),
        "game.add_hook('on_game_started', function() end)",
    )
    .unwrap();
    let data = fixture.data();
    for name in [
        "os",
        "../main",
        "lib.ui.init",
        "./lib.ui",
        "lib/ui",
        "other",
    ] {
        fixture.script(&format!("require('{name}')"));
        let err = data.start_lua(&["test"]).unwrap_err();
        assert!(format!("{err:#}").contains("unsupported Lua module"));
    }
    fixture.script("assert(require('lib.ui').query_yn ~= nil)");
    let rt = data.start_lua(&["test"]).unwrap();
    let mut game = world(&data, 8);
    let before = serde_json::to_vec(&game.snapshot().unwrap()).unwrap();
    assert!(game.enable_lua(&rt).is_err());
    assert_eq!(
        before,
        serde_json::to_vec(&game.snapshot().unwrap()).unwrap()
    );
    fixture.script("game.add_hook('on_dialogue_end', function() end)");
    assert!(data.start_lua(&["test"]).is_err());
}

/// A rejected charge is an event failure. Time proceeds, but the storage
/// write made before the bad energy request must be discarded as well.
#[test]
fn a_failed_weather_hook_cannot_partially_change_storage() {
    let fixture = Fixture::new();
    fixture.script(
        r#"
        local store=game.mod_storage[game.current_mod]
        store.count=3
        game.add_hook('on_game_save', function() end)
        game.add_hook('on_weather_updated', function()
            store.count=4
            gapi.get_avatar():mod_power_level(Energy.from_joule(1))
        end)
    "#,
    );
    let data = fixture.data();
    let mut game = world(&data, 8);
    game.enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    game.enable_lua(&data.start_lua(&["test"]).unwrap())
        .unwrap();
    game.advance_time(30_000).unwrap();
    assert_eq!(game.bionic_power_j(), 0);
    let save = serde_json::to_value(game.snapshot().unwrap()).unwrap();
    assert_eq!(save["lua_storage"]["test"]["count"]["integer"], 3);
    assert!(game
        .lua_messages()
        .any(|s| s.contains("bionic power out of range")));
}

/// Registration must fail when an item action or AI cannot be represented.
/// A faulty permitted callback must lose both its private and actor edits.
#[test]
fn registration_and_turn_errors_cannot_install_inert_or_partial_actor_effects() {
    let files = Fixture::new();
    let entry = files.0.join("test/actor.json");
    let mut actor = json!({"type":"MONSTER","id":"mon_fixture","name":"test robot",
       "flags":["IMMOBILE"],"symbol":"L","vision_night":5,"speed":100,"hp":30,"melee_dice":0,
       "lua_ai":"local_actor","special_attacks":[{"id":"tap","type":"melee","cooldown":3,
       "move_cost":100,"damage_max_instance":[{"damage_type":"bash","amount":1}],"no_dmg_msg_u":"tap"}]});
    fs::write(&entry, actor.to_string()).unwrap();
    for script in [
        "game.iuse_functions.unknown = function() return 0 end",
        "game.monster_ai_functions.orphan = function() return false end",
        "game.monster_attitude_functions.orphan = function() return false end",
        "game.monster_ai_functions.local_actor = function() return false end",
    ] {
        files.script(script);
        assert!(files.data().start_lua(&["test"]).is_err(), "{script}");
    }
    actor["special_attacks"][0]["damage_max_instance"][0]["amount"] = json!(0);
    fs::write(&entry, actor.to_string()).unwrap();
    files.script(
        r#"
      game.monster_ai_functions.local_actor = function(mon)
        game.mod_storage[game.current_mod].partial = true
        mon:set_value("bad", "partial")
        mon:mod_moves(999)
        return true
      end
    "#,
    );
    let data = files.data();
    let mut w = world(&data, 8);
    w.spawn_monster(Point { x: 2, y: 0 }, "mon_fixture")
        .unwrap();
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    w.advance_time(100).unwrap();
    assert!(w
        .lua_messages()
        .any(|s| s.contains("invalid training move cost")));
    assert_eq!(w.monsters()[0].lua_value("bad"), None);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(saved["lua_storage"]["test"], json!({}));
}

/// Freeze the approved sibling module with the entry points. Changed bytes
/// must fail before evaluation, and require must never open another path.
#[test]
fn civilian_options_are_fingerprinted_and_confined() {
    let fixture = Fixture::new();
    let root = fixture.0.join("test");
    let info = root.join("modinfo.json");
    fs::write(
        &info,
        fs::read_to_string(&info)
            .unwrap()
            .replace("test", "civilians"),
    )
    .unwrap();
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/Civilians");
    for name in ["preload.lua", "main.lua", "options.lua"] {
        fs::copy(original.join(name), root.join(name)).unwrap();
    }
    let ids = ["civilians"];
    let data = ModIndex::discover(&fixture.0)
        .unwrap()
        .resolve(&ids)
        .unwrap()
        .load_with_maps()
        .unwrap()
        .0;
    let runtime = data.start_lua(&ids).unwrap();
    let options = root.join("options.lua");
    fs::write(&options, "error('must not evaluate')").unwrap();
    let different = data
        .start_lua_checked(&ids, Some(runtime.hash()))
        .unwrap_err();
    assert!(format!("{different:#}").contains("fingerprint mismatch"));
    fs::copy(original.join("options.lua"), &options).unwrap();
    fixture.script("require('../outside')");
    let denied = data.start_lua(&ids).unwrap_err();
    assert!(format!("{denied:#}").contains("only the frozen options"));
    #[cfg(unix)]
    {
        fs::copy(original.join("main.lua"), root.join("main.lua")).unwrap();
        fs::remove_file(&options).unwrap();
        std::os::unix::fs::symlink(original.join("options.lua"), options).unwrap();
        let link = data.start_lua(&ids).unwrap_err();
        assert!(format!("{link:#}").contains("invalid Lua entry point"));
    }
}

/// A fixed nested helper is part of the approved module. An outside lib
/// directory or linked file must fail the source check before any execution.
#[cfg(unix)]
#[test]
fn drone_helper_paths_cannot_cross_the_package_boundary() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let root = fixture.0.join("test");
    let info = root.join("modinfo.json");
    let id = "lua_ai_attitude_debug";
    fs::write(
        &info,
        fs::read_to_string(&info).unwrap().replace("test", id),
    )
    .unwrap();
    let original =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/lua_ai_attitude_debug");
    for file in ["preload.lua", "main.lua", "ai_behaviors.lua"] {
        fs::copy(original.join(file), root.join(file)).unwrap();
    }
    let data = ModIndex::discover(&fixture.0)
        .unwrap()
        .resolve(&[id])
        .unwrap()
        .load_with_maps()
        .unwrap()
        .0;
    let lib = root.join("lib");
    symlink(original.join("lib"), &lib).unwrap();
    let e = data.start_lua_checked(&[id], Some(0)).unwrap_err();
    assert!(format!("{e:#}").contains("invalid Lua module directory"));
    fs::remove_file(&lib).unwrap();
    fs::create_dir(&lib).unwrap();
    let helper = lib.join("utils.lua");
    symlink(original.join("lib/utils.lua"), &helper).unwrap();
    let e = data.start_lua_checked(&[id], Some(0)).unwrap_err();
    assert!(format!("{e:#}").contains("invalid Lua entry point"));
    fs::remove_file(&helper).unwrap();
    fs::write(&helper, "error('not authorized')").unwrap();
    let e = data.start_lua_checked(&[id], Some(0)).unwrap_err();
    assert!(format!("{e:#}").contains("fingerprint mismatch"));
}

/// Only RPG's frozen definitions may use the prototype adapter. The
/// callback environment must never recover a module loader or metatables.
#[test]
fn only_the_approved_rpg_helper_can_use_the_prototype_adapter() {
    let fixture = Fixture::new();
    let root = fixture.0.join("test");
    let info = root.join("modinfo.json");
    let id = "rpg_system";
    fs::write(
        &info,
        fs::read_to_string(&info).unwrap().replace("test", id),
    )
    .unwrap();
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods/rpg_system");
    for file in ["preload.lua", "main.lua", "rpg_mutations.lua"] {
        fs::copy(original.join(file), root.join(file)).unwrap();
    }
    let data = ModIndex::discover(&fixture.0)
        .unwrap()
        .resolve(&[id])
        .unwrap()
        .load_with_maps()
        .unwrap()
        .0;
    let expected = data.start_lua(&[id]).unwrap().hash();
    let helper = root.join("rpg_mutations.lua");
    fs::write(&helper, "error('changed helper')").unwrap();
    let err = data.start_lua_checked(&[id], Some(expected)).unwrap_err();
    assert!(format!("{err:#}").contains("fingerprint mismatch"));
    fs::copy(original.join("rpg_mutations.lua"), &helper).unwrap();
    for text in ["setmetatable({}, {})", "require('io')", "getmetatable({})"] {
        fs::write(root.join("main.lua"), text).unwrap();
        assert!(data.start_lua(&[id]).is_err(), "{text}");
    }
}
