//! Integration tests for animal-drawn vehicle harnesses (`V12`).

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

/// Verify that a fresh world without any harnessed animal omits `"harness"`
/// from serialized snapshots and refuses harnessing on wave `0.209.0`.
#[test]
fn harness_empty_state_omitted_and_wave_gated() {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", "....."],
        "fill_ter": "t_dirt"
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 2, y: 1 }).unwrap();
    w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
    w.set_survivor(Survivor::new(d)).unwrap();
    assert!(w.harness_animal(1, 0, 1).is_err());
    let snap = w.snapshot().unwrap();
    let json = serde_json::to_value(&snap).unwrap();
    assert!(!json.to_string().contains("\"harness\""));
}
