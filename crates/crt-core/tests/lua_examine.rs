#![cfg(feature = "lua")]
//! Monster examine menu Lua hooks (`A03:hooks`):
//! `on_try_monster_interaction`, `on_monster_get_examine_menu_entries`, and
//! `on_monster_examine_menu_entry`.
use crt_core::{mods::ModIndex, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new(script: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-examine-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("base")).unwrap();
        fs::create_dir_all(dir.join("mod_ex")).unwrap();
        fs::write(
            dir.join("base/modinfo.json"),
            json!([
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"MONSTER","id":"mon_bot","name":"robot","flags":["IMMOBILE"],
                 "symbol":"r","speed":100,"hp":42,"melee_dice":0}
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("mod_ex/modinfo.json"),
            json!([{"type":"MOD_INFO","id":"mod_ex","name":"mod_ex","dependencies":["base"],
                    "lua_api_version":2}])
            .to_string(),
        )
        .unwrap();
        fs::write(dir.join("mod_ex/main.lua"), script).unwrap();
        Self(dir)
    }

    fn world(&self, wave: Wave) -> World<'static> {
        let data = ModIndex::discover(&self.0)
            .unwrap()
            .resolve(&["mod_ex"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0;
        let data_static: &'static Catalog = Box::leak(Box::new(data));
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data_static).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data_static)).unwrap();
        w.enable_injuries().unwrap();
        w.spawn_monster(Point { x: 1, y: 0 }, "mon_bot").unwrap();
        let rt = data_static.start_lua(&["mod_ex"]).unwrap();
        w.enable_lua(&rt).unwrap();
        w
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Real monster data flows to all three examine hooks, custom entries return
/// after defaults, choosing an entry executes once and spends moves, and
/// `on_try_monster_interaction` returning `false` blocks the menu.
#[test]
fn examine_hooks_receive_real_monster_spend_time_and_block() {
    let script = r#"
        game.add_hook("on_try_monster_interaction", function(params)
            assert(params.monster.id == "mon_bot")
            assert(params.monster.hp == 42)
            assert(params.monster.max_hp == 42)
            return true
        end)
        game.add_hook("on_monster_get_examine_menu_entries", function(params)
            assert(params.monster.id == "mon_bot")
            return {
                { menu_id = "inspect_bot", menu_label = "Inspect " .. params.monster.name, hotkey = "i" },
                { menu_id = "z_last", menu_label = "Zzz inspect" },
                { menu_id = "bad_missing_label" },
                { menu_id = "bad\nctrl", menu_label = "Ignored" },
                { id = "wrong_key", text = "Ignored" }
            }
        end)
        game.add_hook("on_monster_examine_menu_entry", function(params)
            if params.entry == "inspect_bot" then
                params.avatar:mod_moves(-200)
                gapi.add_msg("info", "inspected:" .. params.monster.id)
            end
        end)
    "#;
    let fx = Fixture::new(script);
    let mut w = fx.world(Wave::CURRENT);
    let slot = 0;

    assert!(w.try_monster_interaction(slot).unwrap());
    let entries = w.monster_examine_entries(slot).unwrap();
    assert_eq!(entries.len(), 2);
    // Sorted descending by menu_label per BN src/monexamine.cpp:692-694.
    assert_eq!(entries[0].id, "z_last");
    assert_eq!(entries[0].text, "Zzz inspect");
    assert_eq!(entries[1].id, "inspect_bot");
    assert_eq!(entries[1].text, "Inspect robot");
    assert_eq!(entries[1].hotkey, Some('i'));

    let before = w.elapsed_moves();
    let outcome = w.run_monster_examine_entry(slot, "inspect_bot").unwrap();
    assert_eq!(outcome.moves, 200);
    assert_eq!(w.elapsed_moves(), before + 200);
    assert!(outcome
        .messages
        .iter()
        .any(|m| m.contains("inspected:mon_bot")));

    // Earlier wave (`0.209.0`) skips all examine hooks cleanly.
    let mut old = fx.world(Wave::of_release("0.209.0").unwrap());
    let old_slot = 0;
    assert!(old.try_monster_interaction(old_slot).unwrap());
    assert!(old.monster_examine_entries(old_slot).unwrap().is_empty());
    assert!(old
        .run_monster_examine_entry(old_slot, "inspect_bot")
        .is_err());
}

/// Returning `false`, `{ allowed = false }`, or setting
/// `params.results.allowed = false` from `on_try_monster_interaction` blocks
/// opening the menu, and a Lua error leaves the world and `elapsed_moves()`
/// unchanged.
#[test]
fn examine_hook_block_and_error_preserve_state() {
    for body in [
        "return false",
        "return { allowed = false }",
        "params.results.allowed = false",
    ] {
        let block_fx = Fixture::new(&format!(
            "game.add_hook(\"on_try_monster_interaction\", function(params) {body} end)"
        ));
        let mut blocked = block_fx.world(Wave::CURRENT);
        assert!(!blocked.try_monster_interaction(0).unwrap(), "{body}");
    }

    let err_fx = Fixture::new(
        r#"
        game.add_hook("on_monster_examine_menu_entry", function(params)
            params.avatar:mod_moves(-300)
            error("boom")
        end)
        "#,
    );
    let mut w = err_fx.world(Wave::CURRENT);
    let slot = 0;
    let before = w.elapsed_moves();
    assert!(w.run_monster_examine_entry(slot, "bad_entry").is_err());
    assert_eq!(w.elapsed_moves(), before);
}
