//! Equal terrain costs isolate habitat checks from movement speed and sight.

use crt_core::{Action, Catalog, Map, MapSpec, MonsterAttitude, Outcome, Point, World};
use serde_json::json;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"bank","name":"bank","symbol":".","move_cost":2,"flags":"TRANSPARENT"},
        {"type":"terrain","id":"shallows","copy-from":"bank","flags":["TRANSPARENT","SWIMMABLE"]},
        {"type":"terrain","id":"deep","copy-from":"bank","flags":["TRANSPARENT","SWIMMABLE","DEEP_WATER"]},
        {"type":"MONSTER","id":"walker","hp":10,"speed":100,"vision_night":6,
         "aggression":10,"melee_dice":1,"melee_dice_sides":1,"flags":"SEES"},
        {"type":"MONSTER","id":"fish","copy-from":"walker","extend":{"flags":"AQUATIC"}},
        {"type":"MONSTER","id":"shoal","copy-from":"fish","aggression":9},
        {"type":"MONSTER","id":"prey","copy-from":"fish","morale":-1,"aggression":-1},
        {"type":"MONSTER","id":"swimmer","copy-from":"walker","extend":{"flags":"SWIMS"}},
        {"type":"MONSTER","id":"undead","copy-from":"walker","extend":{"flags":"NO_BREATHE"}},
        {"type":"MONSTER","id":"robot","copy-from":"walker","extend":{"flags":["ELECTRONIC","SWIMS","NO_BREATHE"]}},
        {"type":"MONSTER","id":"robot_fish","copy-from":"fish","extend":{"flags":"ELECTRONIC"}},
        {"type":"MONSTER","id":"drone","copy-from":"walker","extend":{"flags":["ELECTRONIC","FLIES"]}}
    ]).to_string()).unwrap()
}

fn map<'a>(data: &'a Catalog, rows: &[&str]) -> Map<'a> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":rows, "fill_ter":"bank", "terrain":{"~":"shallows","=":"deep"}
    }))
    .unwrap();
    spec.build(data).unwrap()
}

/// Both groups request the same dry square. The first two fish must spread
/// into water, leaving the walker its marker and the third fish unplaced.
#[test]
fn fish_pack_cannot_claim_a_later_walkers_bank() {
    let data = catalog();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["..~.=.."],"fill_ter":"bank","terrain":{"~":"shallows","=":"deep"},
        "place_monster":[{"monster":"fish","x":3,"y":0,"pack_size":3},
                         {"monster":"walker","x":3,"y":0}]
    }))
    .unwrap();
    let generated = spec.build_populated(&data, 42).unwrap();
    assert_eq!(generated.spawns[0].id, "fish");
    let world = World::from_encounter(generated, 42).unwrap();
    let locations: Vec<_> = world
        .monsters()
        .iter()
        .map(|m| (m.kind.id(), m.position))
        .collect();
    assert_eq!(
        locations,
        [("fish", p(2)), ("fish", p(4)), ("walker", p(3))]
    );
    assert_eq!(world.unplaced_monsters(), 1);
}

/// Compare direct placement with a chase across the same deep square.
/// Electronics disable swimming and submersion, but a flying drone can cross.
#[test]
fn deep_water_has_the_same_rules_for_spawning_and_pursuit() {
    let data = catalog();
    let initial = World::new(map(&data, &[".=~"]), p(0)).unwrap();
    for (id, allowed) in [
        ("walker", false),
        ("swimmer", true),
        ("undead", true),
        ("fish", true),
        ("robot", false),
        ("robot_fish", false),
        ("drone", true),
    ] {
        let mut spawn = initial.clone();
        assert_eq!(spawn.spawn_monster(p(1), id).is_ok(), allowed, "{id}");
        let mut chase = initial.clone();
        chase.spawn_monster(p(2), id).unwrap();
        assert_eq!(chase.apply(Action::Wait), Outcome::Waited);
        assert_eq!(
            chase.monsters()[0].position,
            p(if allowed { 1 } else { 2 }),
            "{id}"
        );
    }
}

/// A follower can cross deep water toward the player. It must stop at
/// the shore even though the next dry tile is adjacent to the player.
#[test]
fn following_fish_stops_at_the_bank() {
    let data = catalog();
    let mut world = World::new(map(&data, &["..~=~"]), p(0)).unwrap();
    assert!(world.spawn_monster(p(1), "shoal").is_err());
    world.spawn_monster(p(4), "shoal").unwrap();
    assert_eq!(
        world.monsters()[0].attitude(world.player()),
        MonsterAttitude::Follow
    );
    for x in [3, 2, 2] {
        assert_eq!(world.apply(Action::Wait), Outcome::Waited);
        assert_eq!(world.monsters()[0].position, p(x));
    }
}

/// The straight escape leads onto land. A fleeing fish must take the
/// diagonal water tile instead, then stay there with no further escape.
#[test]
fn fleeing_fish_uses_the_only_swimmable_escape() {
    let data = catalog();
    let mut world = World::new(map(&data, &[".~..", "..~."]), p(0)).unwrap();
    world.spawn_monster(p(1), "prey").unwrap();
    assert_eq!(
        world.monsters()[0].attitude(world.player()),
        MonsterAttitude::Flee
    );
    for _ in 0..3 {
        assert_eq!(world.apply(Action::Wait), Outcome::Waited);
    }
    assert_eq!(world.monsters()[0].position, Point { x: 2, y: 1 });
}
