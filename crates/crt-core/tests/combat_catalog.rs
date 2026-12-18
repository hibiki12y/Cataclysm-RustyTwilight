//! The typed combat catalog is independent of the original item and monster hashes.

use crt_core::{ArmorLayer, BodyPart, Catalog, DamageType, DamageUnit, Item};
use serde_json::{json, Value};

fn load(records: Value) -> Catalog {
    Catalog::from_json(&records.to_string()).unwrap()
}

/// Resolve real loot with distinct layers, hand coverage and a ballistic
/// override. An insert that requires a plate carrier cannot be worn on its own.
#[test]
fn checkout_gear_and_blades_are_opt_in() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load_for_mission(&path).unwrap();
    let kind = |id| data.item_kind(id).unwrap();
    for (id, layer, part, parts, coverage, resistance) in [
        (
            "striped_shirt",
            ArmorLayer::Regular,
            BodyPart::ArmR,
            3,
            90,
            1,
        ),
        (
            "striped_pants",
            ArmorLayer::Regular,
            BodyPart::LegL,
            2,
            95,
            2,
        ),
        ("hat_hard", ArmorLayer::Regular, BodyPart::Head, 1, 80, 8),
        ("hoodie", ArmorLayer::Outer, BodyPart::Torso, 3, 95, 3),
        (
            "ballistic_vest_light",
            ArmorLayer::Outer,
            BodyPart::Torso,
            1,
            85,
            8,
        ),
    ] {
        let item = kind(id);
        assert_eq!(data.armor_stats(item), None);
        let stats = data.combat_armor_stats(item).unwrap();
        assert!(stats.covers(part), "{id}");
        assert_eq!(stats.coverage, coverage, "{id}");
        let profile = data.armor_profile(item).unwrap();
        assert_eq!(
            (profile.layer, profile.covered_parts),
            (layer, parts),
            "{id}"
        );
        assert_eq!(
            profile.resistance(DamageType::Bullet, 0),
            resistance,
            "{id}"
        );
    }
    for id in [
        "hard_ballistic_plate",
        "oldguard_armor",
        "shield_wooden_large",
    ] {
        assert_eq!(data.combat_armor_stats(kind(id)), None, "{id}");
        assert_eq!(data.armor_profile(kind(id)), None, "{id}");
    }
    let blade = kind("glass_shiv");
    let def = data.definition_for_item(blade).unwrap();
    assert_eq!(data.weapon_stats(blade), None);
    assert_eq!(def.durability, None);
    assert_eq!(data.combat_weapon_stats(blade).unwrap().bashing, 0);
    assert_eq!(data.combat_durability(blade).unwrap().chip_resistance, 6);
    assert_eq!(def.edge_type(), DamageType::Stab);
    assert_eq!(
        [0, 1, 2, 3, 4].map(|d| def.cutting_at_level(d)),
        [6, 5, 4, 4, 3]
    );
    assert!(def.conductive);
    let soldier = &data
        .monster_definition("mon_zombie_soldier")
        .unwrap()
        .combat;
    assert_eq!(
        [
            DamageType::Bash,
            DamageType::Cut,
            DamageType::Stab,
            DamageType::Acid
        ]
        .map(|kind| soldier.resistance(kind)),
        [11, 21, 16, 10]
    );
    let shocker = &data
        .monster_definition("mon_zombie_brute_shocker")
        .unwrap()
        .combat;
    assert_eq!(shocker.zapback, Some(75));
    assert!(shocker.immune(DamageType::Electric));
    assert!(shocker.can_bleed);
    let blob = data.monster_definition("mon_player_blob").unwrap();
    assert!(blob.flags.contains("WARM"));
    assert!(!blob.combat.can_bleed);
}

