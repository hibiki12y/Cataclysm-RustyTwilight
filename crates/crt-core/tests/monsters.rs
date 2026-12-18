//! Only the basic zombie is required for the valley combat rules.

use std::path::Path;

use crt_core::{Catalog, ZombieStats};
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

/// Pin the stats that determine the attack frequency and damage of the checkout's zombie.
#[test]
fn reads_zed_classic_from_checkout() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load(&root).unwrap();
    assert_eq!(
        data.zombie(),
        Some(ZombieStats {
            hp: 80,
            speed: 70,
            vision_night: 3,
            melee_dice: 3,
            melee_dice_sides: 3
        })
    );
}

/// Terrain-only catalogs still work, and unrelated monster formats need no combat fields.
#[test]
fn reads_only_the_basic_zombie_and_uses_its_values() {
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
            melee_dice_sides: 6
        })
    );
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

/// A second basic zombie must not override the first record according to file order.
#[test]
fn duplicate_zombie_is_rejected() {
    let error = format!("{:#}", catalog(vec![zombie(), zombie()]).unwrap_err());
    assert!(
        error.contains("duplicate MONSTER mon_zombie") && error.contains("entry 3"),
        "{error}"
    );
}
