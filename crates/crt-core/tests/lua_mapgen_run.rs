#![cfg(feature = "lua")]
//! Execution of `"method": "lua"` mapgen records via `game.mapgen_functions`.

use crt_core::{
    mods::ModIndex, overmap::SECTOR_SIZE, Catalog, FieldKind, MapLibrary, Neighbors, Point, Wave,
};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(mapgen_json: serde_json::Value, script: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-mapgen-run-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for id in ["base", "test"] {
            fs::create_dir_all(dir.join(id)).unwrap();
        }
        fs::write(
            dir.join("base/modinfo.json"),
            json!([
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_region_groundcover","name":"ground","symbol":".","move_cost":2,"flags":["FLAT"]},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT"]},
                {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,"flags":["FLAT"]},
                {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0},
                {"type":"furniture","id":"f_table","name":"table","symbol":"T","move_cost_mod":2,"flags":["FLAT"]},
                {"type":"furniture","id":"f_rubble","name":"rubble","symbol":"^","move_cost_mod":4},
                {"type":"trap","id":"tr_beartrap","name":"bear trap","color":"dark_gray","symbol":"^","visibility":2,"avoidance":8,"difficulty":3,"action":"beartrap"},
                {"type":"GENERIC","id":"rock","name":"rock","symbol":"*","color":"light_gray","volume":"100 ml","weight":"100 g"},
                {"type":"item_group","id":"ig_rocks","subtype":"collection","items":[{"item":"rock","prob":100}]},
                {"type":"MONSTER","id":"mon_test","name":"test","symbol":"z","hp":10,"speed":100},
                {"type":"monstergroup","id":"mg_test","monsters":[{"monster":"mon_test","freq":1000,"cost_multiplier":1}]},
                {"type":"mapgen","method":"json","om_terrain":"fallback_chunk","object":{"fill_ter":"t_dirt","rows":vec![".".repeat(SECTOR_SIZE.into()); SECTOR_SIZE.into()]}}
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("base/maps.json"),
            serde_json::to_string(&mapgen_json).unwrap(),
        )
        .unwrap();
        fs::write(
            dir.join("test/modinfo.json"),
            json!([{
                "type":"MOD_INFO","id":"test","name":"test",
                "dependencies":["base"],"lua_api_version":2
            }])
            .to_string(),
        )
        .unwrap();
        fs::write(dir.join("test/main.lua"), script).unwrap();
        Self(dir)
    }

    fn load(&self) -> (Catalog, MapLibrary) {
        ModIndex::discover(&self.0)
            .unwrap()
            .resolve(&["test"])
            .unwrap()
            .load_with_maps()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What: a `"method": "lua"` mapgen record runs its `game.mapgen_functions`
/// callback with `map` and `mapgendata` bindings, including `is_ot_match` with
/// both integer `2` and `OtMatchType.PREFIX`, items, spawns, fields, traps,
/// rubble, rotation, `points_in_radius`, and RNG.
/// Why: BN mods declare scripted mapgen with `"luamethod"` and rely on numeric
/// `ot_match_type` as well as `OtMatchType`.
/// How: attach a mod's runtime at the current wave, build the map with
/// neighbors, and inspect the resulting cells, placements, traps, and fields.
#[test]
fn lua_mapgen_draws_cells_items_spawns_fields_traps_and_rotates() {
    let script = r#"
        local leaked = 0
        game.mapgen_functions["draw_room"] = function(data, map)
            leaked = leaked + 1
            map:draw_fill_background("t_floor")
            assert(map:get_map_size() == 24)
            assert(map:get_map_size_in_submaps() == 2)
            assert(data:id():str() == "lua_room_north")
            assert(data:get_rotation() == 0)
            assert(data:get_rot_suffix() == "_north")
            assert(map.is_ot_match("forest", data:north(), 2))
            assert(map.is_ot_match("forest", data:north(), OtMatchType.PREFIX))
            assert(not map.is_ot_match("fore", data:north(), OtMatchType.PREFIX))
            assert(not map.is_ot_match("forest_north", data:north(), OtMatchType.EXACT))
            assert(map.is_ot_match("forest_thick", data:north(), OtMatchType.TYPE))
            map:set_ter_at(PointOmtMs.new(2, 3), TerId.new("t_wall"):int_id())
            assert(map:get_ter_at(PointOmtMs.new(2, 3)):str() == "t_wall")
            map:set_furn_at(PointOmtMs.new(4, 4), FurnId.new("f_table"))
            assert(map:get_furn_at(PointOmtMs.new(4, 4)):str() == "f_table")
            assert(map:has_flag_at("FLAT", PointOmtMs.new(4, 4)))
            assert(map:has_furn_flag_at("FLAT", PointOmtMs.new(4, 4)))
            assert(map:has_ter_flag_at("FLAT", PointOmtMs.new(4, 4)))
            map:make_rubble(PointOmtMs.new(5, 5), FurnId.new("f_rubble"), TerId.new("t_dirt"))
            map:create_item_at(PointOmtMs.new(6, 6), ItypeId.new("rock"), 1)
            map:create_item_at(PointOmtMs.new(6, 7), ItypeId.new("rock"), 1)
            map:clear_items_at(PointOmtMs.new(6, 7))
            map:place_items("ig_rocks", 100, PointOmtMs.new(7, 7), PointOmtMs.new(7, 7), true)
            map:place_spawns("mg_test", 1, PointOmtMs.new(8, 8), PointOmtMs.new(8, 8), 1.0, true)
            assert(map:add_field_at(PointOmtMs.new(9, 9), FieldTypeId.new("fd_smoke"), 2, TimeDuration.from_turns(5)))
            assert(map:add_field_at(PointOmtMs.new(9, 10), FieldTypeId.new("fd_smoke"), 1, 0))
            map:remove_field_at(PointOmtMs.new(9, 10), FieldTypeId.new("fd_smoke"))
            map:set_trap_at(PointOmtMs.new(10, 10), TrapId.new("tr_beartrap"))
            assert(map:get_trap_at(PointOmtMs.new(10, 10)):str() == "tr_beartrap")
            map:set_trap_at(PointOmtMs.new(10, 11), TrapId.new("tr_beartrap"))
            map:remove_trap_at(PointOmtMs.new(10, 11))
            assert(map:get_trap_at(PointOmtMs.new(10, 11)):str() == "tr_null")
            assert(#map:points_in_radius(PointOmtMs.new(1, 1), 1) == 9)
            local rx = gapi.rng(11, 13)
            local ry = math.random(11, 13)
            map:set_ter_at(PointOmtMs.new(rx, ry), TerId.new("t_dirt"))
            -- Module-local state stays isolated across calls because each call gets a fresh VM.
            assert(leaked == 1)
            map:rotate(1)
        end
    "#;
    let mapgen = json!([
        {"type":"mapgen","method":"lua","om_terrain":"lua_room_north","luamethod":"draw_room"}
    ]);
    let f = Fixture::new(mapgen, script);
    let (data, maps) = f.load();
    let runtime = data.start_lua(&["test"]).unwrap();
    maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
    let around = Neighbors::default()
        .with("north", "forest_thick_north")
        .with("east", "field")
        .with("south", "field")
        .with("west", "field");
    let first = maps
        .build_on(&data, "lua_room_north", 77, &around, 0)
        .unwrap();
    let second = maps
        .build_on(&data, "lua_room_north", 77, &around, 0)
        .unwrap();
    assert!(maps.take_mapgen_notices().is_empty());
    // rotate(1) turns (x, y) to (23 - y, x).
    let rot = |x: u16, y: u16| Point { x: 23 - y, y: x };
    assert_eq!(first.map.at(rot(2, 3)).unwrap().terrain.id, "t_wall");
    assert_eq!(
        first.map.at(rot(4, 4)).unwrap().furniture.unwrap().id,
        "f_table"
    );
    assert_eq!(first.map.at(rot(5, 5)).unwrap().terrain.id, "t_dirt");
    assert_eq!(
        first.map.at(rot(5, 5)).unwrap().furniture.unwrap().id,
        "f_rubble"
    );
    assert_eq!(first.map.initial_fields().len(), 1);
    assert_eq!(first.map.initial_fields()[0].kind, FieldKind::Smoke);
    assert_eq!(first.map.initial_fields()[0].position, rot(9, 9));
    assert_eq!(first.map.initial_traps().len(), 1);
    assert_eq!(first.map.initial_traps()[0].id, "tr_beartrap");
    assert_eq!(first.map.initial_traps()[0].position, rot(10, 10));
    assert!(first
        .spawns
        .iter()
        .any(|s| s.id == "rock" && s.position == rot(6, 6)));
    assert!(!first.spawns.iter().any(|s| s.position == rot(6, 7)));
    assert!(first
        .spawns
        .iter()
        .any(|s| s.id == "rock" && s.position == rot(7, 7)));
    assert!(first
        .spawns
        .iter()
        .any(|s| s.id == "mon_test" && s.position == rot(8, 8)));
    assert_eq!(first.spawns, second.spawns);
    assert_eq!(
        (0..SECTOR_SIZE)
            .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
            .map(|p| first.map.at(p).unwrap().terrain.id.as_str())
            .collect::<Vec<_>>(),
        (0..SECTOR_SIZE)
            .flat_map(|y| (0..SECTOR_SIZE).map(move |x| Point { x, y }))
            .map(|p| second.map.at(p).unwrap().terrain.id.as_str())
            .collect::<Vec<_>>()
    );
}

/// What: a failing mapgen function records a notice and falls back to a JSON
/// record when one exists, or returns an error when no JSON record exists.
/// Why: broken mod scripts must be reported without crashing maps that have a
/// fallback, and older waves must never attach or run scripted mapgen.
/// How: test both a fallback map and a script-only map, plus old waves.
#[test]
fn failing_and_gated_lua_mapgen() {
    let script = r#"
        game.mapgen_functions["boom"] = function(data, map)
            error("kaboom")
        end
    "#;
    let mapgen = json!([
        {"type":"mapgen","method":"lua","om_terrain":"with_fallback","luamethod":"boom","weight":1000},
        {"type":"mapgen","method":"json","om_terrain":"with_fallback","weight":1,"object":{"fill_ter":"t_dirt","rows":vec![".".repeat(SECTOR_SIZE.into()); SECTOR_SIZE.into()]}},
        {"type":"mapgen","method":"lua","om_terrain":"only_lua","luamethod":"boom"}
    ]);
    let f = Fixture::new(mapgen, script);
    let (data, maps) = f.load();
    let runtime = data.start_lua(&["test"]).unwrap();

    // Closed gate: older releases never attach scripted mapgen.
    for old in [None, Wave::of_release("0.209.0")] {
        maps.attach_mapgen(Some(&runtime), old);
        let built = maps.build_populated(&data, "with_fallback", 1).unwrap();
        assert_eq!(
            built.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
            "t_dirt"
        );
        assert!(!maps.has_map(&data, "only_lua"));
        assert!(maps.take_mapgen_notices().is_empty());
    }

    // Open gate: script runs, fails, records notices, falls back or errors.
    maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
    assert!(maps.has_map(&data, "only_lua"));
    let err = maps
        .build_populated(&data, "only_lua", 1)
        .unwrap_err()
        .to_string();
    assert!(err.contains("kaboom"), "{err}");
    let notices = maps.take_mapgen_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("boom") && notices[0].contains("kaboom"));

    let fallback = maps.build_populated(&data, "with_fallback", 1).unwrap();
    assert_eq!(
        fallback.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
        "t_dirt"
    );
    let notices = maps.take_mapgen_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("kaboom"), "{notices:?}");
}

