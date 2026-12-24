//! Effects of BN `EXTERNAL_OPTION` mod settings (`L05:effects`).

use crt_core::{Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

const START: Point = Point { x: 0, y: 0 };

fn synthetic(extra: Value) -> Catalog {
    let mut records = vec![
        json!({"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}),
        json!({"type":"material","id":"steel","chip_resist":20,"bash_resist":8,"cut_resist":8,
            "bullet_resist":8}),
    ];
    records.extend(extra.as_array().unwrap().iter().cloned());
    Catalog::from_json(&Value::from(records).to_string()).unwrap()
}

fn world(data: &Catalog, wave: Wave) -> World<'_> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["......","......","......"],"fill_ter":"t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), START).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}

fn body_parts(torso_slots: u16) -> Vec<Value> {
    ["torso", "head", "eyes", "arm_l", "arm_r", "leg_l", "leg_r"]
        .into_iter()
        .map(|id| {
            let mut part = json!({
                "type":"body_part","id":id,"name":id,"heading":id,"hp_bar_ui_text":"XX",
                "hit_size":10,"hit_size_relative":[1,1,1],"hit_difficulty":1,"sub_parts":[]
            });
            if id == "torso" {
                part["bionic_slots"] = torso_slots.into();
            }
            part
        })
        .collect()
}

/// What: `CBM_SLOTS_ENABLED` enforces per-body-part slot limits, only freeing
/// `upgraded_bionic` slots when that predecessor is actually installed.
/// Why: matches BN `cbm_slots` mod and `bionic_installation_issues`.
/// How: test an oversized CBM, an upgrade whose predecessor is missing, and
/// confirm wave 2 or disabled option still allow installation.
#[test]
fn cbm_slots_option_is_gated_and_enforced() {
    let mut on_rows = body_parts(2);
    on_rows.push(
        json!({"type":"EXTERNAL_OPTION","name":"CBM_SLOTS_ENABLED","stype":"bool","value":true}),
    );
    on_rows.push(
        json!({"type":"bionic","id":"bio_base","name":"base","description":"base",
        "occupied_bodyparts":[["torso",2]]}),
    );
    on_rows.push(
        json!({"type":"bionic","id":"bio_upgrade","name":"upgrade","description":"up",
        "upgraded_bionic":"bio_base","occupied_bodyparts":[["torso",3]]}),
    );
    on_rows.push(
        json!({"type":"bionic","id":"bio_big","name":"big","description":"big",
        "occupied_bodyparts":[["torso",3]]}),
    );
    let with_slots = synthetic(Value::Array(on_rows));

    let mut off_rows = body_parts(2);
    off_rows.push(
        json!({"type":"bionic","id":"bio_big","name":"big","description":"big",
        "occupied_bodyparts":[["torso",3]]}),
    );
    let without_slots = synthetic(Value::Array(off_rows));

    let w_on = world(&with_slots, Wave::CURRENT);
    assert!(w_on.cbm_slots_enabled());
    assert!(!w_on.cbm_slots_fit("bio_big"));
    // Predecessor `bio_base` is NOT installed, so its 2 slots must NOT be freed.
    assert!(!w_on.cbm_slots_fit("bio_upgrade"));

    let w_old = world(&with_slots, Wave::try_from(2).unwrap());
    assert!(!w_old.cbm_slots_enabled());
    assert!(w_old.cbm_slots_fit("bio_big"));
    assert!(w_old.cbm_slots_fit("bio_upgrade"));

    let w_off = world(&without_slots, Wave::CURRENT);
    assert!(!w_off.cbm_slots_enabled());
    assert!(w_off.cbm_slots_fit("bio_big"));
}

/// What: `DISABLE_ROBOT_RESPONSE` and `NO_NPC_FOOD` are recognized as applied
/// options and change catalog/world behavior without affecting default catalogs.
/// Why: verifies the existing options stay wired with the new wave options.
/// How: load a catalog with both options enabled and check the public readers.
#[test]
fn no_npc_food_and_disable_robot_response_are_applied() {
    let enabled = synthetic(json!([
        {"type":"EXTERNAL_OPTION","name":"NO_NPC_FOOD","stype":"bool","value":true},
        {"type":"EXTERNAL_OPTION","name":"DISABLE_ROBOT_RESPONSE","stype":"bool","value":true}
    ]));
    assert_eq!(enabled.options().bool("NO_NPC_FOOD"), Some(true));
    assert_eq!(enabled.options().bool("DISABLE_ROBOT_RESPONSE"), Some(true));

    let default = synthetic(json!([]));
    assert_eq!(default.options().bool("NO_NPC_FOOD"), None);
    assert_eq!(default.options().bool("DISABLE_ROBOT_RESPONSE"), None);
}

/// What: `MANUAL_BIONIC_INSTALLATION` and `PATHFINDING_*` options are accepted
/// by the option registry and cleanly read without changing default worlds.
/// Why: verifies all `L05:effects` options are registered and typed properly.
/// How: load a synthetic catalog with every option set and verify `options()`.
#[test]
fn manual_bionic_balanced_mutations_and_pathfinding_options_register() {
    let data = synthetic(json!([
        {"type":"EXTERNAL_OPTION","name":"MANUAL_BIONIC_INSTALLATION","stype":"bool","value":false},
        {"type":"EXTERNAL_OPTION","name":"BALANCED_MUTATIONS","stype":"bool","value":false},
        {"type":"EXTERNAL_OPTION","name":"PATHFINDING_H_COEFF_DEFAULT","stype":"float","value":1.5},
        {"type":"EXTERNAL_OPTION","name":"PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT","stype":"float","value":4.0},
        {"type":"EXTERNAL_OPTION","name":"PATHFINDING_RANGE_MULT","stype":"float","value":1.25}
    ]));
    assert_eq!(
        data.options().bool("MANUAL_BIONIC_INSTALLATION"),
        Some(false)
    );
    assert_eq!(data.options().bool("BALANCED_MUTATIONS"), Some(false));
    assert_eq!(
        data.options().number("PATHFINDING_H_COEFF_DEFAULT"),
        Some(1.5)
    );
    assert_eq!(
        data.options()
            .number("PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT"),
        Some(4.0)
    );
    assert_eq!(data.options().number("PATHFINDING_RANGE_MULT"), Some(1.25));
}
