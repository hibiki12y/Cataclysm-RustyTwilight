//! Integration checks for shipped plant/triffid definitions and snapshot
//! round-tripping of vine hubs, vines, and triffid hearts.

use crt_core::{Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn bare(at: Point, spawns: &[(&str, Point)]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec!["............"; 12],
        "fill_ter": "t_dirt",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), at).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    for &(id, p) in spawns {
        w.spawn_monster(p, id).unwrap();
    }
    w
}

/// Verify shipped plant and triffid species spawn and round-trip cleanly
/// through snapshots with `COMBAT_PLANT_ATTACKS` enabled.
#[test]
fn plant_and_triffid_species_round_trip_snapshots() {
    let at = Point { x: 0, y: 0 };
    let spawns = [
        ("mon_creeper_hub", Point { x: 2, y: 2 }),
        ("mon_creeper_vine", Point { x: 3, y: 2 }),
        ("mon_triffid_young", Point { x: 4, y: 2 }),
        ("mon_triffid_heart", Point { x: 5, y: 2 }),
    ];
    let mut w = bare(at, &spawns);
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let mut into = bare(at, &spawns);
    into.enable_wave(Wave::CURRENT).unwrap();
    into.enable_injuries().unwrap();
    into.enable_combat().unwrap();
    into.enable_lifecycle(42).unwrap();
    into.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
        Ok(bare(at, &spawns))
    })
    .unwrap();
    assert_eq!(into.zombies().len(), 4);
}
