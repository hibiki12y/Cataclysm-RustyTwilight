//! The same mask may be unused, partially spent or empty in a BN save.
use super::*;
use crt_core::{
    FieldKind::{Smoke, ToxicGas},
    GasMask,
};

fn mask(charges: u32, absorbed: u8) -> Value {
    json!({"typeid":"mask_gas","charges":charges,"active":true,
        "item_vars":{"gas_absorbed":absorbed.to_string(),"overwrite_env_resist":"16"}})
}

fn state(w: &World<'_>, id: u64, charges: u32, active: bool, absorbed: u8) {
    assert_eq!(w.tool_charges(id), Some(charges));
    assert_eq!(w.gas_mask(id), Some(GasMask { active, absorbed }));
}

/// An idle, fully loaded mask still lets gas through. Preparation is free,
/// changes only this copy and cannot be repeated to reset the filter.
#[test]
fn fungal_mask_preparation_controls_protection_and_is_free() {
    let start = protected_patient(json!([{"typeid":"mask_gas","charges":100}]), &[], true);
    let mut w = start.clone();
    let id = item(&w, "mask_gas");
    w.add_field(w.player(), ToxicGas, 1).unwrap();
    assert_eq!(w.field_exposure(ToxicGas), 1);
    assert!(w.can_prepare_gas_mask(id));
    state(&w, id, 100, false, 0);
    w.advance_time(100).unwrap();
    assert_eq!(w.exposure().unwrap().poison, 2);
    state(&w, id, 100, false, 0);
    w.prepare_gas_mask(id).unwrap();
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.field_exposure(ToxicGas), 0);
    state(&w, id, 100, true, 0);
    w.advance_time(100).unwrap();
    state(&w, id, 100, true, 15);
    let before = bytes(&w);
    for invalid in [id, item(&w, "antifungal"), u64::MAX] {
        assert!(!w.can_prepare_gas_mask(invalid));
        assert!(w.prepare_gas_mask(invalid).is_err());
    }
    assert_eq!(bytes(&w), before);
    state(&resume(&start, &w), id, 100, true, 15);
}

/// Six turns of gas use 90 points. Save immediately before the seventh,
/// which consumes the last charge, then verify the eighth is the first hit.
#[test]
fn fungal_mask_spends_the_last_charge_after_protecting_the_tick() {
    let start = protected_patient(json!([mask(1, 0)]), &[], true);
    let mut whole = start.clone();
    let id = item(&whole, "mask_gas");
    whole.add_field(whole.player(), ToxicGas, 1).unwrap();
    let mut part = whole.clone();
    part.advance_time(699).unwrap();
    state(&part, id, 1, true, 90);
    let mut part = resume(&start, &part);
    part.advance_time(1).unwrap();
    assert_eq!(part.exposure().unwrap().poison, 0);
    assert_eq!(part.field_exposure(ToxicGas), 1);
    state(&part, id, 0, false, 0);
    let mut part = resume(&start, &part);
    assert!(!part.can_prepare_gas_mask(id));
    assert!(part.prepare_gas_mask(id).is_err());
    part.advance_time(100).unwrap();
    assert_eq!(part.exposure().unwrap().poison, 2);
    whole.advance_time(800).unwrap();
    assert_eq!(bytes(&whole), bytes(&part));
}

/// The original save has accumulated 75 points. Smoke and toxic gas at
/// different intensities still count once each, and the excess is discarded.
#[test]
fn fungal_mask_combines_native_absorption_with_each_gas_once() {
    let start = protected_patient(json!([mask(99, 75)]), &[], true);
    let mut w = start.clone();
    let id = item(&w, "mask_gas");
    state(&w, id, 99, true, 75);
    w.add_field(w.player(), Smoke, 3).unwrap();
    w.add_field(w.player(), ToxicGas, 2).unwrap();
    w.advance_time(100).unwrap();
    state(&w, id, 98, true, 0);
    let mut w = resume(&start, &w);
    w.advance_time(100).unwrap();
    state(&w, id, 98, true, 27);
}

