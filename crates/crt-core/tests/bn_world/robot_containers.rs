use super::data;
use crt_core::{character::RobotItemState, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

const HERE: Point = Point { x: 1, y: 0 };

fn world(wave: Option<Wave>) -> World<'static> {
    let d = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
    let mut w = World::new(spec.build(d).unwrap(), HERE).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(d)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_robot_pulses(11).unwrap();
    w
}

fn robot_state() -> RobotItemState {
    RobotItemState {
        damage: 1200,
        label: Some("Helper".into()),
        friendly: true,
        hostile: false,
        unavailable: false,
    }
}

fn inject_nested_robot(saved: &mut Value, pack_id: u64, kind_override: Option<&str>) {
    let carried = saved["inventory"]["carried"].as_array_mut().unwrap();
    let pack = carried
        .iter_mut()
        .find(|rec| rec["object"]["id"].as_u64() == Some(pack_id))
        .expect("backpack record");
    let obj = &mut pack["contents"][0]["object"];
    if let Some(kind) = kind_override {
        obj["kind"] = json!(kind);
    }
    obj["robot"] = serde_json::to_value(robot_state()).unwrap();
}

/// A robot item nested inside a backpack retains its damage, label, and
/// `SPAWN_FRIENDLY` flag across snapshot restore, taking out, and putting back
/// in.
#[test]
fn contained_robot_item_keeps_state_across_moves_and_snapshots() {
    let d = data();
    let mut w = world(Some(Wave::CURRENT));
    let pack_id = w
        .give_starting_item(d.item_kind("bag_canvas").unwrap())
        .unwrap();
    let bot_id = w
        .give_starting_item(d.item_kind("bot_manhack").unwrap())
        .unwrap();
    let start = w.clone();
    w.put_in(bot_id, pack_id).unwrap();

    let mut saved_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    inject_nested_robot(&mut saved_json, pack_id, None);
    let saved = serde_json::from_value(saved_json).unwrap();

    let mut restored = start;
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.robot_item(bot_id), Some(&robot_state()));
    assert_eq!(restored.nested(pack_id).count(), 1);

    // Take out of container and put back in: robot state follows the id.
    let took = restored.take_out(bot_id).unwrap();
    assert_eq!(took.items[0].0, bot_id);
    assert_eq!(restored.robot_item(bot_id), Some(&robot_state()));
    restored.put_in(bot_id, pack_id).unwrap();
    assert_eq!(restored.robot_item(bot_id), Some(&robot_state()));
}

/// Non-robot items carrying `robot` state are rejected on restore, and earlier
/// waves (`0.209.0`) reject nested robot items.
#[test]
fn rejects_non_robot_state_and_gates_earlier_waves() {
    let d = data();
    let mut w = world(Some(Wave::CURRENT));
    let pack_id = w
        .give_starting_item(d.item_kind("bag_canvas").unwrap())
        .unwrap();
    let bot_id = w
        .give_starting_item(d.item_kind("bot_manhack").unwrap())
        .unwrap();
    let mut start = w.clone();
    w.put_in(bot_id, pack_id).unwrap();

    let mut bad_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    inject_nested_robot(&mut bad_json, pack_id, Some("rock"));
    let bad = serde_json::from_value(bad_json).unwrap();
    assert!(start.restore_snapshot(&bad, |_| unreachable!()).is_err());

    // Earlier wave rejects nested robot item on restore.
    let mut good_json = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    inject_nested_robot(&mut good_json, pack_id, None);
    let good = serde_json::from_value(good_json).unwrap();
    let mut old = world(Wave::of_release("0.209.0"));
    assert!(old.restore_snapshot(&good, |_| unreachable!()).is_err());
}
