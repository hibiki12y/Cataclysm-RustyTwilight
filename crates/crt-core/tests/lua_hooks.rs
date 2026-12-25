#![cfg(feature = "lua")]
//! Which hook names a mod may register and in which order their functions run.
use crt_core::{
    mods::ModIndex, Action, Calendar, Catalog, Direction, MapSpec, Outcome, Point, Survivor, Wave,
    World,
};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// A floor, one monster, and the mods `test` and `other`, which load in
/// this order.
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-hooks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        for id in ["base", "test", "other"] {
            fs::create_dir(dir.join(id)).unwrap();
        }
        fs::write(
            dir.join("base/modinfo.json"),
            r#"[
            {"type":"MOD_INFO","id":"base","name":"base","core":true},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
            {"type":"MONSTER","id":"mon_fixture","name":"robot","flags":["IMMOBILE"],
             "symbol":"r","speed":100,"hp":1,"melee_dice":0}
        ]"#,
        )
        .unwrap();
        for (id, needs) in [("test", "base"), ("other", "test")] {
            fs::write(
                dir.join(id).join("modinfo.json"),
                json!([{"type":"MOD_INFO","id":id,"name":id,"dependencies":[needs],
                        "lua_api_version":2}])
                .to_string(),
            )
            .unwrap();
        }
        Self(dir)
    }
    fn script(&self, id: &str, name: &str, text: &str) {
        fs::write(self.0.join(id).join(name), text).unwrap();
    }
    fn data(&self) -> Catalog {
        ModIndex::discover(&self.0)
            .unwrap()
            .resolve(&["other"])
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

fn world(data: &Catalog, wave: Option<Wave>) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn messages(w: &World) -> Vec<String> {
    w.lua_messages().map(str::to_owned).collect()
}

/// The messages that a new game with one monster shows.
fn spawn_messages(data: &Catalog, ids: &[&str], wave: Option<Wave>) -> Vec<String> {
    let mut w = world(data, wave);
    w.spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
        .unwrap();
    w.enable_lua(&data.start_lua(ids).unwrap()).unwrap();
    messages(&w)
}

/// BN accepts a hook that CRT does not call yet, so the mod must start. The
/// client gets the names to warn about, and the function never runs.
#[test]
fn a_waiting_hook_starts_and_is_named() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        "game.add_hook('on_throw', function() error('called') end)
         game.add_hook('on_shoot', function() error('called') end)",
    );
    let data = f.data();
    let mut w = world(&data, None);
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    assert_eq!(
        w.lua_waiting_hooks(),
        [("test", vec!["on_shoot", "on_throw"])]
    );
    w.advance_time(10_000).unwrap();
    assert!(messages(&w).is_empty());
    // Its storage is saved, so a later release can call the hook.
    let save = w.snapshot().unwrap();
    assert!(serde_json::to_value(&save).unwrap()["lua_storage"]["test"].is_object());
    let mut copy = world(&data, None);
    copy.enable_lua(&data.start_lua(&["test"]).unwrap())
        .unwrap();
    copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
}

/// A name that BN does not have is a mistake of the mod and refuses it, in
/// every way of registering. The same holds for an entry CRT cannot run.
#[test]
fn unknown_hooks_and_bad_entries_are_refused() {
    let f = Fixture::new();
    let load = |script: &str| {
        f.script("test", "main.lua", script);
        f.data().start_lua(&["test"]).map(|_| ())
    };
    for script in [
        "game.add_hook('unknown', function() end)",
        "game.add_hook('unknown', {fn = function() end})",
        "game.hooks.unknown = {function() end}",
    ] {
        let error = format!("{:#}", load(script).unwrap_err());
        assert!(error.contains("unsupported Lua hook unknown"), "{error}");
    }
    for script in [
        "table.insert(game.hooks.unknown, function() end)",
        "game.add_hook('on_shoot', 3)",
        "game.add_hook('on_shoot', {priority = 1})",
        "game.add_hook('on_shoot', {fn = 1})",
        "game.add_hook('on_shoot', {fn = function() end, priority = 1.5})",
        "game.add_hook('on_shoot', {fn = function() end, priority = 'x'})",
        "table.insert(game.hooks.on_shoot, 'x')",
        "for i = 1, 33 do game.add_hook('on_shoot', function() end) end",
    ] {
        assert!(load(script).is_err(), "{script}");
    }
    load("game.add_hook('on_shoot', {fn = function() end, priority = 10.0})").unwrap();
    load("for i = 1, 32 do game.add_hook('on_shoot', function() end) end").unwrap();
}