/// Dropping and retrieving a prepared mask keeps its partial charge. Ambient
/// gas is absorbed only on turns in which that particular mask is worn.
#[test]
fn fungal_mask_absorption_pauses_on_the_ground() {
    let start = protected_patient(json!([{"typeid":"backpack"}, mask(2, 45)]), &[], true);
    let mut w = start.clone();
    let id = item(&w, "mask_gas");
    assert!(matches!(
        w.apply(Action::Drop {
            id,
            count: 1,
            position: w.player()
        }),
        Outcome::Dropped(_)
    ));
    w.add_field(w.player(), Smoke, 1).unwrap();
    w.advance_time(200).unwrap();
    state(&w, id, 2, true, 45);
    assert_eq!(w.field_exposure(Smoke), 1);
    let mut w = resume(&start, &w);
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    if !w.instance(id).unwrap().equipped {
        w.apply(Action::ToggleInstance(id));
    }
    assert!(w.instance(id).unwrap().equipped);
    assert_eq!(w.field_exposure(Smoke), 0);
    let before = w.gas_mask(id).unwrap().absorbed;
    w.advance_time(100).unwrap();
    assert_eq!(w.gas_mask(id).unwrap().absorbed, before + 12);
    resume(&start, &w);
}

/// Previous rules automatically use a loaded filter every ten seconds.
/// Keep the previous object format even for a native prepared mask.
#[test]
fn fungal_mask_legacy_rules_keep_the_automatic_ten_second_charge() {
    let start = protected_patient(json!([mask(2, 75)]), &[], false);
    let mut w = start.clone();
    let id = item(&w, "mask_gas");
    assert!(w.gas_mask(id).is_none());
    assert!(!w.can_prepare_gas_mask(id));
    assert!(w.prepare_gas_mask(id).is_err());
    w.add_field(w.player(), ToxicGas, 1).unwrap();
    assert_eq!(w.field_exposure(ToxicGas), 0);
    w.advance_time(999).unwrap();
    assert_eq!(w.tool_charges(id), Some(2));
    let mut w = resume(&start, &w);
    w.advance_time(1).unwrap();
    assert_eq!(w.tool_charges(id), Some(1));
    assert!(!String::from_utf8(bytes(&w))
        .unwrap()
        .contains("\"gas_mask\""));
    resume(&start, &w);
}

/// Native item variables and CRT checkpoints are separate inputs. Both
/// must reject impossible charges and spoofed protection without mutation.
#[test]
fn fungal_mask_rejects_invalid_bn_variables_and_snapshot_states() {
    for bad in [
        mask(0, 0),
        mask(1, 100),
        json!({"typeid":"mask_gas","charges":1,"active":true,"item_vars":[]}),
        json!({"typeid":"mask_gas","charges":1,
        "active":true,"item_vars":{"overwrite_env_resist":"99"}}),
        json!({"typeid":"mask_gas","charges":1,"item_vars":{"gas_absorbed":"-1"}}),
    ] {
        let mut raw = patient(0, 0, &[]);
        raw["player"]["worn"] = json!([bad]);
        assert!(BnSave::parse(&encoded(raw), data()).is_err());
    }
    let start = protected_patient(json!([mask(1, 75)]), &[], true);
    for (key, value) in [
        ("charges", json!(0)),
        ("gas_mask", json!({"active":true,"absorbed":100})),
        ("kind", json!("antifungal")),
    ] {
        let mut saved: Value = serde_json::from_slice(&bytes(&start)).unwrap();
        let record = saved["inventory"]["carried"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|r| r["object"]["kind"] == "mask_gas")
            .unwrap();
        record["object"][key] = value;
        let mut copy = start.clone();
        assert!(copy
            .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
            .is_err());
        assert_eq!(bytes(&copy), bytes(&start));
    }
}

