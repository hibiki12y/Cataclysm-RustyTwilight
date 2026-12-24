//! Integration tests for hand-grabbing and mech-pushing vehicles (`V08:grab`, `V13`).

use crt_core::{Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

/// Verify that wave `0.209.0` refuses vehicle grabbing and omits `"grab"` from
/// serialized snapshots.
#[test]
fn shove_respects_wave_gate_and_omits_empty_state() {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "....."],
        "fill_ter": "t_dirt"
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 1 }).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    assert!(w.grab_vehicle(1, 0).is_err());
    let snap = w.snapshot().unwrap();
    let json = serde_json::to_value(&snap).unwrap();
    assert!(!json.to_string().contains("\"grab\""));
}