/// Inherited material resistance gets rounded before wear scaling. At
/// thickness 3, a 1.5 average becomes 5, then rounds to 2 on the last layer.
#[test]
fn mixed_materials_scale_after_rounding_and_use_the_weaker_chip_rating() {
    let data = load(json!([
        {"type":"ARMOR","id":"coat","copy-from":"shell","material":["cotton","hide"]},
        {"type":"ARMOR","id":"coat_heavy","copy-from":"coat","flags":["OUTER","STURDY","NONCONDUCTIVE"]},
        {"type":"ARMOR","abstract":"shell","covers":["arms","torso"],"coverage":75,
            "material_thickness":3,"environmental_protection":10,"resistance":{"bullet":17}},
        {"type":"material","id":"hide","copy-from":"cotton","chip_resist":10,"cut_resist":2,"elec_resist":1},
        {"type":"material","id":"cotton","chip_resist":6,"bash_resist":1,"cut_resist":1,
            "acid_resist":8,"fire_resist":4,"elec_resist":2}
    ]));
    let profile = |id| data.armor_profile(data.item_kind(id).unwrap()).unwrap();
    let light = profile("coat");
    assert_eq!(light.chip_resistance, 6);
    assert_eq!(profile("coat_heavy").chip_resistance, 10);
    assert!(data.item_definition("coat").unwrap().conductive);
    assert!(!data.item_definition("coat_heavy").unwrap().conductive);
    for (kind, expected) in [
        (DamageType::Bash, [3, 2, 1, 1, 1]),
        (DamageType::Cut, [5, 3, 2, 2, 2]),
        (DamageType::Stab, [4, 2, 1, 1, 1]),
        (DamageType::Bullet, [17, 11, 6, 6, 6]),
        (DamageType::Acid, [8, 6, 4, 2, 0]),
        (DamageType::Heat, [4, 3, 2, 1, 0]),
        (DamageType::Electric, [0; 5]),
    ] {
        assert_eq!(
            [0, 1, 2, 3, 4].map(|d| light.resistance(kind, d)),
            expected,
            "{kind:?}"
        );
    }
    assert_eq!(light.own_resistance(DamageType::Cut), 5);
    assert_eq!(light.own_resistance(DamageType::Acid), u16::MAX);
}

/// Damage-map defaults apply from broadest to most specific. A dedicated
/// bullet rating overrides the physical group and heat still inherits all.
#[test]
fn armor_override_groups_respect_typed_overrides() {
    let data = load(json!([{
        "type":"ARMOR", "id":"kevlar", "material_thickness":4,
        "resistance":{"all":4,"physical":10,"bullet":25,"acid":7}
    }]));
    let profile = data.armor_profile(Item::Kevlar).unwrap();
    assert_eq!(profile.resistance(DamageType::Bash, 0), 10);
    assert_eq!(profile.resistance(DamageType::Stab, 0), 8);
    assert_eq!(profile.resistance(DamageType::Bullet, 0), 25);
    assert_eq!(profile.resistance(DamageType::Acid, 1), 7);
    assert_eq!(profile.resistance(DamageType::Heat, 1), 4);
    assert_eq!(profile.resistance(DamageType::True, 0), 0);
}

/// Full penetration of the jacket leaves only two points to pierce the
/// next layer. Large monster resistances must not wrap at the u16 hit limit.
#[test]
fn penetration_is_spent_once_across_layers() {
    let mut blow = DamageUnit {
        kind: DamageType::Bash,
        amount: 40,
        penetration: 8,
    };
    assert_eq!(blow.mitigate(6), 0);
    assert_eq!((blow.amount, blow.penetration), (40, 2));
    assert_eq!(blow.mitigate(12), 10);
    assert_eq!((blow.amount, blow.penetration), (30, 0));
    blow.penetration = u16::MAX;
    assert_eq!(blow.mitigate(1_000_000), 30);
    assert_eq!((blow.amount, blow.penetration), (0, 0));
}

