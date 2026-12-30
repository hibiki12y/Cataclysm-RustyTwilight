//! Exercise free pet commands with native equipment, then reconstruct the
//! same physical items from a fresh world, including on a parked floor.
use super::*;
use crt_core::{
    overmap::Vertical::{Down, Up},
    Direction::{East, South, SouthEast},
    LeashAction::*,
    LeashState, Outcome, WorldSnapshot,
};

fn effect(id: &str) -> Value {
    json!({"12":{"eff_type":id,"bp":"num_bp","duration":1,"permanent":true,"intensity":1}})
}

fn pet() -> Value {
    json!({"typeid":"mon_dog","pos_abs":[-6,-7,0],"hp":19,"friendly":-1,
        "effects":{"pet":effect("pet")}})
}

fn equipped(files: &Files, rows: Value) -> BnSave {
    actors(files, rows);
    edit_native(files, "test.sav", |b| {
        b["player"]["worn"] = json!([{"typeid":"backpack"}]);
        b["player"]["inv"] =
            json!([{"typeid":"rope_6"},{"typeid":"string_36"},{"typeid":"rope_6_plastic"}]);
    });
    files.load().unwrap()
}

fn game(s: &BnSave) -> World<'static> {
    let mut w = trained(s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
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

/// Pick the second real rope and try both invalid and valid orders.
/// Tying preserves a held leash, and leading a tied dog unties it.
#[test]
fn pet_leashes_choose_exact_items_and_leave_time_unchanged() {
    let mut friend = pet();
    friend["effects"] = json!({});
    friend["pos_abs"] = json!([-7, -6, 0]);
    let mut wild = pet();
    wild["friendly"] = json!(0);
    wild["pos_abs"] = json!([-6, -6, 0]);
    let s = equipped(&Files::new(), json!([pet(), friend, wild]));
    let mut w = game(&s);
    let first = held(&w, "rope_6");
    let second = held(&w, "rope_6_plastic");
    let string = held(&w, "string_36");
    let before = state(&w);
    assert_eq!(w.leash_actions(East), [Attach(first), Attach(second)]);
    assert_eq!(w.pet_leash(&w.monsters()[0]), Some(LeashState::default()));
    for dir in [South, SouthEast] {
        assert!(w.leash_actions(dir).is_empty());
        assert!(w.interact_pet_leash(dir, Attach(second)).is_err());
    }
    for action in [
        Attach(string),
        Attach(0),
        Remove,
        Lead,
        Tie,
        Untie,
        StopLeading,
    ] {
        assert!(w.interact_pet_leash(East, action).is_err());
    }
    assert_eq!(state(&w), before);
    let on = w.interact_pet_leash(East, Attach(second)).unwrap();
    assert_eq!(on.rope, Some(second));
    assert!(on.leashed && !on.tied && !on.leading && !on.native_rope);
    assert!(w.cargo_item(second).is_some() && w.instance(second).is_none());
    assert!(w.instance(first).is_some());
    assert!(w.interact_pet_leash(East, Lead).unwrap().leading);
    let tied = w.interact_pet_leash(East, Tie).unwrap();
    assert!(tied.leading && tied.tied);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
    let mut w = restored(&s, &w);
    assert_eq!(w.leash_actions(East), [Untie, StopLeading]);
    let before = state(&w);
    assert!(w.interact_pet_leash(East, Remove).is_err());
    assert_eq!(state(&w), before);
    assert!(w.interact_pet_leash(East, StopLeading).unwrap().tied);
    let leading = w.interact_pet_leash(East, Lead).unwrap();
    assert!(!leading.tied && leading.leading);
    let off = w.interact_pet_leash(East, Remove).unwrap();
    assert_eq!(off, LeashState::default());
    let w = restored(&s, &w);
    assert_eq!(held(&w, "rope_6_plastic"), second);
    assert!(w.cargo_item(second).is_none());
    assert_eq!(w.elapsed_moves(), 0);
}

/// What: the rope around the survivor's body is a leash too. Why: BN looks
/// through the worn things as well, and a rancher starts with the rope on.
/// How: wear a rope, tie it to the pet and look that it left the body.
#[test]
fn pet_leashes_take_a_worn_rope() {
    let s = equipped(&Files::new(), json!([pet()]));
    let mut w = game(&s);
    let rope = held(&w, "rope_6");
    assert!(matches!(w.apply(w.dressing(rope)), Outcome::Worn(_)));
    assert!(w.leash_actions(East).contains(&Attach(rope)));
    w.interact_pet_leash(East, Attach(rope)).unwrap();
    assert!(!w.worn_armor_ids().any(|id| id == rope));
    assert!(w.cargo_item(rope).is_some());
    restored(&s, &w);
}

/// A legacy tether can become a leash without creating a free rope.
/// A real tied_item is recovered once, even after reattaching its new id.
#[test]
fn pet_leashes_untie_legacy_animals_without_minting_gear() {
    for physical in [false, true] {
        let mut m = pet();
        m["effects"]["tied"] = effect("tied");
        if physical {
            m["tied_item"] = json!({"typeid":"rope_6"});
        }
        let files = Files::new();
        actors(&files, json!([m]));
        edit_native(&files, "test.sav", |b| {
            b["player"]["worn"] = json!([{"typeid":"backpack"}])
        });
        let s = files.load().unwrap();
        let mut w = game(&s);
        assert_eq!(w.leash_actions(East), [Untie]);
        let free = w.interact_pet_leash(East, Untie).unwrap();
        assert!(free.leashed && !free.tied);
        assert_eq!(free.native_rope, physical);
        let mut w = restored(&s, &w);
        w.interact_pet_leash(East, Remove).unwrap();
        let mut w = restored(&s, &w);
        assert!(w.interact_pet_leash(East, Remove).is_err());
        assert_eq!(w.leash_actions(East).len(), usize::from(physical));
        if physical {
            let id = held(&w, "rope_6");
            w.interact_pet_leash(East, Attach(id)).unwrap();
            let mut w = restored(&s, &w);
            w.interact_pet_leash(East, Remove).unwrap();
            assert_eq!(held(&w, "rope_6"), id);
            assert_eq!(w.leash_actions(East), [Attach(id)]);
        }
    }
}

/// A tied animal waits on the original floor. Its rope remains owned by
/// that animal while the survivor saves downstairs and then returns.
#[test]
fn pet_leashes_keep_parked_items_out_of_the_backpack() {
    let s = equipped(&native_column(), json!([pet()]));
    let mut w = game(&s);
    let id = held(&w, "rope_6");
    w.interact_pet_leash(East, Attach(id)).unwrap();
    let tied = w.interact_pet_leash(East, Tie).unwrap();
    w.travel_native(Down).unwrap();
    let mut w = restored(&s, &w);
    assert!(w.instance(id).is_none() && w.cargo_item(id).is_some());
    w.travel_native(Up).unwrap();
    let mut w = restored(&s, &w);
    assert_eq!(w.pet_leash(&w.monsters()[0]), Some(tied));
    w.interact_pet_leash(East, Untie).unwrap();
    w.interact_pet_leash(East, Remove).unwrap();
    assert_eq!(held(&w, "rope_6"), id);
}

/// A rabbit normally stays put. Leading it makes even a slow rabbit
/// close a two-square gap in one second and stop beside the survivor.
#[test]
fn pet_leashes_override_species_wait_and_compensate_for_slow_speed() {
    let mut m = pet();
    m["typeid"] = json!("mon_rabbit");
    m["pos_abs"] = json!([-7, -5, 0]);
    m["speed"] = json!(20);
    m["hp"] = json!(1);
    m["effects"]["leashed"] = effect("leashed");
    m["effects"]["led_by_leash"] = effect("led_by_leash");
    m["tied_item"] = json!({"typeid":"rope_6"});
    let s = equipped(&Files::new(), json!([m]));
    let mut w = game(&s);
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(true));
    w.advance_time(100).unwrap();
    let w = restored(&s, &w);
    let at = w.monsters()[0].position;
    assert_eq!(
        w.player().x.abs_diff(at.x).max(w.player().y.abs_diff(at.y)),
        1
    );
    let mut w = w;
    let dir = crt_core::Direction::ALL
        .into_iter()
        .find(|&d| w.player().neighbor(d) == Some(at))
        .unwrap();
    w.interact_pet_leash(dir, StopLeading).unwrap();
    assert_eq!(w.native_animal_following(&w.monsters()[0]), Some(false));
}

