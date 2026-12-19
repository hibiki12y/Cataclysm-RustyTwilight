//! Spawn playable actors and items through the same encounter path as the client.

use std::path::Path;
use std::sync::OnceLock;

use crt_core::{
    Action::{Pickup, Step, Wait},
    Catalog,
    Direction::{East, West},
    GeneratedMap, Map, MapSpec,
    MonsterAttitude::{Attack, Flee, Follow, Friend, Ignore},
    Outcome, Point, Spawn, SpawnKind, Survivor, World, ZombieKind, PLAYER_MAX_HP,
};
use serde_json::json;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
        {"type":"GENERIC","id":"seed"},
        {"type":"GENERIC","id":"stone"},
        {"type":"item_group","id":"pair","subtype":"collection","entries":[{"item":"seed","count":2}]},
        {"type":"item_group","id":"draw","subtype":"collection","entries":[{"item":"seed","count":[1,100]}]},
        {"type":"MONSTER","abstract":"actor","hp":100,"speed":100,"melee_dice":2,
            "melee_dice_sides":1,"aggression":10,"vision_night":6,"flags":"SEES"},
        {"type":"MONSTER","id":"attacker","copy-from":"actor"},
        {"type":"MONSTER","id":"quiet","copy-from":"actor","aggression":0},
        {"type":"MONSTER","id":"follower","copy-from":"actor","aggression":9},
        {"type":"MONSTER","id":"prey","copy-from":"actor","aggression":-1,"morale":-1},
        {"type":"MONSTER","id":"blind","copy-from":"actor","flags":[]},
        {"type":"MONSTER","id":"no_night_vision","copy-from":"actor","vision_night":0},
        {"type":"MONSTER","id":"statue","copy-from":"actor","extend":{"flags":"IMMOBILE"}},
        {"type":"MONSTER","id":"mech","copy-from":"actor","extend":{"flags":"RIDEABLE_MECH"}},
        {"type":"MONSTER","id":"plant","copy-from":"actor","extend":{"flags":"STATIONARY"}},
        {"type":"MONSTER","id":"still","copy-from":"actor","speed":0},
        {"type":"MONSTER","id":"zero_dice","copy-from":"actor","melee_dice":0,"melee_dice_sides":0},
        {"type":"MONSTER","id":"zero_cost","copy-from":"actor","attack_cost":0},
        {"type":"MONSTER","id":"supplies","copy-from":"still","hp":5,"death_drops":"pair"},
        {"type":"MONSTER","id":"random","copy-from":"still","death_drops":"draw"},
        {"type":"MONSTER","id":"preview"}
    ]).to_string()).unwrap())
}

fn map(row: &str) -> Map<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[row],"fill_ter":"floor","terrain":{"#":"wall"}
    }))
    .unwrap();
    spec.build(data()).unwrap()
}

fn world(row: &str) -> World<'static> {
    World::new(map(row), p(0)).unwrap()
}

/// Check the original BN animals and prisoner on the same floor. Neutral
/// animals neither chase nor attack. The rabbit can escape a nearby survivor.
#[test]
fn bn_monsters_react_to_an_unmodified_survivor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let catalog = Catalog::load(&root).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":["....."],"fill_ter":"t_floor"})).unwrap();
    let mut initial = World::new(spec.build(&catalog).unwrap(), p(0)).unwrap();
    initial.set_survivor(Survivor::new(&catalog)).unwrap();
    for (id, attitude, start) in [
        ("mon_zombie_prisoner", Attack, 2),
        ("mon_dog_pup", Ignore, 2),
        ("mon_rabbit", Flee, 1),
        ("mon_dragonfly_mega", Attack, 1),
    ] {
        let mut w = initial.clone();
        w.spawn_monster(p(start), id).unwrap();
        assert_eq!(w.monsters()[0].kind.id(), id);
        assert_eq!(w.monsters()[0].attitude(w.player()), attitude);
        assert_eq!(w.monsters()[0].definition.unwrap().attitude(), attitude);
        for _ in 0..3 {
            assert_eq!(w.apply(Wait), Outcome::Waited);
        }
        let actor = &w.monsters()[0];
        match id {
            "mon_zombie_prisoner" => {
                assert_eq!(actor.position, p(1));
                assert!((3..=12).contains(&w.damage_taken()));
            }
            "mon_dog_pup" => assert_eq!(actor.position, p(start)),
            "mon_rabbit" => assert!(actor.position.x > start),
            _ => {
                let def = actor.definition.unwrap();
                assert_eq!((def.melee_dice, def.melee_dice_sides), (3, 0));
                assert_eq!(w.last_hit_part(), None);
            }
        }
        if id != "mon_zombie_prisoner" {
            assert_eq!(w.hp(), PLAYER_MAX_HP, "{id}");
        }
    }
}

