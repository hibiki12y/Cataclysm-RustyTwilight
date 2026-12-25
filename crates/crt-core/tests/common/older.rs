//! One place that knows how an earlier release wrote a normalized BN import.
//! The tests of `crt-core` and of the client share this file, so a rule that
//! needs an older fixture names the release and never the fields.

use crt_core::Wave;
use serde_json::{json, Value};

/// The marks of 0.206.0 and earlier: the release that introduced each one,
/// the object that holds it and its name. This list is complete. Rules after
/// 0.206.0 belong to a wave and add no mark.
const MARKS: &[(u16, &str, &str)] = &[
    (69, "", "native_inventory"),
    (126, "/missions", "source_kills"),
    (130, "/missions", "native_targets"),
    (132, "/missions", "next_mission_id"),
    (135, "", "native_records"),
    (138, "", "native_provision"),
    (141, "/missions", "native_mission_world"),
    (172, "/missions", "native_tracker"),
    (173, "/missions", "native_horde"),
    (174, "/missions", "native_animals"),
    (175, "/missions", "native_packs"),
    (176, "/missions", "native_city"),
    (177, "/missions", "native_dogs"),
    (178, "/missions", "native_carriers"),
    (179, "/missions", "evolution"),
    (180, "", "caged_animals"),
    (183, "", "native_pet_leashes"),
    (185, "", "native_pet_bags"),
    (188, "", "native_pet_armor"),
    (189, "", "native_pet_feeding"),
    (190, "", "native_pet_play"),
    (191, "", "native_pet_training"),
    (192, "", "native_mount_fear"),
    (193, "", "native_mount_stairs"),
    (195, "", "native_pet_stash_activity"),
    (196, "", "native_mounted_combat"),
    (197, "", "native_pet_push"),
    (198, "", "native_companions"),
    (199, "", "native_companion_actions"),
    (200, "", "native_robot_controls"),
    (201, "", "native_robot_items"),
    (202, "", "monster_guns"),
    (203, "", "robot_pulses"),
    (204, "", "death_effects"),
    (206, "", "death_blasts"),
];

/// Give `import` the rules that `release` wrote into it. Only the marks
/// change. Data that those rules did not allow stays, so a test can show that
/// they refuse it. A second call can go back further, but never forward.
pub fn rewind(import: &mut Value, release: &str) {
    let minor: u16 = release
        .strip_prefix("0.")
        .and_then(|rest| rest.split('.').next())
        .and_then(|minor| minor.parse().ok())
        .unwrap_or_else(|| panic!("no such release: {release}"));
    let native = import.get("nearby").is_some();
    let fields = import.as_object_mut().expect("a normalized import");
    // The first call sees every mark of the current import. A missing one is
    // a spelling mistake here or a fixture that was already edited by hand.
    let complete = fields.remove("wave").is_some();
    // Wave 2 began to keep the start of the cataclysm.
    fields.remove("cataclysm");
    // Wave 3 began to keep the overmap for the ground that BN never saved.
    if minor < 210 {
        fields.remove("atlas");
    }
    // Wave 3 began to keep the calorie limit and the sleep state.
    if minor < 210 {
        for name in ["kcal_limit", "next_try", "cough_until"] {
            fields.remove(name);
        }
    }
    // Wave 3 began to keep effects that have no behaviour and Lua state.
    if minor < 210 {
        fields.remove("lua_state");
        if let Some(actors) = fields.get_mut("actors").and_then(Value::as_object_mut) {
            actors.remove("dormant");
        }
    }
    if let Some(wave) = Wave::of_release(release) {
        fields.insert("wave".into(), json!(wave));
        return;
    }
    for &(introduced, place, name) in MARKS.iter().filter(|row| row.0 > minor) {
        let mark = import
            .pointer_mut(place)
            .and_then(Value::as_object_mut)
            .and_then(|fields| fields.remove(name));
        assert!(
            mark.is_some() || !(native && complete),
            "0.{introduced}.0 wrote no {name}"
        );
        if name == "evolution" {
            forget_evolution(import, native && complete);
        }
    }
}

/// The evolution clock is the only mark that every monster repeats.
fn forget_evolution(import: &mut Value, complete: bool) {
    let mut strip = |area: &mut Value| {
        let states = area.pointer_mut("/actors/states");
        for actor in states.and_then(Value::as_array_mut).into_iter().flatten() {
            let clock = actor.as_object_mut().unwrap().remove("evolution");
            assert!(clock.is_some() || !complete, "monster without evolution");
        }
    };
    if let Some(area) = import.get_mut("nearby") {
        strip(area);
    }
    let floors = import.get_mut("floors").and_then(Value::as_array_mut);
    floors.into_iter().flatten().for_each(&mut strip);
}