/// Reject a second owner, forged equipment, a missing rope and a changed
/// campaign version before replacing the survivor or moving an item.
#[test]
fn pet_leashes_reject_invalid_ownership_and_mixed_rules_atomically() {
    let mut second = pet();
    second["pos_abs"] = json!([-7, -6, 0]);
    let s = equipped(&Files::new(), json!([pet(), second]));
    let mut w = game(&s);
    let id = held(&w, "rope_6");
    w.interact_pet_leash(East, Attach(id)).unwrap();
    w.interact_pet_leash(South, Attach(held(&w, "rope_6_plastic")))
        .unwrap();
    let snapshot = state(&w);
    let mut legacy = trained(&s);
    legacy.enable_native_animal_followers().unwrap();
    assert!(legacy.leash_actions(East).is_empty());
    assert!(legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert!(w
        .restore_snapshot(&legacy.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(state(&w), snapshot);
    for (key, val) in [
        ("/pet_leashes", json!(false)),
        ("/zones/0/monsters/0/timers/leash/rope", json!(null)),
        ("/zones/0/monsters/0/timers/leash/rope", json!(99999)),
        ("/zones/0/monsters/0/timers/leash/leashed", json!(false)),
        ("/zones/0/monsters/0/timers/leash/native_rope", json!(true)),
        ("/zones/0/monsters/1/timers/leash/rope", json!(id)),
    ] {
        let mut raw = snapshot.clone();
        *raw.pointer_mut(key).unwrap() = val;
        let forged: WorldSnapshot = serde_json::from_value(raw).unwrap();
        let mut initial = game(&s);
        let before = state(&initial);
        assert!(
            initial
                .restore_snapshot(&forged, |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(state(&initial), before);
    }
}

/// After the first step a rabbit nine tiles away is still held at eight.
/// One tile farther away it loses the grip, keeping the physical rope.
#[test]
fn pet_leashes_drop_only_the_grip_beyond_eight_tiles() {
    for (x, following) in [(-2, true), (-1, false)] {
        let files = Files::new();
        edit_native(&files, "test.sav", |j| {
            j["turn"] = json!(43200);
            j["player"]["abs_pos"] = json!([-11, -11, 0]);
        });
        let mut m = pet();
        m["typeid"] = json!("mon_rabbit");
        m["pos_abs"] = json!([x, -11, 0]);
        m["hp"] = json!(1);
        m["speed"] = json!(100);
        m["effects"]["leashed"] = effect("leashed");
        m["effects"]["led_by_leash"] = effect("led_by_leash");
        m["tied_item"] = json!({"typeid":"rope_6"});
        let s = equipped(&files, json!([m]));
        let mut w = game(&s);
        w.advance_time(100).unwrap();
        let w = restored(&s, &w);
        let m = &w.monsters()[0];
        assert_eq!(w.native_animal_following(m), Some(following));
        if !following {
            let snapshot = state(&w);
            let leash = &snapshot["zones"][0]["monsters"][0]["timers"]["leash"];
            assert_eq!(leash["native_rope"], true);
            assert_eq!(leash["leashed"], true);
            assert_eq!(leash["leading"], false);
        }
    }
}

/// BN stores several ropes as a single charge count. The profile loader
/// expands it into distinct units so fitting one does not take its siblings.
#[test]
fn pet_leashes_isolate_one_charge_and_leave_long_rope_unavailable() {
    let files = Files::new();
    actors(&files, json!([pet()]));
    edit_native(&files, "test.sav", |b| {
        b["player"]["worn"] = json!([{"typeid":"backpack"}]);
        b["player"]["inv"] =
            json!([{"typeid":"rope_6","charges":3},{"typeid":"rope_30","charges":1}]);
    });
    let s = files.load().unwrap();
    let mut w = game(&s);
    let ids: Vec<_> = w
        .instances()
        .filter(|i| i.position.is_none() && w.item_id(i.kind) == "rope_6")
        .map(|i| i.id)
        .collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.iter().all(|&id| w.pack_charges(id) == Some(1)));
    assert_eq!(
        w.leash_actions(East),
        ids.iter().copied().map(Attach).collect::<Vec<_>>()
    );
    w.interact_pet_leash(East, Attach(ids[1])).unwrap();
    let mut w = restored(&s, &w);
    assert_eq!(w.pack_charges(ids[0]), Some(1));
    assert_eq!(w.pack_charges(ids[2]), Some(1));
    assert!(w.instance(ids[1]).is_none() && w.cargo_item(ids[1]).is_some());
    w.interact_pet_leash(East, Remove).unwrap();
    assert!(ids.iter().all(|&id| w.pack_charges(id) == Some(1)));
    assert_eq!(w.leash_actions(East).len(), 3);
}