/// Distinguish approaching a target from hurting it. Each attacker can
/// inflict exactly two damage once it has spent one turn reaching the player.
#[test]
fn pursuing_following_and_ignoring_use_separate_turn_rules() {
    for (id, attitude, after, damage) in [
        ("attacker", Attack, 1, 2),
        ("follower", Follow, 1, 0),
        ("quiet", Ignore, 2, 0),
        ("prey", Flee, 4, 0),
        ("zero_dice", Attack, 1, 0),
    ] {
        let mut w = world(".....");
        w.spawn_enemy(p(2), ZombieKind::Dynamic(id)).unwrap();
        assert_eq!(w.monsters()[0].attitude(w.player()), attitude);
        w.apply(Wait);
        assert_eq!(w.damage_taken(), 0);
        w.apply(Wait);
        assert_eq!(w.monsters()[0].position, p(after), "{id}");
        assert_eq!(w.damage_taken(), damage, "{id}");
        assert_eq!(w.last_hit_part().is_some(), damage > 0);
    }
}

/// A stationary attacker can fight within reach. Immobile monsters and
/// unattended mechs lose their turn. Blind actors detect only an adjacent target.
#[test]
fn stationary_immobile_and_blind_monsters_cannot_chase() {
    for (id, damage) in [
        ("plant", 2),
        ("statue", 0),
        ("mech", 0),
        ("still", 0),
        ("blind", 2),
        ("no_night_vision", 2),
    ] {
        let mut w = world("...");
        w.spawn_monster(p(2), id).unwrap();
        for _ in 0..4 {
            w.apply(Wait);
        }
        assert_eq!(w.monsters()[0].position, p(2), "{id}");
        assert_eq!(w.hp(), PLAYER_MAX_HP, "{id}");
        assert_eq!(w.apply(Step(East)), Outcome::Moved);
        assert_eq!(w.damage_taken(), damage, "{id}");
    }
}

/// At exactly 60% HP an indifferent animal flees. A nearby creature or
/// wall blocks the only escape square, so neither can be crossed or attacked.
#[test]
fn wounded_monsters_only_flee_into_unoccupied_passable_squares() {
    for (row, occupied, after) in [("...", false, 2), ("..#", false, 1), ("...", true, 1)] {
        let mut w = world(row);
        w.spawn_monster(p(1), "quiet").unwrap();
        if occupied {
            w.spawn_monster(p(2), "quiet").unwrap();
        }
        assert_eq!(w.monsters()[0].attitude(w.player()), Ignore);
        assert_eq!(w.apply(Step(East)), Outcome::Hit);
        let actor = &w.monsters()[0];
        assert_eq!(actor.hp, 60);
        assert_eq!(actor.attitude(w.player()), Flee);
        assert_eq!(actor.position, p(after));
        assert_eq!(w.hp(), PLAYER_MAX_HP);
        if occupied {
            assert_eq!((w.monsters()[1].position, w.monsters()[1].hp), (p(2), 100));
        }
    }
}

/// An explicit relation to the player takes precedence over the player's
/// base faction. Descendants inherit that rule unless they replace it.
#[test]
fn source_and_target_faction_inheritance_precede_mood() {
    let catalog = Catalog::from_json(
        &json!([
            {"type":"MONSTER_FACTION","name":"player","base_faction":"human"},
            {"type":"MONSTER_FACTION","name":"base","friendly":"player"},
            {"type":"MONSTER_FACTION","name":"child","base_faction":"base","hate":"human"},
            {"type":"MONSTER_FACTION","name":"enemy","base_faction":"child","hate":"player"},
            {"type":"MONSTER_FACTION","name":"neutral","neutral":"human"},
            {"type":"MONSTER","id":"a","hp":10,"morale":-3,"default_faction":"child"},
            {"type":"MONSTER","id":"b","copy-from":"a","default_faction":"enemy"},
            {"type":"MONSTER","id":"c","copy-from":"a","default_faction":"neutral"},
            {"type":"MONSTER","id":"d","copy-from":"c","aggression":10,"morale":10}
        ])
        .to_string(),
    )
    .unwrap();
    for (id, expected) in [("a", Friend), ("b", Attack), ("c", Ignore), ("d", Attack)] {
        assert_eq!(
            catalog.monster_definition(id).unwrap().attitude(),
            expected,
            "{id}"
        );
    }
    let error = Catalog::from_json(
        &json!([
            {"type":"MONSTER_FACTION","name":"a","base_faction":"b"},
            {"type":"MONSTER_FACTION","name":"b","base_faction":"a"},
            {"type":"MONSTER","id":"loop","hp":1,"default_faction":"a"}
        ])
        .to_string(),
    )
    .unwrap_err();
    assert!(format!("{error:#}").contains("MONSTER_FACTION"));
}

