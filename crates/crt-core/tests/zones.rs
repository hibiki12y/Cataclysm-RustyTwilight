//! Zone changes use the same physical inventory and world clock as a normal turn.

use std::path::Path;

use crt_core::{
    overmap::{Overmap, Site},
    Action::{Aim, Drop, Open, Pickup, Reload, Shoot, Step, Throw, ToggleInstance, Unload, Wait},
    BodyPart, Calendar, Catalog,
    Direction::East,
    GeneratedMap, Item, MapSpec, Outcome, Point, Spawn, SpawnKind, Survivor, Wave, World,
};
use serde_json::json;

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

fn catalog() -> Catalog {
    Catalog::from_json(&json!([
        {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
        {"type":"terrain","id":"open","copy-from":"floor","close":"shut"},
        {"type":"terrain","id":"shut","copy-from":"floor","open":"open","move_cost":0},
        {"type":"GENERIC","id":"stone","weight":"300 g","volume":"250 ml","bashing":8},
        {"type":"GENERIC","id":"jar","weight":"200 g","volume":"500 ml","container_data":{
            "contains":"500 ml","seals":true,"watertight":true}},
        {"type":"COMESTIBLE","id":"water","phase":"liquid","weight":"250 g","volume":"250 ml"},
        {"type":"MONSTER","id":"foe","hp":15,"speed":50,"melee_dice":1,"melee_dice_sides":3,
            "aggression":100,"vision_night":6,"flags":["SEES"]},
        {"type":"MONSTER","id":"still","copy-from":"foe","flags":["IMMOBILE"],"death_drops":[{"item":"stone"}]},
        {"type":"TOOL","id":"bomb","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"transform","active":true,"target":"active","target_charges":3}},
        {"type":"TOOL","id":"active","weight":"100 g","volume":"50 ml",
            "use_action":{"type":"explosion","explosion":{"damage":10,"radius":1}}},
    ]).to_string()).unwrap()
}

fn world<'a>(data: &'a Catalog, row: &str) -> World<'a> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows":[row],"fill_ter":"floor","terrain":{"+":"shut"}
    }))
    .unwrap();
    World::new(map.build(data).unwrap(), p(0)).unwrap()
}

/// Rebase two contiguous batches and their liquid child exactly once.
/// An item collected in a branch must not disappear from the original game.
#[test]
fn rebasing_preserves_consecutive_ids_and_container_contents() {
    let data = catalog();
    let stone = data.item_kind("stone").unwrap();
    let jar = data.item_kind("jar").unwrap();
    let mut w = world(&data, ".....");
    w.place_item(p(1), stone, 3).unwrap();
    assert_eq!(w.apply(Pickup(2)), Outcome::PickedUp(stone));
    assert_eq!(w.apply(ToggleInstance(2)), Outcome::Wielded(stone));
    assert_eq!(w.damage_weapon(2), Some(false));
    let mut other = world(&data, "....");
    other.place_item(p(1), stone, 3).unwrap();
    let bottle = other.place_single_by_id(p(1), "jar").unwrap();
    other
        .place_liquid(bottle, data.item_kind("water").unwrap(), 2)
        .unwrap();
    let before = w.elapsed_moves();
    w.enter_zone("lab", Some(other)).unwrap();
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.active_zone(), "lab");
    assert_eq!(w.visited_zones().collect::<Vec<_>>(), ["lab", "valley"]);
    assert_eq!(
        w.instances().map(|it| it.id).collect::<Vec<_>>(),
        [2, 4, 5, 6, 7]
    );
    assert_eq!(w.contents(7).unwrap().id, 8);
    assert_eq!(w.apply(Pickup(5)), Outcome::PickedUp(stone));
    assert_eq!(w.apply(Pickup(7)), Outcome::PickedUp(jar));
    assert_eq!(w.items_at(p(1)), [(stone, 2)]);
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.count(stone), 2);
    assert_eq!(w.items_at(p(1)), [(stone, 2)]);
    assert_eq!(w.weapon_instance(), Some(2));
    assert_eq!(w.weapon_condition(2).unwrap().damage, 1);
    assert_eq!(w.contents(7).unwrap().charges, 2);
    assert_eq!(w.place_single_by_id(p(2), "stone").unwrap(), 9);
    let mut branch = w.clone();
    branch.enter_zone("lab", None).unwrap();
    assert_eq!(branch.apply(Pickup(4)), Outcome::PickedUp(stone));
    w.enter_zone("lab", None).unwrap();
    assert_eq!(w.instance(4).unwrap().position, Some(p(1)));
    assert_eq!(w.instance(5).unwrap().position, None);
    assert_eq!(w.instance(6).unwrap().position, Some(p(1)));
    assert_eq!(w.contents(7).unwrap().id, 8);
    assert!(w.instance(9).is_none());
    assert_eq!(w.place_single_by_id(p(2), "jar").unwrap(), 10);
}

