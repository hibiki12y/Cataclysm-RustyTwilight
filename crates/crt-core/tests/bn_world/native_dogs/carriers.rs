//! Creatures with gear in a carrier, in a campaign that BN saved.
use super::armor::{game, pet, LEATHER};
use super::*;
use crt_core::{CarrierOutcome, World, WorldSnapshot};

/// A tamed dog with armor, a leash and a bag goes into a carrier. Its weight
/// counts the carried gear without the leash, the save with the dog inside
/// opens again, and the dog comes out with the same gear.
#[test]
fn a_dog_with_gear_stays_whole_in_a_carrier() {
    let f = Files::new();
    let mut dog = pet();
    dog["storage_item"] = json!({"typeid":"fanny"});
    dog["tied_item"] = json!({"typeid":"rope_6_plastic","charges":1});
    dog["armor_item"] = json!({"typeid": LEATHER});
    dog["inv"] = json!([{"typeid":"rock","charges":1}]);
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = json!([{"typeid":"pet_carrier"}]);
    });
    let save = f.load().unwrap();
    let fresh = || {
        let mut w = game(&save);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let mut w = fresh();
    let carrier = w
        .instances()
        .find(|it| w.item_id(it.kind) == "pet_carrier")
        .unwrap()
        .id;
    let empty = w.dimensions(w.instance(carrier).unwrap()).0;
    let dog_of = |w: &World<'_>| {
        let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        saved["zones"][0]["monsters"][0].clone()
    };
    let before = dog_of(&w);
    assert!(before.is_object());
    let at = w.monsters()[0].position;
    let slot = w
        .item_uses()
        .into_iter()
        .find(|u| u.item == carrier)
        .unwrap()
        .slot;
    let report = w.use_item_at(carrier, slot, at).unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Caught);
    assert!(w.monsters().is_empty());
    let full = w.dimensions(w.instance(carrier).unwrap()).0;
    assert!(full > empty + 30_000_000, "{full}");

    let saved: WorldSnapshot = w.snapshot().unwrap();
    let mut back = fresh();
    back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(back.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&saved).unwrap()
    );
    let report = back.use_item_at(carrier, slot, at).unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Released);
    let after = dog_of(&back);
    assert_eq!(after, before);
}

fn timed(id: &str, duration: u32) -> Value {
    json!({"12":{"eff_type":id,"bp":"num_bp","duration":duration,"intensity":1}})
}

fn carrier_of(w: &World<'_>) -> (u64, usize) {
    let carrier = w
        .instances()
        .find(|it| w.item_id(it.kind) == "pet_carrier")
        .unwrap()
        .id;
    let row = w.item_uses().into_iter().find(|u| u.item == carrier);
    (carrier, row.unwrap().slot)
}

/// A dog that BN saved on fire, waiting, bonded and a friend for a time goes
/// into the carrier between two seconds and comes out later. BN's countdowns
/// stood still, so what is left of each is what was left at the catch. The save
/// with the dog inside and the save after the release both open.
#[test]
fn imported_countdowns_stand_still_in_a_carrier() {
    let f = Files::new();
    let mut dog = pet();
    dog["friendly"] = json!(100);
    dog["effects"] = json!({"onfire":timed("onfire", 40),"ai_waiting":timed("ai_waiting", 30),
        "pet_bonding":timed("pet_bonding", 500),"well_fed":timed("well_fed", 90)});
    actors(&f, json!([dog]));
    edit_native(&f, "test.sav", |j| {
        j["player"]["worn"] = json!([{"typeid":"backpack"}]);
        j["player"]["inv"] = json!([{"typeid":"pet_carrier"}]);
    });
    let save = f.load().unwrap();
    let fresh = || {
        let mut w = super::feeding::game(&save);
        w.enable_death_effects().unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let resume = |w: &World<'_>| {
        let saved: WorldSnapshot = w.snapshot().unwrap();
        let mut back = fresh();
        back.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        assert_eq!(
            serde_json::to_value(back.snapshot().unwrap()).unwrap(),
            serde_json::to_value(&saved).unwrap()
        );
        back
    };
    let left = |w: &World<'_>| {
        let dog = &w.monsters()[0];
        let now = w.elapsed_moves();
        (
            w.temporary_friendship_moves(dog),
            dog.burning_until() / 100 - now / 100,
            w.pet_bond(dog).map(|b| b.bonding_seconds),
        )
    };
    let mut w = fresh();
    w.advance_time(154).unwrap();
    let before = left(&w);
    let at = w.monsters()[0].position;
    let (carrier, slot) = carrier_of(&w);
    let report = w.use_item_at(carrier, slot, at).unwrap();
    assert_eq!(report.outcome, CarrierOutcome::Caught);
    w.advance_time(777).unwrap();
    let mut w = resume(&w);
    w.use_item_at(carrier, slot, at).unwrap();
    let w = resume(&w);
    let after = left(&w);
    assert_eq!((after.0, after.1), (before.0, before.1));
    // The bond counts in whole seconds that are not yet over.
    assert!(
        after.2.unwrap().abs_diff(before.2.unwrap()) <= 1,
        "{after:?} {before:?}"
    );
}
