//! Boss and breather special attacks and death rules (`C10:bosses`, `C03:bosses`).
//! Tests public-API behavior for `JACKSON`, `BREATHE`, `DARKMAN`, snapshot
//! round-tripping of spawned `BirthCause` records, and wave gating.

use crt_core::{Action, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::sync::OnceLock;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"zombie","by_mood":"zombie"},
            {"type":"MONSTER_FACTION","name":"nether","by_mood":"nether"},
            {"type":"MONSTER","id":"mon_zombie","name":"zombie","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":80,"speed":70,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":1,"melee_dice_sides":1,"volume":"62500 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"mon_zombie_dancer","name":"dancer","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":80,"speed":70,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"special_attacks":[["DANCE",2]]},
            {"type":"MONSTER","id":"mon_zombie_hulk","name":"hulk","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":400,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"200000 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"mon_zombie_jackson","name":"jackson","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":100,"speed":90,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["JACKSON"],
             "special_attacks":[["JACKSON",1],["DANCE",10]]},
            {"type":"MONSTER","id":"mon_breather_hub","name":"hub","default_faction":"nether",
             "species":["NETHER"],"hp":100,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES","IMMOBILE"],"death_function":["KILL_BREATHERS"],
             "special_attacks":[["BREATHE",1]]},
            {"type":"MONSTER","id":"mon_breather","name":"breather","default_faction":"nether",
             "species":["NETHER"],"hp":100,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES","IMMOBILE"],"death_function":["KILL_BREATHERS"],
             "special_attacks":[["BREATHE",5]]},
            {"type":"MONSTER","id":"mon_darkman","name":"darkman","default_faction":"nether",
             "species":["NETHER"],"hp":200,"speed":120,"aggression":100,"morale":100,
             "vision_day":40,"vision_night":40,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["DARKMAN"],
             "special_attacks":[["DARKMAN",1]]},
            {"type":"MONSTER","id":"mon_shadow","name":"shadow","default_faction":"nether",
             "species":["NETHER"],"hp":60,"speed":100,"aggression":100,"morale":100,
             "vision_day":20,"vision_night":20,"melee_dice":0,"volume":"62500 ml","flags":["SEES"]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    })
}

fn world(wave: Option<Wave>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor",
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), at(0, 0)).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.set_survivor(Survivor::new(data())).unwrap();
    w.seed_combat(7);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.enable_monster_tactics().unwrap();
    w
}

/// Checks that `JACKSON` converts nearby zombies into `mon_zombie_dancer`
/// and that the transformation round-trips through a snapshot.
#[test]
fn jackson_converts_zombies_to_dancers() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(at(5, 5), "mon_zombie_jackson").unwrap();
    w.spawn_monster(at(6, 5), "mon_zombie").unwrap();
    w.apply(Action::Wait);
    assert!(w
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_zombie_dancer"));
    assert!(!w.monsters().iter().any(|m| m.kind.id() == "mon_zombie"));

    let saved = w.snapshot().unwrap();
    let mut restored = world(Some(Wave::CURRENT));
    restored
        .spawn_monster(at(5, 5), "mon_zombie_jackson")
        .unwrap();
    restored.spawn_monster(at(6, 5), "mon_zombie").unwrap();
    restored
        .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
        .unwrap();
    assert!(restored
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_zombie_dancer"));
    assert!(!restored
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_zombie"));
}

/// Checks that `BREATHE` spawns a `mon_breather` with a valid birth record
/// that survives a snapshot round-trip.
#[test]
fn breathe_spawns_and_roundtrips_snapshot() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(at(5, 5), "mon_breather_hub").unwrap();
    w.apply(Action::Wait);
    assert!(w.monsters().iter().any(|m| m.kind.id() == "mon_breather"));
    let saved = w.snapshot().unwrap();
    let mut restored = world(Some(Wave::CURRENT));
    restored
        .spawn_monster(at(5, 5), "mon_breather_hub")
        .unwrap();
    restored
        .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
        .unwrap();
    assert!(restored
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_breather"));
}

/// Checks that `DARKMAN` spawns a `mon_shadow` when it sees the survivor and
/// round-trips cleanly through a snapshot.
#[test]
fn darkman_spawns_shadow_and_roundtrips_snapshot() {
    let mut w = world(Some(Wave::CURRENT));
    w.spawn_monster(at(5, 0), "mon_darkman").unwrap();
    w.apply(Action::Wait);
    assert!(w.monsters().iter().any(|m| m.kind.id() == "mon_shadow"));
    let saved = w.snapshot().unwrap();
    let mut restored = world(Some(Wave::CURRENT));
    restored.spawn_monster(at(5, 0), "mon_darkman").unwrap();
    restored
        .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
        .unwrap();
    assert!(restored
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_shadow"));
}

/// Checks that `JACKSON` does not fire on waves before `gates::COMBAT_BOSS_POWERS`.
#[test]
fn boss_powers_are_gated_on_wave() {
    let earlier = Wave::of_release("0.209.0").unwrap();
    let mut w = world(Some(earlier));
    w.spawn_monster(at(5, 5), "mon_zombie_jackson").unwrap();
    w.spawn_monster(at(6, 5), "mon_zombie").unwrap();
    for _ in 0..3 {
        w.apply(Action::Wait);
    }
    assert!(w.monsters().iter().any(|m| m.kind.id() == "mon_zombie"));
    assert!(!w
        .monsters()
        .iter()
        .any(|m| m.kind.id() == "mon_zombie_dancer"));
}