/// What: `data:generate` draws a JSON record, handles self-generation without
/// stack overflow, enforces `MAX_DEPTH` on mutual recursion, and `data:nest`
/// overlays a nested mapgen chunk.
/// Why: scripted mapgen must not bypass depth limits or recurse via `self.id`.
/// How: run a mod with a nested chunk, a self-generating map with a JSON
/// fallback, and two mutually recursive Lua mapgen ids.
#[test]
fn lua_mapgen_generate_depth_limit_and_nest() {
    let script = r#"
        game.mapgen_functions["draw_self"] = function(data, map)
            data:generate("self_gen")
            map:set_ter_at(PointOmtMs.new(1, 1), TerId.new("t_wall"))
        end
        game.mapgen_functions["draw_nested"] = function(data, map)
            map:draw_fill_background("t_floor")
            data:nest("mini_chunk", PointRelMs.new(2, 2))
        end
        game.mapgen_functions["draw_ping"] = function(data, map)
            data:generate("pong")
        end
        game.mapgen_functions["draw_pong"] = function(data, map)
            data:generate("ping")
        end
    "#;
    let mapgen = json!([
        {"type":"mapgen","method":"json","nested_mapgen_id":"mini_chunk","object":{"mapgensize":[2,2],"rows":["##",".."],"terrain":{"#":"t_wall",".":"t_dirt"}}},
        {"type":"mapgen","method":"lua","om_terrain":"self_gen","luamethod":"draw_self","weight":1000},
        {"type":"mapgen","method":"json","om_terrain":"self_gen","weight":1,"object":{"fill_ter":"t_dirt","rows":vec![".".repeat(SECTOR_SIZE.into()); SECTOR_SIZE.into()]}},
        {"type":"mapgen","method":"lua","om_terrain":"with_nest","luamethod":"draw_nested"},
        {"type":"mapgen","method":"lua","om_terrain":"ping","luamethod":"draw_ping"},
        {"type":"mapgen","method":"lua","om_terrain":"pong","luamethod":"draw_pong"}
    ]);
    let f = Fixture::new(mapgen, script);
    let (data, maps) = f.load();
    let runtime = data.start_lua(&["test"]).unwrap();
    maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));

    let self_built = maps.build_populated(&data, "self_gen", 3).unwrap();
    assert_eq!(
        self_built.map.at(Point { x: 0, y: 0 }).unwrap().terrain.id,
        "t_dirt"
    );
    assert_eq!(
        self_built.map.at(Point { x: 1, y: 1 }).unwrap().terrain.id,
        "t_wall"
    );
    assert!(maps.take_mapgen_notices().is_empty());

    let nested = maps.build_populated(&data, "with_nest", 4).unwrap();
    assert_eq!(
        nested.map.at(Point { x: 2, y: 2 }).unwrap().terrain.id,
        "t_wall"
    );
    assert_eq!(
        nested.map.at(Point { x: 3, y: 3 }).unwrap().terrain.id,
        "t_dirt"
    );
    assert!(maps.take_mapgen_notices().is_empty());

    let err = maps
        .build_populated(&data, "ping", 5)
        .unwrap_err()
        .to_string();
    assert!(err.contains("nest too deeply"), "{err}");
    let notices = maps.take_mapgen_notices();
    assert!(!notices.is_empty());
    assert!(notices.iter().any(|n| n.contains("nest too deeply")));
}

