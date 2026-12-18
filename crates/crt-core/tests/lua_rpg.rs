#![cfg(feature = "lua")]
//! Use the shipped sources, a real player and a slow high-HP monster. The
//! victim's spawn stats and remaining HP must never be confused.
use crt_core::{
    mods::ModIndex, Action, Calendar, Catalog, Direction, MapSpec, Point, Survivor, World,
    ZombieStats,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};
const ID: &str = "rpg_system";
fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve_existing(&[ID, "test_lua_hooks"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}
fn setup(strength: u8) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 0 }).unwrap();
    w.set_survivor(Survivor {
        strength,
        ..Survivor::new(data())
    })
    .unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.spawn_zombie(
        Point { x: 2, y: 0 },
        ZombieStats {
            hp: 300,
            speed: 1,
            vision_night: 1,
            melee_dice: 1,
            melee_dice_sides: 1,
            attack_cost: 100,
        },
    )
    .unwrap();
    w
}
fn game() -> World<'static> {
    let mut w = setup(8);
    assert!(w.lua_rpg().is_none() && w.lua_devices().is_empty());
    w.enable_lua(&data().start_lua(&[ID, "test_lua_hooks"]).unwrap())
        .unwrap();
    w
}
fn save(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn resume(w: &World) -> World<'static> {
    let mut next = game();
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(w));
    assert_eq!(next.lua_rpg(), w.lua_rpg());
    next
}
fn win(w: &mut World) {
    for _ in 0..150 {
        if w.kills() == 1 {
            break;
        }
        w.apply(Action::Step(Direction::East));
    }
    assert_eq!(w.kills(), 1);
    let r = w.lua_rpg().unwrap();
    assert_eq!(
        (r.kills, r.level, r.points, r.xp, r.slots),
        (1, 2, 1, 30, 1),
        "{:?}",
        w.lua_messages().collect::<Vec<_>>()
    );
    assert!(w.lua_messages().any(|s| s.contains("LEVEL UP!")));
}

/// Open two original menus, choose the warrior and allocate the first earned
/// point. Class and manual strength must both affect the real carrying limit.
#[test]
fn class_xp_and_assignment_are_recomputed_on_load() {
    let mut w = game();
    assert_eq!(w.lua_devices().len(), 1);
    let before = save(&w);
    let menu = w.lua_use_device(1, &[]).unwrap().unwrap();
    assert!(menu.title.contains("Lv 0"));
    assert_eq!(menu.options[&1].0, "Manage Class");
    assert_eq!(menu.options.len(), 2);
    let classes = w.lua_use_device(1, &[1]).unwrap().unwrap();
    assert_eq!(classes.options.len(), 5);
    assert!(classes.options[&1].0.contains("Warrior"));
    assert!(w.lua_use_device(1, &[1, 6]).is_err());
    w.lua_use_device(1, &[1, 5]).unwrap();
    assert_eq!(save(&w), before);
    w.lua_use_device(1, &[1, 1]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_WARRIOR"));
    let base = w.load().capacity_mg;
    win(&mut w);
    assert!(w.load().capacity_mg > base);
    let mut next = resume(&w);
    let cap = next.load().capacity_mg;
    let menu = next.lua_use_device(1, &[1]).unwrap().unwrap();
    assert!(menu.options[&1].0.contains("Current: 9"));
    next.lua_use_device(1, &[1, 1]).unwrap();
    assert_eq!(next.lua_rpg().unwrap().assigned, [1, 0, 0, 0]);
    assert!(next.load().capacity_mg > cap);
    assert_eq!(next.survivor().unwrap().strength, 8);
    let before = save(&next);
    assert!(next.lua_use_device(1, &[1, 1]).is_err());
    assert_eq!(save(&next), before);
    resume(&next);
}

/// Class options must keep stable row ids even though the module enumerates
/// a Lua hash table. Recomputing the scout modifies elapsed action costs.
#[test]
fn class_order_and_requirements_are_consistent() {
    let mut weak = setup(7);
    weak.enable_lua(&data().start_lua(&[ID]).unwrap()).unwrap();
    weak.lua_use_device(1, &[1, 1]).unwrap();
    assert!(weak.lua_rpg().unwrap().class.is_none());
    assert_eq!(weak.elapsed_moves(), 0);
    let mut w = game();
    win(&mut w);
    let base = w.speed();
    w.lua_use_device(1, &[1, 4]).unwrap();
    assert_eq!(w.lua_rpg().unwrap().class.as_deref(), Some("RPG_SCOUT"));
    assert_eq!(w.speed(), base + 2);
    assert_eq!(w.perception(), 9);
    assert_eq!(w.movement_cost(100, false, false), 95);
    assert_eq!(resume(&w).speed(), base + 2);
}

/// Rebuild a real saved survivor for every malformed record. An unearned
/// level, unknown class or mismatched item may never overwrite the live save.
#[test]
fn rpg_progress_rejects_tampering_and_double_issuance() {
    let mut w = game();
    win(&mut w);
    for (key, value) in [
        ("level", json!(4)),
        ("slots", json!(2)),
        ("assigned", json!([2, 0, 0, 0])),
        ("xp", json!(7000)),
        ("class", json!("RPG_ASSASSIN")),
        ("interface", json!(2)),
        ("kills", json!(0)),
    ] {
        let mut v = save(&w);
        let text = &mut v["lua_storage"][ID]["avatar"]["text"];
        let mut r: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
        r[key] = value;
        *text = json!(r.to_string());
        let mut next = game();
        let before = save(&next);
        assert!(
            next.restore_snapshot(&serde_json::from_value(v).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(save(&next), before);
    }
    let mut issued = setup(8);
    issued
        .give_starting_item(data().item_kind("system_interface").unwrap())
        .unwrap();
    issued
        .enable_lua(&data().start_lua(&[ID]).unwrap())
        .unwrap();
    assert_eq!(issued.lua_devices().len(), 1);
}

/// Resume one second before the timer on a depleted survivor. The warrior
/// gains 150 per level exactly once in addition to the normal regeneration.
#[test]
fn warrior_recovery_is_anchored_to_the_clock() {
    let mut w = game();
    w.lua_use_device(1, &[1, 1]).unwrap();
    win(&mut w);
    w.advance_time(29900 - w.elapsed_moves() as u32).unwrap();
    let mut snapshot = save(&w);
    snapshot["survivor"]["stamina"] = json!(0);
    let mut next = game();
    next.restore_snapshot(
        &serde_json::from_value(snapshot).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    next.advance_time(99).unwrap();
    assert_eq!(next.survivor().unwrap().stamina, 0);
    next.advance_time(1).unwrap();
    let regen = data().stamina_rules().regen;
    assert_eq!(next.survivor().unwrap().stamina, 300 + regen);
    let mut resumed = resume(&next);
    resumed.advance_time(100).unwrap();
    assert_eq!(resumed.survivor().unwrap().stamina, 300 + 2 * regen);
}