/// Reserve the next group's anchor before spreading a pack. Spawned items
/// stay on their marked square and subsequent kills give every drop a fresh id.
#[test]
fn packed_encounter_preserves_anchors_ground_items_and_drop_ids() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":["......."],"fill_ter":"floor",
        "place_item":[{"item":"stone","x":1,"y":0,"amount":2}],
        "place_monster":[{"monster":"supplies","x":3,"y":0,"pack_size":2},
                         {"monster":"still","x":2,"y":0}]
    }))
    .unwrap();
    let start = || World::from_encounter(spec.build_populated(data(), 42).unwrap(), 42).unwrap();
    let mut w = start();
    assert_eq!(w.monsters(), start().monsters());
    assert_eq!(w.player(), p(5));
    let locations = w
        .monsters()
        .iter()
        .map(|m| (m.kind.id(), m.position))
        .collect::<Vec<_>>();
    assert_eq!(
        locations,
        [("supplies", p(3)), ("supplies", p(4)), ("still", p(2))]
    );
    let stone = data().item_kind("stone").unwrap();
    let seed = data().item_kind("seed").unwrap();
    assert_eq!(w.items_at(p(1)), [(stone, 2)]);
    assert_eq!(w.instances().count(), 2);
    assert_eq!(w.apply(Step(West)), Outcome::Killed);
    assert_eq!(w.last_target(), Some(ZombieKind::Dynamic("supplies")));
    assert_eq!(w.items_at(p(4)), [(seed, 2)]);
    assert_eq!(w.apply(Pickup(4)), Outcome::PickedUp(seed));
    assert_eq!(w.instance(3).unwrap().position, Some(p(4)));
    assert_eq!(w.instance(4).unwrap().position, None);
    assert_eq!(w.apply(Step(West)), Outcome::Moved);
    assert_eq!(w.apply(Step(West)), Outcome::Killed);
    assert_eq!(w.kills(), 2);
    assert_eq!(w.monsters()[0].kind.id(), "still");
    assert_eq!(w.items_at(p(1)), [(stone, 2)]);
    assert_eq!(w.count(seed), 2);
    assert_eq!(w.items_at(p(3)), [(seed, 2)]);
    for (id, expected) in [
        (1, Some(p(1))),
        (2, Some(p(1))),
        (3, None),
        (4, None),
        (5, Some(p(3))),
        (6, Some(p(3))),
    ] {
        assert_eq!(w.instance(id).unwrap().position, expected);
    }
}

/// Bad ids, unsafe costs and occupied positions must leave the world and
/// its deterministic death-drop sequence identical to an untouched control.
#[test]
fn failed_dynamic_spawns_do_not_shift_loot_or_turns() {
    let mut control = world("....#.");
    control.seed_combat(42);
    control.spawn_monster(p(1), "random").unwrap();
    let mut checked = control.clone();
    for (x, id) in [
        (0, "random"),
        (1, "random"),
        (4, "random"),
        (6, "random"),
        (2, "missing"),
        (2, "preview"),
        (2, "zero_cost"),
    ] {
        assert!(checked.spawn_monster(p(x), id).is_err(), "{id} at {x}");
        assert_eq!(checked.monsters(), control.monsters());
        assert_eq!(checked.elapsed_moves(), 0);
    }
    for w in [&mut checked, &mut control] {
        w.spawn_monster(p(2), "random").unwrap();
        w.spawn_monster(p(3), "random").unwrap();
    }
    assert_eq!(checked.monsters(), control.monsters());
    assert_ne!(
        checked.monsters()[1].death_loot(),
        checked.monsters()[2].death_loot()
    );
}

/// Only four squares are within three steps of the edge marker. Leave the
/// fifth monster unplaced and start the survivor outside the occupied area.
#[test]
fn crowded_pack_reports_members_outside_the_spawn_radius() {
    let generated = GeneratedMap {
        map: map("......."),
        spawns: vec![Spawn {
            firearm: None,
            kind: SpawnKind::Monster,
            id: "still".into(),
            position: p(0),
            count: 5,
        }],
    };
    let world = World::from_encounter(generated, 42).unwrap();
    let occupied: Vec<_> = world.monsters().iter().map(|m| m.position).collect();
    assert_eq!(occupied, [p(0), p(1), p(2), p(3)]);
    assert_eq!(world.unplaced_monsters(), 1);
    assert_eq!(world.player(), p(4));
}

/// A public GeneratedMap may contain malformed placements. Refuse impossible
/// starts, zero counts and markers outside the map.
#[test]
fn impossible_encounters_fail_before_the_player_can_take_a_turn() {
    let marker = |id: &str, x, count| Spawn {
        firearm: None,
        kind: SpawnKind::Monster,
        id: id.into(),
        position: p(x),
        count,
    };
    for (row, spawns) in [
        ("...", vec![]),
        (".", vec![marker("still", 0, 1)]),
        ("..", vec![marker("still", 1, 3)]),
        (".....", vec![marker("preview", 1, 1)]),
        // The first pack fills all four nearby squares. The second id
        // must still be checked even though no actor would be placed.
        (
            ".....",
            vec![marker("still", 0, 4), marker("preview", 0, 1)],
        ),
        (
            ".....",
            vec![marker("still", 0, 4), marker("zero_cost", 0, 1)],
        ),
        (".....", vec![marker("quiet", 1, 1), marker("still", 2, 0)]),
        (".....", vec![marker("quiet", 1, 1), marker("still", 5, 1)]),
    ] {
        let generated = GeneratedMap {
            map: map(row),
            spawns,
        };
        assert!(World::from_encounter(generated, 42).is_err(), "{row}");
    }
}