/// Resume the last local position, door, charger and partially earned move.
/// Unloaded maps must neither pursue the player nor catch up on time away.
#[test]
fn doors_and_enemy_credit_stay_in_their_zone() {
    let data = catalog();
    let mut w = world(&data, ".+....");
    w.set_charger(p(0)).unwrap();
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.injure(BodyPart::ArmL, 16).unwrap();
    assert_eq!(w.apply(Open(East)), Outcome::Opened);
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    w.spawn_monster(p(4), "foe").unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(4));
    let health = w.injuries().unwrap().clone();
    let before = w.elapsed_moves();
    w.enter_zone("yard", Some(world(&data, "..."))).unwrap();
    assert_eq!(w.map().width(), 3);
    assert!(!w.near_charger());
    assert!(w.monsters().is_empty());
    assert_eq!(w.apply(Step(East)), Outcome::Moved);
    w.advance_time(2_000).unwrap();
    let after = w.elapsed_moves();
    w.enter_zone("valley", None).unwrap();
    assert!(after > before + 2_000);
    assert_eq!(w.elapsed_moves(), after);
    assert_eq!(w.injuries().unwrap(), &health);
    assert_eq!(w.player(), p(1));
    assert_eq!(w.map().at(p(1)).unwrap().terrain.id, "open");
    assert!(w.near_charger());
    assert_eq!(w.monsters()[0].position, p(4));
    w.advance_time(100).unwrap();
    assert_eq!(w.monsters()[0].position, p(3));
    w.enter_zone("yard", None).unwrap();
    assert_eq!(w.player(), p(1));
}

/// The encounter loader can crowd out monsters. Its recorded count and
/// rolled death loot belong to that map, but the kill count travels with us.
#[test]
fn dead_monsters_and_their_drops_do_not_respawn() {
    let data = catalog();
    let mut w = world(&data, ".....");
    let map = world(&data, ".......").map().clone();
    let encounter = World::from_encounter(
        GeneratedMap {
            map,
            spawns: vec![Spawn::new(SpawnKind::Monster, "still", p(0), 6)],
        },
        42,
    )
    .unwrap();
    assert_eq!(encounter.unplaced_monsters(), 2);
    w.enter_zone("camp", Some(encounter)).unwrap();
    assert_eq!(w.player(), p(4));
    assert_eq!(w.apply(Step(crt_core::Direction::West)), Outcome::Killed);
    assert_eq!(w.kills(), 1);
    let drop = w.instances().next().unwrap();
    assert_eq!(drop.position, Some(p(3)));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.kills(), 1);
    assert_eq!(w.unplaced_monsters(), 0);
    assert!(w.instance(drop.id).is_none());
    w.enter_zone("camp", None).unwrap();
    assert_eq!(w.monsters().len(), 3);
    assert_eq!(w.unplaced_monsters(), 2);
    assert_eq!(w.instance(drop.id), Some(drop));
}

