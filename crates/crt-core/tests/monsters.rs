//! The valley uses a small set of standalone BN monster definitions.

use std::path::Path;

use crt_core::{Catalog, ZombieKind, ZombieStats};
use serde_json::{json, Value};

fn catalog(monsters: Vec<Value>) -> anyhow::Result<Catalog> {
    let mut records =
        vec![json!({"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."})];
    records.extend(monsters);
    Catalog::from_json(&serde_json::to_string(&records)?)
}

fn zombie() -> Value {
    json!({
        "type":"MONSTER", "id":"mon_zombie", "hp":54, "speed":120,
        "vision_night":9, "melee_dice":2, "melee_dice_sides":6
    })
}

/// Pin combat inputs together so an upstream balance change is visible before replay tests run.
#[test]
fn reads_combat_stats_from_checkout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load(&root).unwrap();
    let basic = ZombieStats {
        hp: 80,
        speed: 70,
        vision_night: 3,
        melee_dice: 3,
        melee_dice_sides: 3,
        attack_cost: 100,
    };
    assert_eq!(data.zombie(), Some(basic));
    assert_eq!(data.zombie_stats(ZombieKind::Basic), Some(basic));
    assert_eq!(
        data.zombie_stats(ZombieKind::Decayed),
        Some(ZombieStats {
            hp: 55,
            melee_dice_sides: 2,
            ..basic
        })
    );
    assert_eq!(
        data.zombie_stats(ZombieKind::Tough),
        Some(ZombieStats {
            hp: 100,
            speed: 85,
            melee_dice: 4,
            attack_cost: 115,
            ..basic
        })
    );
    assert_eq!(data.bat_damage(), Some(26));
    assert_eq!(data.jacket_protection(), Some(3));
}

/// Terrain-only catalogs still work, and unrelated monster formats need no combat fields.
#[test]
fn ignores_unrelated_records_and_defaults_missing_attack_cost() {
    let mut records = vec![
        json!({"type":"MONSTER", "id":"mon_zombie_cop", "copy-from":"mon_zombie"}),
        json!({"type":"MONSTER", "abstract":"mon_zombie", "speed":"overridden"}),
        json!({"type":"item_group", "id":"mon_zombie"}),
    ];
    assert_eq!(catalog(vec![]).unwrap().zombie(), None);
    assert_eq!(catalog(records.clone()).unwrap().zombie(), None);
    records.push(zombie());
    assert_eq!(
        catalog(records).unwrap().zombie(),
        Some(ZombieStats {
            hp: 54,
            speed: 120,
            vision_night: 9,
            melee_dice: 2,
            melee_dice_sides: 6,
            attack_cost: 100,
        })
    );
}

/// A partial catalog may have just one variant. Its cost is read even when BN defaults that kind.
#[test]
fn standalone_variant_uses_its_own_attack_cost() {
    let mut record = zombie();
    record["id"] = json!("mon_zombie_rot");
    record["attack_cost"] = json!(93);
    let data = catalog(vec![record]).unwrap();
    assert_eq!(data.zombie(), None);
    assert_eq!(data.zombie_stats(ZombieKind::Tough), None);
    let decayed = data.zombie_stats(ZombieKind::Decayed).unwrap();
    assert_eq!(decayed.attack_cost, 93);
    assert_eq!(decayed.hp, 54);
}

/// Only omission can trigger BN's attack cost default. Reject explicit invalid values by name.
#[test]
fn invalid_explicit_attack_cost_is_not_defaulted() {
    for invalid in [
        Value::Null,
        json!(-1),
        json!(0),
        json!(2.5),
        json!(65536),
        json!("100"),
    ] {
        let mut record = zombie();
        record["id"] = json!("mon_zombie_tough");
        record["attack_cost"] = invalid;
        let error = format!("{:#}", catalog(vec![record]).unwrap_err());
        assert!(
            error.contains("mon_zombie_tough")
                && error.contains("attack_cost")
                && error.contains("entry 2"),
            "{error}"
        );
    }
}

/// Each field must be present and fit its positive integer type. Name the faulty field and entry.
#[test]
fn invalid_zombie_stats_are_actionable() {
    for (field, overflow) in [
        ("hp", 65536),
        ("speed", 65536),
        ("vision_night", 65536),
        ("melee_dice", 256),
        ("melee_dice_sides", 256),
    ] {
        for replacement in [
            None,
            Some(json!(0)),
            Some(json!(-1)),
            Some(json!(1.5)),
            Some(json!(overflow)),
        ] {
            let mut record = zombie();
            if let Some(value) = replacement {
                record[field] = value;
            } else {
                record.as_object_mut().unwrap().remove(field);
            }
            let error = format!("{:#}", catalog(vec![record]).unwrap_err());
            assert!(
                error.contains("mon_zombie") && error.contains(field) && error.contains("entry 2"),
                "{error}"
            );
        }
    }
}

/// A second entry for the same kind must not override the first according to file order.
#[test]
fn duplicate_zombie_is_rejected() {
    for kind in ZombieKind::ALL {
        let id = kind.id();
        let mut record = zombie();
        record["id"] = json!(id);
        let error = format!("{:#}", catalog(vec![record.clone(), record]).unwrap_err());
        assert!(
            error.contains(&format!("duplicate MONSTER {id}")) && error.contains("entry 3"),
            "{error}"
        );
    }
}
