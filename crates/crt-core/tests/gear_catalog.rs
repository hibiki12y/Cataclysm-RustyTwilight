//! Optional equipment fields must be read from their own BN definitions.

use std::path::Path;

use crt_core::{Catalog, Item, WeaponStats, MOVES_PER_TURN};
use serde_json::{json, Value};

fn catalog(items: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records =
        vec![json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."})];
    records.extend(items);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

/// Wrong types, abstracts and derived items cannot supply equipment for a terrain-only mission.
#[test]
fn only_concrete_equipment_with_the_expected_type_is_loaded() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"bat"}),
        json!({"type":"GENERIC","id":"jacket_leather"}),
        json!({"type":"GENERIC","abstract":"bat"}),
        json!({"type":"ARMOR","id":"cudgel","material_thickness":5}),
        json!({"type":"GENERIC","id":"kevlar","bashing":10}),
        json!({"type":"ARMOR","id":"other_jacket","copy-from":"jacket_leather"}),
    ])
    .unwrap();
    assert_eq!(data.bat_damage(), None);
    assert_eq!(data.jacket_protection(), None);
    assert_eq!(data.weapon_stats(Item::Cudgel), None);
    assert_eq!(data.armor_protection(Item::Kevlar), None);
}

/// Use nonstandard values to catch hard-coded combat stats or a mix-up between equipment IDs.
#[test]
fn equipment_uses_catalog_values() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":7}),
        json!({"type":"GENERIC","id":"bat","bashing":31}),
        json!({"type":"GENERIC","id":"cudgel","bashing":19,"weight":"2 kg","volume":"1 L"}),
        json!({"type":"ARMOR","id":"kevlar","material_thickness":8}),
    ])
    .unwrap();
    assert_eq!(data.bat_damage(), Some(31));
    assert_eq!(data.jacket_protection(), Some(7));
    assert_eq!(
        data.weapon_stats(Item::Bat),
        Some(WeaponStats {
            bashing: 31,
            attack_cost: MOVES_PER_TURN
        })
    );
    assert_eq!(
        data.weapon_stats(Item::Cudgel),
        Some(WeaponStats {
            bashing: 19,
            attack_cost: 114
        })
    );
    assert_eq!(data.armor_protection(Item::Kevlar), Some(8));
    assert_eq!(data.weapon_stats(Item::Kevlar), None);
    assert_eq!(data.armor_protection(Item::Cudgel), None);
}

/// Malformed and duplicate equipment must identify the record and the field or duplicated id.
#[test]
fn invalid_equipment_reports_the_failing_record() {
    for (kind, id, field) in [
        ("GENERIC", "bat", "bashing"),
        ("GENERIC", "cudgel", "bashing"),
        ("ARMOR", "kevlar", "material_thickness"),
        ("ARMOR", "jacket_leather", "material_thickness"),
    ] {
        for value in [
            None,
            Some(Value::Null),
            Some(json!(-1)),
            Some(json!(0)),
            Some(json!(1.5)),
            Some(json!(65536)),
        ] {
            let mut record = json!({"type":kind, "id":id});
            if let Some(value) = value {
                record[field] = value;
            }
            let error = format!("{:#}", catalog(vec![record]).unwrap_err());
            assert!(
                error.contains("entry 2") && error.contains(id) && error.contains(field),
                "{error}"
            );
        }
        let record = json!({"type":kind, "id":id, (field):9});
        let error = format!("{:#}", catalog(vec![record.clone(), record]).unwrap_err());
        assert!(
            error.contains("entry 3") && error.contains(&format!("duplicate {kind} {id}")),
            "{error}"
        );
    }
}

/// Pin the two base attack costs and both armor values against the checkout used by the CLI.
#[test]
fn equipment_matches_the_bn_checkout() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    for (item, bashing, attack_cost) in [(Item::Bat, 26, 111), (Item::Cudgel, 8, 80)] {
        assert_eq!(
            data.weapon_stats(item),
            Some(WeaponStats {
                bashing,
                attack_cost
            })
        );
    }
    assert_eq!(data.armor_protection(Item::Jacket), Some(3));
    assert_eq!(data.armor_protection(Item::Kevlar), Some(6));
}

/// Separate truncation matters just below both divisors. Cover mixed mass units, liter
/// conversion and the older numeric gram and quarter-liter format in the same test.
#[test]
fn weapon_cost_truncates_weight_and_volume_independently() {
    for (weight, volume, cost) in [
        (json!("59 g 999 mg"), json!("62ml"), 65),
        (json!("60g"), json!("63 ml"), 67),
        (json!("1 kg 133 g"), json!("1750 ml"), 111),
        (json!("1kg -400g"), json!("1 L"), 91),
        (json!(600), json!(4), 91),
    ] {
        let data = catalog(vec![json!({"type":"GENERIC","id":"bat","bashing":5,
            "weight":weight,"volume":volume})])
        .unwrap();
        assert_eq!(
            data.weapon_stats(Item::Bat).unwrap().attack_cost,
            cost,
            "{weight}, {volume}"
        );
    }
}

/// Limit enemy actions per swing by accepting the largest supported cost and rejecting one more.
#[test]
fn weapon_cost_is_bounded_even_for_valid_measurements() {
    let weapon = |volume| {
        catalog(vec![json!({"type":"GENERIC","id":"bat","bashing":1,
            "weight":"1 g","volume":volume})])
    };
    let data = weapon("4091875 ml").unwrap();
    assert_eq!(
        data.weapon_stats(Item::Bat).unwrap().attack_cost,
        u32::from(u16::MAX)
    );
    let error = weapon("4091938 ml").unwrap_err();
    assert!(format!("{error:#}").contains("attack cost"), "{error:#}");
}

/// Partial dimensions must fail instead of silently using the fallback for dimensionless fixtures.
#[test]
fn malformed_measurements_do_not_change_the_swing_cost_silently() {
    for (field, value) in [
        ("weight", None),
        ("volume", None),
        ("weight", Some(Value::Null)),
        ("volume", Some(Value::Null)),
        ("weight", Some(json!("1 lb"))),
        ("weight", Some(json!("0 g"))),
        ("weight", Some(json!("1.5 kg"))),
        ("weight", Some(json!("2 g mystery"))),
        ("volume", Some(json!("-2 ml"))),
        ("volume", Some(json!("0 L"))),
        ("volume", Some(json!("1 L 45 ml"))),
        ("weight", Some(json!("9223372036854775807 kg"))),
        ("volume", Some(json!("9223372036854775807 L"))),
    ] {
        let mut record = json!({"type":"GENERIC","id":"cudgel","bashing":8,
            "weight":"400 g","volume":"600 ml"});
        if let Some(value) = value {
            record[field] = value;
        } else {
            record.as_object_mut().unwrap().remove(field);
        }
        let err = catalog(vec![record]).unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("cudgel") && message.contains(field),
            "{message}"
        );
    }
    let huge = json!({"type":"GENERIC","id":"bat","bashing":10,"weight":"1 g","volume":"9223372036854775807 ml"});
    let err = catalog(vec![huge]).unwrap_err();
    assert!(format!("{err:#}").contains("attack cost"), "{err:#}");
}
