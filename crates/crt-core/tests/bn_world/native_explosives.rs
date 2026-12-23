//! Charges that were already lit in the BN save go off after the time that
//! BN had left. The tests go from the BN files to the explosion, and through
//! a checkpoint while the fuse burns.
use super::*;
use crt_core::{overmap::Vertical, vehicles::VehicleAction, Action, Direction, Outcome};

const STICK: &str = "dynamite_act";
/// The survivor starts here, on a stair, and the ground stack lies east.
const HOME: Point = Point { x: 65, y: 65 };
const EAST: Point = Point { x: 66, y: 65 };

fn lit(charges: impl Into<Option<u32>>, turns: impl Into<Option<u32>>) -> Value {
    let mut stick = json!({"typeid":STICK,"active":true});
    if let Some(n) = charges.into() {
        stick["charges"] = json!(n);
    }
    if let Some(n) = turns.into() {
        stick["turns_active"] = json!(n);
    }
    stick
}

/// Two floors. Zombies that barely move stand on these columns of the row
/// of the survivor, whose pack and east square hold the items.
fn source(pack: Value, ground: Value, zombies: &[u16]) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        let row = |&x: &u16| {
            json!({"typeid":"mon_zombie","hp":80,"speed":1,
                "pos_abs":[i32::from(x) - 72, -7, 0]})
        };
        s["active_monsters"] = zombies.iter().map(row).collect();
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = pack;
    });
    edit_map(&files, MAP, |row| {
        row["items"] = if ground == json!([]) {
            json!([])
        } else {
            json!([6, 5, ground])
        };
    });
    files.load().unwrap()
}

fn edit_map(files: &Files, map: &str, change: impl FnOnce(&mut Value)) {
    let path = files.0.join(map);
    let mut row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    change(&mut row[0]);
    fs::write(path, row.to_string()).unwrap();
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World) -> World<'static> {
    let mut next = layered(save);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&next), state(w));
    next
}