/// BN runs the entries of one hook by priority, highest first, and keeps the
/// order of registration for equal ones. This holds for both ways to
/// register, with the rules of any release.
#[test]
fn hooks_run_by_priority_and_keep_ties() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        r#"
        local function say(text) return function() gdebug.log_info(text) end end
        game.add_hook('on_monster_spawn', say('legacy'))
        game.add_hook('on_monster_spawn', {priority = 5, fn = say('p5a')})
        game.add_hook('on_monster_spawn', {priority = 10, fn = say('p10')})
        game.add_hook('on_monster_spawn', {priority = -3, fn = say('m3')})
        game.add_hook('on_monster_spawn', {priority = 5, fn = say('p5b')})
        table.insert(game.hooks.on_monster_spawn, say('plain'))
    "#,
    );
    let data = f.data();
    let expected =
        ["p10", "p5a", "p5b", "legacy", "plain", "m3"].map(|text| format!("test: {text}"));
    assert_eq!(
        spawn_messages(&data, &["test"], Some(Wave::CURRENT)),
        expected
    );
}

/// Two mods with priorities and two names for one spawn.
fn two_mods() -> Fixture {
    let f = Fixture::new();
    let script = |mod_name: &str, first: i8, second: i8| {
        format!(
            r#"
            local function hook(text, out)
                return function(params)
                    gdebug.log_info(text .. " " .. tostring(params.prev))
                    return out
                end
            end
            game.add_hook('on_monster_loaded', {{priority = {first},
                fn = hook('{mod_name}{first}', '{mod_name}{first}')}})
            game.add_hook('on_monster_loaded', {{priority = {second},
                fn = hook('{mod_name}{second}', '{mod_name}{second}')}})
            game.add_hook('on_creature_spawn', hook('{mod_name}c'))
            game.add_hook('on_monster_spawn', hook('{mod_name}m'))
        "#
        )
    };
    f.script("test", "preload.lua", &script("a", 0, -1));
    f.script("other", "preload.lua", &script("b", 10, 0));
    f
}

/// From the wave of this package all mods share one order for each name, and
/// the value of one mod reaches the next. BN runs `creature_spawn` for all
/// mods before `monster_spawn`.
#[test]
fn two_mods_share_one_order() {
    let f = two_mods();
    let data = f.data();
    let said = spawn_messages(&data, &["test", "other"], Some(Wave::CURRENT));
    assert_eq!(
        said,
        [
            "test: ac nil",
            "other: bc nil",
            "test: am nil",
            "other: bm nil"
        ]
    );
    // Restoring emits the loaded hooks.
    let runtime = data.start_lua(&["test", "other"]).unwrap();
    let mut w = world(&data, Some(Wave::CURRENT));
    w.spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
        .unwrap();
    w.enable_lua(&runtime).unwrap();
    let save = w.snapshot().unwrap();
    let mut copy = world(&data, Some(Wave::CURRENT));
    copy.spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
        .unwrap();
    copy.enable_lua(&runtime).unwrap();
    copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
    assert_eq!(
        messages(&copy),
        [
            "other: b10 nil",
            "test: a0 b10",
            "other: b0 a0",
            "test: a-1 b0"
        ]
    );
    assert_eq!(
        serde_json::to_vec(&save).unwrap(),
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap()
    );
}

