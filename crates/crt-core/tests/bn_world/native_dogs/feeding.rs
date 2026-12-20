//! Offer physical BN portions to pets and wild animals. Preserve the
//! friendship separately from the short feeding and bonding effects.
use super::*;
use crt_core::{
    BodyPart,
    Direction::{East, South},
    MonsterAttitude,
    PetFeedingOutcome::{Declined, Fed, Refused, Stolen, Tamed},
    WorldSnapshot,
};

fn wild(kind: &str) -> Value {
    json!({"typeid":kind,"hp":5,"pos_abs":[-6,-7,0],"friendly":0})
}

pub(super) fn effect(mon: &mut Value, id: &str, seconds: u32) {
    mon["effects"][id] =
        json!({"12":{"eff_type":id,"bp":"num_bp","duration":seconds,"intensity":1}});
}

fn saved(f: &Files, animal: Value, foods: &[&str]) -> BnSave {
    actors(f, json!([animal]));
    edit_native(f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = Value::Array(foods.iter().map(|id| json!({"typeid":id})).collect());
    });
    f.load().unwrap()
}

pub(super) fn game(s: &BnSave) -> World<'static> {
    let mut w = armor::game(s);
    w.enable_native_pet_feeding().unwrap();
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
    assert_eq!(state(w), state(&other));
    other
}

/// A cat is not a mount. Choose the second of two matching portions
/// and verify the cat becomes a named companion with a working leash.
#[test]
fn pet_feeding_tames_a_cat_and_consumes_only_the_selected_id() {
    let s = saved(
        &Files::new(),
        wild("mon_cat"),
        &["dogfood", "catfood", "catfood", "rope_6_plastic"],
    );
    let mut w = game(&s);
    let before = state(&w);
    let food = w.pet_feeding(East).unwrap();
    assert_eq!(food.food_ids.len(), 3);
    assert_eq!(food.accepted_ids, &food.food_ids[1..]);
    assert!(food.can_feed && !food.tame);
    assert!(w.pet_bond(&w.monsters()[0]).is_none());
    let rope = held(&w, "rope_6_plastic");
    for id in [rope, 0, u64::MAX] {
        assert!(w.feed_pet(East, id, false).is_err());
        assert_eq!(state(&w), before);
    }
    let [first, second] = food.accepted_ids[..] else {
        panic!("two portions")
    };
    assert_eq!(w.offer_pet_food(East, second, false).unwrap(), Tamed);
    assert!(w.instance(first).is_some() && w.instance(second).is_none());
    assert_eq!(w.elapsed_moves(), 100);
    let info = w.pet_feeding(East).unwrap();
    assert!(info.tame && info.can_feed);
    assert_eq!(info.accepted_ids, [first]);
    assert_eq!(
        (info.well_fed_seconds, info.bonding_seconds, info.bond_level),
        (86399, 28799, 1)
    );
    assert_eq!(
        w.monsters()[0].attitude(w.player()),
        MonsterAttitude::Friend
    );
    w.rename_pet(East, "Whiskers").unwrap();
    w.interact_pet_leash(East, crt_core::LeashAction::Attach(rope))
        .unwrap();
    let w = copy(&s, &w);
    assert_eq!(w.pet_display_name(&w.monsters()[0]), Some("Whiskers"));
    assert_eq!(w.pet_leash(&w.monsters()[0]).unwrap().rope, Some(rope));
    assert_eq!(w.pet_feeding(East), Some(info));
}

