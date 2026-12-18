//! Optional equipment fields must be read from their own BN definitions.

use std::path::Path;

use crt_core::{BodyPart, Catalog, Item, WeaponStats, MOVES_PER_TURN};
use serde_json::{json, Value};

fn catalog(items: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records =
        vec![json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."})];
    records.extend(items);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

/// An abstract template, the wrong BN type or a child with a different id cannot supply mission gear.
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
            attack_cost: MOVES_PER_TURN,
            weight_mg: 0,
            always_two_handed: false,
            reach: 1,
        })
    );
    assert_eq!(
        data.weapon_stats(Item::Cudgel),
        Some(WeaponStats {
            bashing: 19,
            attack_cost: 114,
            weight_mg: 2_000_000,
            always_two_handed: false,
            reach: 1,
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
        ("GENERIC", "2h_flail_wood", "bashing"),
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

/// Check the supported weapons, their reach, armor by part and equal-size hit weights
/// against the checkout used by the CLI. A missing target must give zero coverage.
#[test]
fn equipment_matches_the_bn_checkout() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    for (item, bashing, attack_cost, reach, weight_mg) in [
        (Item::Bat, 26, 111, 1, 1_133_000),
        (Item::Cudgel, 8, 80, 1, 400_000),
        (Item::Flail, 30, 120, 2, 1_600_000),
    ] {
        assert_eq!(
            data.weapon_stats(item),
            Some(WeaponStats {
                bashing,
                attack_cost,
                reach,
                weight_mg,
                always_two_handed: false,
            })
        );
    }
    let jacket = data.armor_stats(Item::Jacket).unwrap();
    let kevlar = data.armor_stats(Item::Kevlar).unwrap();
    assert_eq!((jacket.protection, jacket.coverage), (3, 90));
    assert_eq!((jacket.encumbrance, kevlar.encumbrance), (15, 10));
    assert_eq!((kevlar.protection, kevlar.coverage), (6, 85));
    for part in BodyPart::ALL {
        assert_eq!(
            jacket.covers(part),
            matches!(part, BodyPart::Torso | BodyPart::ArmL | BodyPart::ArmR)
        );
        assert_eq!(kevlar.covers(part), part == BodyPart::Torso);
    }
    assert_eq!(data.hit_weights(), [3333, 233, 33, 2000, 2000, 1200, 1200]);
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

/// A weapon gets a third square only if it already supports reach attacks. Flags
/// belong to the item in the data, even if a fixture assigns them to a baseball bat.
#[test]
fn reach_requires_the_attack_flag_and_valid_flag_names() {
    let weapon = |flags| {
        catalog(vec![json!({
            "type": "GENERIC", "id": "bat", "bashing": 1, "flags": flags
        })])
    };
    for (flags, reach) in [
        (json!([]), 1),
        (json!(["REACH3"]), 1),
        (json!("REACH_ATTACK"), 2),
        (json!(["REACH3", "REACH_ATTACK"]), 3),
    ] {
        let stats = weapon(flags).unwrap().weapon_stats(Item::Bat).unwrap();
        assert_eq!(stats.reach, reach);
    }
    for flags in [Value::Null, json!(1), json!(["REACH_ATTACK", false])] {
        let error = weapon(flags).unwrap_err();
        assert!(format!("{error:#}").contains("flags"));
    }
}

/// Check group names, an individual limb and both percent endpoints. A legacy
/// thickness-only record must still cover every part on every roll.
#[test]
fn coverage_accepts_percent_endpoints_groups_and_individual_parts() {
    let data = catalog(vec![
        json!({"type":"ARMOR","id":"jacket_leather","material_thickness":7,
               "covers":["legs","arm_l","eyes"],"coverage":0}),
        json!({"type":"ARMOR","id":"kevlar","material_thickness":8,"covers":"arms","coverage":100}),
    ])
    .unwrap();
    let jacket = data.armor_stats(Item::Jacket).unwrap();
    let vest = data.armor_stats(Item::Kevlar).unwrap();
    assert_eq!((jacket.coverage, vest.coverage), (0, 100));
    assert_eq!(
        BodyPart::ALL.map(|p| jacket.covers(p)),
        [false, false, true, true, false, true, true]
    );
    assert_eq!(
        BodyPart::ALL.map(|p| vest.covers(p)),
        [false, false, false, true, true, false, false]
    );
    let flat = catalog(vec![
        json!({"type":"ARMOR","id":"kevlar","material_thickness":8}),
    ])
    .unwrap()
    .armor_stats(Item::Kevlar)
    .unwrap();
    assert_eq!(flat.coverage, 100);
    assert!(BodyPart::ALL.into_iter().all(|p| flat.covers(p)));
}

/// A missing half of a coverage rule, an unknown part or an invalid percentage
/// must identify the armor instead of granting the full legacy protection.
#[test]
fn malformed_armor_does_not_fall_back_to_full_coverage() {
    for (field, value) in [
        ("covers", None),
        ("coverage", None),
        ("covers", Some(json!(null))),
        ("covers", Some(json!([]))),
        ("covers", Some(json!(["torso", "tail"]))),
        ("covers", Some(json!(["legs", 1]))),
        ("coverage", Some(json!(null))),
        ("coverage", Some(json!(-1))),
        ("coverage", Some(json!(101))),
        ("coverage", Some(json!(1.5))),
        ("coverage", Some(json!("90"))),
        ("encumbrance", Some(json!(null))),
        ("encumbrance", Some(json!(-1))),
        ("encumbrance", Some(json!(1.5))),
        ("encumbrance", Some(json!(65536))),
    ] {
        let mut record = json!({"type":"ARMOR","id":"kevlar","material_thickness":6,
                               "covers":["torso"],"coverage":85});
        if let Some(value) = value {
            record[field] = value;
        } else {
            record.as_object_mut().unwrap().remove(field);
        }
        let error = format!("{:#}", catalog(vec![record]).unwrap_err());
        assert!(error.contains(field) && error.contains("kevlar"), "{error}");
    }
}

/// Custom middle weights must be read by ID, independent of the order in the file.
/// A body part such as a hand has no same-size weight in the checkout.
#[test]
fn hit_weights_keep_hundredths_in_body_part_order() {
    let mut records: Vec<_> = BodyPart::ALL
        .into_iter()
        .zip([0.01, 0.15, 0.0, 4.5, 10.0, 25.95, 655.35])
        .map(|(part, size)| {
            json!({"type":"body_part","id":part.id(),"hit_size_relative":[2,size,4]})
        })
        .collect();
    records.reverse();
    records.push(json!({"type":"body_part","id":"hand_l"}));
    let data = catalog(records).unwrap();
    assert_eq!(data.hit_weights(), [1, 15, 0, 450, 1000, 2595, 65535]);
    assert_eq!(
        BodyPart::ALL.map(BodyPart::id),
        ["torso", "head", "eyes", "arm_l", "arm_r", "leg_l", "leg_r"]
    );
}

/// Once anatomy records are present, reject partial, repeated or unusable tables.
/// A corrupt size must never wrap the count or leave a zero-bound random draw.
#[test]
fn incomplete_and_invalid_hit_weights_are_rejected() {
    let records: Vec<_> = BodyPart::ALL
        .into_iter()
        .map(|part| json!({"type":"body_part","id":part.id(),"hit_size_relative":[0,0,0]}))
        .collect();
    assert!(catalog(records.clone())
        .unwrap_err()
        .to_string()
        .contains("positive"));
    assert!(catalog(records[..6].to_vec())
        .unwrap_err()
        .to_string()
        .contains("leg_r"));
    let mut repeated = records.clone();
    repeated.push(records[0].clone());
    assert!(format!("{:#}", catalog(repeated).unwrap_err()).contains("duplicate body_part torso"));
    for sizes in [
        json!([1]),
        json!([1, 2, 3, 4]),
        json!([0, "1", 0]),
        json!([1, -1, 1]),
        json!([1, 0.001, 1]),
        json!([1, 655.36, 1]),
        Value::Null,
    ] {
        let mut invalid = records.clone();
        invalid[0]["hit_size_relative"] = sizes;
        let error = format!("{:#}", catalog(invalid).unwrap_err());
        assert!(
            error.contains("torso") && error.contains("hit_size_relative"),
            "{error}"
        );
    }
}
