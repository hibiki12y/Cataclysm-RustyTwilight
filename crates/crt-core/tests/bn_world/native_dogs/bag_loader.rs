//! Native equipment positions must be checked before a gear change can
//! expose the original items as loot on this or any other floor.
use super::*;
use crt_core::Direction::East;

fn dog() -> Value {
    json!({"typeid":"mon_dog","pos_abs":[-6,-7,0],"hp":15,"friendly":-1,
        "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}}}})
}

pub(super) fn loaded(raw: Value) -> anyhow::Result<BnSave> {
    let save: BnSave = serde_json::from_value(raw)?;
    let mut w = save.build_nearby(data())?;
    w.import_bn_save(&save)?;
    Ok(save)
}

/// A bag in inventory and an identical equipped bag are distinct. Verify
/// the source order with all five slots present before trying invalid edits.
#[test]
fn pet_bag_loader_rechecks_every_index_and_the_equipped_item() {
    let files = Files::new();
    let mut m = dog();
    m["inv"] = json!([{"typeid":"backpack"}]);
    m["tack_item"] = json!({"typeid":"horse_tack"});
    m["armor_item"] = json!({"typeid":"bandana"});
    m["storage_item"] = json!({"typeid":"backpack"});
    m["tied_item"] = json!({"typeid":"rope_6"});
    m["battery_item"] = json!({"typeid":"light_battery_cell"});
    actors(&files, json!([m.clone()]));
    let s = files.load().unwrap();
    let raw = serde_json::to_value(s).unwrap();
    drop(files);
    assert!(loaded(raw.clone()).unwrap().includes_native_pet_bags());
    let state = &raw["nearby"]["actors"]["states"][0];
    assert_eq!(state["inventory_count"], 1);
    assert_eq!(state["tack_index"], 1);
    assert_eq!(state["armor_index"], 2);
    assert_eq!(state["storage_index"], 3);
    assert_eq!(state["tied_index"], 4);
    assert_eq!(state["has_bag"], true);
    assert_eq!(state["unweighed_attachments"], 2);
    for (field, value) in [
        ("inventory_count", json!(usize::MAX)),
        ("tack_index", json!(0)),
        ("armor_index", json!(3)),
        ("storage_index", json!(0)),
        ("storage_index", json!(usize::MAX)),
        ("storage_index", Value::Null),
        ("has_bag", json!(false)),
        ("unweighed_attachments", json!(1)),
    ] {
        let mut edited = raw.clone();
        edited["nearby"]["actors"]["states"][0][field] = value;
        assert!(loaded(edited).is_err(), "{field}");
    }
    for bad in ["rock", "rope_6"] {
        let mut edited = raw.clone();
        edited["nearby"]["actors"]["states"][0]["items"][3]["id"] = json!(bad);
        assert!(loaded(edited).is_err());
        let f = Files::new();
        m["storage_item"] = json!({"typeid":bad});
        actors(&f, json!([m.clone()]));
        assert!(f.load().is_err());
    }
    let mut previous = raw;
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_push")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_mounted_combat")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_stash_activity")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_mount_stairs")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_mount_fear")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_training")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_play")
        .unwrap();
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_feeding")
        .unwrap();
    previous.as_object_mut().unwrap().remove("native_pet_armor");
    previous["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap()
        .remove("has_armor")
        .unwrap();
    previous.as_object_mut().unwrap().remove("native_pet_bags");
    assert!(loaded(previous.clone()).is_err());
    let old = previous["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap();
    for key in ["inventory_count", "armor_index", "storage_index", "has_bag"] {
        old.remove(key).unwrap();
    }
    let original = loaded(previous.clone()).unwrap();
    assert!(!original.includes_native_pet_bags());
    assert_eq!(serde_json::to_value(original).unwrap(), previous);
}

/// An old has_bag flag must not produce free gear. Load just the flag,
/// then corrupt its duration and intensity to check the source validation.
#[test]
fn pet_bag_loader_keeps_a_legacy_effect_without_minting_a_bag() {
    let f = Files::new();
    let mut row = dog();
    row["effects"]["has_bag"] = json!({"12":{"eff_type":"has_bag","bp":"num_bp",
        "duration":1,"permanent":true,"intensity":1}});
    actors(&f, json!([row.clone()]));
    let s = f.load().unwrap();
    let mut w = trained(&s);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    w.enable_native_pet_orders().unwrap();
    w.enable_native_pet_bags().unwrap();
    let info = w.pet_bag(&w.monsters()[0]).unwrap();
    assert!(info.equipped && !info.native_bag && info.kind.is_none());
    assert_eq!(info.capacity_ml, 0);
    assert!(w.pet_bag_actions(East).is_empty());
    for (key, value) in [("duration", -1), ("intensity", 2)] {
        let mut edited = row.clone();
        edited["effects"]["has_bag"]["12"][key] = json!(value);
        actors(&f, json!([edited]));
        assert!(f.load().is_err());
    }
}
