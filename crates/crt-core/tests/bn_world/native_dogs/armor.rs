//! Check the independent armor slot on an imported animal. Real data
//! supplies shape, volume, load limits and damage-type protection.
use super::*;
use crt_core::{
    overmap::Vertical::{Down, Up},
    DamageType::{Acid, Bash, Bullet, Cut, Heat, Stab},
    Direction::{East, South},
    FieldKind,
    PetArmorAction::{Equip, Remove},
    WorldSnapshot,
};

pub(super) const LEATHER: &str = "leather_armor_small_quadruped";
const CHITIN: &str = "acidchitin_armor_small_quadruped";

pub(super) fn pet() -> Value {
    json!({"typeid":"mon_dog","hp":19,"friendly":-1,"pos_abs":[-6,-7,0],
        "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1,"permanent":true}}}})
}
fn laden() -> Value {
    let mut dog = pet();
    dog["storage_item"] = json!({"typeid":"fanny"});
    dog["tied_item"] = json!({"typeid":"rope_6_plastic","charges":1});
    dog["inv"] = json!([{"typeid":"rock","charges":1}]);
    dog
}
fn saved(f: &Files, dog: Value, items: Value) -> BnSave {
    actors(f, json!([dog]));
    edit_native(f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = items;
    });
    f.load().unwrap()
}
fn legacy(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    w.enable_native_pet_storage().unwrap();
    w.enable_native_pet_stairs().unwrap();
    w
}
pub(super) fn game(s: &BnSave) -> World<'static> {
    let mut w = legacy(s);
    w.enable_native_pet_armor().unwrap();
    w
}
fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn copy(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut other = game(s);
    other
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&other), state(w));
    other
}
fn ground(w: &World<'_>, at: Point, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}
fn leather(w: &World<'_>) {
    let dog = &w.monsters()[0];
    let a = w.pet_armor(dog).unwrap();
    assert!(a.equipped);
    assert_eq!(a.kind.as_deref(), Some(LEATHER));
    assert_eq!((a.weight_mg, a.capacity_mg), (3_772_000, 9_000_000));
    assert_eq!(
        (
            a.protection[&Bash],
            a.protection[&Cut],
            a.protection[&Bullet],
            a.protection[&Stab]
        ),
        (8, 8, 8, 6)
    );
    let bag = w.pet_bag(dog).unwrap();
    assert_eq!((bag.weight_mg, bag.volume_ml), (a.weight_mg, 250));
    assert!(w.pet_leash(dog).unwrap().native_rope);
}

/// Refit a dropped suit after a stair round trip. Its physical id and
/// the contents of the pack must stay distinct through each transfer.
#[test]
fn pet_armor_preserves_real_gear_and_drops_on_the_animal_square() {
    let s = saved(&native_column(), laden(), json!([{"typeid":LEATHER}]));
    let mut w = game(&s);
    let at = w.monsters()[0].position;
    let id = held(&w, LEATHER);
    let initial = state(&w);
    assert_eq!(w.pet_armor(&w.monsters()[0]).unwrap().weight_mg, 772_000);
    assert_eq!(w.pet_armor_actions(East), [Equip(id)]);
    assert!(w.pet_armor_actions(South).is_empty());
    assert!(w.interact_pet_armor(East, Remove).is_err());
    assert_eq!(state(&w), initial);
    let cost = w.elapsed_cost(200);
    assert_eq!(w.interact_pet_armor(East, Equip(id)).unwrap(), 200);
    assert_eq!(w.elapsed_moves(), u64::from(cost));
    leather(&w);
    w.travel_native(Down).unwrap();
    let mut w = copy(&s, &w);
    assert!(w.instance(id).is_none() && w.cargo_item(id).is_some());
    w.travel_native(Up).unwrap();
    let mut w = copy(&s, &w);
    leather(&w);
    assert_eq!(w.interact_pet_armor(East, Remove).unwrap(), 200);
    assert_eq!(ground(&w, at, LEATHER), [id]);
    assert!(ground(&w, w.player(), LEATHER).is_empty());
    assert!(w.cargo_item(id).is_none());
    w.interact_pet_armor(East, Equip(id)).unwrap();
    let w = copy(&s, &w);
    assert_eq!(w.pet_armor(&w.monsters()[0]).unwrap().armor, Some(id));
    leather(&w);
}

/// A native suit counts only until detached. Wear reduces material
/// thickness before rounding, and follows the same suit after refitting.
#[test]
fn pet_armor_retains_wear_and_never_recreates_a_native_suit() {
    let mut dog = laden();
    dog["armor_item"] = json!({"typeid":LEATHER,"damaged":1000});
    let s = saved(&Files::new(), dog, json!([]));
    let mut w = game(&s);
    let original = w.pet_armor(&w.monsters()[0]).unwrap();
    assert!(original.native_armor && original.armor.is_none());
    assert_eq!(original.protection[&Cut], 6);
    let at = w.monsters()[0].position;
    w.interact_pet_armor(East, Remove).unwrap();
    let mut w = copy(&s, &w);
    let id = ground(&w, at, LEATHER)[0];
    assert!(w.interact_pet_armor(East, Remove).is_err());
    assert_eq!(w.pet_armor(&w.monsters()[0]).unwrap().weight_mg, 772_000);
    w.interact_pet_armor(East, Equip(id)).unwrap();
    let mut w = copy(&s, &w);
    let fitted = w.pet_armor(&w.monsters()[0]).unwrap();
    assert_eq!(fitted.protection, original.protection);
    assert_eq!(fitted.armor, Some(id));
    assert!(!fitted.native_armor);
    w.interact_pet_armor(East, Remove).unwrap();
    let w = copy(&s, &w);
    assert_eq!(ground(&w, at, LEATHER), [id]);
}

/// Twelve stones and a 3 kg suit exactly fill the dog's 9 kg capacity.
/// BN requires spare weight for armor, and a matching animal body plan.
#[test]
fn pet_armor_requires_a_compatible_animal_and_strict_spare_weight() {
    for (kind, stones, allowed) in [
        ("mon_dog", 11, true),
        ("mon_dog", 12, false),
        ("mon_horse", 0, false),
        ("mon_manhack", 0, false),
    ] {
        let mut actor = pet();
        actor["typeid"] = json!(kind);
        actor["hp"] = json!(1);
        actor["inv"] = json!(vec![json!({"typeid":"rock","charges":1}); stones]);
        let s = saved(&Files::new(), actor, json!([{"typeid":LEATHER}]));
        let mut w = game(&s);
        let id = held(&w, LEATHER);
        let before = state(&w);
        assert_eq!(
            w.pet_armor_actions(East).contains(&Equip(id)),
            allowed,
            "{kind} {stones}"
        );
        assert_eq!(w.interact_pet_armor(East, Equip(id)).is_ok(), allowed);
        if !allowed {
            assert_eq!(state(&w), before);
        }
    }
}

/// Use a real acid field. The unarmored dog loses HP while a fitted
/// chitin suit prevents the same contact damage with the same seed.
#[test]
fn pet_armor_resists_contact_damage_with_the_actual_materials() {
    for protected in [false, true] {
        let mut dog = pet();
        if protected {
            dog["armor_item"] = json!({"typeid":CHITIN});
        }
        let s = saved(&Files::new(), dog, json!([]));
        let mut w = game(&s);
        w.enable_environment(s.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        if protected {
            let armor = w.pet_armor(&w.monsters()[0]).unwrap();
            assert_eq!((armor.protection[&Acid], armor.protection[&Heat]), (7, 2));
        }
        w.add_field(w.monsters()[0].position, FieldKind::Acid, 1)
            .unwrap();
        w.advance_time(100).unwrap();
        assert_eq!(w.monsters()[0].hp == 19, protected);
    }
}

/// Lethal fire drops armor, a loaded bag and a leash once. A recovered
/// suit must never remain hidden in the cargo store.
#[test]
fn pet_armor_drops_once_alongside_other_equipment_on_death() {
    let mut dog = laden();
    dog["hp"] = json!(1);
    let s = saved(&Files::new(), dog, json!([{"typeid":LEATHER}]));
    let burning = || {
        let mut w = game(&s);
        w.enable_environment(s.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w
    };
    let mut w = burning();
    let id = held(&w, LEATHER);
    w.interact_pet_armor(East, Equip(id)).unwrap();
    let at = w.monsters()[0].position;
    w.add_field(at, FieldKind::Fire, 3).unwrap();
    w.advance_time(100).unwrap();
    let mut restored = burning();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(restored.monsters().is_empty());
    assert_eq!(ground(&restored, at, LEATHER), [id]);
    assert!(restored.cargo_item(id).is_none());
    for kind in ["rock", "fanny", "rope_6_plastic"] {
        assert_eq!(ground(&restored, at, kind).len(), 1);
    }
}

/// Reject a changed rule hash, an invented original and invalid cargo
/// claims. A failed restoration must not affect a live animal's equipment.
#[test]
fn pet_armor_rejects_invalid_owners_and_older_rules() {
    let s = saved(&Files::new(), laden(), json!([{"typeid":LEATHER}]));
    let mut w = game(&s);
    assert!(w.enable_native_pet_armor().is_err());
    let id = held(&w, LEATHER);
    w.interact_pet_armor(East, Equip(id)).unwrap();
    assert!(legacy(&s)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(w
        .restore_snapshot(&legacy(&s).snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let before = state(&w);
    for (key, value) in [
        ("removed", json!(true)),
        ("fitted", json!(99999)),
        ("fitted", json!(0)),
    ] {
        let mut raw = before.clone();
        raw["zones"][0]["monsters"][0]["timers"]["pet_armor"][key] = value;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
        assert_eq!(state(&w), before);
    }
    let mut raw = before.clone();
    raw["pet_armor"] = json!(0);
    let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
    assert!(w.restore_snapshot(&bad, |_| unreachable!()).is_err());
    assert_eq!(state(&w), before);
}
