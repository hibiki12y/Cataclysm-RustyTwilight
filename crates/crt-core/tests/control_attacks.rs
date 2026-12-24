//! Integration tests for control attacks (`STARE`, `PULL_METAL_WEAPON`)
//! through the public `World` API.

use crt_core::{Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn arena(rows: &[&str], player: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_grass",
        "terrain": { "#": "t_wall" }
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.seed_combat(42);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_disease_progression().unwrap();
    w.enable_parasites().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_fungal_monsters().unwrap();
    w.enable_fungal_infections().unwrap();
    w.seed_effect_symptoms(42).unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w
}

fn effect_left(w: &World<'_>, id: &str) -> Option<(u64, u16)> {
    w.native_modifiers()
        .find(|m| m.id == id)
        .map(|m| (m.remaining_moves, m.intensity))
}

/// What: `STARE` applies 80 minutes of `attention` when `mon_flaming_eye` sees the survivor.
/// Why: staring enemies trigger nether attention (`DIMENSIONAL_ANCHOR` block is in unit tests).
/// How: spawn `mon_flaming_eye` in daylight and advance past its 200-move attack cost.
#[test]
fn stare_applies_attention_in_sight() {
    let mut w = arena(&["......."], Point { x: 1, y: 0 });
    w.spawn_monster(Point { x: 4, y: 0 }, "mon_flaming_eye")
        .unwrap();
    w.advance_time(600).unwrap();
    let (left, _) = effect_left(&w, "attention").expect("attention applied");
    assert!(left > 70 * 60 * 100 && left <= 80 * 60 * 100, "{left}");
}

/// What: `STARE` does not fire when line of sight is blocked by a wall.
/// Why: monster attacks that require sight must fail cleanly behind cover.
/// How: place a wall between `mon_flaming_eye` and the survivor.
#[test]
fn stare_fails_behind_wall() {
    let mut w = arena(&["...#..."], Point { x: 1, y: 0 });
    w.spawn_monster(Point { x: 5, y: 0 }, "mon_flaming_eye")
        .unwrap();
    w.advance_time(600).unwrap();
    assert!(effect_left(&w, "attention").is_none());
}

/// What: `PULL_METAL_WEAPON` yanks a steel weapon preserving its id on the ground.
/// Why: disarmed items must not be duplicated, destroyed or stripped of contents.
/// How: wield a steel `knife_combat`, stand in front of `mon_zombie_technician`, advance turns.
#[test]
fn pull_metal_weapon_drops_weapon_with_same_id() {
    let mut w = arena(&["............"], Point { x: 1, y: 0 });
    let knife = data().item_kind("knife_combat").unwrap();
    let weapon = w.give_starting_item(knife).unwrap();
    let _ = w.apply(Action::ToggleInstance(weapon));
    assert_eq!(w.weapon_instance(), Some(weapon));
    w.spawn_monster(Point { x: 5, y: 0 }, "mon_zombie_technician")
        .unwrap();
    for _ in 0..20 {
        w.advance_time(200).unwrap();
        if w.weapon_instance().is_none() {
            break;
        }
    }
    assert!(w.weapon_instance().is_none());
    let on_ground = w.instance(weapon).expect("disarmed weapon still exists");
    assert!(on_ground.position.is_some());
}
