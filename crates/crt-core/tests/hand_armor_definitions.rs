//! Hand coverage is separate from the seven same-size melee targets.

use crt_core::{ArmorStats, BodyPart, Catalog, Item, Side};
use serde_json::json;

fn armor(data: &Catalog, id: &str) -> ArmorStats {
    let kind = data.item_kind(id).unwrap();
    assert!(matches!(kind, Item::Dynamic(_)));
    assert_eq!(data.weapon_stats(kind), None);
    data.armor_stats(kind).unwrap()
}

/// Load all five wearable BN definitions. The fencing gloves are fixed to
/// one hand, while each shield can cover either arm but only one at a time.
#[test]
fn bn_gloves_and_shields_use_their_own_parts_and_encumbrance() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&root).unwrap();
    for (id, hands, coverage, encumbrance, protection) in [
        ("gloves_leather", [true, true], 95, 10, 1),
        ("gauntlet_fencing", [false, true], 100, 4, 3),
        ("gauntlet_fencing_l", [true, false], 100, 4, 3),
    ] {
        let stats = armor(&data, id);
        assert!(stats.is_gloves() && !stats.is_shield());
        assert_eq!(
            (stats.coverage, stats.encumbrance, stats.protection),
            (coverage, encumbrance, protection),
            "{id}"
        );
        for worn in [None, Some(Side::Left), Some(Side::Right)] {
            assert_eq!(
                [Side::Left, Side::Right].map(|side| stats.covers_hand(side, worn)),
                hands,
                "{id}"
            );
            assert!(BodyPart::ALL
                .into_iter()
                .all(|part| !stats.covers_on(part, worn)));
        }
    }
    for (id, has_hand, coverage, encumbrance) in [
        ("shield_wooden", true, 90, 15),
        ("shield_targe_wooden", false, 55, 10),
    ] {
        let stats = armor(&data, id);
        assert!(stats.is_shield() && !stats.is_gloves());
        assert_eq!(
            (stats.coverage, stats.encumbrance, stats.protection),
            (coverage, encumbrance, 3),
            "{id}"
        );
        let flags = &data.item_definition(id).unwrap().flags;
        assert_eq!(flags.contains("RESTRICT_HANDS"), has_hand);
        assert!(flags.contains("BLOCK_WHILE_WORN"));
        for (side, arm) in [(Side::Left, BodyPart::ArmL), (Side::Right, BodyPart::ArmR)] {
            assert!(stats.covers_on(arm, None));
            assert_eq!(stats.covers_hand(side, None), has_hand);
            assert_eq!(stats.covers_hand(side, Some(side)), has_hand);
            assert!(!stats.covers_hand(side.opposite(), Some(side)));
            for part in BodyPart::ALL {
                assert_eq!(stats.covers_on(part, Some(side)), part == arm, "{id}");
            }
        }
    }
    assert_eq!(
        data.armor_stats(data.item_kind("shield_wooden_large").unwrap()),
        None
    );
}

/// Preserve the exact armor bytes used in old checkpoint hashes and ignore
/// hand records without hit weights. Hand orientation still matters to new saves.
#[test]
fn hand_coverage_does_not_change_legacy_armor_or_hit_weights() {
    let data = Catalog::from_json(&json!([
        {"type":"body_part","id":"hand_l"},
        {"type":"body_part","id":"hand_r"},
        {"type":"ARMOR","id":"jacket_leather","covers":["torso","arms"],"coverage":90,"material_thickness":3,"encumbrance":15},
        {"type":"ARMOR","id":"kevlar","covers":"torso","coverage":85,"material_thickness":6,"encumbrance":10},
        {"type":"ARMOR","id":"gauntlet_fencing","covers":"hand_r","coverage":100,"material_thickness":3},
        {"type":"ARMOR","id":"gauntlet_fencing_l","copy-from":"gauntlet_fencing","covers":"hand_l"}
    ]).to_string()).unwrap();
    assert_eq!(data.hit_weights(), [3333, 233, 33, 2000, 2000, 1200, 1200]);
    assert_eq!(
        serde_json::to_string(&Item::ARMORS.map(|item| data.armor_stats(item))).unwrap(),
        r#"[{"protection":3,"coverage":90,"encumbrance":15,"parts":[true,false,false,true,true,false,false]},{"protection":6,"coverage":85,"encumbrance":10,"parts":[true,false,false,false,false,false,false]}]"#
    );
    for item in Item::ARMORS {
        let stats = data.armor_stats(item).unwrap();
        assert!(!stats.is_gloves() && !stats.is_shield());
        for side in [Side::Left, Side::Right] {
            assert!(!stats.covers_hand(side, None));
            for part in BodyPart::ALL {
                assert_eq!(stats.covers_on(part, Some(side)), stats.covers(part));
            }
        }
    }
    let serialized = |id| serde_json::to_vec(&armor(&data, id)).unwrap();
    assert_ne!(
        serialized("gauntlet_fencing"),
        serialized("gauntlet_fencing_l")
    );
    assert_eq!(
        serde_json::to_value([Side::Left, Side::Right]).unwrap(),
        json!(["left", "right"])
    );
}

/// A deferred glove can inherit a single hand and adjust its stats. Replacing
/// covers on another copy must clear the inherited hand rather than merge it.
#[test]
fn a_glove_inherits_coverage_without_assuming_its_side_from_the_id() {
    let data = Catalog::from_json(&json!([
        {"type":"ARMOR","id":"gloves_leather","copy-from":"pattern","relative":{"encumbrance":2,"coverage":-5}},
        {"type":"ARMOR","abstract":"pattern","covers":"hand_l","coverage":82,"encumbrance":7,"material_thickness":4},
        {"type":"ARMOR","id":"gauntlet_fencing_l","copy-from":"pattern","covers":"hand_r"},
        {"type":"GENERIC","id":"shield_wooden","copy-from":"pattern"},
        {"type":"ARMOR","id":"other_gloves","copy-from":"pattern"}
    ]).to_string()).unwrap();
    let gloves = armor(&data, "gloves_leather");
    assert_eq!(
        (gloves.protection, gloves.coverage, gloves.encumbrance),
        (4, 77, 9)
    );
    assert!(gloves.covers_hand(Side::Left, None));
    assert!(!gloves.covers_hand(Side::Right, None));
    let right = armor(&data, "gauntlet_fencing_l");
    assert!(right.covers_hand(Side::Right, None));
    assert!(!right.covers_hand(Side::Left, None));
    for id in ["shield_wooden", "other_gloves"] {
        assert_eq!(data.armor_stats(data.item_kind(id).unwrap()), None);
    }
}

/// A malformed glove or shield must never fall back to the all-over defense
/// kept for very old jacket and vest fixtures without coverage information.
#[test]
fn invalid_hand_armor_reports_the_record_and_part() {
    for (id, covers) in [
        ("gloves_leather", json!([])),
        ("gauntlet_fencing", json!("arm_r")),
        ("shield_wooden", json!("hand_either")),
        ("shield_targe_wooden", json!(["arm_either", "hands"])),
    ] {
        let record =
            json!({"type":"ARMOR","id":id,"covers":covers,"coverage":95,"material_thickness":2});
        let error = format!("{:#}", Catalog::from_json(&record.to_string()).unwrap_err());
        assert!(error.contains(id) && error.contains("covers"), "{error}");
    }
    let record = json!({"type":"ARMOR","id":"gloves_leather","material_thickness":1});
    let error = format!("{:#}", Catalog::from_json(&record.to_string()).unwrap_err());
    assert!(
        error.contains("gloves_leather") && error.contains("coverage"),
        "{error}"
    );
}
