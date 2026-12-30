//! Integration tests for glowing monsters, burning-monster light, and
//! `NIGHT_INVISIBILITY` / `CAMOUFLAGE` monster hiding behind
//! `gates::COMBAT_STEALTH_AND_GLOW`.
use crt_core::{Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

const HOME: Point = Point { x: 14, y: 14 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn world_at(wave: Wave, hour: u8) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(29); 29],
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
    let cal = Calendar::new(0, hour, 14).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_senses(cal).unwrap();
    w
}

/// What: a monster with `luminance` lights its own square and surroundings at
/// night, and the same monster leaves the darkness unchanged before
/// `COMBAT_STEALTH_AND_GLOW`.
/// Why: verifies species glow wiring into `World::sight()` and wave gating.
/// How: spawn `mon_spawn_raptor_electric` (luminance 8) 3 squares east at
/// midnight and compare `light_at` across `Wave::CURRENT` and `0.209.0`.
#[test]
fn luminance_monster_lights_surroundings_only_when_enabled() {
    let at = Point { x: 17, y: 14 };
    let beside = Point { x: 18, y: 14 };

    let mut w = world_at(Wave::CURRENT, 0);
    w.spawn_monster(at, "mon_spawn_raptor_electric").unwrap();
    assert_eq!(w.light_at(at), 8);
    // BN `light_calc`: 8 / e^0.038.
    assert_eq!(w.light_at(beside), 7);

    let mut old = world_at(Wave::of_release("0.209.0").unwrap(), 0);
    old.spawn_monster(at, "mon_spawn_raptor_electric").unwrap();
    assert_eq!(old.light_at(at), 1);
    assert_eq!(old.light_at(beside), 1);
}

/// What: `NIGHT_INVISIBILITY` hides a monster in dim light beyond distance 1,
/// reveals it when adjacent or in bright daylight, and `CAMOUFLAGE` hides a
/// monster beyond `spotting_range` while revealing it inside.
/// Why: verifies BN `Creature::sees` stealth rules and wave gating.
/// How: spawn `mon_spawn_raptor_shady` and `mon_cat_tabby` with real BN data.
#[test]
fn stealth_monsters_hide_beyond_their_conditions() {
    // NIGHT_INVISIBILITY: visible at noon, hidden in dim light at range 2,
    // visible when adjacent at night.
    let mut day = world_at(Wave::CURRENT, 12);
    let far = Point { x: 16, y: 14 };
    day.spawn_monster(far, "mon_spawn_raptor_shady").unwrap();
    assert!(day.can_see_monster(&day.monsters()[0]));

    let mut night = world_at(Wave::CURRENT, 0);
    night.spawn_monster(far, "mon_spawn_raptor_shady").unwrap();
    let near = Point { x: 15, y: 14 };
    night.spawn_monster(near, "mon_spawn_raptor_shady").unwrap();
    // Square is within the 2-tile baseline sight radius, but light < 10 hides it.
    assert!(night.can_see(far));
    assert!(!night.can_see_monster(&night.monsters()[0]));
    assert!(!night.gaze().sees_creature(&night.monsters()[0]));
    assert!(night.can_see_monster(&night.monsters()[1]));
    assert!(night.gaze().sees_creature(&night.monsters()[1]));

    // CAMOUFLAGE: hidden at distance 9 (> PER 8), visible at distance 8.
    let mut cam = world_at(Wave::CURRENT, 12);
    let beyond = Point { x: 23, y: 14 };
    let edge = Point { x: 22, y: 14 };
    cam.spawn_monster(beyond, "mon_cat_tabby").unwrap();
    cam.spawn_monster(edge, "mon_cat_tabby").unwrap();
    assert!(cam.can_see(beyond));
    assert!(!cam.can_see_monster(&cam.monsters()[0]));
    assert!(cam.can_see_monster(&cam.monsters()[1]));

    // Older wave keeps stealth monsters visible on every visible square.
    let mut old = world_at(Wave::of_release("0.209.0").unwrap(), 12);
    old.spawn_monster(beyond, "mon_cat_tabby").unwrap();
    assert!(old.can_see_monster(&old.monsters()[0]));
    let mut old_night = world_at(Wave::of_release("0.209.0").unwrap(), 0);
    old_night
        .spawn_monster(far, "mon_spawn_raptor_shady")
        .unwrap();
    assert!(old_night.can_see_monster(&old_night.monsters()[0]));
}