/// A child inherits an attack and adds its own melee_cut. Stab and acid
/// resistance derive from the final cut value unless overridden explicitly.
#[test]
fn monster_inheritance_combines_cut_and_derives_armor_after_edits() {
    let data = load(json!([
        {"type":"MONSTER","id":"child","copy-from":"base","melee_cut":25,
            "relative":{"armor_cut":6,"dodge":1},"volume":"8 L","special_when_hit":["ZAPBACK",75]},
        {"type":"MONSTER","id":"replaced","copy-from":"child","armor_stab":0,"armor_acid":1,
            "special_when_hit":["ACIDSPLASH",100],"melee_damage":[{"damage_type":"stab","amount":6,"armor_penetration":3}]},
        {"type":"MONSTER","abstract":"base","hp":100,"dodge":3,"melee_skill":7,"armor_cut":15,
            "species":["hot"],"melee_cut":12},
        {"type":"SPECIES","id":"hot","flags":["FIREPROOF"]}
    ]));
    let child = &data.monster_definition("child").unwrap().combat;
    assert_eq!(
        (child.dodge, child.melee_skill, child.size_penalty),
        (4, 7, 15)
    );
    assert_eq!(child.resistance(DamageType::Stab), 16);
    assert_eq!(child.resistance(DamageType::Acid), 10);
    assert_eq!(
        child.melee_damage,
        [DamageUnit {
            kind: DamageType::Cut,
            amount: 37,
            penetration: 0
        }]
    );
    assert!(child.immune(DamageType::Heat));
    let mut shock = DamageUnit {
        kind: DamageType::Electric,
        amount: 8,
        penetration: 1,
    };
    assert_eq!(child.mitigate(&mut shock), 8);
    assert_eq!(shock.amount, 0);
    let replaced = &data.monster_definition("replaced").unwrap().combat;
    assert_eq!(replaced.resistance(DamageType::Stab), 0);
    assert_eq!(replaced.resistance(DamageType::Acid), 1);
    assert_eq!((replaced.zapback, replaced.acid_splash), (None, Some(100)));
    assert!(!replaced.immune(DamageType::Electric));
    assert_eq!(
        replaced.melee_damage,
        [DamageUnit {
            kind: DamageType::Stab,
            amount: 6,
            penetration: 3
        }]
    );
}

/// Extra combat properties need their own rule hash. Change only a monster
/// defense and a material so that the old serialized definitions stay equal.
#[test]
fn combat_only_data_does_not_change_the_legacy_serialization() {
    let sample = |rating| {
        load(json!([
            {"type":"material","id":"shell","chip_resist":8,"bash_resist":rating,"elec_resist":rating},
            {"type":"ARMOR","id":"jacket_leather","material":"shell","material_thickness":3},
            {"type":"MONSTER","id":"golem","hp":10,"armor_cut":rating}
        ]))
    };
    let first = sample(1);
    let second = sample(3);
    let legacy = |data: &Catalog| {
        serde_json::to_vec(&(
            data.item_definition("jacket_leather"),
            data.armor_stats(Item::Jacket),
            data.monster_definition("golem"),
        ))
        .unwrap()
    };
    assert_eq!(legacy(&first), legacy(&second));
    assert_ne!(
        first.armor_profile(Item::Jacket),
        second.armor_profile(Item::Jacket)
    );
    assert_ne!(
        first.monster_definition("golem").unwrap().combat,
        second.monster_definition("golem").unwrap().combat
    );
    assert!(first.item_definition("jacket_leather").unwrap().conductive);
    assert!(!second.item_definition("jacket_leather").unwrap().conductive);
}

/// Invalid fields must fail at load time. Missing or zero blade dimensions
/// still allow ordinary loot, even though the final catalog displays 1 ml.
#[test]
fn bad_combat_data_has_context_and_blades_require_real_dimensions() {
    for (key, value) in [
        ("armor_cut", json!(-1)),
        ("melee_skill", json!(65536)),
        ("dodge", json!(2.5)),
        ("melee_cut", json!(-3)),
        ("special_when_hit", json!(["ZAPBACK", 101])),
        ("melee_damage", json!([{"damage_type":"bad","amount":3}])),
    ] {
        let mut record = json!({"type":"MONSTER","id":"golem","hp":10});
        record[key] = value;
        let error = format!("{:#}", Catalog::from_json(&record.to_string()).unwrap_err());
        assert!(error.contains("golem") && error.contains(key), "{error}");
    }
    let data = load(json!([
        {"type":"GENERIC","id":"missing","weight":"2 g","cutting":4},
        {"type":"GENERIC","id":"zero","weight":"2 g","volume":"0 ml","cutting":4},
        {"type":"GENERIC","id":"actual","weight":"2 g","volume":"1 ml","cutting":4}
    ]));
    for id in ["missing", "zero", "actual"] {
        let item = data.item_kind(id).unwrap();
        assert_eq!(data.item_definition(id).unwrap().volume_ml, 1);
        assert_eq!(data.combat_weapon_stats(item).is_some(), id == "actual");
        assert_eq!(data.combat_durability(item).is_some(), id == "actual");
    }
}