/// A one-step tear lowers 16 protection to 12. Like a cheaper mouth filter,
/// the torn mask still absorbs both gases even when toxic gas penetrates.
#[test]
fn fungal_mask_applies_filter_strength_before_wear() {
    for (kind, wear, worn) in [
        ("mask_gas", 1, mask(2, 0)),
        (
            "mask_filter",
            0,
            json!({"typeid":"mask_filter","charges":2,
            "active":true,"item_vars":{"overwrite_env_resist":"7"}}),
        ),
    ] {
        let start = protected_patient(json!([worn]), &[], true);
        let id = item(&start, kind);
        let mut saved: Value = serde_json::from_slice(&bytes(&start)).unwrap();
        let object = saved["inventory"]["carried"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["object"]["id"] == id)
            .unwrap();
        object["object"]["damage"] = json!(wear);
        let mut w = start.clone();
        w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
            .unwrap();
        w.add_field(w.player(), Smoke, 1).unwrap();
        w.add_field(w.player(), ToxicGas, 1).unwrap();
        assert_eq!(w.field_exposure(Smoke), 0);
        assert_eq!(w.field_exposure(ToxicGas), 1);
        w.advance_time(100).unwrap();
        assert_eq!(w.exposure().unwrap().poison, 2);
        state(&resume(&start, &w), id, 2, true, 27);
    }
}

fn protection(w: &World<'_>, mouth: u16, eyes: u16) {
    let actual = w.environmental_protection().unwrap();
    assert_eq!((actual.mouth, actual.eyes), (mouth, eyes));
}

/// A scavenger cowl covers the head. Its one-charge activation is paid
/// before the first breath. Earlier saves did not treat it as wearable gear.
#[test]
fn fungal_hood_uses_its_own_activation_cost_and_head_coverage() {
    let outfit = json!([{"typeid":"helmet_scavenger","charges":100}]);
    let old = protected_patient(outfit.clone(), &[], false);
    let id = item(&old, "helmet_scavenger");
    assert!(!old.instance(id).unwrap().equipped);
    assert!(old.gas_mask(id).is_none());
    assert!(old.environmental_protection().is_none());
    resume(&old, &old);

    let start = protected_patient(outfit, &[], true);
    let mut w = start.clone();
    let id = item(&w, "helmet_scavenger");
    let hood = w.instance(id).unwrap();
    assert!(hood.equipped && w.armor_stats(hood.kind).unwrap().covers(BodyPart::Head));
    state(&w, id, 100, false, 0);
    protection(&w, 1, 1);
    w.prepare_gas_mask(id).unwrap();
    assert_eq!(w.elapsed_moves(), 0);
    state(&w, id, 99, true, 0);
    protection(&w, 15, 15);
    w.add_field(w.player(), FungalHaze, 1).unwrap();
    w.advance_time(699).unwrap();
    state(&w, id, 99, true, 90);
    let mut w = resume(&start, &w);
    w.advance_time(1).unwrap();
    state(&w, id, 98, true, 0);
    assert!(w.fungal_infection().is_none());
}

/// BN can layer a mouth-only filter under a cowl. Replay the two native
/// seven-turn counters and then deplete one filter while the other keeps working.
#[test]
fn fungal_hood_and_mouth_filter_each_absorb_the_full_gas_dose() {
    let start = protected_patient(
        json!([
            {"typeid":"helmet_scavenger","active":true,"charges":98,"item_vars":{"overwrite_env_resist":"15"}},
            {"typeid":"mask_filter","active":true,"charges":1,"item_vars":{"overwrite_env_resist":"7"}}
        ]),
        &[],
        true,
    );
    let mut w = start.clone();
    let hood = item(&w, "helmet_scavenger");
    let mask = item(&w, "mask_filter");
    assert!(w.instance(hood).unwrap().equipped && w.instance(mask).unwrap().equipped);
    protection(&w, 22, 15);
    w.add_field(w.player(), FungalHaze, 1).unwrap();
    w.advance_time(699).unwrap();
    state(&w, hood, 98, true, 90);
    state(&w, mask, 1, true, 90);
    let mut copy = resume(&start, &w);
    copy.advance_time(1).unwrap();
    state(&copy, hood, 97, true, 0);
    state(&copy, mask, 0, false, 0);
    // The spent mouth filter still provides its one point of base resistance.
    protection(&copy, 16, 15);
    copy.advance_time(100).unwrap();
    state(&copy, hood, 97, true, 15);
    state(&copy, mask, 0, false, 0);
    assert!(copy.fungal_infection().is_none());
    w.advance_time(101).unwrap();
    assert_eq!(bytes(&copy), bytes(&w));
}

