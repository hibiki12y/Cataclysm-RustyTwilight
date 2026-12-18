//! The three original enemies and data-driven monsters share the resolved catalog.

use std::{collections::BTreeSet, path::Path, sync::OnceLock};

use crt_core::{Catalog, ZombieKind, ZombieStats};
use serde_json::{json, Value};

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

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
    let data = checkout();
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

/// An inherited attacker, a puppy and a harmless animal should all be
/// queryable without changing the original three ids used by old saves.
#[test]
fn resolves_the_prisoner_puppy_and_rabbit_from_bn() {
    let data = checkout();
    let ids: Vec<_> = data.monster_definitions().map(|m| m.id.as_str()).collect();
    assert_eq!(ids.len(), 631);
    assert!(ids.windows(2).all(|ids| ids[0] < ids[1]));
    assert!(!data.has_monster("base_drone"));
    let prisoner = data.monster_definition("mon_zombie_prisoner").unwrap();
    assert_eq!(
        prisoner.stats(),
        ZombieStats {
            hp: 90,
            melee_dice_sides: 4,
            ..data.zombie().unwrap()
        }
    );
    assert_eq!(prisoner.symbol, "Z");
    assert_eq!(
        prisoner.death_drops.as_deref(),
        Some("mon_zombie_prisoner_death_drops")
    );
    assert_eq!(
        data.zombie_stats(ZombieKind::Dynamic(&prisoner.id)),
        Some(prisoner.stats())
    );
    let puppy = data.monster_definition("mon_dog_pup").unwrap();
    assert_eq!(puppy.name, "Labrador puppy");
    assert_eq!(puppy.default_faction, "dog");
    assert!(puppy.flags.contains("ANIMAL") && puppy.flags.contains("NO_BREED"));
    assert!(!puppy.aggro_character);
    assert_eq!(
        (puppy.hp, puppy.speed, puppy.aggression, puppy.morale),
        (8, 98, -13, 8)
    );
    let rabbit = data.monster_definition("mon_rabbit").unwrap();
    assert_eq!((rabbit.melee_dice, rabbit.melee_dice_sides), (0, 0));
    assert_eq!((rabbit.vision_night, rabbit.attack_cost), (1, 100));
    assert_eq!(data.monster_definition("mon_wasp_larva").unwrap().speed, 0);
}

/// The obsolete wasp overwrites one concrete id after its guard has already
/// inherited from it. A child of an abstract drone also gains its species flag.
#[test]
fn later_redefinitions_leave_existing_children_alone() {
    let data = checkout();
    let wasp = data.monster_definition("mon_wasp_small").unwrap();
    assert_eq!((wasp.hp, wasp.speed), (1, 150));
    let guard = data.monster_definition("mon_wasp_small_guard").unwrap();
    assert_eq!((guard.hp, guard.speed), (20, 130));
    let drone = data.monster_definition("mon_EMP_hack").unwrap();
    assert_eq!(drone.hp, 10);
    assert!(drone.flags.contains("LOUDMOVES"));
    assert!(drone.flags.contains("FLIES"));
}

/// Resolve a forward reference through a partial template. Apply one BN
/// arithmetic operation per field, truncating each generation separately.
#[test]
fn a_standalone_pack_can_inherit_and_edit_monster_fields() {
    let pack = json!([
        {"type":"MONSTER","id":"calf","copy-from":"mammal","relative":{"hp":-1,"morale":-5},
         "proportional":{"hp":3,"speed":0.5,"vision_night":2},"hp":202,
         "extend":{"flags":["SMELLS"]},"delete":{"flags":"SEES"}},
        {"type":"MONSTER","abstract":"mammal","copy-from":"animal","hp":21,
         "proportional":{"speed":0.5},"death_drops":"small"},
        {"type":"MONSTER","abstract":"animal","name":{"str_sp":"moose"},"speed":35,
         "default_faction":"herd","symbol":"M","species":"HERD","morale":2,
         "flags":["SEES","WARM"],"aggro_character":false,"tracking_distance":4},
        {"type":"SPECIES","id":"HERD","copy-from":"animal","extend":{"flags":"HEARS"}},
        {"type":"SPECIES","abstract":"animal","flags":["GROUP_MORALE"]},
        {"type":"MONSTER","id":"adult","copy-from":"calf","flags":"BASHES","species":[]}
    ]);
    let data = Catalog::from_json(&pack.to_string()).unwrap();
    assert_eq!(data.monster_definitions().len(), 2);
    let calf = data.monster_definition("calf").unwrap();
    assert_eq!(calf.name, "moose");
    assert_eq!(calf.symbol, "M");
    assert_eq!(
        (calf.hp, calf.speed, calf.vision_night, calf.morale),
        (20, 8, 2, -3)
    );
    assert_eq!(calf.default_faction, "herd");
    assert!(!calf.aggro_character);
    assert_eq!(calf.tracking_distance, 4);
    assert_eq!(calf.death_drops.as_deref(), Some("small"));
    assert_eq!(
        calf.flags,
        BTreeSet::from(["GROUP_MORALE", "HEARS", "SMELLS", "WARM"].map(String::from))
    );
    let adult = data.monster_definition("adult").unwrap();
    assert!(adult.species.is_empty());
    assert_eq!(adult.flags, BTreeSet::from(["BASHES".to_owned()]));
}

