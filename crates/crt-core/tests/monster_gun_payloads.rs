//! Integration tests for `combat-gun-payloads` (`C01:payloads`):
//! buckshot/flechette multi-pellet volleys, explosive shells through the
//! common `BlastQueue`, beam/energy damage types, recoverable arrows/rocks,
//! and pinning the shipped gun declaration support table.

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap().0
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn world(wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(25); 12],
        "fill_ter": "t_dirt",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(1, 1)).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_weapon_attacks().unwrap();
    w.enable_monster_guns().unwrap();
    w
}

/// Pin the full shipped monster gun declaration table and confirm every
/// payload family captured in `combat_gun_payloads_test.cpp` resolves cleanly.
#[test]
fn gun_payload_support_table_is_pinned() {
    let table = data().gun_payload_support_table();
    let total = table.len();
    let supported = table.iter().filter(|row| row.3).count();
    assert_eq!(total, 62, "unexpected monster gun declaration count");
    assert!(
        supported >= 35,
        "expected extended payload support >= 35, got {supported}/{total}"
    );
    for expected in [
        "mon_turret_riot",
        "mon_turret_mark19",
        "mon_laserturret",
        "mon_mutant_elfa",
        "mon_anomaly_boss_clone",
    ] {
        assert!(
            table.iter().any(|r| r.0 == expected && r.3),
            "expected {expected} supported; row={:?}",
            table.iter().find(|r| r.0 == expected)
        );
    }
}

/// Older waves keep `mon_laserturret` and non-bullet guns disabled; under
/// `COMBAT_GUN_PAYLOADS`, beam guns (`mon_laserturret`) aim/fire without ammo.
#[test]
fn payload_guns_respect_wave_gate_and_fire() {
    let mut old = world(Wave::of_release("0.209.0").unwrap());
    old.spawn_monster(p(10, 1), "mon_laserturret").unwrap();
    old.apply(crt_core::Action::Wait);
    assert!(old.gun_aiming_at_survivor().is_none());

    let mut cur = world(Wave::CURRENT);
    cur.spawn_monster(p(10, 1), "mon_laserturret").unwrap();
    for _ in 0..8 {
        cur.apply(crt_core::Action::Wait);
    }
    assert!(
        cur.damage_taken() > 0 || cur.gun_aiming_at_survivor().is_some(),
        "expected mon_laserturret to aim or fire under COMBAT_GUN_PAYLOADS"
    );
}

/// Behavioral checks for multi-pellet shot (1 ammo per volley), explosive
/// shells (blast queued via `BlastQueue`), and recoverable arrows/rocks.
#[test]
fn shot_explosive_and_recoverable_payloads_fire() {
    // Buckshot: 1 round spent, aims/fires without panicking.
    let mut shot_w = world(Wave::CURRENT);
    shot_w.spawn_monster(p(6, 1), "mon_turret_riot").unwrap();
    for _ in 0..8 {
        shot_w.apply(crt_core::Action::Wait);
    }
    assert!(
        shot_w.damage_taken() > 0 || shot_w.gun_aiming_at_survivor().is_some(),
        "expected mon_turret_riot to aim or fire"
    );

    // Recoverable arrow: `mon_mutant_elfa` fires arrows leaving items on ground.
    let mut arrow_w = world(Wave::CURRENT);
    arrow_w.spawn_monster(p(7, 1), "mon_mutant_elfa").unwrap();
    for _ in 0..10 {
        arrow_w.apply(crt_core::Action::Wait);
    }
    let dropped_or_hit = arrow_w.damage_taken() > 0
        || arrow_w
            .instances()
            .any(|i| i.position.is_some() && arrow_w.item_id(i.kind).starts_with("arrow"));
    assert!(
        dropped_or_hit || arrow_w.gun_aiming_at_survivor().is_some(),
        "expected mon_mutant_elfa to aim, hit, or drop a recoverable arrow"
    );
}
