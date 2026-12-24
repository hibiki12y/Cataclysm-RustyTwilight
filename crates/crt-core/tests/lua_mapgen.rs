#![cfg(feature = "lua")]
//! The list of Lua mapgen functions and `on_make_mapgen_factory_list`.
use crt_core::{mods::ModIndex, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

/// A floor and the mods `test` and `other`, which load in this order.
struct Fixture(PathBuf);
impl Fixture {
    fn new(test: &str, other: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-mapgen-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for id in ["base", "test", "other"] {
            fs::create_dir_all(dir.join(id)).unwrap();
        }
        fs::write(
            dir.join("base/modinfo.json"),
            r#"[{"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        for (id, needs, script) in [("test", "base", test), ("other", "test", other)] {
            fs::write(
                dir.join(id).join("modinfo.json"),
                json!([{"type":"MOD_INFO","id":id,"name":id,"dependencies":[needs],
                        "lua_api_version":2}])
                .to_string(),
            )
            .unwrap();
            fs::write(dir.join(id).join("main.lua"), script).unwrap();
        }
        Self(dir)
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
        serde_json::from_value(json!({"rows": ["."], "fill_ter": "t_floor"})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w
}

fn messages(w: &World) -> Vec<String> {
    w.lua_messages().map(str::to_owned).collect()
}

fn start<'a>(data: &'a Catalog, wave: Option<Wave>, mods: &[&str]) -> World<'a> {
    let mut w = world(data, wave);
    w.enable_lua(&data.start_lua(mods).unwrap()).unwrap();
    w
}

const DRAW: &str = r#"
    local floor = "data:hidden_in_a_string()"
    -- data:fill_groundcover() in a comment does nothing
    --[[ map:destroy( p ) ]]
    local own = { new = function() end }
    game.mapgen_functions["b_cave"] = function(data, map)
        if map.is_ot_match("road", data:east(), 1) then map:rotate(1) end
        map:set_ter_at(PointOmtMs.new(0, gapi.rng(0, 2)), TerId.new("t_floor"):int_id())
        gapi.add_msg("x")
        math.floor(1.5)
    end
    game.mapgen_functions["a_pit"] = function() end
"#;

/// What: each mapgen function is named, and each API that it calls and CRT
/// lacks, but not what CRT has or what is only a comment or a string.
/// Why: the player must learn which part of a mod does nothing.
/// How: a mod with two functions and no hook. Read the messages.
#[test]
fn missing_mapgen_api_is_named() {
    let f = Fixture::new(DRAW, "");
    let data = f.data();
    let w = start(&data, Some(Wave::CURRENT), &["test"]);
    assert_eq!(
        messages(&w),
        [
            "Lua: test: CRT does not run these mapgen functions: a_pit, b_cave",
            "Lua: test: mapgen API that CRT lacks: PointOmtMs.new, TerId.new, data:east, \
             gapi.rng, map.is_ot_match, map:rotate, map:set_ter_at",
        ]
    );
}

/// What: the hook runs once when the list is made, with a `results` set that
/// all mods fill, as BN's preload does.
/// Why: a second run would repeat what a mod does in it.
/// How: two mods add ids and log the size of the set. Let time pass.
#[test]
fn the_factory_list_hook_runs_once() {
    let hook = |id: &str| {
        format!(
            "game.add_hook('on_make_mapgen_factory_list', function(params)
                 params.results:insert(#params.results + 1, '{id}')
                 params.results:insert(#params.results + 1, 'shared')
                 gdebug.log_info('ids ' .. #params.results)
             end)"
        )
    };
    let f = Fixture::new(&hook("one"), &hook("two"));
    let data = f.data();
    let mut w = start(&data, Some(Wave::CURRENT), &["test", "other"]);
    let said = ["test: ids 2", "other: ids 3"];
    assert_eq!(messages(&w), said);
    assert!(w.lua_waiting_hooks().is_empty());
    w.advance_time(10_000).unwrap();
    assert_eq!(messages(&w), said);
}

/// What: a hook that fails is reported and the campaign still starts.
/// Why: BN reports the error and goes on.
/// How: the first mod raises an error, the second still runs.
#[test]
fn a_failing_factory_list_hook_is_reported() {
    let f = Fixture::new(
        "game.add_hook('on_make_mapgen_factory_list', function() error('boom') end)",
        "game.add_hook('on_make_mapgen_factory_list', function() gdebug.log_info('ran') end)",
    );
    let data = f.data();
    let w = start(&data, Some(Wave::CURRENT), &["test", "other"]);
    let said = messages(&w);
    assert!(said[0].contains("boom"), "{said:?}");
    assert_eq!(said[1], "other: ran");
}

/// What: a resumed campaign makes the list again and says it once.
/// Why: a load replaces the messages of the start.
/// How: save after some time, then restore into a new start of the same mod.
#[test]
fn a_resumed_campaign_names_the_functions_once() {
    let script = format!(
        "{DRAW}\ngame.add_hook('on_make_mapgen_factory_list', function() \
         gdebug.log_info('listed') end)"
    );
    let f = Fixture::new(&script, "");
    let data = f.data();
    let mut w = start(&data, Some(Wave::CURRENT), &["test"]);
    w.advance_time(10_000).unwrap();
    let said = messages(&w);
    assert_eq!(said.len(), 3);
    let save = w.snapshot().unwrap();
    let mut copy = start(&data, Some(Wave::CURRENT), &["test"]);
    copy.restore_snapshot(&save, |_| unreachable!()).unwrap();
    assert_eq!(messages(&copy), said);
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        serde_json::to_vec(&save).unwrap()
    );
}

/// What: an older campaign hears nothing and saves no Lua state.
/// Why: released saves must replay unchanged and keep their bytes.
/// How: a mod with functions only, and a mod with the hook, in old waves.
#[test]
fn an_older_campaign_does_not_change() {
    let f = Fixture::new(
        DRAW,
        "game.add_hook('on_make_mapgen_factory_list', function() error('called') end)",
    );
    let data = f.data();
    for wave in [None, Wave::of_release("0.209.0")] {
        let w = start(&data, wave, &["test"]);
        assert!(messages(&w).is_empty());
        let save = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        assert!(save.get("lua_storage").is_none(), "{save}");
        let w = start(&data, wave, &["other"]);
        assert!(messages(&w).is_empty());
        assert_eq!(
            w.lua_waiting_hooks(),
            [("other", vec!["on_make_mapgen_factory_list"])]
        );
    }
}
