//! Monster equipment and its effect are separate records in a BN world.
use super::{
    armor::{game, pet, LEATHER},
    bag_loader::loaded,
    *,
};
use crt_core::{DamageType::Bash, Direction::East, PetArmorAction::Remove};

/// BN restores the effect from the equipment slot. Check protection and
/// removal after deleting the source, then reject forged records on reload.
#[test]
fn pet_armor_loader_restores_the_slot_and_checks_revisions() {
    let f = Files::new();
    let mut dog = pet();
    dog["armor_item"] = json!({"typeid":LEATHER});
    actors(&f, json!([dog.clone()]));
    let raw = serde_json::to_value(f.load().unwrap()).unwrap();
    dog["armor_item"] = json!({"typeid":"rock"});
    actors(&f, json!([dog]));
    assert!(f.load().is_err());
    drop(f);

    let saved = loaded(raw.clone()).unwrap();
    assert!(saved.includes_native_pet_armor());
    let w = game(&saved);
    let armor = w.pet_armor(&w.monsters()[0]).unwrap();
    assert!(armor.equipped && armor.native_armor);
    assert_eq!(armor.kind.as_deref(), Some(LEATHER));
    assert_eq!(armor.protection[&Bash], 8);
    assert_eq!(w.pet_armor_actions(East), [Remove]);

    let mut forged = raw.clone();
    forged["nearby"]["actors"]["states"][0]["items"][0]["id"] = json!("rock");
    assert!(loaded(forged).is_err());
    let mut missing = raw.clone();
    missing["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap()
        .remove("has_armor")
        .unwrap();
    assert!(loaded(missing).is_err());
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
    previous
        .as_object_mut()
        .unwrap()
        .remove("native_pet_armor")
        .unwrap();
    assert!(loaded(previous.clone()).is_err());
    previous["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap()
        .remove("has_armor")
        .unwrap();
    let original = loaded(previous.clone()).unwrap();
    assert!(!original.includes_native_pet_armor());
    assert_eq!(serde_json::to_value(original).unwrap(), previous);
}

/// An orphaned effect occupies the slot without creating armor, protection
/// or loot. Reject malformed intensity, duration and body-part records.
#[test]
fn pet_armor_loader_preserves_an_effect_without_inventing_gear() {
    let f = Files::new();
    let mut dog = pet();
    dog["effects"]["monster_armor"] = json!({"12":{
        "eff_type":"monster_armor","bp":"num_bp","duration":1,"intensity":1,"permanent":true}});
    actors(&f, json!([dog.clone()]));
    let s = f.load().unwrap();
    let w = game(&s);
    let armor = w.pet_armor(&w.monsters()[0]).unwrap();
    assert!(armor.equipped && !armor.native_armor);
    assert!(armor.kind.is_none() && armor.armor.is_none() && armor.protection.is_empty());
    assert_eq!(armor.weight_mg, 0);
    assert!(w.pet_armor_actions(East).is_empty());
    for (key, value) in [("duration", -1), ("intensity", 2)] {
        let mut edited = dog.clone();
        edited["effects"]["monster_armor"]["12"][key] = json!(value);
        actors(&f, json!([edited]));
        assert!(f.load().is_err(), "{key}");
    }
    dog["effects"]["monster_armor"] = json!({"0":{
        "eff_type":"monster_armor","bp":"torso","duration":1,"intensity":1,"permanent":true}});
    actors(&f, json!([dog]));
    assert!(f.load().is_err());
}