/// Both the classic type and a dynamic id can inherit from a later template.
/// Only the classic type requires the full set of positive combat statistics.
#[test]
fn mission_zombies_validate_the_resolved_stats_and_keep_their_keys() {
    let data = catalog(vec![
        json!({"type":"MONSTER","id":"mon_zombie","copy-from":"base","hp":55}),
        json!({"type":"MONSTER","abstract":"base","speed":61,"vision_night":2,
            "melee_dice":2,"melee_dice_sides":3}),
        json!({"type":"MONSTER","id":"crawler","copy-from":"mon_zombie","speed":0,"vision_night":0}),
        json!({"type":"MONSTER","id":"preview"}),
    ]).unwrap();
    let basic = data.zombie().unwrap();
    assert_eq!((basic.hp, basic.speed, basic.vision_night), (55, 61, 2));
    let crawler = data.zombie_stats(ZombieKind::Dynamic("crawler")).unwrap();
    assert_eq!(
        crawler,
        ZombieStats {
            speed: 0,
            vision_night: 0,
            ..basic
        }
    );
    assert!(data.has_monster("preview"));
    assert!(data.monster_definition("preview").is_none());
    assert_eq!(
        serde_json::to_value(ZombieKind::ALL).unwrap(),
        json!(["Basic", "Decayed", "Tough"])
    );
}

/// Deferred diagnostics must point to the missing edge or actual loop,
/// even if a different child appears at the front of the waiting queue.
#[test]
fn deferred_monster_errors_name_the_broken_dependency() {
    for (parent, expected) in [
        ("missing", "missing copy-from target missing"),
        ("loop", "cycle involving loop"),
    ] {
        let error = catalog(vec![
            json!({"type":"MONSTER","id":"child","copy-from":"loop"}),
            json!({"type":"MONSTER","id":"loop","copy-from":parent}),
        ])
        .unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains(expected) && text.contains("entry 3"),
            "{text}"
        );
    }
}

/// Reject malformed combat values and terminal control sequences at the
/// definition, including overflows caused by edits to an inherited value.
#[test]
fn hostile_values_and_invalid_edits_are_reported_by_field() {
    for (key, value, field) in [
        ("hp", json!(0), "hp"),
        ("aggression", json!(-101), "aggression"),
        ("aggression", json!(101), "aggression"),
        ("speed", json!(-1), "speed"),
        ("melee_dice", json!(256), "melee_dice"),
        ("vision_night", json!(null), "vision_night"),
        ("aggro_character", json!(1), "aggro_character"),
        ("tracking_distance", json!(-1), "tracking_distance"),
        ("symbol", json!("xy"), "symbol"),
        ("name", json!("\u{1b}[2J"), "name"),
        ("flags", json!(7), "flags"),
        ("death_drops", json!(null), "death_drops"),
        ("relative", json!({"hp":65530}), "hp"),
        ("proportional", json!({"hp":0}), "hp"),
    ] {
        let mut child = json!({"type":"MONSTER","id":"derived","copy-from":"base"});
        child[key] = value;
        let error = catalog(vec![
            child,
            json!({"type":"MONSTER","abstract":"base","hp":6}),
        ])
        .unwrap_err();
        let text = format!("{error:#}");
        assert!(
            text.contains("derived") && text.contains("entry 2") && text.contains(field),
            "{text}"
        );
    }
}
