//! A BN bond can outlive both the pet effect and the original species.
use super::{armor::pet, bag_loader::loaded, *};

fn bonded() -> Value {
    let mut dog = pet();
    dog["pet_bond_level"] = json!(10);
    dog["bonded_character_id"] = json!(31);
    dog["effects"]["pet_bonding"] = json!({"12":{
        "eff_type":"pet_bonding","bp":"num_bp","duration":57597,"intensity":1}});
    dog
}

/// Import an accumulated timer and another survivor's id. Repeat with the
/// native sentinel and no pet effect to keep identity independent of attitude.
#[test]
fn pet_bond_loader_preserves_extended_cooldowns_and_normalizes_the_owner() {
    let f = Files::new();
    let mut dog = bonded();
    actors(&f, json!([dog.clone()]));
    let raw = serde_json::to_value(f.load().unwrap()).unwrap();
    let save = loaded(raw.clone()).unwrap();
    assert!(save.includes_native_pet_feeding());
    assert_eq!(serde_json::to_value(&save).unwrap(), raw);
    let mut w = armor::game(&save);
    w.enable_native_pet_feeding().unwrap();
    let bond = w.pet_bond(&w.monsters()[0]).unwrap();
    assert_eq!(
        (
            bond.bond_level,
            bond.bonded_character_id,
            bond.bonding_seconds
        ),
        (10, Some(31), 57597)
    );

    dog["friendly"] = json!(0);
    dog["pet_bond_level"] = json!(2);
    dog["bonded_character_id"] = json!(-1);
    dog["effects"]
        .as_object_mut()
        .unwrap()
        .remove("pet")
        .unwrap();
    actors(&f, json!([dog]));
    let source = serde_json::to_value(f.load().unwrap()).unwrap();
    let entry = &source["nearby"]["actors"]["states"][0];
    assert_eq!(entry["pet_bond_level"], 2);
    assert_eq!(entry["pet_bonding"], 57597);
    assert!(entry.get("bonded_character_id").is_none());
    assert!(loaded(source).is_ok());
}

/// Mutate the native actor first and the portable record separately. Reject
/// bad body slots, permanent timers, owner ids and mixed save revisions.
#[test]
fn pet_bond_loader_rechecks_dates_levels_owners_and_older_revisions() {
    let f = Files::new();
    let dog = bonded();
    actors(&f, json!([dog.clone()]));
    let raw = serde_json::to_value(f.load().unwrap()).unwrap();
    assert!(loaded(raw.clone()).is_ok());
    for (key, val) in [
        ("pet_bond_level", json!(11)),
        ("pet_bond_level", json!(9)),
        ("pet_bond_level", json!(-1)),
        ("bonded_character_id", json!(0)),
        ("bonded_character_id", json!(-2)),
        ("bonded_character_id", Value::Null),
    ] {
        let mut edited = dog.clone();
        edited[key] = val.clone();
        actors(&f, json!([edited]));
        assert!(f.load().is_err(), "source {key} = {val}");
        let mut edited = raw.clone();
        edited["nearby"]["actors"]["states"][0][key] = val.clone();
        assert!(loaded(edited).is_err(), "normalized {key} = {val}");
    }
    for (key, val) in [
        ("duration", json!(-1)),
        ("intensity", json!(2)),
        ("permanent", json!(true)),
    ] {
        let mut edited = dog.clone();
        edited["effects"]["pet_bonding"]["12"][key] = val;
        actors(&f, json!([edited]));
        assert!(f.load().is_err(), "{key}");
    }
    let mut localized = dog;
    localized["effects"]["pet_bonding"] = json!({"0":{
        "eff_type":"pet_bonding","bp":"torso","duration":12,"intensity":1}});
    actors(&f, json!([localized]));
    assert!(f.load().is_err());
    for invalid in [Value::Null, json!(0), json!(u32::MAX)] {
        let mut edited = raw.clone();
        edited["nearby"]["actors"]["states"][0]["pet_bonding"] = invalid;
        assert!(loaded(edited).is_err());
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
    assert!(loaded(previous.clone()).is_err());
    let state = previous["nearby"]["actors"]["states"][0]
        .as_object_mut()
        .unwrap();
    for key in ["pet_bond_level", "bonded_character_id", "pet_bonding"] {
        state.remove(key).unwrap();
    }
    let old = loaded(previous.clone()).unwrap();
    assert!(!old.includes_native_pet_feeding());
    assert_eq!(serde_json::to_value(old).unwrap(), previous);
}
