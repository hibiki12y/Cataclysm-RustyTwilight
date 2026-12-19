use super::*;

/// A captured creature can be entangled by a projectile. It drops the
/// object normally and never offers it as a removable pet leash.
#[test]
fn native_leash_keeps_an_unrelated_tangle_in_loot() {
    let f = Files::new();
    actors(
        &f,
        json!([{"typeid":"mon_dog","pos_abs":[-6,-7,0],"hp":15,
        "tied_item":{"typeid":"rock"},
        "effects":{"tied":{"12":{"eff_type":"tied","bp":"num_bp","duration":1,"intensity":1}}}}]),
    );
    let save = f.load().unwrap();
    let raw = serde_json::to_value(&save).unwrap();
    let dog = &raw["nearby"]["actors"]["states"][0];
    assert_eq!(dog["items"][0]["id"], "rock");
    assert!(dog.get("tied_index").is_none());
    let mut w = trained(&save);
    w.enable_native_animal_followers().unwrap();
    w.enable_native_pet_leashes().unwrap();
    assert!(w.pet_leash(&w.monsters()[0]).is_none());
}

/// A spare and an equipped rope can have the same type. Reject a moved
/// slot, an out-of-range index and an old import claiming a new leash.
#[test]
fn native_leash_rechecks_the_saved_equipment_slot_and_revision() {
    let f = Files::new();
    let mut row = json!({"typeid":"mon_dog","pos_abs":[-6,-7,0],"hp":15,"friendly":-1,
        "inv":[{"typeid":"rope_6"}],"armor_item":{"typeid":"bandana"},
        "storage_item":{"typeid":"backpack"},"tied_item":{"typeid":"rope_6","charges":1},
        "battery_item":{"typeid":"light_battery_cell"},
        "effects":{"pet":{"12":{"eff_type":"pet","bp":"num_bp","duration":1,"intensity":1}},
           "leashed":{"12":{"eff_type":"leashed","bp":"num_bp","duration":1,"intensity":1}},
           "led_by_leash":{"12":{"eff_type":"led_by_leash","bp":"num_bp","duration":1,"intensity":1}}}});
    actors(&f, json!([row.clone()]));
    let save = f.load().unwrap();
    assert!(save.includes_native_pet_leashes());
    let raw = serde_json::to_value(&save).unwrap();
    let dog = &raw["nearby"]["actors"]["states"][0];
    assert_eq!(dog["tied_index"], 3);
    assert_eq!(dog["items"][3]["id"], "rope_6");
    for (path, value) in [
        ("/native_pet_leashes", json!(false)),
        ("/nearby/actors/states/0/tied_index", json!(0)),
        ("/nearby/actors/states/0/tied_index", json!(4)),
        ("/nearby/actors/states/0/tied_index", json!(usize::MAX)),
        ("/nearby/actors/states/0/items/3/count", json!(2)),
        ("/nearby/actors/states/0/leashed", json!(false)),
    ] {
        let mut edited = raw.clone();
        *edited.pointer_mut(path).unwrap() = value;
        let s: BnSave = serde_json::from_value(edited).unwrap();
        assert!(s.validate().is_err(), "{path}");
    }
    for (path, value) in [
        ("/effects/leashed/12/duration", json!(-1)),
        ("/effects/led_by_leash/12/intensity", json!(2)),
        ("/effects/pet/12/bp", json!("arm_l")),
        ("/tied_item/typeid", json!("rock")),
        ("/tied_item/charges", json!(2)),
    ] {
        let mut edited = row.clone();
        *edited.pointer_mut(path).unwrap() = value;
        actors(&f, json!([edited]));
        assert!(f.load().is_err(), "{path}");
    }
    row["effects"].as_object_mut().unwrap().remove("leashed");
    actors(&f, json!([row]));
    assert!(f.load().is_err());
}