/// A campaign of an earlier release replays its messages unchanged: one mod
/// after the other, and no `params.results` or `params.prev`.
#[test]
fn an_earlier_campaign_keeps_its_order() {
    let f = two_mods();
    let data = f.data();
    let runtime = data.start_lua(&["test", "other"]).unwrap();
    for wave in [None, Wave::of_release("0.209.0")] {
        assert_eq!(
            spawn_messages(&data, &["test", "other"], wave),
            [
                "test: ac nil",
                "test: am nil",
                "other: bc nil",
                "other: bm nil"
            ]
        );
        let mut w = world(&data, wave);
        w.spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
            .unwrap();
        w.enable_lua(&runtime).unwrap();
        let mut copy = world(&data, wave);
        copy.spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
            .unwrap();
        copy.enable_lua(&runtime).unwrap();
        copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            messages(&copy),
            [
                "test: a0 nil",
                "test: a-1 nil",
                "other: b10 nil",
                "other: b0 nil"
            ]
        );
    }
}

/// BN runs every preload script, then every finalize script, then every main
/// script, and equal priorities keep that order.
#[test]
fn equal_priorities_follow_the_load_order_of_bn() {
    let f = Fixture::new();
    for id in ["test", "other"] {
        for name in ["preload", "main", "finalize"] {
            f.script(
                id,
                &format!("{name}.lua"),
                &format!(
                    "game.add_hook('on_monster_spawn',
                        function() gdebug.log_info('{name}') end)"
                ),
            );
        }
    }
    let said = spawn_messages(&f.data(), &["test", "other"], Some(Wave::CURRENT));
    assert_eq!(
        said,
        [
            "test: preload",
            "other: preload",
            "test: finalize",
            "other: finalize",
            "test: main",
            "other: main"
        ]
    );
}

/// The weather hooks of all mods share one energy reserve. From the wave the
/// higher priority runs first, so a mod can see what a later mod spends. A
/// failure of one hook still drops the whole event.
#[test]
fn weather_hooks_follow_priority_and_fail_as_one_event() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        r#"
        local store = game.mod_storage[game.current_mod]
        store.count = 3
        game.add_hook('on_game_save', function() end)
        game.add_hook('on_weather_updated', function(params)
            store.count = 4
            gdebug.log_info('test ' .. tostring(params.prev))
        end)
    "#,
    );
    let other = |body: &str| {
        f.script(
            "other",
            "main.lua",
            &format!(
                "game.add_hook('on_weather_updated', {{priority = 10, fn = function() {body} end}})"
            ),
        );
    };
    let run = |wave| {
        let data = f.data();
        let mut w = world(&data, wave);
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_lua(&data.start_lua(&["test", "other"]).unwrap())
            .unwrap();
        w.advance_time(30_000).unwrap();
        let count = serde_json::to_value(w.snapshot().unwrap()).unwrap()["lua_storage"]["test"]
            ["count"]["integer"]
            .clone();
        (messages(&w), count)
    };
    other("gdebug.log_info('other') return 'sun'");
    let (said, count) = run(Some(Wave::CURRENT));
    assert_eq!(said[..2], ["other: other", "test: test sun"]);
    assert_eq!(count, 4);
    let (said, _) = run(None);
    assert_eq!(said[..2], ["test: test nil", "other: other"]);
    other("error('stop')");
    for wave in [None, Some(Wave::CURRENT)] {
        let (said, count) = run(wave);
        assert_eq!(count, 3);
        assert!(said.iter().all(|m| !m.contains("test test")));
        assert!(said.iter().any(|m| m.contains("stop")));
    }
}

