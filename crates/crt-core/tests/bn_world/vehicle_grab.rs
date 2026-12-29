//! BN saves the held square relative to the avatar, without a vehicle id.
use super::*;
use crt_core::{vehicles::VehicleGrab, Action, Direction, Outcome};

fn cart() -> Value {
    json!({"type":"shopping_cart","posx":6,"posy":5,"faceDir":0,"parts":[
        {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":0,"mount_dy":0},
        {"id":"wheel_caster","base":{"typeid":"wheel_caster"},"mount_dx":0,"mount_dy":0},
        {"id":"basketlg_cart","base":{"typeid":"basket"},"mount_dx":0,"mount_dy":0,
            "items":[{"typeid":"wrapper"},{"typeid":"pockknife"}]}
    ]})
}

fn source(vehicles: Value, point: Value) -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["grab_type"] = json!("OBJECT_VEHICLE");
        s["player"]["grab_point"] = point;
    });
    files.write(
        "o.-1.-1",
        json!({"layers":vec![json!([["field",32400]]);21]}),
    );
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":vehicles}]));
    files
}

/// Rebuild the baseline without BN and resume a held shopping cart. Pull it
/// west with its two items, then check a subsequent release survives reload.
#[test]
fn held_cart_follows_after_import_and_resume_until_released() {
    let files = source(json!([cart()]), json!([1, 0, 0]));
    let bytes = serde_json::to_vec(&files.load().unwrap()).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    let first = vehicle_links::game(&save);
    let grab = Some(VehicleGrab {
        vehicle: 1,
        part: 0,
    });
    assert_eq!(first.vehicle_grab(), grab);
    assert_eq!(first.elapsed_moves(), 0);
    let cargo = &first.vehicle(1).unwrap().cargo;
    let mut free = first.clone();
    assert_eq!(free.release_vehicle_grab(), grab);
    assert_eq!(free.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(free.vehicle(1).unwrap().origin, Point { x: 66, y: 65 });
    let mut w = vehicle_links::resume(&save, &first);
    assert_eq!(w.vehicle_grab(), grab);
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(w.player(), Point { x: 64, y: 65 });
    assert_eq!(w.elapsed_moves(), free.elapsed_moves() + 50);
    assert_eq!(w.vehicle_grab(), grab);
    let car = w.vehicle(1).unwrap();
    assert_eq!(car.origin, first.player());
    assert_eq!(&car.cargo, cargo);
    assert_eq!(car.cargo_parts, [2, 2]);
    let objects = cargo
        .iter()
        .map(|&id| {
            let item = w.cargo_item(id).unwrap();
            (w.item_id(item.kind), item.count)
        })
        .collect::<Vec<_>>();
    assert_eq!(objects, [("wrapper", 1), ("pockknife", 1)]);
    assert_eq!(w.release_vehicle_grab(), grab);
    let mut released = vehicle_links::resume(&save, &w);
    assert_eq!(released.vehicle_grab(), None);
    assert_eq!(
        released.apply(Action::Step(Direction::West)),
        Outcome::Moved
    );
    assert_eq!(released.vehicle(1).unwrap().origin, first.player());
}

/// The player held the rear of a south-facing bicycle with a shifted pivot.
/// A second vehicle and a broken frame rule out picking the first nearby part.
#[test]
fn grab_uses_the_first_intact_part_on_the_saved_square() {
    let mut bike = json!({"type":"bicycle","posx":5,"posy":6,"faceDir":90,"pivot":[-1,0,0],"parts":[
        {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":0,"mount_dy":0},
        {"id":"xlframe_vertical","base":{"typeid":"xlframe","damaged":4000},"mount_dx":-1,"mount_dy":0},
        {"id":"wheel_bicycle_rear","base":{"typeid":"wheel_bicycle"},"mount_dx":-1,"mount_dy":0}
    ]});
    let save = source(json!([cart(), bike]), json!([0, 1, 0]))
        .load()
        .unwrap();
    let w = start(&save);
    assert_eq!(
        w.vehicle_grab(),
        Some(VehicleGrab {
            vehicle: 2,
            part: 2
        })
    );
    bike["parts"][2]["base"]["damaged"] = json!(4000);
    let broken = source(json!([cart(), bike]), json!([0, 1, 0]))
        .load()
        .unwrap();
    assert_eq!(start(&broken).vehicle_grab(), None);
}

/// A valid diagonal grip must keep its sign. Older baselines without the
/// field stay free and cannot acquire a grip under rules predating shoves.
#[test]
fn diagonal_grab_needs_vehicle_shove_rules_and_a_real_vehicle() {
    let mut vehicle = cart();
    vehicle["posx"] = json!(4);
    vehicle["posy"] = json!(4);
    let save = source(json!([vehicle]), json!([-1, -1, 0])).load().unwrap();
    let w = start(&save);
    assert_eq!(
        w.vehicle_grab(),
        Some(VehicleGrab {
            vehicle: 1,
            part: 0
        })
    );
    let mut raw = serde_json::to_value(&save).unwrap();
    raw["nearby"]["grab"]["vehicle"] = json!(2);
    assert!(serde_json::from_value::<BnSave>(raw)
        .unwrap()
        .validate()
        .is_err());
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.209.0");
    assert!(serde_json::from_value::<BnSave>(old.clone())
        .unwrap()
        .validate()
        .is_err());
    old["nearby"].as_object_mut().unwrap().remove("grab");
    let old = serde_json::from_value::<BnSave>(old).unwrap();
    assert_eq!(start(&old).vehicle_grab(), None);
}

/// Stale, non-vehicle and malformed claims must leave a nearby cart free.
/// Include an intact vehicle next to a missing target to catch fallback grabs.
#[test]
fn no_grab_without_an_unambiguous_adjacent_vehicle_claim() {
    let files = source(json!([cart()]), json!([1, 0, 0]));
    for kind in ["OBJECT_NONE", "OBJECT_FURNITURE"] {
        edit_native(&files, "test.sav", |s| {
            s["player"]["grab_type"] = json!(kind)
        });
        assert_eq!(start(&files.load().unwrap()).vehicle_grab(), None);
    }
    edit_native(&files, "test.sav", |s| {
        s["player"].as_object_mut().unwrap().remove("grab_type");
    });
    assert_eq!(start(&files.load().unwrap()).vehicle_grab(), None);
    for point in [
        json!([0, 1, 0]),
        json!([0, 0, 0]),
        json!([1, 0, 1]),
        json!([2, 0, 0]),
        json!([1, 0]),
        json!([1, 0, 0, 0]),
        json!([i32::MIN, 0, 0]),
        Value::Null,
    ] {
        edit_native(&files, "test.sav", |s| {
            s["player"]["grab_type"] = json!("OBJECT_VEHICLE");
            s["player"]["grab_point"] = point.clone();
        });
        assert_eq!(
            start(&files.load().unwrap()).vehicle_grab(),
            None,
            "{point}"
        );
    }
}