/// Rejecting a meal on the selected square still spends a second. An
/// empty square, a wrong diet and a declined extra portion all keep it.
#[test]
fn pet_feeding_attempts_charge_one_second_and_keep_unaccepted_food() {
    let mut dog = armor::pet();
    effect(&mut dog, "well_fed", 91);
    let s = saved(&Files::new(), dog, &["birdfood", "dogfood"]);
    let mut w = game(&s);
    let wrong = held(&w, "birdfood");
    let right = held(&w, "dogfood");
    assert!(w.pet_feeding(South).is_none());
    for (dir, id, expected) in [
        (South, right, Refused),
        (East, wrong, Refused),
        (East, right, Declined),
    ] {
        let elapsed = w.elapsed_moves();
        assert_eq!(w.offer_pet_food(dir, id, false).unwrap(), expected);
        assert_eq!(w.elapsed_moves(), elapsed + 100);
        assert!(w.instance(id).is_some());
        let info = w.pet_feeding(East).unwrap();
        assert_eq!(info.well_fed_seconds, 91 - w.elapsed_moves() / 100);
        assert_eq!(info.bond_level, 0);
    }
    let mut w = copy(&s, &w);
    assert_eq!(w.offer_pet_food(East, right, true).unwrap(), Fed);
    let info = copy(&s, &w).pet_feeding(East).unwrap();
    assert_eq!((info.well_fed_seconds, info.bond_level), (86399, 1));
    assert_eq!(info.food_ids, [wrong]);
    assert!(!info.can_feed);
}

/// Exercise native tamer traits and the feral survivor veto. Rejected
/// food stays available even when the creature has the right diet.
#[test]
fn pet_feeding_observes_feral_and_empathy_requirements() {
    for (species, food, mutation, accepted) in [
        ("mon_dog", "dogfood", Some("PROF_FERAL"), false),
        ("mon_moose", "cattlefodder", None, false),
        ("mon_moose", "cattlefodder", Some("ANIMALEMPATH"), true),
    ] {
        let files = Files::new();
        if let Some(id) = mutation {
            edit_native(&files, "test.sav", |j| {
                j["player"]["mutations"] = json!({(id):{}})
            });
        }
        let s = saved(&files, wild(species), &[food]);
        let mut w = game(&s);
        let id = held(&w, food);
        assert_eq!(w.pet_feeding(East).unwrap().can_feed, accepted);
        assert_eq!(w.feed_pet(East, id, true).unwrap(), 100);
        assert_eq!(w.instance(id).is_none(), accepted);
        assert_eq!(w.elapsed_moves(), 100);
        copy(&s, &w);
    }
}

/// A newly completed bond uses the native avatar id. An imported
/// level-ten bond with someone else can never be reassigned by feeding.
#[test]
fn pet_feeding_assigns_an_owner_only_when_reaching_level_ten() {
    for (start, owner) in [(9, 1), (10, 42)] {
        let mut dog = armor::pet();
        dog["pet_bond_level"] = json!(start);
        if start == 10 {
            dog["bonded_character_id"] = json!(owner);
        }
        let s = saved(&Files::new(), dog, &["dogfood"]);
        let mut w = game(&s);
        w.feed_pet(East, held(&w, "dogfood"), false).unwrap();
        let w = copy(&s, &w);
        let bond = w.pet_bond(&w.monsters()[0]).unwrap();
        assert_eq!(
            (bond.bond_level, bond.bonded_character_id),
            (10, Some(owner))
        );
        assert_eq!(bond.bonding_seconds, if start == 10 { 0 } else { 28799 });
    }
}

/// Vary the cooldown roll in a fresh game, then resume the same state
/// twice. Successful rolls extend the existing effect by eight hours.
#[test]
fn pet_feeding_replays_both_outcomes_of_the_native_bonding_cooldown() {
    let mut dog = armor::pet();
    effect(&mut dog, "pet_bonding", 90);
    dog["pet_bond_level"] = json!(2);
    let s = saved(&Files::new(), dog, &["dogfood", "dogfood"]);
    let initial = state(&game(&s));
    let mut seen = [false; 2];
    for seed in 0..32 {
        let mut raw = initial.clone();
        raw["pet_feeding"]["rolls"] = json!(seed);
        let mut w = game(&s);
        w.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
            .unwrap();
        w.feed_pet(East, held(&w, "dogfood"), false).unwrap();
        let info = w.pet_feeding(East).unwrap();
        match (info.bond_level, info.bonding_seconds) {
            (2, 89) => seen[0] = true,
            (3, 28889) => seen[1] = true,
            _ => panic!("unexpected bond {info:?}"),
        }
        let mut replay = copy(&s, &w);
        for world in [&mut w, &mut replay] {
            world.feed_pet(East, held(world, "dogfood"), true).unwrap();
        }
        assert_eq!(state(&w), state(&replay));
        if seen == [true, true] {
            break;
        }
    }
    assert_eq!(seen, [true, true]);
}