/// All mods of a death read and write the same character values, each after
/// the one before it. Give the mods the other order by priority and read the
/// value that both extended.
#[test]
fn a_death_hands_the_character_values_from_mod_to_mod() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        r#"
        game.add_hook('on_character_display_skill_info', function() end)
        local function add(text)
            return function(params)
                local who = params.killer
                local old = who:get_value('trail')
                who:set_value('trail', old .. text)
                gdebug.log_info(old .. text)
            end
        end
        game.add_hook('on_mon_death', add('a'))
        game.add_hook('on_mon_death', {priority = -1, fn = add('c')})
    "#,
    );
    f.script(
        "other",
        "main.lua",
        r#"
        game.add_hook('on_mon_death', function(params)
            local who = params.killer
            who:set_value('trail', who:get_value('trail') .. 'b')
        end)
    "#,
    );
    fs::write(
        f.0.join("base/skills.json"),
        r#"[{"type":"skill","id":"melee","name":"melee","description":"x"}]"#,
    )
    .unwrap();
    let data = f.data();
    let mut w = world(&data, Some(Wave::CURRENT));
    let profile = crt_core::character::CharacterProfile::valley(w.survivor().unwrap(), 15);
    w.enable_training(&profile).unwrap();
    w.spawn_monster(Point { x: 2, y: 0 }, "mon_fixture")
        .unwrap();
    w.enable_lua(&data.start_lua(&["test", "other"]).unwrap())
        .unwrap();
    let mut outcome = Outcome::Hit;
    for _ in 0..20 {
        outcome = w.apply(Action::Step(Direction::East));
        if outcome == Outcome::Killed {
            break;
        }
    }
    assert_eq!(outcome, Outcome::Killed);
    assert_eq!(messages(&w), ["test: a", "test: abc"]);
    let save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert_eq!(save["lua_storage"]["@avatar"]["trail"]["text"], "abc");
}

/// The map batch has no `results`, and each mod may replace vehicles. Give
/// both mods the same vehicle: the one with the lower priority runs last, so
/// its choice stands, whatever the load order says.
#[test]
fn the_last_map_replacement_of_the_shared_order_wins() {
    let f = Fixture::new();
    let replace = |id: &str, priority: i8, chair: &str| {
        f.script(
            id,
            "main.lua",
            &format!(
                "game.add_hook('on_mapgen_postprocess', {{priority = {priority},
                    fn = function(params)
                        gdebug.log_info('{chair} ' .. tostring(params.results))
                        for _, v in ipairs(params.map:get_vehicles()) do
                            params.map:replace_vehicle(v, '{chair}',
                                {{status = 0, locks = false}})
                        end
                    end}})"
            ),
        );
    };
    replace("test", 1, "first");
    replace("other", 5, "second");
    let data = f.data();
    let vehicle =
        |id: &str| json!({"type":"vehicle","id":id,"parts":[{"x":0,"y":0,"part":"frame"}]});
    let catalog = crt_core::vehicles::VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"rock","durability":40,"symbol":"#"},
            vehicle("sample"), vehicle("first"), vehicle("second"),
            {"type":"mapgen","om_terrain":"house","object":{"place_vehicles":
                [{"vehicle":"sample","x":3,"y":0,"chance":100,"status":1}]}}
        ])
        .to_string(),
    )
    .unwrap();
    for (wave, winner, said) in [
        (
            Some(Wave::CURRENT),
            "first",
            ["other: second nil", "test: first nil"],
        ),
        (None, "second", ["test: first nil", "other: second nil"]),
    ] {
        let mut w = world(&data, wave);
        w.enable_vehicles(&catalog, Calendar::default()).unwrap();
        w.enable_lua(&data.start_lua(&["test", "other"]).unwrap())
            .unwrap();
        assert_eq!(w.populate_vehicles("house", 42).unwrap(), vec![1]);
        assert_eq!(w.vehicle(1).unwrap().prototype, winner);
        assert_eq!(messages(&w), said);
    }
}

