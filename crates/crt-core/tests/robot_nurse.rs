//! Nurse robot (`CHECK_UP`, `ASSIST`, `OPERATE`) and `SCIENCE` attacks
//! through the named-attack registry, verifying wave gating and data lookup.

use std::{path::Path, sync::OnceLock};

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let data = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "......"],
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w
}

/// Real checkout definitions for `mon_nursebot`, `mon_nursebot_defective`,
/// and `mon_science_bot` load cleanly under `ROBOT_NURSE`.
#[test]
fn nurse_and_science_monsters_spawn_and_round_trip() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
        .unwrap();
    w.spawn_monster(Point { x: 3, y: 0 }, "mon_nursebot_defective")
        .unwrap();
    w.spawn_monster(Point { x: 5, y: 0 }, "mon_science_bot")
        .unwrap();
    assert_eq!(w.monsters().len(), 3);
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut fresh = world(Some(Wave::CURRENT));
    fresh
        .spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
        .unwrap();
    fresh
        .spawn_monster(Point { x: 3, y: 0 }, "mon_nursebot_defective")
        .unwrap();
    fresh
        .spawn_monster(Point { x: 5, y: 0 }, "mon_science_bot")
        .unwrap();
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    assert_eq!(fresh.monsters().len(), 3);
}

/// Earlier rule wave loads cleanly without nurse/science state and rejects
/// tampered `NurseState` memory carrying `countdown_until` or `couch`.
#[test]
fn earlier_wave_keeps_nurse_state_empty() {
    let mut old = world(Wave::of_release("0.209.0"));
    old.spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
        .unwrap();
    let saved = serde_json::to_value(old.snapshot().unwrap()).unwrap();
    assert!(!saved.to_string().contains("countdown_until"));
    assert!(!saved.to_string().contains("couch"));

    // Inject CHECK_UP memory into a 0.209.0 snapshot and confirm restore rejects it.
    let mut tampered = saved.clone();
    tampered["zones"][0]["monsters"][0]["timers"] = json!({
        "ready": {},
        "holding_until": 0,
        "state": {
            "attacks": {
                "CHECK_UP": { "memory": { "countdown_until": 100 } }
            }
        }
    });
    let parsed = serde_json::from_value(tampered).unwrap();
    let mut fresh = world(Wave::of_release("0.209.0"));
    fresh
        .spawn_monster(Point { x: 1, y: 0 }, "mon_nursebot")
        .unwrap();
    assert!(fresh.restore_snapshot(&parsed, |_| unreachable!()).is_err());
}
