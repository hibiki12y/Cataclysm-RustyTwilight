//! Tests for `pet-habits` (`A08`): offering pet food to residents.

use crt_core::{Catalog, Direction, MapSpec, Point, ResidentFeedingOutcome, Wave, World};
use serde_json::json;

/// Checks: `ResidentFeedingOutcome` is re-exported at the crate root and
/// `offer_resident_pet_food` rejects games before `0.210.0`.
/// Why: verifies wave gating and public API visibility for `A08`.
#[test]
fn resident_feeding_respects_wave_gate() {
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
    let err = world.offer_resident_pet_food(Direction::East, 1, true);
    assert!(err.is_err());
    let _ = ResidentFeedingOutcome::Declined;
}
