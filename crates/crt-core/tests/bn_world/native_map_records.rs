//! Integration checks for `b-map-records` (`B10:marks`, `B12:records`):
//! submap graffiti and wave gating.

use super::{data, Point, Wave, World};
use crt_core::{Calendar, MapSpec, Survivor};
use serde_json::json;

/// Checks: a world with senses enabled exposes the same baseline `scent_at`
/// under `Wave::CURRENT` and `0.209.0` before any external scent is seeded.
/// Why: `B_MAP_RECORDS` must not alter pre-wave scent behavior. How: build a
/// small floor world in both waves and compare `scent_at`.
#[test]
fn baseline_scent_is_clean_across_waves() {
    let cat = data();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": ["........"], "fill_ter": "t_floor"})).unwrap();
    let mut values = Vec::new();
    for wave in [Wave::CURRENT, Wave::of_release("0.209.0").unwrap()] {
        let mut w = World::new(spec.build(cat).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(cat)).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        values.push(w.scent_at(Point { x: 5, y: 0 }));
    }
    assert_eq!(values[0], values[1]);
}