/// What: a world built from a scripted Lua map saves and restores identically.
/// Why: scripted maps must be deterministic so reload matches the live world.
/// How: generate the map twice with the same seed, snapshot the first `World`,
/// restore onto the second, and compare terrain, traps, fields, and bytes.
#[test]
fn lua_mapgen_world_round_trips_through_snapshot() {
    let script = r#"
        game.mapgen_functions["saved_room"] = function(data, map)
            map:draw_fill_background("t_floor")
            map:set_ter_at(PointOmtMs.new(3, 4), TerId.new("t_wall"))
            map:set_furn_at(PointOmtMs.new(4, 4), FurnId.new("f_table"))
            map:create_item_at(PointOmtMs.new(5, 4), ItypeId.new("rock"), 1)
            map:set_trap_at(PointOmtMs.new(6, 4), TrapId.new("tr_beartrap"))
            map:add_field_at(PointOmtMs.new(7, 4), FieldTypeId.new("fd_smoke"), 2, 0)
        end
    "#;
    let mapgen = json!([
        {"type":"mapgen","method":"lua","om_terrain":"saved_room","luamethod":"saved_room"}
    ]);
    let f = Fixture::new(mapgen, script);
    let (data, maps) = f.load();
    let runtime = data.start_lua(&["test"]).unwrap();
    maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));

    let make = || {
        let drawn = maps.build_populated(&data, "saved_room", 99).unwrap();
        let mut w = crt_core::World::from_sector(drawn, 99).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    };
    let w = make();
    let saved = w.snapshot().unwrap();
    let mut copy = make();
    copy.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(
        copy.map().at(Point { x: 3, y: 4 }).unwrap().terrain.id,
        "t_wall"
    );
    assert_eq!(
        copy.map()
            .at(Point { x: 4, y: 4 })
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_table"
    );
    assert!(copy.items_at(Point { x: 5, y: 4 }).len() == 1);
    assert_eq!(copy.map().initial_traps()[0].position, Point { x: 6, y: 4 });
    assert_eq!(
        copy.map().initial_fields()[0].position,
        Point { x: 7, y: 4 }
    );
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&saved).unwrap()
    );
}

