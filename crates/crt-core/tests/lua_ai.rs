#![cfg(feature = "lua")]
//! Tests use both real Lua demonstration monsters on a bounded floor.
use crt_core::{mods::ModIndex, Action, Catalog, Direction, MapSpec, Point, Survivor, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const DEMO: &str = "mon_lua_special_attack_demo";
const BOSS: &str = "mon_lua_boss_phase_demo";
fn fresh(execute: bool, id: &str, x: u16) -> World<'static> {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let d = DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&["lua_special_attack_demo"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    });
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    w.spawn_monster(Point { x, y: 0 }, id).unwrap();
    if execute {
        w.enable_lua(&d.start_lua(&["lua_special_attack_demo"]).unwrap())
            .unwrap();
    }
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn has(w: &World, text: &str) -> bool {
    w.lua_messages().any(|s| s.contains(text))
}

/// The first out-of-reach attempt costs a turn but leaves the attack ready.
/// Step next to the actor and resume one move before its real 7-second timer.
#[test]
fn the_demo_consumes_only_successful_cooldowns() {
    let mut w = fresh(true, DEMO, 3);
    let hp = w.hp();
    w.advance_time(99).unwrap();
    assert!(w.lua_messages().next().is_none());
    w.advance_time(1).unwrap();
    assert!(
        has(&w, "#1] FAILED"),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert_eq!(w.monsters()[0].lua_special_ready_at("demo_tap"), None);
    w.apply(Action::Step(Direction::East));
    assert!(has(&w, "#2] USED"));
    assert!(has(&w, "actor move cost: 100"));
    let deadline = w.monsters()[0].lua_special_ready_at("demo_tap").unwrap();
    assert_eq!(deadline, 900);
    w.advance_time((deadline - w.elapsed_moves() - 1) as u32)
        .unwrap();
    assert!(has(&w, "#8] WAIT"));
    let mut copy = fresh(true, DEMO, 3);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&w), save(&copy));
    for game in [&mut w, &mut copy] {
        game.advance_time(1).unwrap();
        assert!(has(game, "#9] USED"));
        assert_eq!(game.monsters()[0].lua_value("special_demo_step"), Some("9"));
        assert_eq!(
            game.monsters()[0].lua_special_ready_at("demo_tap"),
            Some(1600)
        );
        assert_eq!(game.hp(), hp);
    }
    assert_eq!(save(&w), save(&copy));
}

/// Vary restored HP to exercise the real script's three branches. Returning
/// false lets only the enabled melee action run on each ordinary turn.
#[test]
fn the_phase_boss_selects_one_ready_attack() {
    let mut w = fresh(true, BOSS, 2);
    for (hp, phase, word) in [
        (300, "phase_opening", "OPENING"),
        (150, "phase_midgame", "MIDGAME"),
        (90, "phase_enrage", "ENRAGE"),
    ] {
        let mut input = save(&w);
        input["zones"][0]["monsters"][0]["hp"] = json!(hp);
        let mut next = fresh(true, BOSS, 2);
        next.restore_snapshot(&serde_json::from_value(input).unwrap(), |_| unreachable!())
            .unwrap();
        next.advance_time(100).unwrap();
        assert_eq!(next.monsters()[0].lua_value("boss_phase"), Some(phase));
        assert_eq!(
            next.monsters()[0].lua_special_ready_at(phase),
            Some(next.elapsed_moves() + 300)
        );
        assert!(has(&next, word));
        assert_eq!(
            next.lua_messages()
                .filter(|s| s.contains("pattern"))
                .count(),
            1
        );
        w = next;
    }
}

/// A mod installed only as data never runs callbacks. Reject altered action
/// ids and impossible deadlines before updating a saved actor.
#[test]
fn ai_state_requires_approved_code_and_valid_actor_clocks() {
    let mut offline = fresh(false, DEMO, 2);
    offline.advance_time(100).unwrap();
    assert!(offline.lua_messages().next().is_none());
    assert_eq!(offline.monsters()[0].lua_value("special_demo_step"), None);
    let mut game = fresh(true, DEMO, 2);
    game.advance_time(100).unwrap();
    // Even a save made before the first AI callback must not bank turns.
    let pristine = fresh(true, DEMO, 2);
    let mut too_many = save(&pristine);
    too_many["zones"][0]["monsters"][0]["credit"] = json!(10000);
    let mut dst = fresh(true, DEMO, 2);
    assert!(dst
        .restore_snapshot(
            &serde_json::from_value(too_many).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    for ready in [json!({"demo_tap":801}), json!({"unknown":100})] {
        let mut input = save(&game);
        input["zones"][0]["monsters"][0]["timers"]["lua"]["ready"] = ready;
        let mut dst = fresh(true, DEMO, 2);
        let before = save(&dst);
        assert!(dst
            .restore_snapshot(&serde_json::from_value(input).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(before, save(&dst));
    }
}
