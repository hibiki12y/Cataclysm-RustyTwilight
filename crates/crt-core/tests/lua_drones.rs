#![cfg(feature = "lua")]
//! The shipped controllers and AI run in the same opt-in campaign.
use crt_core::{
    mods::ModIndex, Action, Calendar, Catalog, Direction, MapSpec, MonsterAttitude, Point,
    Survivor, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const ID: &str = "lua_ai_attitude_debug";
fn data() -> &'static Catalog {
    static D: OnceLock<Catalog> = OnceLock::new();
    D.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&[ID])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn pt(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn map() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(34);10],"fill_ter":"t_floor"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), pt(4, 4)).unwrap()
}
fn game(dancer: bool) -> World<'static> {
    let mut w = map();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    if dancer {
        w.spawn_monster(pt(15, 5), "mon_lua_dancer").unwrap();
    }
    for name in ["lua_ai_debug_remote", "lua_ai_debug_selector"] {
        w.give_starting_item(data().item_kind(name).unwrap())
            .unwrap();
    }
    assert!(w.lua_devices().is_empty());
    w.enable_lua(&data().start_lua(&[ID]).unwrap()).unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn restore(w: &World, dancer: bool) -> World<'static> {
    let mut next = game(dancer);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(map()))
        .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// An untouched remote has a pure preview. Spawn one idle actor, move away,
/// switch to follow and resume while the drone is still catching up.
#[test]
fn debug_remote_and_selector_move_one_real_robot() {
    let mut w = game(false);
    assert_eq!(w.lua_devices().len(), 2);
    let initial = save(&w);
    let menu = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert_eq!(menu.title, "Select Lua AI debug mode");
    assert_eq!(menu.options.len(), 3);
    assert!(w.lua_use_device(1, &[4]).is_err());
    assert_eq!(save(&w), initial);
    w.lua_use_device(1, &[3]).unwrap();
    assert_eq!(w.monsters().len(), 1);
    let start = w.monsters()[0].position;
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Ignore
    );
    for _ in 0..8 {
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.monsters()[0].position, start);
    w.lua_use_device(2, &[2]).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].lua_value("lua_ai_mode"), Some("follow"));
    let mut copy = restore(&w, false);
    for x in [&mut copy, &mut w] {
        x.advance_time(1000).unwrap();
        let p = x.monsters()[0].position;
        assert!(p.x.abs_diff(x.player().x) <= 2 && p != start);
        assert!(
            x.lua_messages().all(|s| !s.starts_with("Lua:")),
            "{:?}",
            x.lua_messages().collect::<Vec<_>>()
        );
    }
    assert_eq!(save(&w), save(&copy));
    w.lua_use_device(2, &[1]).unwrap();
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Attack
    );
    w.advance_time(400).unwrap();
    assert!(w.hp() < 100);
    restore(&w, false);
}

/// Keep a per-zone creation history even when a robot is parked. Forging
/// the mode, physical remote or source slot must invalidate the entire save.
#[test]
fn parked_robot_origins_and_modes_are_checked() {
    let mut w = game(false);
    w.lua_use_device(1, &[3]).unwrap();
    w.enter_zone("another", Some(map())).unwrap();
    w.lua_use_device(1, &[3]).unwrap();
    let mut other = restore(&w, false);
    other.enter_zone("valley", None).unwrap();
    assert_eq!(other.monsters().len(), 1);
    for bad in ["mode", "slot", "remote", "missing"] {
        let mut v = save(&w);
        if bad == "missing" {
            v["zones"][0]["monsters"][0]["timers"]["lua"] = Value::Null;
        } else if bad == "mode" {
            v["zones"][0]["monsters"][0]["timers"]["lua"]["values"]["lua_ai_mode"] = json!("mine");
        } else {
            let text = &mut v["lua_storage"]["@drones"]["another"]["text"];
            let mut records: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
            records[0][bad] = json!(2);
            *text = json!(records.to_string());
        }
        let mut next = game(false);
        let before = save(&next);
        assert!(
            next.restore_snapshot(&serde_json::from_value(v).unwrap(), |_| Ok(map()))
                .is_err(),
            "{bad}"
        );
        assert_eq!(save(&next), before);
    }
}

/// The original dancer uses the frozen nested utils.lua to retain its
/// anchor across a process boundary and continue its eight-square pattern.
#[test]
fn dancer_keeps_its_anchor_through_restoration() {
    let mut w = game(true);
    w.advance_time(100).unwrap();
    assert_eq!(
        w.monsters()[0].position,
        pt(16, 5),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert_eq!(
        w.monsters()[0].lua_value("lua_dance_anchor_abs"),
        Some("15,5,0")
    );
    let mut next = restore(&w, true);
    for x in [&mut w, &mut next] {
        x.advance_time(700).unwrap();
        assert_eq!(x.monsters()[0].position, pt(16, 4));
    }
    assert_eq!(save(&w), save(&next));
}

/// A destroyed robot keeps its birth slot. A later robot must still be
/// reproducible when rebuilding from the unmodified initial map.
#[test]
fn spent_drone_slots_are_never_reused() {
    let mut w = game(false);
    w.lua_use_device(1, &[3]).unwrap();
    for _ in 0..40 {
        if w.monsters().is_empty() {
            break;
        }
        w.apply(Action::Step(Direction::North));
    }
    assert!(w.monsters().is_empty());
    w.lua_use_device(1, &[3]).unwrap();
    assert_eq!(save(&w)["zones"][0]["monsters"][0]["slot"], 1);
    restore(&w, false);
}

/// Reject a syntactically valid position from another map or elevation
/// without exposing the half-restored dancer to the next Lua tick.
#[test]
fn dancer_anchor_must_be_in_the_actors_zone() {
    let mut w = game(true);
    w.advance_time(100).unwrap();
    for anchor in ["34,5,0", "15,5,-1"] {
        let mut v = save(&w);
        v["zones"][0]["monsters"][0]["timers"]["lua"]["values"]["lua_dance_anchor_abs"] =
            json!(anchor);
        let mut next = game(true);
        let before = save(&next);
        assert!(next
            .restore_snapshot(&serde_json::from_value(v).unwrap(), |_| Ok(map()))
            .is_err());
        assert_eq!(save(&next), before);
    }
}