fn ids(w: &World, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

fn health(w: &World) -> Vec<u16> {
    w.monsters().iter().map(|m| m.hp).collect()
}

/// Turns until each charge goes off, and where it is.
fn fuses(w: &World) -> Vec<(u64, Point)> {
    w.active_explosives()
        .iter()
        .map(|bomb| ((bomb.detonate_at - w.elapsed_moves()) / 100, bomb.position))
        .collect()
}

/// item::process_tool burns one charge per turn and the charge goes off in
/// the turn that finds none. Compare saves from every part of a fuse with the
/// turns that the BN test counted, for a stick in the pack and on the ground.
#[test]
fn a_lit_charge_keeps_the_time_that_bn_had_left() {
    for (stick, turns) in [
        (lit(20, None), 21),
        (lit(3, 1), 3),
        (lit(1, 1), 1),
        (lit(None, None), 1),
        (lit(None, 1), 1),
    ] {
        for (pack, ground, at) in [
            (json!([stick]), json!([]), HOME),
            (json!([]), json!([stick]), EAST),
        ] {
            let save = source(pack, ground, &[]);
            assert!(save.warnings().iter().any(|s| s.contains("Lit explosives")));
            let mut w = layered(&save);
            assert_eq!(fuses(&w), [(turns, at)]);
            let id = ids(&w, STICK)[0];
            assert_eq!(w.charge_stats(id).unwrap().fuse, turns as u16);
            w.advance_time(turns as u32 * 100 - 1).unwrap();
            assert!(w.instance(id).is_some(), "too early");
            w.advance_time(1).unwrap();
            assert!(w.instance(id).is_none() && fuses(&w).is_empty());
            assert_eq!(w.ranged_report().unwrap().impact, at);
        }
    }
}

/// Not everything that looks lit has a fuse. CRT gives a flashbang no blast,
/// and BN saves some sticks unlit. Both must come in without stopping the
/// import and stay quiet, next to rocket candy that really burns.
#[test]
fn only_a_burning_blast_gets_a_fuse() {
    let pack = json!([
        {"typeid":"flashbang_act","active":true,"charges":2},
        {"typeid":STICK,"charges":5},
        {"typeid":"dynamite"},
        {"typeid":"tool_rocket_candy_act","active":true,"charges":1}
    ]);
    let save = source(pack, json!([]), &[]);
    let mut w = layered(&save);
    let quiet = ["flashbang_act", STICK, "dynamite"];
    assert!(quiet
        .iter()
        .all(|id| w.item_state(ids(&w, id)[0]).is_none()));
    assert_eq!(fuses(&w), [(2, HOME)]);
    w.advance_time(2_500).unwrap();
    assert!(quiet.iter().all(|id| ids(&w, id).len() == 1));
    assert!(ids(&w, "tool_rocket_candy_act").is_empty());
}

/// Carry a stick away from the square where the save held it. It must go
/// off on the survivor's last square, hurt the survivor and use the item up,
/// with a checkpoint in the middle of the fuse or without one.
#[test]
fn a_carried_charge_goes_off_where_the_survivor_stands() {
    let save = source(json!([lit(3, 1)]), json!([]), &[69, 70, 71]);
    let mut straight = layered(&save);
    let mut resumed = layered(&save);
    let stand = Point { x: 63, y: 65 };
    for (w, reload) in [(&mut straight, false), (&mut resumed, true)] {
        for left in [2, 1] {
            let before = w.elapsed_moves();
            assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
            assert!(w.elapsed_moves() < before + 200);
            assert_eq!(fuses(w)[0].1, w.player(), "{left}");
            if reload {
                let deadline = w.active_explosives()[0].detonate_at;
                *w = resume(&save, w);
                assert_eq!(w.active_explosives()[0].detonate_at, deadline);
            }
        }
        assert_eq!(w.player(), stand);
        assert_eq!(w.active_explosives()[0].detonate_at, 300);
        let hp = w.hp();
        w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
        assert_eq!(w.ranged_report().unwrap().impact, stand);
        assert!(w.hp() < hp);
        assert!(ids(w, STICK).is_empty());
        // Only the nearest zombie is within the outer half of six squares.
        assert_eq!(health(w), [30, 80, 80]);
    }
    assert_eq!(state(&straight), state(&resumed));
}

/// Throw a stick with six turns left, reload while its fuse burns and wait. The throw must neither restart nor shorten the fuse, and the stick
/// stays an item that lies where it landed until then.
#[test]
fn a_thrown_charge_keeps_its_deadline() {
    let save = source(json!([lit(6, 1)]), json!([]), &[70, 71]);
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert_eq!(w.active_explosives()[0].detonate_at, 600);
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    let landed = w.instance(id).unwrap().position.unwrap();
    assert_eq!(landed, EAST);
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!((bomb.detonate_at, bomb.position), (600, landed));
    let mut w = resume(&save, &w);
    w.advance_time(599 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(health(&w), [80, 80]);
    let mut w = resume(&save, &w);
    w.advance_time(1).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, landed);
    assert_eq!(health(&w), [30, 30]);
    assert!(ids(&w, STICK).is_empty() && fuses(&w).is_empty());
}

/// An open window holds no items. A stick thrown there is used up like any
/// thrown charge, but it still goes off there at the old time.
#[test]
fn a_charge_thrown_where_nothing_can_lie_still_goes_off() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([lit(5, None)]);
    });
    edit_map(&files, MAP, |row| {
        row["terrain"] = json!([
            ["t_floor", 65],
            "t_stairs_down",
            "t_single_pane_glass_open",
            ["t_floor", 77]
        ]);
        row["items"] = json!([]);
    });
    let save = files.load().unwrap();
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    assert!(w.instance(id).is_none());
    assert_eq!(w.active_explosives()[0].item, None);
    let mut w = resume(&save, &w);
    w.advance_time(599 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(fuses(&w).len(), 1);
    w.advance_time(1).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, EAST);
    assert!(fuses(&w).is_empty());
}

/// Pick a burning stick up, put it down two squares further and walk on.
/// The charge follows the item at every step and stays with it at the end.
#[test]
fn a_charge_follows_its_item_between_hands_and_ground() {
    let save = source(json!([]), json!([lit(20, None)]), &[]);
    let mut w = layered(&save);
    let id = ids(&w, STICK)[0];
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(fuses(&w)[0].1, w.player());
    let position = w.player();
    let drop = Action::Drop {
        id,
        count: 1,
        position,
    };
    assert!(matches!(w.apply(drop), Outcome::Dropped(_)));
    for _ in 0..3 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    let mut w = resume(&save, &w);
    assert_eq!(w.active_explosives()[0].position, position);
    assert_eq!(w.active_explosives()[0].detonate_at, 2_100);
    w.advance_time(2_100 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, position);
}