/// An invalid destination must not consume a zone id, physical item id,
/// turn, charge or pending fuse. Entering a second copy cannot replace loot.
#[test]
fn invalid_transitions_are_atomic() {
    let data = catalog();
    let duplicate = catalog();
    let mut w = world(&data, "....");
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    let stone = w.place_single_by_id(p(1), "stone").unwrap();
    assert!(w.enter_zone(" ", Some(world(&data, "..."))).is_err());
    assert!(w.enter_zone("valley", None).is_err());
    assert!(w.enter_zone("camp", None).is_err());
    assert!(w
        .enter_zone("camp", Some(world(&duplicate, "...")))
        .is_err());
    let mut played = world(&data, "...");
    played.apply(Wait);
    assert!(w.enter_zone("camp", Some(played)).is_err());
    let mut supplied = world(&data, "...");
    supplied
        .give_starting_item(data.item_kind("jar").unwrap())
        .unwrap();
    assert!(w.enter_zone("camp", Some(supplied)).is_err());
    let mut crowded = world(&data, "...");
    crowded.place_item_by_id(p(1), "stone", 65_535).unwrap();
    assert!(w.enter_zone("camp", Some(crowded)).is_err());
    assert_eq!(w.visited_zones().collect::<Vec<_>>(), ["valley"]);
    assert_eq!(w.elapsed_moves(), 0);
    assert_eq!(w.instance(stone).unwrap().position, Some(p(1)));
    let bomb = w
        .give_starting_item(data.item_kind("bomb").unwrap())
        .unwrap();
    assert_eq!(bomb, 2);
    assert_eq!(
        w.apply(Throw {
            id: bomb,
            target: p(2)
        }),
        Outcome::Thrown
    );
    let at = w.elapsed_moves();
    let report = w.ranged_report().cloned();
    assert!(w.enter_zone("camp", Some(world(&data, "..."))).is_err());
    assert_eq!(w.elapsed_moves(), at);
    assert_eq!(w.ranged_report(), report.as_ref());
    assert_eq!(w.active_explosives().len(), 1);
    w.advance_time(300).unwrap();
    w.enter_zone("camp", Some(world(&data, "..."))).unwrap();
    assert!(w.enter_zone("valley", Some(world(&data, ".."))).is_err());
    assert_eq!(w.active_zone(), "camp");
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.map().width(), 4);
    w.injure(BodyPart::Head, 500).unwrap();
    assert!(w.enter_zone("camp", None).is_err());
    assert_eq!(w.active_zone(), "valley");
}

/// Carry a loaded BN pistol from the shelter to the original prison map.
/// Leaving it there must hide its installed magazine until the gun returns.
#[test]
fn a_loaded_magazine_follows_its_gun_between_real_bn_maps() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_maps(&path).unwrap();
    let region = Overmap::new(42);
    let start = region.landmark(Site::Shelter).unwrap();
    let mut w = World::new(region.generate(&data).unwrap(), start).unwrap();
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.seed_combat(42);
    let gun = w
        .give_starting_item(data.item_kind("glock_19").unwrap())
        .unwrap();
    let mag = w
        .give_starting_item(data.item_kind("glockmag").unwrap())
        .unwrap();
    let rounds = w
        .give_starting_item(data.item_kind("9mm").unwrap())
        .unwrap();
    let coat = w.give_starting_item(Item::Jacket).unwrap();
    w.wield_starting_item(gun).unwrap();
    assert_eq!(w.apply(ToggleInstance(coat)), Outcome::Worn(Item::Jacket));
    assert_eq!(w.apply(Reload), Outcome::Reloaded);
    let target = start.neighbor(East).unwrap();
    assert_eq!(w.apply(Shoot(target)), Outcome::Fired);
    assert_eq!(w.apply(Aim(target)), Outcome::Aimed);
    let loaded = w.wielded_ranged().unwrap();
    let before = w.elapsed_moves();
    let load = w.load();
    let actor = w.survivor();
    let id = "prison_1_b_9_hidden";
    let encounter =
        World::from_encounter(maps.build_populated(&data, id, 42).unwrap(), 42).unwrap();
    let local = encounter.player();
    let count = encounter.instances().count();
    w.enter_zone(id, Some(encounter)).unwrap();
    assert_eq!(w.player(), local);
    assert_eq!(w.map().width(), 24);
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.survivor(), actor);
    assert_eq!(w.armor_instance(), Some(coat));
    assert_eq!(w.load(), load);
    assert_eq!(w.aim_target(), None);
    assert_eq!(w.wielded_ranged(), Some(loaded));
    assert_eq!((loaded.magazine_id, loaded.rounds), (Some(mag), 14));
    assert_eq!(w.instances().count(), count + 3);
    assert_eq!(w.loose_rounds(rounds), Some(35));
    assert!(matches!(
        w.apply(Drop {
            id: gun,
            count: 1,
            position: local
        }),
        Outcome::Dropped(_)
    ));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.player(), start);
    assert!(w.instance(gun).is_none());
    assert_eq!(w.wielded_ranged(), None);
    assert_eq!(w.instances().count(), 2);
    w.enter_zone(id, None).unwrap();
    assert_eq!(w.ranged_weapon(gun), Some(loaded));
    assert!(matches!(w.apply(Pickup(gun)), Outcome::PickedUp(_)));
    assert!(matches!(w.apply(ToggleInstance(gun)), Outcome::Wielded(_)));
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.apply(Unload), Outcome::Unloaded);
    assert_eq!(
        w.magazine_load(mag),
        Some((data.item_kind("9mm").unwrap(), 14))
    );
}

