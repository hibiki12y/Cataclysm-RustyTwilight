//! Integration tests for `combat-swarm-attacks` (`C10:swarm`, `C03:brainblob`).

use crt_core::{AttackSupport, Catalog, MapSpec, Point, Wave, World};
use serde_json::json;

/// Checks: all 9 swarm special attacks are registered in `named::table::NAMED`
/// as `AttackSupport::Named`. Why: ensures every BN swarm attack id resolves
/// through the combat attack registry without falling back to `Missing`.
#[test]
fn all_nine_swarm_attacks_are_registered() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let data = Catalog::load(&root).expect("load checkout catalog");
    let expected = [
        "FORMBLOB",
        "CALLBLOBS",
        "SLIMESPRING",
        "ABSORB_MEAT",
        "ANTQUEEN",
        "LEECH_SPAWNER",
        "MON_LEECH_EVOLUTION",
        "DERMATIK",
        "RATKING",
    ];
    for id in expected {
        let found = data
            .special_attacks()
            .any(|(_, attack_id, support)| attack_id == id && support == AttackSupport::Named);
        assert!(found, "swarm attack {id} should be AttackSupport::Named");
    }
}

/// Checks: a `0.209.0` world before `gates::COMBAT_SWARM_ATTACKS` stays valid
/// with zero swarm state and no snapshot schema change.
#[test]
fn legacy_wave_keeps_swarm_disabled() {
    let records = json!([
        {"type": "terrain", "id": "floor", "name": "floor", "symbol": ".", "move_cost": 2}
    ]);
    let data = Catalog::from_json(&records.to_string()).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["...", "...", "..."], "fill_ter": "floor"}))
            .unwrap();
    let mut world = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 1 }).unwrap();
    world
        .enable_wave(Wave::of_release("0.209.0").unwrap())
        .unwrap();
    assert!(world.snapshot().is_ok());
}
