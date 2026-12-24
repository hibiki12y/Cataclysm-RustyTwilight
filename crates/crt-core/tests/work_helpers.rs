//! Integration tests for `items-work-helpers` (`I13:helpers`):
//! BN `max_assistants` parsing and `ACT_*` helper speed gating across waves.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Pace, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap().0
    })
}

fn world(wave: Wave) -> World<'static> {
    let d = data();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "......", "......"],
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    let profile = CharacterProfile::valley(Survivor::new(d), 0);
    w.set_survivor(profile.survivor(d)).unwrap();
    w.enable_training(&profile).unwrap();
    w.enable_community(d.community_catalog().unwrap()).unwrap();
    w
}

/// Why: `player_activities.json` defines `max_assistants` on `complex_moves`
/// activities. Verify shipped data loads them cleanly and `activity_pace`
/// runs identically in both current and pre-wave (`0.209.0`) worlds when solo.
#[test]
fn solo_activity_pace_matches_across_waves() {
    let now = world(Wave::CURRENT);
    let old = world(Wave::of_release("0.209.0").unwrap());
    for act in ["ACT_CHOP_TREE", "ACT_CLEAR_RUBBLE", "ACT_READ"] {
        let a = match now.activity_pace(act, Worker::Survivor) {
            Pace::Fixed(n) | Pace::Worker(n) => n,
        };
        let b = match old.activity_pace(act, Worker::Survivor) {
            Pace::Fixed(n) | Pace::Worker(n) => n,
        };
        assert_eq!(a, b, "{act} solo pace must not change");
    }
}