/// A dog thing always cuts the right hand. Its one-in-five theft
/// consumes food without granting permanent friendship.
#[test]
fn pet_feeding_a_dog_thing_damages_the_hand_even_when_it_steals_food() {
    let mut dog = wild("mon_dog_thing");
    effect(&mut dog, "stunned", 5);
    let s = saved(&Files::new(), dog, &["dogfood"]);
    let initial = state(&game(&s));
    let mut seen = [false; 2];
    for seed in 0..48 {
        let mut raw = initial.clone();
        raw["pet_feeding"]["rolls"] = json!(seed);
        let mut w = game(&s);
        w.restore_snapshot(&serde_json::from_value(raw).unwrap(), |_| unreachable!())
            .unwrap();
        let hp = |w: &World| w.injuries().unwrap().part(BodyPart::ArmR).hp;
        let before = hp(&w);
        let id = held(&w, "dogfood");
        let result = w.offer_pet_food(East, id, false).unwrap();
        assert!((1..=10).contains(&(before - hp(&w))));
        assert!(w.instance(id).is_none());
        assert_eq!(w.pet_feeding(East).unwrap().tame, result == Tamed);
        match result {
            Stolen => seen[0] = true,
            Tamed => seen[1] = true,
            _ => panic!("unexpected offer {result:?}"),
        }
        copy(&s, &w);
        if seen == [true, true] {
            break;
        }
    }
    assert_eq!(seen, [true, true]);
}

/// A forged bond, mismatched revision or fake saddle on a cat must
/// leave the fresh restore target and both inventories untouched.
#[test]
fn pet_feeding_rejects_tampered_bonds_tack_and_revision_changes() {
    let s = saved(&Files::new(), wild("mon_cat"), &["catfood"]);
    let mut w = game(&s);
    assert!(w.enable_native_pet_feeding().is_err());
    w.feed_pet(East, held(&w, "catfood"), false).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut previous = armor::game(&s);
    let mut fresh = game(&s);
    let initial = state(&fresh);
    assert!(previous
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
    assert!(fresh
        .restore_snapshot(&previous.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    for (field, value) in [
        ("/pet_feeding/rules", json!(0)),
        ("/zones/0/monsters/0/timers/pet_bond/level", json!(0)),
        ("/zones/0/monsters/0/timers/pet_bond/level", json!(11)),
        ("/zones/0/monsters/0/timers/pet_bond/until", json!(1)),
        ("/zones/0/monsters/0/timers/pet_bond/until", json!(u64::MAX)),
        ("/zones/0/monsters/0/timers/care/tack_removed", json!(true)),
    ] {
        let mut raw = state(&w);
        *raw.pointer_mut(field).unwrap() = value;
        let bad: WorldSnapshot = serde_json::from_value(raw).unwrap();
        assert!(
            fresh.restore_snapshot(&bad, |_| unreachable!()).is_err(),
            "{field}"
        );
        assert_eq!(state(&fresh), initial);
    }
}

/// BN stores multiple loose portions as one charged item. Import the
/// stack, feed one chosen portion and reload after each withdrawal.
#[test]
fn pet_feeding_imports_every_charge_of_a_native_stack() {
    let f = Files::new();
    actors(&f, json!([wild("mon_dog")]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] =
            json!([{"typeid":"catfood","charges":1},{"typeid":"dogfood","charges":4}]);
    });
    let s = f.load().unwrap();
    let mut w = game(&s);
    for n in (1..=4).rev() {
        let info = w.pet_feeding(East).unwrap();
        assert_eq!(info.accepted_ids.len(), n);
        assert_eq!(info.food_ids.len(), n + 1);
        let id = info.accepted_ids[n - 1];
        assert_eq!(w.feed_pet(East, id, n != 4).unwrap(), 100);
        assert!(w.instance(id).is_none());
        w = copy(&s, &w);
    }
    assert_eq!(w.pet_feeding(East).unwrap().food_ids, [held(&w, "catfood")]);
}
