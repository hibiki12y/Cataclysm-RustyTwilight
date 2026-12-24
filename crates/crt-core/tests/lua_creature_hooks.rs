#![cfg(feature = "lua")]
//! End-to-end checks for the 18 `lua-creature-hooks` lifecycle hooks.
use crt_core::{mods::ModIndex, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-lua-creature-hooks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        for id in ["base", "test"] {
            fs::create_dir(dir.join(id)).unwrap();
        }
        fs::write(
            dir.join("base/modinfo.json"),
            r#"[
            {"type":"MOD_INFO","id":"base","name":"base","core":true},
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"skill","id":"melee","name":"melee","description":"x"},
            {"type":"MONSTER","id":"mon_walker","name":"walker","symbol":"z",
             "default_faction":"zombie","flags":["SEES"],"vision_day":40,"vision_night":40,
             "speed":100,"hp":10,"melee_dice":1,"melee_dice_sides":2,"aggression":100,"morale":100},
            {"type":"MONSTER","id":"mon_fragile","name":"fragile","flags":["IMMOBILE"],
             "symbol":"f","speed":100,"hp":1,"melee_dice":0},
            {"type":"SPELL","id":"test_spark","name":"spark","description":"spark",
             "valid_targets":["self"],"effect":"attack","effect_str":"NONE",
             "min_damage":0,"max_damage":0,"base_casting_time":100,"base_energy_cost":0,
             "energy_source":"MANA","difficulty":0,"max_level":1}
        ]"#,
        )
        .unwrap();
        fs::write(
            dir.join("test/modinfo.json"),
            json!([{"type":"MOD_INFO","id":"test","name":"test","dependencies":["base"],
                    "lua_api_version":2}])
            .to_string(),
        )
        .unwrap();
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

fn world(data: &Catalog, wave: Option<Wave>) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......."],"fill_ter":"t_floor"})).unwrap();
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

/// Checks: all 18 creature hooks are gated behind the current wave.
/// Why: released campaigns must report them as waiting and never invoke them.
/// How: register every hook name in one mod and compare `lua_waiting_hooks()`
/// between `None`, `0.209.0`, and `Wave::CURRENT`.
#[test]
fn creature_hooks_are_gated_behind_current_wave() {
    let hooks = [
        "on_creature_attacked_by_character",
        "on_creature_blocked",
        "on_creature_do_turn",
        "on_creature_dodged",
        "on_creature_melee_attacked",
        "on_creature_performed_technique",
        "on_mon_effect",
        "on_mon_effect_added",
        "on_mon_effect_removed",
        "on_monster_do_turn",
        "on_monster_tame",
        "on_monster_try_evolve",
        "on_monster_try_move",
        "on_npc_do_turn",
        "on_shoot",
        "on_throw",
        "on_spell_try_cast",
        "on_spell_cast",
    ];
    let f = Fixture::new();
    let mut script = String::new();
    for h in hooks {
        script.push_str(&format!("game.add_hook('{h}', function() end)\n"));
    }
    f.script(&script);
    let data = f.data();

    for wave in [None, Wave::of_release("0.209.0")] {
        let mut w = world(&data, wave);
        w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
        let waiting = w.lua_waiting_hooks();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].1.len(), hooks.len());
    }

    let mut w = world(&data, Some(Wave::CURRENT));
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    assert!(w.lua_waiting_hooks().is_empty());
}

/// Checks: monster turn hooks fire in BN order and `on_monster_try_move` can block movement.
/// Why: `on_creature_do_turn` precedes `on_monster_do_turn`, and returning `false`
/// from `on_monster_try_move` prevents the step.
/// How: spawn a hostile walker at x=4, advance 100 moves with a blocking hook,
/// and assert both the message order and that the monster did not move.
#[test]
fn monster_turn_and_try_move_hooks_fire_and_can_block_move() {
    let f = Fixture::new();
    f.script(
        r#"
        game.add_hook('on_creature_do_turn', function(p)
            gapi.add_msg('info', 'creature:' .. p.creature:get_type():str())
        end)
        game.add_hook('on_monster_do_turn', function(p)
            gapi.add_msg('info', 'monster:' .. p.monster:get_type():str())
        end)
        game.add_hook('on_monster_try_move', function(p)
            gapi.add_msg('info', 'move:' .. tostring(p.from.x) .. '->' .. tostring(p.to.x) .. ':' .. tostring(p.force))
            return false
        end)
        "#,
    );
    let data = f.data();
    let mut w = world(&data, Some(Wave::CURRENT));
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    let start = Point { x: 4, y: 0 };
    w.spawn_monster(start, "mon_walker").unwrap();
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    w.advance_time(500).unwrap();

    let said = messages(&w);
    let c_idx = said.iter().position(|m| m.contains("creature:mon_walker"));
    let m_idx = said.iter().position(|m| m.contains("monster:mon_walker"));
    assert!(c_idx.is_some() && m_idx.is_some(), "said={said:?}");
    assert!(c_idx.unwrap() < m_idx.unwrap(), "said={said:?}");
    assert!(
        said.iter().any(|m| m.contains("move:4->3:false")),
        "said={said:?}"
    );
    assert_eq!(w.zombies()[0].position, start);
}

/// Checks: `on_creature_melee_attacked` and `on_creature_attacked_by_character`
/// fire on an avatar melee swing and leave world state valid if the target dies.
/// Why: melee combat hooks must receive attacker/target/success without corrupting
/// monster storage when the blow kills the target.
/// How: place a 1-HP monster adjacent to the player, attack it, and assert both
/// hook messages appear and the monster is gone.
#[test]
fn melee_attack_hooks_fire_and_survive_target_death() {
    let f = Fixture::new();
    f.script(
        r#"
        game.add_hook('on_creature_melee_attacked', function(p)
            gapi.add_msg('info', 'melee:' .. p.target:get_type():str() .. ':' .. tostring(p.success))
        end)
        game.add_hook('on_creature_attacked_by_character', function(p)
            gapi.add_msg('info', 'by_char:' .. p.target:get_type():str() .. ':' .. tostring(p.success))
        end)
        "#,
    );
    let data = f.data();
    let mut w = world(&data, Some(Wave::CURRENT));
    let profile = crt_core::character::CharacterProfile::valley(w.survivor().unwrap(), 15);
    w.enable_training(&profile).unwrap();
    w.spawn_monster(Point { x: 2, y: 0 }, "mon_fragile")
        .unwrap();
    w.enable_lua(&data.start_lua(&["test"]).unwrap()).unwrap();
    let mut outcome = Outcome::Missed;
    for _ in 0..20 {
        outcome = w.apply(crt_core::Action::Step(crt_core::Direction::East));
        if outcome == Outcome::Killed {
            break;
        }
    }
    assert_eq!(outcome, Outcome::Killed);
    let said = messages(&w);
    assert!(said.iter().any(|m| m.contains("melee:mon_fragile:")));
    assert!(said.iter().any(|m| m.contains("by_char:mon_fragile:")));
}
