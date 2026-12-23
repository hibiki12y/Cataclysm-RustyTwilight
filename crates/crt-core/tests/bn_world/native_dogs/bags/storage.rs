//! Select actual inventory slots, including duplicate item kinds, and
//! prove that taking or dropping a stack never changes its neighbours.
use super::*;
use crt_core::{
    Action, Outcome,
    PetBagAction::{Dump, Store, Take},
    PetBagSlot::{Native, Stored},
};

fn pack(f: &Files, mut actor: Value, inv: Value, carried: Value) -> BnSave {
    actor["storage_item"] = json!({"typeid":"fanny"});
    actor["inv"] = inv;
    actors(f, json!([actor]));
    edit_native(f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = carried;
    });
    f.load().unwrap()
}

fn storage(s: &BnSave) -> World<'static> {
    let mut w = game(s);
    w.enable_native_pet_storage().unwrap();
    w
}

fn copy(s: &BnSave, w: &World<'_>) -> World<'static> {
    let mut next = storage(s);
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(state(w), state(&next));
    next
}

/// Take the middle native item, then put it back as a physical object.
/// Its former neighbours retain their indices through a floor round trip.
#[test]
fn pet_storage_retains_native_slots_and_returns_the_physical_id() {
    let s = pack(
        &native_column(),
        pet(),
        json!([{"typeid":"rock","charges":1},{"typeid":"hammer"},{"typeid":"rock","charges":1}]),
        json!([{"typeid":"rope_6"}]),
    );
    let mut w = storage(&s);
    let before = state(&w);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().capacity_ml, 3000);
    assert!(w.interact_pet_bag(East, Take(Native(3))).is_err());
    assert_eq!(state(&w), before);
    assert_eq!(w.interact_pet_bag(East, Take(Native(1))).unwrap(), 0);
    assert_eq!(w.elapsed_moves(), 0);
    let hammer = held(&w, "hammer");
    let rope = held(&w, "rope_6");
    let charge = w.drop_cost(hammer, 1).unwrap();
    assert_eq!(w.interact_pet_bag(East, Store(hammer)).unwrap(), charge);
    w.interact_pet_bag(East, Store(rope)).unwrap();
    let view = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!(
        view.contents.iter().map(|i| i.slot).collect::<Vec<_>>(),
        [Native(0), Native(2), Stored(hammer), Stored(rope)]
    );
    assert!(w.instance(hammer).is_none() && w.cargo_item(hammer).is_some());
    w.travel_native(Down).unwrap();
    let mut w = copy(&s, &w);
    w.travel_native(Up).unwrap();
    let mut w = copy(&s, &w);
    let stamp = w.elapsed_moves();
    assert_eq!(w.interact_pet_bag(East, Take(Stored(hammer))).unwrap(), 0);
    assert_eq!(w.elapsed_moves(), stamp);
    assert_eq!(held(&w, "hammer"), hammer);
    assert!(w.interact_pet_bag(East, Take(Native(1))).is_err());
    assert_eq!(w.interact_pet_bag(East, Dump).unwrap(), 200);
    let mut w = copy(&s, &w);
    assert_eq!(ground(&w, w.player(), "rock").len(), 2);
    assert_eq!(ground(&w, w.player(), "rope_6"), [rope]);
    assert!(w.pet_bag(&w.monsters()[0]).unwrap().contents.is_empty());
    assert!(!w.pet_bag_actions(East).contains(&Dump));
    assert_eq!(w.interact_pet_bag(East, Remove).unwrap(), 200);
    let w = copy(&s, &w);
    assert_eq!(ground(&w, w.player(), "rock").len(), 2);
    assert_eq!(ground(&w, w.player(), "fanny").len(), 1);
}

/// Eleven rocks leave exactly one 250 ml slot in the native 3 L bag.
/// A twelfth fits, and a thirteenth must not consume moves or change ids.
#[test]
fn pet_storage_accepts_an_exact_volume_fit_and_refuses_overflow() {
    let s = pack(
        &Files::new(),
        pet(),
        json!(vec![json!({"typeid":"rock","charges":1}); 11]),
        json!([{"typeid":"rock","charges":1},{"typeid":"rock","charges":1}]),
    );
    let mut w = storage(&s);
    let ids: Vec<_> = w
        .instances()
        .filter(|i| i.position.is_none() && w.item_id(i.kind) == "rock")
        .map(|i| i.id)
        .collect();
    assert_eq!(ids.len(), 2);
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert_eq!((bag.capacity_ml, bag.volume_ml), (3000, 2750));
    assert_eq!((bag.capacity_mg, bag.weight_mg), (9_000_000, 5_772_000));
    w.interact_pet_bag(East, Store(ids[1])).unwrap();
    let mut w = copy(&s, &w);
    assert_eq!(w.pet_bag(&w.monsters()[0]).unwrap().volume_ml, 3000);
    let before = state(&w);
    assert!(!w.pet_bag_actions(East).contains(&Store(ids[0])));
    assert!(w.interact_pet_bag(East, Store(ids[0])).is_err());
    assert_eq!(state(&w), before);
    assert_eq!(w.interact_pet_bag(East, Remove).unwrap(), 400);
    assert_eq!(ground(&w, w.player(), "rock").len(), 12);
    assert_eq!(w.instance(ids[1]).unwrap().position, Some(w.player()));
    assert_eq!(w.instance(ids[0]).unwrap().position, None);
}