/// BN lost the charges of this stick when it loaded the save, and a fuse of
/// zero goes off in the next turn. Save before and after it: loading must
/// neither delay the blast nor repeat it.
#[test]
fn a_spent_fuse_goes_off_exactly_once() {
    let save = source(json!([]), json!([lit(None, None)]), &[70, 71]);
    let mut w = resume(&save, &layered(&save));
    w.advance_time(50).unwrap();
    for _ in 0..3 {
        w = resume(&save, &w);
        assert_eq!(w.active_explosives()[0].detonate_at, 100);
    }
    w.advance_time(50).unwrap();
    assert_eq!(health(&w), [30, 30]);
    let mut w = resume(&save, &w);
    w.advance_time(500).unwrap();
    assert_eq!(health(&w), [30, 30]);
    assert!(ids(&w, STICK).is_empty() && fuses(&w).is_empty());
}

/// Two sticks side by side each have a fuse. The first blast may not use up
/// or delay the other one.
#[test]
fn every_charge_has_a_fuse_of_its_own() {
    let save = source(json!([lit(8, None)]), json!([lit(2, None)]), &[70]);
    let mut w = layered(&save);
    assert_eq!(fuses(&w), [(3, EAST), (9, HOME)]);
    w.advance_time(300).unwrap();
    assert_eq!(health(&w), [30]);
    let w = resume(&save, &w);
    assert_eq!(fuses(&w), [(6, HOME)]);
    assert_eq!(ids(&w, STICK).len(), 1);
}

/// A stick lies in the cellar. Its fuse waits while the survivor is
/// upstairs, burns from the moment of arrival, and nobody can leave it.
#[test]
fn a_fuse_on_another_floor_waits_for_the_survivor() {
    let files = native_column();
    edit_native(&files, "test.sav", |s| s["active_monsters"] = json!([]));
    edit_map(&files, "maps/-1.-1.-1/-1.-1.-1.map", |row| {
        row["items"] = json!([1, 5, [lit(9, None)]]);
    });
    let save = files.load().unwrap();
    let mut w = layered(&save);
    w.advance_time(2_000).unwrap();
    assert!(fuses(&w).is_empty());
    let mut w = resume(&save, &w);
    let left = w.elapsed_moves();
    w.travel_native(Vertical::Down).unwrap();
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!(bomb.detonate_at, left + 1_000);
    assert!(w.clone().travel_native(Vertical::Up).is_err());
    let mut w = resume(&save, &w);
    w.advance_time((left + 1_000 - w.elapsed_moves()) as u32)
        .unwrap();
    assert!(ids(&w, STICK).is_empty());
}

/// The basket of the bicycle holds a stick, where its fuse waits. Taken out
/// it burns, and stowing it again would stop the fuse, so that is refused.
#[test]
fn a_burning_charge_cannot_be_hidden_in_a_vehicle() {
    let files = Files::new();
    edit_map(&files, MAP, |row| {
        row["vehicles"][0]["posx"] = json!(5);
        row["vehicles"][0]["posy"] = json!(6);
        row["vehicles"][0]["parts"][1]["items"] = json!([lit(9, None)]);
        row["items"] = json!([]);
    });
    let save = files.load().unwrap();
    let mut w = start(&save);
    assert!(fuses(&w).is_empty());
    let car = w.vehicles().next().unwrap();
    let (vehicle, item) = (car.id, car.cargo[0]);
    assert_eq!(w.item_state(item).unwrap().fuse, Some(10));
    w.vehicle_action(vehicle, VehicleAction::Retrieve(item))
        .unwrap();
    assert_eq!(w.active_explosives()[0].item, Some(item));
    let before = state(&w);
    let error = w
        .vehicle_action(vehicle, VehicleAction::Store(item))
        .unwrap_err();
    assert!(format!("{error:#}").contains("burning fuse"), "{error}");
    assert_eq!(state(&w), before);
}

