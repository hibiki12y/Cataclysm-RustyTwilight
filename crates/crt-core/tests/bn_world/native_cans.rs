//! Sealed tin cans with solid food (`B_SEALED_CANS`): imported as one sealed
//! item, kept from rotting while sealed (BN `item::is_in_preserving_container`),
//! and opened once into one opened can and one loose food pack.
use super::*;
use crt_core::Freshness;

const DAY: u32 = 86_400 * 100;

fn can(food: &str, charges: u32, rot: i32) -> Value {
    let mut inner = json!({"typeid":food,"charges":charges});
    if rot > 0 {
        inner["rot"] = json!(rot);
    }
    json!({"typeid":"can_medium","contents":{"items":[inner]}})
}

fn game(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    let _ = w.enable_injuries();
    w.enable_environment(save.calendar(), 81).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_water_sources(81).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn carried_of(w: &World<'_>, name: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| it.position.is_none() && w.item_id(it.kind) == name)
        .map(|it| it.id)
        .collect()
}

fn floor_of(w: &World<'_>, name: &str, at: Point) -> Vec<u64> {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == name)
        .map(|it| it.id)
        .collect()
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(save: &BnSave, w: &World<'_>) -> World<'static> {
    let written = bytes(w);
    let mut next = game(save);
    next.restore_snapshot(
        &serde_json::from_slice(&written).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&next), written);
    next
}

fn record(w: &World<'_>, id: u64) -> Value {
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut queue = vec![&saved];
    while let Some(value) = queue.pop() {
        match value {
            Value::Object(map)
                if map.get("object").and_then(|o| o.get("id")) == Some(&json!(id)) =>
            {
                return value.clone();
            }
            Value::Object(map) => queue.extend(map.values()),
            Value::Array(rows) => queue.extend(rows),
            _ => {}
        }
    }
    panic!("no record of {id}");
}

fn is_zero(obj: &Value, key: &str) -> bool {
    obj.get(key).map_or(true, |v| v == &json!(0))
}

/// What: sealed tin cans with solid food import as sealed items and stay fresh
/// for 30 days both carried and on the floor, then age only after opening.
/// Why: BN `item::is_in_preserving_container` stops rot inside preserving
/// containers, and unloading produces one opened can and one loose pack.
/// How: import carried/floor cans plus loose beans, wait 30 days with a save
/// in between, verify rot stays 0 inside and loose beans rot, unload once,
/// verify counts and freshness, then wait 1 day and verify aging resumes.
#[test]
fn sealed_cans_stop_rot_until_opened() {
    let files = native_column();
    edit_native(&files, "test.sav", |save| {
        save["turn"] = json!(45 * 86_400 + 43_200);
        save["player"]["worn"] = json!([{"typeid":"backpack"}]);
        save["player"]["inv"] = json!([
            can("can_beans", 2, 0),
            can("dogfood", 1, 0),
            {"typeid":"can_beans","charges":1},
        ]);
        save["active_monsters"] = json!([]);
    });
    let mut maps = map();
    maps[0]["items"] = json!([5, 5, [can("can_beans", 2, 0), can("dogfood", 1, 0)],]);
    files.map(&maps);
    let save = files.load().unwrap();
    let mut w = game(&save);
    let floor = Point { x: 65, y: 65 };
    let cans = carried_of(&w, "can_medium");
    assert_eq!(cans.len(), 2);
    assert_eq!(floor_of(&w, "can_medium", floor).len(), 2);
    let beans_can = cans
        .iter()
        .copied()
        .find(|&id| w.nested(id).any(|n| w.item_id(n.kind) == "can_beans"))
        .unwrap();
    let dog_can = cans
        .iter()
        .copied()
        .find(|&id| w.nested(id).any(|n| w.item_id(n.kind) == "dogfood"))
        .unwrap();
    let loose_id = carried_of(&w, "can_beans")[0];

    // Wait 30 days in two halves with a checkpoint reload between them.
    w.advance_time(15 * DAY).unwrap();
    let mut w = resume(&save, &w);
    w.advance_time(15 * DAY).unwrap();
    let mut w = resume(&save, &w);

    // Loose beans rotted badly; contents of both carried and floor cans kept rot_delta 0 and born_at 0.
    assert!(w.food(loose_id).unwrap().age_seconds > 0);
    assert_eq!(w.food(loose_id).unwrap().freshness, Freshness::Rotten);
    for id in [beans_can, dog_can]
        .into_iter()
        .chain(floor_of(&w, "can_medium", floor))
    {
        let rec = record(&w, id);
        let child = &rec["contents"][0]["object"];
        assert!(is_zero(child, "born_at"), "{rec}");
        assert!(is_zero(child, "rot_delta"), "{rec}");
    }

    // Open the carried beans can once: one opened can + one loose pack of 2 portions, still fresh.
    let report = w.empty_container(beans_can).unwrap();
    assert_eq!(report.items.len(), 1);
    let beans_id = report.items[0].0;
    assert_eq!(carried_of(&w, "can_medium_unsealed"), vec![beans_can]);
    assert!(w.nested(beans_can).next().is_none());
    let opened_food = w.food(beans_id).unwrap();
    assert_eq!(opened_food.portions, 2);
    assert!(opened_food.age_seconds <= 5, "{opened_food:?}");
    assert_eq!(opened_food.freshness, Freshness::Fresh);

    // Save/reload immediately after opening, then wait 1 day and verify beans age normally.
    let mut w = resume(&save, &w);
    w.advance_time(DAY).unwrap();
    let aged = w.food(beans_id).unwrap();
    assert!(aged.age_seconds > 0, "{aged:?}");
    let _ = resume(&save, &w);
}

/// What: a pre-import rot value on solid food inside a sealed can is preserved
/// without advancing while sealed or doubling when opened.
/// Why: BN freezes rot at the saved value until the preserving container opens.
/// How: import beans with `rot: 100` inside `can_medium`, wait 10 days, open,
/// verify age is still 100 seconds (within the move rounding of opening).
#[test]
fn sealed_can_preserves_existing_rot_without_advancing() {
    let files = native_column();
    edit_native(&files, "test.sav", |save| {
        save["player"]["worn"] = json!([{"typeid":"backpack"}]);
        save["player"]["inv"] = json!([can("can_beans", 2, 100)]);
        save["active_monsters"] = json!([]);
    });
    let save = files.load().unwrap();
    let mut w = game(&save);
    let beans_can = carried_of(&w, "can_medium")[0];
    w.advance_time(10 * DAY).unwrap();
    let report = w.empty_container(beans_can).unwrap();
    let beans_id = report.items[0].0;
    let food = w.food(beans_id).unwrap();
    assert!((100..=105).contains(&food.age_seconds), "{food:?}");
    let _ = resume(&save, &w);
}

/// What: a sealed can inside a non-preserving bag stays frozen, and a sealed
/// inner can inside an outer preserving container stays frozen after the outer
/// opens.
/// Why: `aging_inside` and `release_preserved_children` must recurse and stop
/// at each preserving boundary.
/// How: import `bag_canvas -> can_medium -> can_beans`, wait 10 days, verify
/// `born_at` and `rot_delta` stay 0, then verify `release_preserved_children`
/// skips a nested `can_medium`.
#[test]
fn nested_sealed_can_keeps_its_boundary() {
    let nested = json!({"typeid":"bag_canvas","contents":{"items":[can("can_beans", 2, 0)]}});
    let double = json!({"typeid":"can_medium","contents":{"items":[can("can_beans", 2, 0)]}});
    let files = native_column();
    edit_native(&files, "test.sav", |save| {
        save["turn"] = json!(45 * 86_400 + 43_200);
        save["player"]["worn"] = json!([{"typeid":"backpack"}]);
        save["player"]["inv"] = json!([nested, double]);
        save["active_monsters"] = json!([]);
    });
    let save = files.load().unwrap();
    let mut w = game(&save);
    let bag = carried_of(&w, "bag_canvas")[0];
    let outer = carried_of(&w, "can_medium")[0];
    w.advance_time(10 * DAY).unwrap();
    let rec = record(&w, bag);
    let beans = &rec["contents"][0]["contents"][0]["object"];
    assert!(is_zero(beans, "born_at"), "{rec}");
    assert!(is_zero(beans, "rot_delta"), "{rec}");
    let outer_rec = record(&w, outer);
    let inner_beans = &outer_rec["contents"][0]["contents"][0]["object"];
    assert!(is_zero(inner_beans, "born_at"), "{outer_rec}");
    assert!(is_zero(inner_beans, "rot_delta"), "{outer_rec}");
    // Unloading the outer can leaves the inner sealed can frozen.
    let report = w.empty_container(outer).unwrap();
    let inner_id = report.items[0].0;
    let inner_rec = record(&w, inner_id);
    let inner_beans = &inner_rec["contents"][0]["object"];
    assert!(is_zero(inner_beans, "born_at"), "{inner_rec}");
    assert!(is_zero(inner_beans, "rot_delta"), "{inner_rec}");
    let _ = resume(&save, &w);
}

/// What: unloading a sealed can on the floor unseals it and leaves one opened
/// can and one fresh pack of beans.
/// Why: floor cans must preserve rot and unseal cleanly into one can and one pack.
/// How: import a floor `can_medium(can_beans)`, wait 10 days, call
/// `empty_container`, verify `can_medium_unsealed` + loose `can_beans` at `age_seconds == 0`.
#[test]
fn floor_sealed_can_unloads_once_and_stays_fresh() {
    let files = native_column();
    let mut maps = map();
    maps[0]["items"] = json!([5, 5, [can("can_beans", 2, 0)]]);
    files.map(&maps);
    let save = files.load().unwrap();
    let mut w = game(&save);
    let floor = Point { x: 65, y: 65 };
    let beans_can = floor_of(&w, "can_medium", floor)[0];
    w.advance_time(10 * DAY).unwrap();
    let _ = w.empty_container(beans_can).unwrap();
    let loose = w
        .instances()
        .find(|it| w.item_id(it.kind) == "can_beans")
        .unwrap()
        .id;
    let food = w.food(loose).unwrap();
    assert_eq!(food.age_seconds, 0, "{food:?}");
    assert_eq!(food.freshness, Freshness::Fresh);
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "can_medium_unsealed")
            .count(),
        1
    );
    let _ = resume(&save, &w);
}
