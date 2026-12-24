//! Damage in thousandths of a BN save: a worn jacket, a weapon, a magazine in
//! a gun and a vessel with water. The numbers are those of the capture
//! `rusty_twilight_wear` (tests/rusty_twilight/wear_test.cpp).
use super::*;
use crt_core::{Action, Outcome};

fn save_with(worn: Value, pack: Value) -> BnSave {
    let files = native_column();
    edit_native(&files, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = worn;
        s["player"]["inv"] = pack;
    });
    files.load().unwrap()
}

fn kept(w: &World, kind: &str) -> Vec<u64> {
    let found = w.instances().filter(|it| w.item_id(it.kind) == kind);
    found.map(|it| it.id).collect()
}

fn one(w: &World, kind: &str) -> u64 {
    let found = kept(w, kind);
    assert_eq!(found.len(), 1, "{kind}");
    found[0]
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

/// The `native.wear` that the checkpoint holds for the item `id`.
fn saved_wear(w: &World, id: u64) -> Option<i64> {
    let saved = state(w);
    let mut queue = vec![&saved];
    while let Some(value) = queue.pop() {
        match value {
            Value::Object(map) if value["id"] == id && map.contains_key("kind") => {
                return value["native"]["wear"].as_i64();
            }
            Value::Object(map) => queue.extend(map.values()),
            Value::Array(rows) => queue.extend(rows),
            _ => {}
        }
    }
    panic!("no record of {id}");
}

fn rounded(save: &BnSave) -> bool {
    let text = "Partial item wear was rounded to whole CRT increments.";
    save.warnings().iter().any(|s| s == text)
}

/// The items of the capture `rusty_twilight_partial_wear` after its first
/// save: a gun with a worn magazine, a spare magazine, a bottle with water
/// and a jacket.
fn capture_pack() -> Value {
    json!([
        {"typeid":"glock_19","damaged":500,"contents":{"items":[
            {"typeid":"glockmag","damaged":1500,"contents":{"items":[
                {"typeid":"9mm","charges":15}]}}]}},
        {"typeid":"glockmag","damaged":2500},
        {"typeid":"bottle_plastic","damaged":1234,"contents":{"items":[
            {"typeid":"water_clean","charges":2}]}},
        {"typeid":"jacket_leather","damaged":1750},
        {"typeid":"bottle_plastic"}
    ])
}

/// What: every item of the capture keeps its thousandths, also after a save.
/// Why: the import rounded them to whole steps, and dropped the wear of the
/// magazine in the gun and of the bottle with water.
/// How: import the capture, compare the exact value of each item, then save
/// and restore.
#[test]
fn partial_wear_comes_in_exactly_and_survives_a_save() {
    let save = save_with(json!([{"typeid":"backpack"}]), capture_pack());
    assert!(!rounded(&save));
    for text in ["Installed magazine wear", "Liquid container wear"] {
        assert!(!save.warnings().iter().any(|s| s.contains(text)), "{text}");
    }
    let w = layered(&save);
    let gun = one(&w, "glock_19");
    let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
    let bottle = kept(&w, "bottle_plastic")
        .into_iter()
        .find(|&id| w.contents(id).is_some())
        .unwrap();
    let jacket = one(&w, "jacket_leather");
    let spare = kept(&w, "glockmag")
        .into_iter()
        .find(|&id| id != magazine)
        .unwrap();
    let exact =
        |w: &World| [gun, magazine, spare, bottle, jacket].map(|id| w.exact_wear(id).unwrap());
    assert_eq!(exact(&w), [500, 1500, 2500, 1234, 1750]);
    assert_eq!(exact(&resume(&save, &w)), exact(&w));
}

/// What: the magazine keeps its wear when it leaves the gun, and the bottle
/// when it is emptied.
/// Why: the record belongs to the physical id, not to the place of the item.
/// How: unload the wielded gun, pour the water out and compare the values.
#[test]
fn wear_stays_with_the_magazine_and_the_emptied_bottle() {
    let save = save_with(json!([{"typeid":"backpack"}]), capture_pack());
    let mut w = layered(&save);
    let gun = one(&w, "glock_19");
    let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
    let full = kept(&w, "bottle_plastic")
        .into_iter()
        .find(|&id| w.contents(id).is_some())
        .unwrap();
    let empty = kept(&w, "bottle_plastic")
        .into_iter()
        .find(|&id| id != full)
        .unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(gun)),
        Outcome::Wielded(_)
    ));
    assert_eq!(w.apply(Action::Unload), Outcome::Unloaded);
    assert!(w.ranged_weapon(gun).unwrap().magazine_id.is_none());
    assert_eq!(w.exact_wear(magazine), Some(1500));
    let water = w.contents(full).unwrap().kind;
    // One serving at a time.
    for _ in 0..2 {
        let pour = Action::Pour {
            from: full,
            to: empty,
        };
        assert_eq!(w.apply(pour), Outcome::Poured(water));
    }
    assert!(w.contents(full).is_none());
    assert_eq!(w.exact_wear(full), Some(1234));
    assert_eq!(w.exact_wear(empty), Some(0));
    let copy = resume(&save, &w);
    assert_eq!(copy.exact_wear(magazine), Some(1500));
    assert_eq!(copy.exact_wear(full), Some(1234));
}

/// What: a whole damage adds no field, and a campaign of an earlier wave
/// refuses a record with thousandths.
/// Why: a released save has to stay as it was, and an old campaign has no
/// rule for the extra value.
/// How: import 2000, search the checkpoint for the field, then rewind the wave
/// of a checkpoint with 1750 and restore it.
#[test]
fn whole_wear_adds_no_field_and_an_old_wave_refuses_it() {
    let pack = |damage| json!([{"typeid":"jacket_leather","damaged":damage}]);
    let save = save_with(json!([{"typeid":"backpack"}]), pack(2000));
    let w = layered(&save);
    let jacket = one(&w, "jacket_leather");
    assert_eq!(saved_wear(&w, jacket), None);
    assert_eq!(w.exact_wear(jacket), Some(2000));

    let save = save_with(json!([{"typeid":"backpack"}]), pack(1750));
    let w = layered(&save);
    assert_eq!(saved_wear(&w, one(&w, "jacket_leather")), Some(-250));
    let mut old = layered(&save);
    let mut saved = state(&w);
    saved["wave"] = json!(2);
    let saved = serde_json::from_value(saved).unwrap();
    assert!(old.restore_snapshot(&saved, |_| unreachable!()).is_err());
}

/// What: each hit adds one increment to the exact value, and an item that
/// would pass its limit breaks.
/// Why: a hammer at 1250 that is hit once has 2250, and a knife at 3999 has
/// no room for another increment, as in BN.
/// How: hit both after an import and read the value or the outcome.
#[test]
fn a_hit_adds_to_the_exact_value() {
    let pack = json!([
        {"typeid":"hammer","damaged":1250},
        {"typeid":"knife_combat","damaged":3999}
    ]);
    let save = save_with(json!([{"typeid":"backpack"}]), pack);
    let mut w = layered(&save);
    let hammer = one(&w, "hammer");
    assert_eq!(w.exact_wear(hammer), Some(1250));
    assert_eq!(w.damage_weapon(hammer), Some(false));
    assert_eq!(w.exact_wear(hammer), Some(2250));
    assert_eq!(exact_of(&resume(&save, &w), hammer), Some(2250));
    let knife = one(&w, "knife_combat");
    assert_eq!(w.damage_weapon(knife), Some(true));
    assert!(w.instance(knife).is_none());
}

fn exact_of(w: &World, id: u64) -> Option<u32> {
    w.exact_wear(id)
}