/// What: a Lua-only `mapgen_functions` om_terrain (no JSON rule record) is
/// reported by `MapLibrary::has_ruled` only while attached and generated by
/// `MapLibrary::build_on`. Why: `world/bn_save/nearby/generate.rs:296` checks
/// `has_ruled` before calling `build_on`; unapproved/detached (guest lobby)
/// libraries must never invoke Lua mapgen functions.
#[test]
fn lua_mapgen_has_ruled_and_build_on_require_attached_runtime() {
    let script = r#"
        game.mapgen_functions["lua_only_site"] = function(data, map)
            map:draw_fill_background("t_floor")
            map:set_ter_at(PointOmtMs.new(2, 2), TerId.new("t_wall"))
        end
    "#;
    let mapgen = json!([
        {"type":"mapgen","method":"lua","om_terrain":"lua_only_site","luamethod":"lua_only_site"}
    ]);
    let f = Fixture::new(mapgen, script);
    let (data, maps) = f.load();
    // Unattached (e.g. guest lobby with Lua strictly OFF): not ruled and errors.
    assert!(!maps.has_ruled(&data, "lua_only_site"));
    assert!(maps
        .build_on(&data, "lua_only_site", 7, &Neighbors::default(), 0)
        .is_err());

    // Attached runtime on Wave 17: ruled and generated by Lua.
    let runtime = data.start_lua(&["test"]).unwrap();
    maps.attach_mapgen(Some(&runtime), Some(Wave::CURRENT));
    assert!(maps.has_ruled(&data, "lua_only_site"));
    let drawn = maps
        .build_on(&data, "lua_only_site", 7, &Neighbors::default(), 0)
        .unwrap();
    assert_eq!(
        drawn.map.at(Point { x: 2, y: 2 }).unwrap().terrain.id,
        "t_wall"
    );

    // Detaching restores OFF behavior immediately.
    maps.attach_mapgen(None, None);
    assert!(!maps.has_ruled(&data, "lua_only_site"));
}