/// Taking a free round trip through maps generated with different seeds
/// must not reset the player's combat, injury or hit-location streams.
#[test]
fn a_round_trip_keeps_the_next_combat_rolls() {
    let data = catalog();
    let mut w = world(&data, "....");
    w.set_survivor(Survivor::new(&data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.seed_combat(1234);
    w.spawn_monster(p(1), "foe").unwrap();
    w.advance_time(215).unwrap();
    let mut baseline = w.clone();
    for (name, seed) in [("warehouse", 1), ("cellar", 2)] {
        let mut away = world(&data, "...");
        away.seed_combat(seed);
        w.enter_zone(name, Some(away)).unwrap();
    }
    assert_eq!(
        w.visited_zones().collect::<Vec<_>>(),
        ["cellar", "valley", "warehouse"]
    );
    w.enter_zone("valley", None).unwrap();
    assert_eq!(
        w.visited_zones().collect::<Vec<_>>(),
        ["cellar", "valley", "warehouse"]
    );
    for action in [Wait, Wait, Step(East), Wait, Step(East)] {
        assert_eq!(w.apply(action), baseline.apply(action));
        assert_eq!(w.elapsed_moves(), baseline.elapsed_moves());
        assert_eq!(w.monsters(), baseline.monsters());
        assert_eq!(w.injuries(), baseline.injuries());
        assert_eq!(w.combat_report(), baseline.combat_report());
    }
}

/// What: returning from a smaller zone to a larger zone while an unpulped
/// corpse revives must not panic in `Senses::light_with`. Why: `advance_lifecycle`
/// calls `note_rising` -> `can_see` against the larger map's coordinates, so
/// `change_senses_zone` must swap and rebuild `senses.lights` first. How: kill a
/// `REVIVES` monster at a high linear index in a 20x20 valley, enter a 3x3
/// cellar, wait past revival time, and return to the valley.
#[test]
fn reviving_corpse_on_return_from_smaller_zone_does_not_panic() {
    let data = Catalog::from_json(
        &json!([
            {"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
            {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
            {"type":"MONSTER","id":"riser","material":"flesh","hp":25,"speed":0,
                "weight":"2 kg","species":["ZOMBIE"],"death_function":["NORMAL"],
                "flags":["REVIVES","IMMOBILE"]}
        ])
        .to_string(),
    )
    .unwrap();
    let grid = |size: usize| {
        let row = ".".repeat(size);
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![row; size],
            "fill_ter": "floor"
        }))
        .unwrap();
        spec.build(&data).unwrap()
    };
    let start = Point { x: 10, y: 9 };
    let corpse_at = Point { x: 11, y: 9 };
    let mut w = World::new(grid(20), start).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_lifecycle(17).unwrap();
    w.spawn_monster(corpse_at, "riser").unwrap();
    while !w.monsters().is_empty() {
        assert!(matches!(
            w.apply(Step(East)),
            Outcome::Hit | Outcome::Killed
        ));
    }
    assert_eq!(w.corpses().count(), 1);
    assert!(w.corpses().next().unwrap().revive_at.is_some());

    let cellar = World::new(grid(3), Point { x: 1, y: 1 }).unwrap();
    w.enter_zone("cellar", Some(cellar)).unwrap();
    assert_eq!(w.map().width(), 3);
    // Past the 6-hour revival timer so returning triggers `population.revive`.
    w.advance_time(7 * 3600 * 100).unwrap();

    // Linear index of `corpse_at` on the 20x20 map is 9 * 20 + 11 = 191 >> 9.
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.active_zone(), "valley");
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monsters()[0].position, corpse_at);
    assert_eq!(w.corpses().count(), 0);
    assert!(w.can_see(corpse_at));
    assert!(w.zone_map("cellar").is_some());
}
