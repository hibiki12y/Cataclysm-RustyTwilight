//! Native monster inventory occupies different slots from fitted equipment.
//! Exercise those slots through real item placement, floor travel and death.
use super::*;
use crt_core::{
    overmap::Vertical::{Down, Up},
    Direction::{East, South},
    FieldKind::Fire,
    PetBagAction::{Attach, Remove},
    PetBagSlot, WorldSnapshot,
};

fn pet() -> Value {
    json!({"typeid":"mon_dog","hp":19,"friendly":-1,"pos_abs":[-6,-7,0],
        "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"permanent":true,"intensity":1}}}})
}

fn packed() -> Value {
    let mut m = pet();
    m["storage_item"] = json!({"typeid":"backpack"});
    m["inv"] = json!([{"typeid":"hammer"},{"typeid":"rock"}]);
    m
}

fn old(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w
}

fn game(s: &BnSave) -> World<'static> {
    let mut w = old(s);
    w.enable_native_pet_bags().unwrap();
    w
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restored(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut copy = game(s);
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn ground(w: &World<'_>, at: Point, kind: &str) -> Vec<u64> {
    w.instances()
        .filter(|it| it.position == Some(at) && w.item_id(it.kind) == kind)
        .map(|it| it.id)
        .collect()
}

/// A bag without a serialized has_bag effect is still a physical bag.
/// Removal dumps inventory first, without moving armor or the pet's rope.
#[test]
fn pet_bags_recover_native_inventory_then_refit_the_same_bag() {
    let files = Files::new();
    let mut m = packed();
    m["armor_item"] = json!({"typeid":"bandana"});
    m["tied_item"] = json!({"typeid":"rope_6"});
    m["effects"]["leashed"] =
        json!({"12":{"eff_type":"leashed","bp":"num_bp","duration":1,"intensity":1}});
    actors(&files, json!([m]));
    let s = files.load().unwrap();
    let mut w = game(&s);
    let before = state(&w);
    let view = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(view.equipped && view.native_bag && view.bag.is_none());
    assert_eq!(view.kind.as_deref(), Some("backpack"));
    assert!(view.capacity_ml > view.volume_ml && view.volume_ml > 0);
    assert_eq!(
        view.contents
            .iter()
            .map(|it| (it.slot, it.kind.as_str()))
            .collect::<Vec<_>>(),
        [
            (PetBagSlot::Native(0), "hammer"),
            (PetBagSlot::Native(1), "rock")
        ]
    );
    assert_eq!(w.pet_bag_actions(East), [Remove]);
    assert_eq!(state(&w), before);
    let at = w.player();
    let cost = w.elapsed_cost(400);
    assert_eq!(w.interact_pet_bag(East, Remove).unwrap(), 400);
    assert_eq!(w.elapsed_moves(), u64::from(cost));
    let mut w = restored(&s, &w);
    let bag = ground(&w, at, "backpack")[0];
    for kind in ["hammer", "rock", "backpack"] {
        assert_eq!(ground(&w, at, kind).len(), 1);
    }
    for kind in ["bandana", "rope_6"] {
        assert!(ground(&w, at, kind).is_empty());
    }
    assert!(w.pet_leash(&w.monsters()[0]).unwrap().native_rope);
    assert_eq!(w.interact_pet_bag(East, Attach(bag)).unwrap(), 200);
    let mut w = restored(&s, &w);
    let view = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(view.bag, Some(bag));
    assert!(!view.native_bag && view.contents.is_empty());
    assert_eq!(w.interact_pet_bag(East, Remove).unwrap(), 200);
    let w = restored(&s, &w);
    assert_eq!(ground(&w, at, "backpack"), [bag]);
    assert_eq!(ground(&w, at, "hammer").len(), 1);
    assert_eq!(ground(&w, at, "rock").len(), 1);
}

/// An empty worn pack can be detached without a second equipment action.
/// A failed attempt on a friendly non-pet cannot consume that same pack.
#[test]
fn pet_bags_move_worn_storage_and_wait_on_the_original_floor() {
    let f = native_column();
    actors(
        &f,
        json!([pet(),{"typeid":"mon_dog","friendly":-1,"hp":17,"pos_abs":[-7,-6,0]}]),
    );
    edit_native(&f, "test.sav", |b| {
        b["player"]["worn"] = json!([{"typeid":"backpack"}])
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    let id = held(&w, "backpack");
    assert!(w.instance(id).unwrap().equipped);
    let before = state(&w);
    assert!(w.pet_bag_actions(South).is_empty());
    assert!(w.interact_pet_bag(South, Attach(id)).is_err());
    assert!(w.interact_pet_bag(East, Remove).is_err());
    assert_eq!(state(&w), before);
    assert_eq!(w.interact_pet_bag(East, Attach(id)).unwrap(), 200);
    assert!(w.instance(id).is_none() && w.cargo_item(id).is_some());
    assert!(!w.worn_armor_ids().any(|n| n == id));
    w.travel_native(Down).unwrap();
    let mut w = restored(&s, &w);
    w.travel_native(Up).unwrap();
    let mut w = restored(&s, &w);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().bag, Some(id));
    w.interact_pet_bag(East, Remove).unwrap();
    assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
}

/// Use lethal fire on the dog's square. An attached bag drops there and
/// an already emptied one stays on the survivor's square without a copy.
#[test]
fn pet_bags_drop_only_remaining_slots_on_death() {
    let burning = |s: &BnSave| {
        let mut w = game(s);
        w.enable_environment(s.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w
    };
    let restore = |s: &BnSave, w: &World<'_>| {
        let mut other = burning(s);
        other
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(w), state(&other));
        other
    };

    for remove in [false, true] {
        let f = Files::new();
        let mut m = packed();
        m["hp"] = json!(1);
        actors(&f, json!([m]));
        let s = f.load().unwrap();
        let mut w = burning(&s);
        let at = w.monsters()[0].position;
        if remove {
            w.interact_pet_bag(East, Remove).unwrap();
            w = restore(&s, &w);
        }
        w.add_field(at, Fire, 3).unwrap();
        w.advance_time(100).unwrap();
        let w = restore(&s, &w);
        assert!(w.monsters().is_empty());
        for kind in ["backpack", "hammer", "rock"] {
            assert_eq!(ground(&w, at, kind).len(), usize::from(!remove));
            assert_eq!(ground(&w, w.player(), kind).len(), usize::from(remove));
        }
    }
}

/// A second actor cannot claim a physical id, and a replacement bag
/// cannot silently put the original bag or its contents back on the pet.
#[test]
fn pet_bags_reject_forged_claims_and_mixed_revisions() {
    let f = Files::new();
    let mut other = pet();
    other["pos_abs"] = json!([-7, -6, 0]);
    actors(&f, json!([packed(), other]));
    let s = f.load().unwrap();
    let mut w = game(&s);
    w.interact_pet_bag(East, Remove).unwrap();
    let id = ground(&w, w.player(), "backpack")[0];
    w.interact_pet_bag(East, Attach(id)).unwrap();
    let snapshot = state(&w);
    let mut legacy = old(&s);
    assert!(legacy.pet_bag_actions(East).is_empty());
    assert!(legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (key, value) in [
        ("removed", json!(false)),
        ("fitted", json!(null)),
        ("fitted", json!(99999)),
        ("taken", json!([])),
        ("taken", json!([0, 0])),
        ("taken", json!([0, 1, 2])),
    ] {
        let mut raw = snapshot.clone();
        raw["zones"][0]["monsters"][0]["timers"]["bag"][key] = value;
        let forged: WorldSnapshot = serde_json::from_value(raw).unwrap();
        let mut fresh = game(&s);
        let before = state(&fresh);
        assert!(
            fresh.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{key}"
        );
        assert_eq!(state(&fresh), before);
    }
    let mut raw = snapshot;
    raw["zones"][0]["monsters"][1]["timers"] = json!({"ready":{},"holding_until":0,
        "bag":{"fitted":id,"removed":false,"taken":[]}});
    let forged: WorldSnapshot = serde_json::from_value(raw).unwrap();
    assert!(game(&s)
        .restore_snapshot(&forged, |_| unreachable!())
        .is_err());
}

#[path = "bags/storage.rs"]
mod storage;