/// A small pet can run out of strength before it fills the bag. Reject
/// a heavy item even with extensive free volume and a visible destination.
#[test]
fn pet_storage_checks_animal_weight_separately_from_bag_space() {
    let mut rabbit = pet();
    rabbit["typeid"] = json!("mon_rabbit");
    rabbit["hp"] = json!(1);
    let s = pack(
        &Files::new(),
        rabbit,
        json!([]),
        json!([{"typeid":"hammer"}]),
    );
    let mut w = storage(&s);
    let hammer = held(&w, "hammer");
    let (weight, volume) = w.dimensions(w.instance(hammer).unwrap());
    let bag = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(bag.capacity_ml >= volume && bag.weight_mg + weight > bag.capacity_mg);
    let before = state(&w);
    assert!(w.interact_pet_bag(East, Store(hammer)).is_err());
    assert_eq!(state(&w), before);
}

/// Invalid slot order, duplicate owners and a disabled storage revision
/// must all fail before a live item can be moved to another owner.
#[test]
fn pet_storage_rejects_forged_slots_and_stale_owners() {
    let s = pack(
        &Files::new(),
        pet(),
        json!([{"typeid":"hammer"},{"typeid":"rock"}]),
        json!([{"typeid":"rope_6"}]),
    );
    let mut w = storage(&s);
    let id = held(&w, "rope_6");
    w.interact_pet_bag(East, Take(Native(0))).unwrap();
    w.interact_pet_bag(East, Store(id)).unwrap();
    let base = state(&w);
    assert!(game(&s)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (key, value) in [
        ("taken", json!([0, 0])),
        ("taken", json!([1, 0])),
        ("taken", json!([2])),
        ("stored", json!([id, id])),
        ("stored", json!([99999])),
        ("stored", json!([])),
    ] {
        let mut edited = base.clone();
        edited["zones"][0]["monsters"][0]["timers"]["bag"][key] = value;
        let forged: WorldSnapshot = serde_json::from_value(edited).unwrap();
        let mut fresh = storage(&s);
        let before = state(&fresh);
        assert!(
            fresh.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{key}"
        );
        assert_eq!(state(&fresh), before);
    }
}

/// Inspect prices before each transfer, then kill the animal with a
/// mixture of original and transferred objects still in its bag.
#[test]
fn pet_storage_previews_transfers_and_drops_each_remaining_stack_once() {
    let mut dog = pet();
    dog["hp"] = json!(1);
    let s = pack(
        &Files::new(),
        dog,
        json!([{"typeid":"rock","charges":1},{"typeid":"hammer"}]),
        json!([{"typeid":"rope_6"}]),
    );
    let burning = || {
        let mut w = storage(&s);
        w.enable_environment(s.calendar(), 9).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w
    };
    let restore = |w: &World<'_>| {
        let mut other = burning();
        other
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(w), state(&other));
        other
    };
    let mut w = burning();
    let rope = held(&w, "rope_6");
    let before = state(&w);
    assert_eq!(w.pet_bag_cost(East, Take(Native(1))), Some(0));
    assert_eq!(w.pet_bag_cost(East, Take(Native(2))), None);
    assert_eq!(w.pet_bag_cost(East, Dump), Some(200));
    assert_eq!(w.pet_bag_cost(East, Remove), Some(400));
    assert_eq!(w.pet_bag_cost(South, Remove), None);
    assert_eq!(state(&w), before);
    w.interact_pet_bag(East, Take(Native(1))).unwrap();
    let hammer = held(&w, "hammer");
    let price = w.pet_bag_cost(East, Store(rope)).unwrap();
    assert_eq!(price, w.drop_cost(rope, 1).unwrap());
    assert_eq!(w.interact_pet_bag(East, Store(rope)).unwrap(), price);
    let mut w = restore(&w);
    let at = w.monsters()[0].position;
    assert_eq!(w.pet_bag_cost(East, Take(Native(1))), None);
    assert_eq!(w.pet_bag_cost(East, Take(Stored(rope))), Some(0));
    assert_eq!(w.pet_bag_cost(East, Store(rope)), None);
    w.add_field(at, Fire, 3).unwrap();
    w.advance_time(100).unwrap();
    let w = restore(&w);
    assert!(w.monsters().is_empty());
    assert_eq!(held(&w, "hammer"), hammer);
    assert!(ground(&w, at, "hammer").is_empty());
    assert_eq!(ground(&w, at, "rope_6"), [rope]);
    assert!(w.cargo_item(rope).is_none());
    for kind in ["rock", "fanny"] {
        assert_eq!(ground(&w, at, kind).len(), 1);
    }
}

#[path = "storage/stash.rs"]
mod stash;

/// A dog carries a lit stick, whose fuse waits in the bag. Taking it out is
/// free, but from then on it burns. The bag refuses it, or a survivor could
/// stop every fuse for good.
#[test]
fn pet_storage_keeps_no_burning_fuse() {
    let s = pack(
        &native_column(),
        pet(),
        json!([{"typeid":"dynamite_act","active":true,"charges":5}]),
        json!([]),
    );
    let mut w = storage(&s);
    w.advance_time(1_000).unwrap();
    assert!(w.active_explosives().is_empty());
    let mut w = copy(&s, &w);
    w.interact_pet_bag(East, Take(Native(0))).unwrap();
    let mut w = copy(&s, &w);
    let stick = held(&w, "dynamite_act");
    let mut hasty = copy(&s, &w);
    let target = w.player().neighbor(South).unwrap();
    let throw = Action::Throw { id: stick, target };
    assert_eq!(hasty.apply(throw), Outcome::Thrown);
    assert_eq!(hasty.active_explosives()[0].detonate_at, 1_600);
    w.advance_time(100).unwrap();
    let [bomb] = w.active_explosives() else {
        panic!("one charge expected");
    };
    assert_eq!((bomb.item, bomb.detonate_at), (Some(stick), 1_600));
    let before = state(&w);
    assert!(w.interact_pet_bag(East, Store(stick)).is_err());
    assert_eq!(state(&w), before);
}
