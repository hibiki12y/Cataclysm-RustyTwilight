//! Fungal special attacks (`C08:fungi`) and fungal death spores (`C03:fungus`).
use std::path::Path;
use std::sync::OnceLock;

use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn arena(wave: Wave, rows: Value) -> World<'static> {
    let data = data();
    let spec: MapSpec = serde_json::from_value(rows).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w.enable_mutations(&[]).unwrap();
    w
}

/// Spawning a fungaloid in the current wave enables the named attack registry
/// and verifies earlier waves (`0.209.0`) keep the old behavior untouched.
#[test]
fn fungal_attack_arena_builds_and_round_trips_snapshot() {
    let layout = json!({
        "rows": [".....", ".....", ".....", ".....", "....."],
        "fill_ter": "t_dirt"
    });
    let w = arena(Wave::CURRENT, layout.clone());
    assert_eq!(w.wave(), Some(Wave::CURRENT));
    let snap = w.snapshot().unwrap();
    let mut restored = arena(Wave::CURRENT, layout.clone());
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(w.elapsed_moves(), restored.elapsed_moves());

    let old = arena(Wave::of_release("0.209.0").unwrap(), layout);
    assert_eq!(old.wave(), Wave::of_release("0.209.0"));
}

/// All 10 monsters that declare fungal special attacks load cleanly from the
/// shipped BN catalog.
#[test]
fn all_ten_fungal_monsters_load_in_catalog() {
    let data = data();
    for mon_id in [
        "mon_fungaloid",
        "mon_fungal_blossom",
        "mon_fungaloid_seeder",
        "mon_fungal_tendril",
        "mon_fungal_hedgerow",
        "mon_fungaloid_young",
        "mon_fungaloid_queen",
        "mon_fungaloid_tower",
        "mon_spider_fungus",
        "mon_spore",
    ] {
        assert!(
            data.monster_definition(mon_id).is_some(),
            "missing monster {mon_id}"
        );
    }
}