/// Save between two events of a new campaign, load, and go on. Both games
/// must show the same order and end with the same bytes. A changed priority
/// changes the scripts, so the save must not accept it.
#[test]
fn priorities_survive_a_reload() {
    let f = Fixture::new();
    let script = |id: &str, priority: i8, text: &str| {
        f.script(
            id,
            "main.lua",
            &format!(
                "local store = game.mod_storage[game.current_mod]
                store.seen = ''
                game.add_hook('on_game_load', {{priority = {priority}, fn = function()
                    store.seen = store.seen .. '{text}'
                    gdebug.log_info('{text}')
                end}})
                game.add_hook('on_game_save', function() end)"
            ),
        );
    };
    script("test", 0, "a");
    script("other", 5, "b");
    let data = f.data();
    let runtime = data.start_lua(&["test", "other"]).unwrap();
    let fresh = |runtime| {
        let mut w = world(&data, Some(Wave::CURRENT));
        w.enable_lua(runtime).unwrap();
        w
    };
    let mut w = fresh(&runtime);
    w.advance_time(500).unwrap();
    let save = w.snapshot().unwrap();
    let load = |save| {
        let mut copy = fresh(&runtime);
        copy.restore_snapshot(save, |_| unreachable!()).unwrap();
        copy
    };
    let mut copy = load(&save);
    assert_eq!(messages(&copy), ["other: b", "test: a"]);
    let mut twin = load(&save);
    for game in [&mut copy, &mut twin] {
        game.advance_time(1_000).unwrap();
    }
    let bytes = serde_json::to_vec(&copy.snapshot().unwrap()).unwrap();
    assert_eq!(
        bytes,
        serde_json::to_vec(&twin.snapshot().unwrap()).unwrap()
    );
    let again = load(&copy.snapshot().unwrap());
    let stored = serde_json::to_value(again.snapshot().unwrap()).unwrap();
    assert_eq!(stored["lua_storage"]["test"]["seen"]["text"], "aa");
    assert_eq!(stored["lua_storage"]["other"]["seen"]["text"], "bb");
    script("other", -5, "b");
    let changed = data.start_lua(&["test", "other"]).unwrap();
    assert_ne!(changed.hash(), runtime.hash());
    assert!(fresh(&changed)
        .restore_snapshot(&save, |_| unreachable!())
        .is_err());
}

/// What: verifies `game.hooks` is `nil` when `LUA_HOOK_BUS_REGISTRY` is closed
/// (`0.209.0`) and a table when open (`Wave::CURRENT`), while `game.add_hook`
/// still works on closed-gate campaigns, and guarded `on_character_reset_stats`
/// and skill display hooks stay inactive when the gate is closed.
/// Why: prevents mods guarded by `if game.hooks then` from activating on older
/// saves, altering `speed_bonus`, requiring `training`, or breaking save load.
/// How: loads guarded `on_monster_spawn`, `on_character_reset_stats`, and
/// `on_character_display_skill_action` scripts plus an `on_game_load` probe
/// under both `0.209.0` and `Wave::CURRENT`.
#[test]
fn game_hooks_is_gated_on_lua_hook_bus_registry() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        r#"
        if game.hooks then
            table.insert(game.hooks.on_monster_spawn, function()
                gdebug.log_info('exposed')
            end)
            table.insert(game.hooks.on_character_reset_stats, function(p)
                p.character:mod_speed_bonus(10)
            end)
        end
    "#,
    );
    f.script(
        "other",
        "main.lua",
        r#"
        game.add_hook('on_game_load', function() gdebug.log_info('hooks:' .. type(game.hooks)) end)
        if game.hooks then
            table.insert(game.hooks.on_character_display_skill_action, function() end)
        end
    "#,
    );
    let data = f.data();
    let old = Wave::of_release("0.209.0").unwrap();
    let mut old_w = world(&data, Some(old));
    old_w
        .spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
        .unwrap();
    old_w
        .enable_lua(&data.start_lua(&["test"]).unwrap())
        .unwrap();
    assert_eq!(old_w.speed(), 100);
    assert_eq!(messages(&old_w), Vec::<String>::new());
    let old_snap = serde_json::to_value(old_w.snapshot().unwrap()).unwrap();
    assert!(old_snap["lua_storage"].is_null());

    let mut cur_w = world(&data, Some(Wave::CURRENT));
    cur_w
        .spawn_monster(Point { x: 3, y: 0 }, "mon_fixture")
        .unwrap();
    cur_w
        .enable_lua(&data.start_lua(&["test"]).unwrap())
        .unwrap();
    assert_eq!(cur_w.speed(), 110);
    assert_eq!(messages(&cur_w), ["test: exposed"]);

    let rt = data.start_lua(&["other"]).unwrap();
    let mut probe = world(&data, Some(old));
    probe.enable_lua(&rt).unwrap();
    let probe_snap = serde_json::to_value(probe.snapshot().unwrap()).unwrap();
    assert!(probe_snap["lua_storage"]["@character"].is_null());
    let snap = probe.snapshot().unwrap();
    let mut loaded = world(&data, Some(old));
    loaded.enable_lua(&rt).unwrap();
    loaded.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(messages(&loaded), ["other: hooks:nil"]);
}

