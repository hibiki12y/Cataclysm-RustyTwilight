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
