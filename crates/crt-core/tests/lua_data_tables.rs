#![cfg(feature = "lua")]
//! BN's Lua data tables for spells and mutations, and the hook of monster
//! evolution, each reached by the action of the game that BN calls them from.
use crt_core::{
    mods::ModIndex, Action, Catalog, MapSpec, Point, Survivor, Wave, World, MOVES_PER_TURN,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

/// A core mod with a spell, a power and a young monster, and one mod that
/// runs `script`.
struct Mods(PathBuf);

impl Mods {
    fn new(script: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-data-tables-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("base")).unwrap();
        fs::create_dir_all(dir.join("tables")).unwrap();
        fs::write(
            dir.join("base/modinfo.json"),
            json!([
                {"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
                 "flags":["TRANSPARENT"]},
                {"type":"skill","id":"melee","name":"melee","description":"x"},
                {"type":"MONSTER","id":"adult","name":"adult","symbol":"a","hp":20,"speed":0,
                 "flags":["IMMOBILE"]},
                {"type":"MONSTER","id":"kit","name":"kit","symbol":"k","hp":10,"speed":0,
                 "flags":["IMMOBILE"],"upgrades":{"age_grow":1,"into":"adult"}},
                {"type":"MONSTER","id":"other","name":"other","symbol":"o","hp":30,"speed":0,
                 "flags":["IMMOBILE"]},
                {"type":"mutation","id":"GLOWER","name":"glower","points":1,"description":"x",
                 "active":true,"lumination":[["torso",20]]}
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            dir.join("base/spells.json"),
            r#"[{"type":"SPELL","id":"test_spark","name":"spark","description":"spark",
                "valid_targets":["self"],"effect":"recover_energy","effect_str":"MANA",
                "min_damage":1,"max_damage":1,"base_casting_time":100,"base_energy_cost":0,
                "energy_source":"MANA","difficulty":0,"max_level":1}]"#,
        )
        .unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/effects.json"),
            dir.join("base/effects.json"),
        )
        .unwrap();
        fs::write(
            dir.join("tables/modinfo.json"),
            json!([{"type":"MOD_INFO","id":"tables","name":"tables","dependencies":["base"],
                    "lua_api_version":2}])
            .to_string(),
        )
        .unwrap();
        fs::write(dir.join("tables/main.lua"), script).unwrap();
        Self(dir)
    }

    fn data(&self) -> Catalog {
        let mut data = ModIndex::discover(&self.0)
            .unwrap()
            .resolve(&["tables"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0;
        data.load_spells(&self.0.join("base")).unwrap();
        data
    }
}

impl Drop for Mods {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn map<'a>(data: &'a Catalog) -> World<'a> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn world<'a>(data: &'a Catalog, wave: Option<Wave>) -> World<'a> {
    let mut w = map(data);
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

fn said(w: &World<'_>) -> Vec<String> {
    w.lua_messages().map(str::to_owned).collect()
}

const SPELL: &str = r#"
game.spell_functions.test_spark = {
    on_try_cast = function(p)
        local store = game.mod_storage[game.current_mod]
        store.tries = (store.tries or 0) + 1
        gdebug.log_info("try " .. p.spell.id .. " " .. tostring(p.char:is_avatar()))
        return store.tries > 1
    end,
    on_cast = function(p)
        gdebug.log_info("cast " .. p.spell.id .. " " .. p.target_pos.x)
    end,
}
"#;

/// What: `on_try_cast` returning false stops a cast, and `on_cast` follows a
/// cast that happened. How: cast twice; the mod refuses the first.
#[test]
fn casting_a_spell_asks_and_tells_the_mod() {
    let mods = Mods::new(SPELL);
    let data = mods.data();
    let mut w = world(&data, Some(Wave::CURRENT));
    w.enable_magic(10, &[("test_spark", 0)]).unwrap();
    w.enable_lua(&data.start_lua(&["tables"]).unwrap()).unwrap();
    let here = w.player();
    let before = w.elapsed_moves();
    assert!(w.cast_spell("test_spark", here).is_err());
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(said(&w), ["tables: try test_spark true"]);
    w.cast_spell("test_spark", here).unwrap();
    assert_eq!(
        said(&w),
        [
            "tables: try test_spark true",
            "tables: try test_spark true",
            "tables: cast test_spark 0",
        ]
    );
}

const POWER: &str = r#"
local function tell(what)
    return function(p)
        gdebug.log_info(what .. " " .. p.trait_id:str() .. " " .. tostring(p.user:is_avatar()))
    end
end
game.mutation_functions.GLOWER = {
    on_gain = tell("gain"), on_loss = tell("loss"),
    on_activate = tell("on"), on_deactivate = tell("off"),
}
"#;

/// A trait that arrives after the script is loaded counts as gained.
fn power(data: &Catalog) -> World<'_> {
    let mut w = world(data, Some(Wave::CURRENT));
    w.enable_lua(&data.start_lua(&["tables"]).unwrap()).unwrap();
    w.enable_mutations(&["GLOWER"]).unwrap();
    w.enable_needs().unwrap();
    w.enable_mutation_progression().unwrap();
    w.enable_mutation_powers().unwrap();
    w
}

/// What: a gained power and each use of it reach the mod once, and loading a
/// save does not report them again. How: grant a trait after the script
/// is loaded, pass a turn, switch it on, reload, and switch it off.
#[test]
fn a_power_tells_the_mod_of_gain_use_and_stop() {
    let mods = Mods::new(POWER);
    let data = mods.data();
    let mut w = power(&data);
    w.apply(Action::Wait);
    w.use_mutation("GLOWER").unwrap();
    assert_eq!(
        said(&w),
        ["tables: gain GLOWER true", "tables: on GLOWER true"]
    );
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = power(&data);
    copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    copy.apply(Action::Wait);
    assert!(said(&copy).is_empty(), "{:?}", said(&copy));
    copy.use_mutation("GLOWER").unwrap();
    assert_eq!(said(&copy), ["tables: off GLOWER true"]);
}

const EVOLVE: &str = r#"
game.add_hook("on_monster_try_evolve", function(p)
    gdebug.log_info("evolve " .. p.from .. " " .. p.into)
    return false
end)
"#;

/// What: a monster that would grow up asks `on_monster_try_evolve`, and stays
/// as it is when refused. How: let more than a day pass beside a young one,
/// with and without the script.
#[test]
fn a_refused_monster_does_not_evolve() {
    for (script, expected) in [(EVOLVE, "kit"), ("", "adult")] {
        let mods = Mods::new(script);
        let data = mods.data();
        let mut w = world(&data, Some(Wave::CURRENT));
        w.enable_lifecycle(51).unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "kit").unwrap();
        if !script.is_empty() {
            w.enable_lua(&data.start_lua(&["tables"]).unwrap()).unwrap();
        }
        w.advance_time(25 * 3600 * MOVES_PER_TURN).unwrap();
        let kinds: Vec<_> = w
            .monsters()
            .iter()
            .map(|m| m.kind.id().to_owned())
            .collect();
        assert_eq!(kinds, [expected]);
        assert_eq!(!said(&w).is_empty(), !script.is_empty(), "{:?}", said(&w));
    }
}

const EVOLVE_OTHER: &str = r#"
game.add_hook("on_monster_try_evolve", function(p)
    return { into = MonsterTypeId.new("other") }
end)
"#;

/// What: a hook may name the form that the monster takes, and save/restore
/// keeps that form. How: the script names a third monster while the young one
/// grows up, then the world is saved and restored.
#[test]
fn a_hook_names_the_new_form() {
    let mods = Mods::new(EVOLVE_OTHER);
    let data = mods.data();
    let fresh = || {
        let mut w = world(&data, Some(Wave::CURRENT));
        w.enable_lifecycle(51).unwrap();
        w.spawn_monster(Point { x: 2, y: 0 }, "kit").unwrap();
        w.enable_lua(&data.start_lua(&["tables"]).unwrap()).unwrap();
        w
    };
    let mut w = fresh();
    w.advance_time(25 * 3600 * MOVES_PER_TURN).unwrap();
    let kinds: Vec<_> = w.monsters().iter().map(|m| m.kind.id()).collect();
    assert_eq!(kinds, ["other"]);
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = fresh();
    copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    let kinds: Vec<_> = copy.monsters().iter().map(|m| m.kind.id()).collect();
    assert_eq!(kinds, ["other"]);
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        saved
    );
}