/// A checkpoint may not give a charge more time, another blast, someone
/// else's item or a second fuse on one stick.
#[test]
fn a_changed_fuse_is_refused() {
    let save = source(json!([lit(6, None)]), json!([]), &[]);
    let mut w = layered(&save);
    w.advance_time(200).unwrap();
    let saved = state(&w);
    let row = "/ranged/explosives/0";
    let good = saved.pointer(row).unwrap().clone();
    let restore = |saved: Value| {
        let snapshot = serde_json::from_value(saved).unwrap();
        layered(&save).restore_snapshot(&snapshot, |_| unreachable!())
    };
    restore(saved.clone()).unwrap();
    for (field, value) in [
        ("detonate_at", json!(901)),
        ("detonate_at", json!(200)),
        ("item", json!(1)),
        ("item_id", json!("grenade_act")),
        ("position", json!({"x":900,"y":0})),
    ] {
        let mut bad = saved.clone();
        bad.pointer_mut(row).unwrap()[field] = value;
        assert!(restore(bad).is_err(), "{field}");
    }
    for (field, value) in [("fuse", 60), ("fuse", 0), ("damage", 1)] {
        let mut bad = saved.clone();
        bad.pointer_mut(row).unwrap()["stats"][field] = json!(value);
        assert!(restore(bad).is_err(), "{field}");
    }
    let mut bad = saved;
    bad["ranged"]["explosives"] = json!([good, good]);
    assert!(restore(bad).is_err(), "two fuses");
}

/// Release 0.208 had no lit items. Its import refuses the new record, and a
/// stick that its survivor lights by throwing works and saves as before.
#[test]
fn an_earlier_campaign_has_no_lit_items() {
    let raw = |pack| {
        let mut raw = serde_json::to_value(source(pack, json!([]), &[])).unwrap();
        rewind(&mut raw, "0.208.0");
        raw
    };
    let new: BnSave = serde_json::from_value(raw(json!([lit(6, None)]))).unwrap();
    assert!(new.validate().is_err());
    let old: BnSave = serde_json::from_value(raw(json!([{"typeid":"dynamite"}]))).unwrap();
    let mut w = layered(&old);
    let id = ids(&w, "dynamite")[0];
    assert_eq!(w.apply(Action::Throw { id, target: EAST }), Outcome::Thrown);
    assert!(w.instance(id).is_none());
    let mut w = resume(&old, &w);
    let bomb = state(&w)["ranged"]["explosives"][0].clone();
    assert_eq!(bomb["detonate_at"], 2_000);
    assert!(bomb.get("item").is_none());
    w.advance_time(2_000 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.ranged_report().unwrap().impact, EAST);
}

/// Write a fuse on a stick in a checkpoint. The current release reads it,
/// but a campaign that started with 0.208 must refuse the unknown record.
#[test]
fn an_earlier_checkpoint_cannot_gain_a_fuse() {
    for (version, accepted) in [(None, true), (Some("0.208.0"), false)] {
        let save = source(json!([{"typeid":STICK,"charges":5}]), json!([]), &[]);
        let mut raw = serde_json::to_value(save).unwrap();
        if let Some(version) = version {
            rewind(&mut raw, version);
        }
        let save: BnSave = serde_json::from_value(raw).unwrap();
        let mut saved = state(&layered(&save));
        let stick = find(&mut saved, STICK).expect("the stick is in the checkpoint");
        stick["native"] = json!({"fuse":6});
        let snapshot = serde_json::from_value(saved).unwrap();
        let result = layered(&save).restore_snapshot(&snapshot, |_| unreachable!());
        assert_eq!(result.is_ok(), accepted, "{version:?} {result:?}");
    }
}

/// The saved object of this kind, wherever the checkpoint keeps it.
fn find<'a>(value: &'a mut Value, kind: &str) -> Option<&'a mut Value> {
    if value.get("id").is_some() && value.get("kind").is_some_and(|k| k == kind) {
        return Some(value);
    }
    match value {
        Value::Array(rows) => rows.iter_mut().find_map(|v| find(v, kind)),
        Value::Object(rows) => rows.values_mut().find_map(|v| find(v, kind)),
        _ => None,
    }
}
