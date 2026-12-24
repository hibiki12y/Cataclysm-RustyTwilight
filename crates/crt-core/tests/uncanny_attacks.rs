//! Integration tests for teleport, electric storm and flesh/uncanny special
//! attacks through the public `World` API.

use crt_core::{Calendar, Catalog, FieldKind, MapSpec, Point, Survivor, Wave, World};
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
    w.enable_lifecycle(42).unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
        .unwrap();
    w.enable_senses(Calendar::new(0, 12, 14).unwrap()).unwrap();
    w
}

/// What: `DISAPPEAR` removes a vanishing monster silently without leaving a body.
/// Why: hallucination monsters must vanish cleanly when their attack fires.
/// How: spawn `mon_hallu_hatman` and advance turns until it disappears.
#[test]
fn disappear_removes_monster_without_corpse() {
    let mut w = arena(&["......."], Point { x: 1, y: 0 });
    w.spawn_monster(Point { x: 4, y: 0 }, "mon_hallu_hatman")
        .unwrap();
    assert_eq!(w.monsters().len(), 1);
    w.advance_time(400).unwrap();
    assert_eq!(w.monsters().len(), 0);
}

/// What: `SHOCKSTORM` places electricity fields along sight and never crosses walls.
/// Why: electric arcs must obey line of sight and stop at solid terrain.
/// How: test `mon_zombie_electric` once in open air and once behind a wall.
#[test]
fn shockstorm_places_electricity_and_stops_at_wall() {
    let mut open = arena(
        &[
            "............",
            "............",
            "............",
            "............",
            "............",
        ],
        Point { x: 1, y: 2 },
    );
    open.spawn_monster(Point { x: 6, y: 2 }, "mon_zombie_electric")
        .unwrap();
    open.advance_time(400).unwrap();
    let electric = (0..12u16)
        .flat_map(|x| (0..5u16).map(move |y| Point { x, y }))
        .filter(|&p| open.field_at(p, FieldKind::Electricity) > 0)
        .count();
    assert!(electric > 0, "expected electricity fields in open arena");

    let mut walled = arena(
        &[
            "...#........",
            "...#........",
            "...#........",
            "...#........",
            "...#........",
        ],
        Point { x: 1, y: 2 },
    );
    walled
        .spawn_monster(Point { x: 6, y: 2 }, "mon_zombie_electric")
        .unwrap();
    walled.advance_time(400).unwrap();
    let behind_wall = (0..3u16)
        .flat_map(|x| (0..5u16).map(move |y| Point { x, y }))
        .any(|p| walled.field_at(p, FieldKind::Electricity) > 0);
    assert!(!behind_wall, "electricity must not cross solid wall");
}

/// What: `TINDALOS_TELEPORT` blinks closer to the survivor onto an empty tile only.
/// Why: teleporting monsters must never overlap the player or impassable terrain.
/// How: spawn `mon_hound_tindalos` at distance 8 and advance turns.
#[test]
fn tindalos_teleport_lands_on_empty_tile() {
    let player = Point { x: 1, y: 2 };
    let mut w = arena(
        &[
            "............",
            "............",
            "............",
            "............",
            "............",
        ],
        player,
    );
    w.spawn_monster(Point { x: 9, y: 2 }, "mon_hound_tindalos")
        .unwrap();
    w.advance_time(300).unwrap();
    let hound = w
        .monsters()
        .iter()
        .find(|m| m.kind.id() == "mon_hound_tindalos")
        .expect("hound still alive");
    assert_ne!(hound.position, player);
    let dist = hound
        .position
        .x
        .abs_diff(player.x)
        .max(hound.position.y.abs_diff(player.y));
    assert!(dist <= 5, "expected hound to teleport closer, got {dist}");
}

/// What: `DOGTHING` transforms `mon_dog_thing` into `mon_headless_dog_thing` in sight.
/// Why: BN morphs the dog thing with 1/3 probability when visible.
/// How: spawn `mon_dog_thing` and run across a few seconds until it morphs.
#[test]
fn dogthing_transforms_when_seen() {
    let mut w = arena(&["......."], Point { x: 1, y: 0 });
    w.spawn_monster(Point { x: 4, y: 0 }, "mon_dog_thing")
        .unwrap();
    let mut morphed = false;
    for _ in 0..10 {
        w.advance_time(400).unwrap();
        if w.monsters()
            .iter()
            .any(|m| m.kind.id() == "mon_headless_dog_thing")
        {
            morphed = true;
            break;
        }
    }
    assert!(morphed, "expected mon_dog_thing to morph");
}