/// What: the traits that a new survivor starts with reach `on_gain` once, not
/// again on restore or later wait, and never in a released wave. How: start a
/// world with `enable_lua`, restore into a world initialized with
/// `enable_lua_for_restore`, wait, and compare with a `0.209.0` world.
#[test]
fn starting_traits_reach_the_mod() {
    let mods = Mods::new(POWER);
    let data = mods.data();
    let holder = |wave: Wave, restoring: bool| {
        let mut w = world(&data, Some(wave));
        w.enable_mutations(&["GLOWER"]).unwrap();
        w.enable_needs().unwrap();
        w.enable_mutation_progression().unwrap();
        w.enable_mutation_powers().unwrap();
        let runtime = data.start_lua(&["tables"]).unwrap();
        if restoring {
            w.enable_lua_for_restore(&runtime).unwrap();
        } else {
            w.enable_lua(&runtime).unwrap();
        }
        w
    };
    let w = holder(Wave::CURRENT, false);
    assert_eq!(said(&w), ["tables: gain GLOWER true"]);
    let saved = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut copy = holder(Wave::CURRENT, true);
    assert!(said(&copy).is_empty(), "{:?}", said(&copy));
    copy.restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| unreachable!())
        .unwrap();
    assert!(said(&copy).is_empty(), "{:?}", said(&copy));
    copy.apply(Action::Wait);
    assert!(said(&copy).is_empty(), "{:?}", said(&copy));

    let old = holder(Wave::of_release("0.209.0").unwrap(), false);
    assert!(said(&old).is_empty(), "{:?}", said(&old));
}

/// What: a game of a released wave calls no table entry. How: cast with the
/// spell mod in a world without the current wave.
#[test]
fn released_waves_never_call_the_tables() {
    let mods = Mods::new(SPELL);
    let data = mods.data();
    let mut w = world(&data, Wave::of_release("0.209.0"));
    w.enable_magic(10, &[("test_spark", 0)]).unwrap();
    w.enable_lua(&data.start_lua(&["tables"]).unwrap()).unwrap();
    let here = w.player();
    w.cast_spell("test_spark", here).unwrap();
    assert!(said(&w).is_empty(), "{:?}", said(&w));
}