/// Native clothing allows two identical masks and a mouth filter. A
/// third identical mask must stay in the pack, including after reload.
#[test]
fn fungal_mask_layers_keep_each_filter_and_the_native_copy_limit() {
    let start = protected_patient(
        json!([
            {"typeid":"backpack"}, mask(3, 90), mask(4, 90), mask(5, 90),
            {"typeid":"mask_filter","active":true,"charges":6,"item_vars":{"overwrite_env_resist":"7","gas_absorbed":"90"}}
        ]),
        &[],
        true,
    );
    let mut w = start.clone();
    protection(&w, 39, 32);
    let filters = w
        .instances()
        .filter(|i| w.gas_mask(i.id).is_some())
        .collect::<Vec<_>>();
    assert_eq!(filters.len(), 4);
    let third = filters.iter().find(|i| !i.equipped).unwrap();
    assert_eq!(w.item_id(third.kind), "mask_gas");
    assert!(third.position.is_none());
    assert_eq!(w.apply(Action::ToggleInstance(third.id)), Outcome::Blocked);
    let mut bad: Value = serde_json::from_slice(&bytes(&w)).unwrap();
    bad["inventory"]["worn"]
        .as_array_mut()
        .unwrap()
        .push(json!(third.id));
    assert!(w
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&w), bytes(&start));
    w.add_field(w.player(), Smoke, 1).unwrap();
    w.advance_time(100).unwrap();
    let mut w = resume(&start, &w);
    for filter in &filters {
        let original = start.tool_charges(filter.id).unwrap();
        if filter.equipped {
            state(&w, filter.id, original - 1, true, 0);
        } else {
            state(&w, filter.id, original, true, 90);
        }
    }
    let first = filters
        .iter()
        .find(|i| i.kind == third.kind && i.equipped)
        .unwrap();
    assert!(matches!(
        w.apply(Action::ToggleInstance(first.id)),
        Outcome::Removed(_)
    ));
    protection(&w, 23, 16);
    assert!(matches!(
        w.apply(Action::ToggleInstance(third.id)),
        Outcome::Worn(_)
    ));
    protection(&w, 39, 32);
    resume(&start, &w);
}

/// One activation charge leaves the cowl ready until the first item tick.
/// Check both clean air and toxic gas across a save at move 99.
#[test]
fn fungal_hood_last_activation_charge_expires_at_the_next_whole_second() {
    let start = protected_patient(
        json!([{"typeid":"helmet_scavenger","charges":1}]),
        &[],
        true,
    );
    for gas in [false, true] {
        let mut w = start.clone();
        let id = item(&w, "helmet_scavenger");
        w.prepare_gas_mask(id).unwrap();
        if gas {
            w.add_field(w.player(), ToxicGas, 1).unwrap();
        }
        w.advance_time(99).unwrap();
        state(&w, id, 0, true, 0);
        protection(&w, 15, 15);
        let mut copy = resume(&start, &w);
        copy.advance_time(1).unwrap();
        state(&copy, id, 0, false, if gas { 15 } else { 0 });
        protection(&copy, 1, 1);
        assert_eq!(copy.exposure().unwrap().poison, 0);
        copy.advance_time(100).unwrap();
        assert_eq!(copy.exposure().unwrap().poison, if gas { 2 } else { 0 });
        w.advance_time(101).unwrap();
        assert_eq!(bytes(&copy), bytes(&w));
    }
}