/// What: verifies `on_game_save` and `on_game_load` isolate Lua errors per hook
/// and per mod on both closed-gate (`0.209.0`) and shared-bus (`Wave::CURRENT`)
/// campaigns.
/// Why: BN logs save/load hook failures and finishes saving/loading instead of
/// aborting progress or refusing valid saves.
/// How: pairs a failing mod (`test`) that mutates storage before throwing with
/// a healthy mod (`other`), checking snapshot save/restore completes, `test`
/// retains its last committed storage, `other` commits, and load logs the error.
#[test]
fn save_and_load_hooks_isolate_errors_per_hook_and_mod() {
    let f = Fixture::new();
    f.script(
        "test",
        "main.lua",
        r#"
        local store = game.mod_storage[game.current_mod]
        store.val = 1
        game.add_hook('on_game_save', {priority = 10, fn = function()
            store.val = 99
            error('save boom')
        end})
        game.add_hook('on_game_load', {priority = 10, fn = function()
            store.val = 77
            error('load boom')
        end})
    "#,
    );
    f.script(
        "other",
        "main.lua",
        r#"
        local store = game.mod_storage[game.current_mod]
        store.saved = 0
        store.loaded = 0
        game.add_hook('on_game_save', function() store.saved = 2 end)
        game.add_hook('on_game_load', function()
            store.loaded = 3
            gdebug.log_info('other loaded')
        end)
    "#,
    );
    let data = f.data();
    let rt = data.start_lua(&["test", "other"]).unwrap();
    for wave in [Wave::of_release("0.209.0").unwrap(), Wave::CURRENT] {
        let mut w = world(&data, Some(wave));
        w.enable_lua(&rt).unwrap();
        let snap = w.snapshot().unwrap();
        let json = serde_json::to_value(&snap).unwrap();
        assert_eq!(json["lua_storage"]["test"]["val"]["integer"], 1);
        assert_eq!(json["lua_storage"]["other"]["saved"]["integer"], 2);

        let mut loaded = world(&data, Some(wave));
        loaded.enable_lua(&rt).unwrap();
        loaded.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        let msgs = messages(&loaded);
        assert!(msgs.iter().any(|m| m.contains("load boom")), "{msgs:?}");
        assert!(msgs.iter().any(|m| m == "other: other loaded"), "{msgs:?}");
        let resaved = serde_json::to_value(loaded.snapshot().unwrap()).unwrap();
        assert_eq!(resaved["lua_storage"]["test"]["val"]["integer"], 1);
        assert_eq!(resaved["lua_storage"]["other"]["loaded"]["integer"], 3);
    }
}
