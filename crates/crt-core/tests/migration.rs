//! Preserve the native identity of a paid, cross-map monster pursuit.
use crt_core::{
    community::CommunityCatalog,
    vehicles::VehicleCatalog,
    Action, Calendar, Catalog,
    Direction::{East, West},
    MapSpec, Outcome, Point, Survivor, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

const EAST: &str = "frontier/1/0";
const LOWER: &str = "level/0/0/-1";
fn p(x: u16) -> Point {
    Point { x, y: 1 }
}
fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(||Catalog::from_json(&json!([
        {"type":"terrain","id":"ground","name":"ground","move_cost":2,"symbol":".","flags":["TRANSPARENT","FLAT"]},
        {"type":"terrain","id":"down","name":"down","move_cost":2,"symbol":">","flags":["TRANSPARENT","GOES_DOWN"]},
        {"type":"terrain","id":"up","name":"up","move_cost":2,"symbol":"<","flags":["TRANSPARENT","GOES_UP"]},
        {"type":"terrain","id":"wall","name":"wall","move_cost":0,"symbol":"#"},
        {"type":"terrain","id":"hall","copy-from":"ground","roof":"roof"},
        {"type":"terrain","id":"lamp","copy-from":"hall","light_emitted":160},
        {"type":"terrain","id":"upper","copy-from":"down","roof":"roof"},
        {"type":"terrain","id":"lower","copy-from":"up","roof":"roof"},
        {"type":"GENERIC","id":"coin","weight":"1 g","volume":"1 ml"},
        {"type":"GENERIC","id":"club","weight":"100 g","volume":"50 ml","bashing":10},
        {"type":"item_group","id":"gear","subtype":"collection","entries":[{"item":"club"}]},
        {"type":"item_group","id":"pocket","subtype":"collection","entries":[{"item":"coin"}]},
        {"type":"MONSTER","id":"hunter","hp":1,"speed":100,"vision_night":20,"vision_day":20,"aggression":100,"morale":100,"melee_skill":1,"melee_dice":1,"melee_dice_sides":1,"flags":["SEES","GROUP_BASH","REVIVES"],"death_drops":"pocket","monster_weapon":"gear"},
        {"type":"MONSTER","id":"sentry","copy-from":"hunter","flags":["SEES","IMMOBILE"]},
        {"type":"MONSTER","id":"burrower","copy-from":"hunter","flags":["SEES"],"death_function":["WORM"]},
        {"type":"MONSTER","id":"mon_halfworm","copy-from":"hunter","flags":["SEES"]},
        {"type":"MONSTER","id":"listener","copy-from":"hunter","flags":["HEARS"]},
        {"type":"MONSTER","id":"juvenile","copy-from":"hunter","upgrades":{"age_grow":1,"into":"hunter"}}
    ]).to_string()).unwrap())
}
fn fresh(row: &str, x: u16) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":vec![row;3],"fill_ter":"ground","terrain":{"#":"wall",">":"down","<":"up","i":"hall","!":"lamp","d":"upper","u":"lower"}}),
    )
    .unwrap();
    World::new(spec.build(catalog()).unwrap(), p(x)).unwrap()
}
fn start(row: &str, x: u16, monsters: &[(u16, &str)], advanced: bool) -> World<'static> {
    let mut w = fresh(row, x);
    w.set_survivor(Survivor {
        strength: 20,
        dexterity: 20,
        melee: 10,
        ..Survivor::new(catalog())
    })
    .unwrap();
    w.enable_injuries().unwrap();
    w.seed_combat(42);
    w.enable_combat().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_lifecycle(51).unwrap();
    if advanced {
        w.enable_advanced_tactics().unwrap();
    }
    for &(x, name) in monsters {
        w.spawn_monster(p(x), name).unwrap();
    }
    w
}
fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn other(id: &str) -> World<'static> {
    match id {
        LOWER => fresh("..<....", 2),
        EAST => {
            let mut zone = fresh(".......", 0);
            zone.spawn_monster(p(6), "sentry").unwrap();
            zone
        }
        _ => fresh(".......", 0),
    }
}
fn reload(w: &World<'_>, mut initial: World<'static>) -> World<'static> {
    initial
        .restore_snapshot(&serde_json::from_value(saved(w)).unwrap(), |id| {
            Ok(other(id))
        })
        .unwrap();
    assert_eq!(saved(&initial), saved(w));
    initial
}
fn valley() -> World<'static> {
    start(
        ".......",
        6,
        &[(4, "hunter"), (2, "hunter"), (1, "sentry")],
        true,
    )
}
fn travel(w: &mut World<'_>) {
    w.enter_zone_at(EAST, Some(other(EAST)), p(0)).unwrap();
    assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
}

fn burrower(x: u16) -> World<'static> {
    let mut w = start(".......", 6, &[(x, "burrower")], true);
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w
}

/// A child chasing the survivor through a gate keeps its own creation
/// date and loot. A visitor cannot claim the dead parent's ordinary slot.
#[test]
fn offspring_keep_their_birth_and_loot_across_a_border() {
    let mut w = burrower(5);
    w.advance_time(8).unwrap();
    assert_eq!(w.apply(Action::Step(West)), Outcome::Killed);
    assert_eq!(w.monsters().len(), 2);
    let born = saved(&w)["lifecycle"]["zones"]["valley"]["broods"][0]["at"].clone();
    assert_eq!(born, 8);
    let slots = w
        .monsters()
        .iter()
        .map(|m| w.monster_origin(m).1)
        .collect::<Vec<_>>();
    travel(&mut w);
    let mut w = reload(&w, burrower(5));
    w.advance_time(450).unwrap();
    let mut w = reload(&w, burrower(5));
    let child = w.monsters().iter().find(|m| m.position == p(0)).unwrap();
    assert_eq!(child.kind.id(), "mon_halfworm");
    let (zone, slot) = w.monster_origin(child);
    assert_eq!(zone, "valley");
    assert!(slots.contains(&slot));
    assert!(child.armed());
    let state = saved(&w);
    for (key, value) in [("born", 0), ("slot", 0)] {
        let mut altered = state.clone();
        let visits = altered["lifecycle"]["zones"][EAST]["visitors"]
            .as_object_mut()
            .unwrap();
        let row = visits.values_mut().find(|v| v["slot"] == slot).unwrap();
        assert_eq!(row["born"], born);
        row[key] = json!(value);
        let mut fresh = burrower(5);
        let err = fresh
            .restore_snapshot(&serde_json::from_value(altered).unwrap(), |id| {
                Ok(other(id))
            })
            .unwrap_err();
        assert_eq!(
            err.root_cause().to_string(),
            "invalid or duplicate migrant origin"
        );
    }
    assert_eq!(w.apply(Action::Step(West)), Outcome::Killed);
    let w = reload(&w, burrower(5));
    assert_eq!(w.kills(), 2);
    assert_eq!(w.items_at(p(0)).len(), 2);
    assert_eq!(w.corpses().count(), 1);
}

/// When the parent first crosses the border, the new family belongs to
/// the destination. Restore once there and again after parking the map.
#[test]
fn a_visiting_parent_leaves_local_offspring() {
    let mut w = burrower(4);
    travel(&mut w);
    w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 0));
    assert_eq!(w.apply(Action::Step(West)), Outcome::Killed);
    let mut w = reload(&w, burrower(4));
    assert_eq!(w.monsters().len(), 3);
    assert!(w.monsters().iter().all(|m| w.monster_origin(m).0 == EAST));
    assert_eq!(w.corpses().count(), 0);
    w.enter_zone("rest", Some(other("rest"))).unwrap();
    let mut w = reload(&w, burrower(4));
    w.enter_zone(EAST, None).unwrap();
    assert_eq!(
        w.monsters()
            .iter()
            .filter(|m| m.offspring_speed().is_some())
            .count(),
        2
    );
    assert_eq!(w.kills(), 1);
    reload(&w, burrower(4));
}

/// Two paid steps and the crossing take three seconds. The first arrival
/// retains its native slot beside an unrelated resident with local slot 0.
#[test]
fn paid_pursuit_survives_mid_route_save_and_native_slot_collisions() {
    let mut w = valley();
    travel(&mut w);
    assert_eq!(w.approaching_monsters(), 2);
    w.advance_time(299 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.monsters().len(), 1);
    let mut copy = reload(&w, valley());
    for a in [&mut w, &mut copy] {
        a.advance_time(1).unwrap();
        assert_eq!(a.monsters().len(), 2);
        assert_eq!(a.monster_origin(&a.monsters()[0]), (EAST, 0));
        assert_eq!(a.monster_origin(&a.monsters()[1]), ("valley", 0));
        assert_eq!(a.monsters()[1].position, p(0));
        assert_eq!(a.approaching_monsters(), 1);
    }
    assert_eq!(saved(&w), saved(&copy));
    let mut w = reload(&w, valley());
    assert_eq!(w.apply(Action::Step(West)), Outcome::Killed);
    assert_eq!(w.corpses().count(), 1);
    assert_eq!(w.items_at(p(0)).len(), 2);
    w.advance_time(300).unwrap();
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 1));
    assert_eq!(w.approaching_monsters(), 0);
    reload(&w, valley());
}

/// Returning over a border restores the original native slot rather than
/// creating another visitor. The source no longer contains a second copy.
#[test]
fn round_trip_restores_the_native_slot_and_history() {
    let initial = || start(".......", 6, &[(4, "hunter")], true);
    let mut w = initial();
    travel(&mut w);
    w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 0));
    // Go around the hunter onto the gate while it moves to our old tile.
    w.apply(Action::Step(East));
    assert_eq!(w.monsters()[1].position, p(1));
    w.apply(Action::Step(crt_core::Direction::NorthWest));
    w.apply(Action::Step(crt_core::Direction::SouthWest));
    assert_eq!(w.player(), p(0));
    w.enter_zone_at("valley", None, p(6)).unwrap();
    assert_eq!(w.approaching_monsters(), 1);
    w.apply(Action::Step(West));
    w.advance_time(450).unwrap();
    assert_eq!(w.monsters().len(), 1);
    assert_eq!(w.monster_origin(&w.monsters()[0]), ("valley", 0));
    assert!(saved(&w)["lifecycle"]["zones"][EAST]
        .get("visitors")
        .is_none());
    reload(&w, initial());
}

/// A body and both drop groups stay on the map where the monster died.
/// Reviving and killing the same visitor cannot duplicate either group.
#[test]
fn a_migrant_revives_in_its_destination_without_duplicating_gear() {
    let initial = || start(".......", 6, &[(4, "hunter")], true);
    let mut w = initial();
    travel(&mut w);
    w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
    assert_eq!(w.apply(Action::Step(West)), Outcome::Killed);
    let mut w = reload(&w, initial());
    w.enter_zone("rest", Some(other("rest"))).unwrap();
    w.advance_time(6 * 360_000).unwrap();
    w.enter_zone(EAST, None).unwrap();
    assert!(!w.monsters()[1].armed());
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 0));
    let mut w = reload(&w, initial());
    for _ in 0..4 {
        if w.apply(Action::Step(West)) == Outcome::Killed {
            break;
        }
    }
    assert_eq!(w.kills(), 2);
    assert_eq!(w.instances().count(), 2);
    reload(&w, initial());
}

/// Only matched stairs permit vertical pursuit. A legacy campaign, a
/// featureless floor and an unrelated zone cannot create a shortcut.
#[test]
fn pursuit_requires_a_valid_route_and_both_stair_flags() {
    for (advanced, exit, id, expected) in [
        (true, "...>...", LOWER, 1),
        (false, "...>...", LOWER, 0),
        (true, ".......", LOWER, 0),
        (true, "...>...", "level/0/0/-2", 0),
    ] {
        let initial = || start(exit, 3, &[(1, "hunter")], advanced);
        let mut w = initial();
        w.enter_zone_at(id, Some(other(id)), p(2)).unwrap();
        assert_eq!(w.approaching_monsters(), expected);
        let mut w = reload(&w, initial());
        w.apply(Action::Step(East));
        w.advance_time(250).unwrap();
        assert_eq!(w.monsters().len(), expected);
        reload(&w, initial());
    }
}

/// A gate occupied by a survivor, parked mount or resident stays impassable.
/// The pack eventually gives up and remains on the source side.
#[test]
fn blocked_landings_expire_without_eviction() {
    let npcs = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    let cars = VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"wheel","item":"wheel","durability":40},
            {"type":"vehicle","id":"cart","parts":[{"x":1,"y":0,"part":"wheel"}]}
        ])
        .to_string(),
    )
    .unwrap();
    for blocker in ["survivor", "resident", "mount"] {
        let mut w = valley();
        w.enable_vehicles(&cars, Calendar::default()).unwrap();
        w.enable_community(&npcs).unwrap();
        w.enter_zone_at(EAST, Some(other(EAST)), p(0)).unwrap();
        if blocker != "survivor" {
            w.apply(Action::Step(East));
        }
        if blocker == "resident" {
            w.spawn_npc("guard", p(0)).unwrap();
        }
        if blocker == "mount" {
            w.spawn_vehicle("cart", p(1), West, 0).unwrap();
        }
        w.advance_time(6_001).unwrap();
        assert_eq!(w.approaching_monsters(), 0);
        assert_eq!(w.monsters().len(), 1, "{blocker}");
        w.enter_zone_at("valley", None, p(6)).unwrap();
        assert_eq!(w.monsters().len(), 3);
    }
}

/// A destination can become inactive before the pursuer arrives. Continue
/// the paid crossing there and resolve its original gear on regeneration.
#[test]
fn migration_continues_between_two_parked_maps() {
    let initial = || start(".......", 6, &[(4, "hunter")], true);
    let mut w = initial();
    travel(&mut w);
    w.enter_zone("rest", Some(other("rest"))).unwrap();
    w.advance_time(300).unwrap();
    let mut w = reload(&w, initial());
    w.enter_zone(EAST, None).unwrap();
    assert_eq!(w.monsters().len(), 2);
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 0));
    reload(&w, initial());
}

/// A forged pending slot or duplicated native identity may never remove a
/// real actor, grant another weapon or partially overwrite the fresh world.
#[test]
fn forged_pursuits_and_origins_are_atomic() {
    let mut w = valley();
    travel(&mut w);
    let mut bad = saved(&w);
    bad["lifecycle"]["pursuits"]["valley"]["slots"] = json!([0, 0]);
    w.advance_time(300 - w.elapsed_moves() as u32).unwrap();
    let mut duplicate = saved(&w);
    let visitors = &mut duplicate["lifecycle"]["zones"][EAST]["visitors"];
    let record = visitors
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .clone();
    visitors["4194305"] = record;
    let mut invalid = saved(&w);
    let visitors = &mut invalid["lifecycle"]["zones"][EAST]["visitors"];
    visitors
        .as_object_mut()
        .unwrap()
        .values_mut()
        .next()
        .unwrap()["slot"] = json!(999);
    for state in [bad, duplicate, invalid] {
        let mut fresh = valley();
        let original = saved(&fresh);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(state).unwrap(), |id| Ok(other(id)))
            .is_err());
        assert_eq!(saved(&fresh), original);
    }
}

/// Migration cannot reset a juvenile's birthday. After half a day at
/// home and half a day away it evolves, using the original slot on reload.
#[test]
fn a_traveling_monster_keeps_its_birth_time_and_upgrade_seed() {
    let initial = || start(".......", 6, &[(4, "juvenile")], true);
    let mut w = initial();
    w.enter_zone("rest", Some(other("rest"))).unwrap();
    w.advance_time(12 * 360_000).unwrap();
    w.enter_zone("valley", None).unwrap();
    travel(&mut w);
    w.advance_time(300).unwrap();
    assert_eq!(w.monsters()[1].kind.id(), "juvenile");
    let mut w = reload(&w, initial());
    w.enter_zone("rest", None).unwrap();
    w.advance_time(12 * 360_000).unwrap();
    w.enter_zone(EAST, None).unwrap();
    assert_eq!(w.monsters()[1].kind.id(), "hunter");
    assert_eq!(w.monster_origin(&w.monsters()[1]), ("valley", 0));
    reload(&w, initial());
}

fn layered(row: &str, actors: &[(u16, &str)]) -> World<'static> {
    let mut w = start(row, 3, actors, true);
    w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w
}

fn stairwell() -> World<'static> {
    fresh("iiui#ii", 2)
}

fn resume_stairs(w: &World<'_>, mut initial: World<'static>) -> World<'static> {
    initial
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, LOWER);
            Ok(stairwell())
        })
        .unwrap();
    assert_eq!(saved(&initial), saved(w));
    initial
}

/// An overhead light shines down the matched pair after a reload. The wall
/// beyond the stairs and another wall above each stop light independently.
#[test]
fn light_passes_only_through_the_open_stairwell() {
    for (row, power) in [("i!idiii", 40), ("i!#diii", 0), ("i!iiiii", 0)] {
        let mut w = layered(row, &[]);
        w.enter_zone_at(LOWER, Some(stairwell()), p(2)).unwrap();
        assert_eq!(w.light_at(p(2)), power);
        assert_eq!(w.light_at(p(5)), 0);
        let mut copy = resume_stairs(&w, layered(row, &[]));
        assert_eq!(copy.light_at(p(2)), power);
        copy.enter_zone_at("valley", None, p(3)).unwrap();
        copy.enter_zone_at(LOWER, None, p(2)).unwrap();
        assert_eq!(copy.light_at(p(2)), power);
        if row.contains('d') {
            assert_eq!(
                saved(&copy)["senses"]["passages"].as_array().unwrap().len(),
                1
            );
        }
    }
}

/// The sun is still moving above a roofed floor. A late revisit and a
/// direct continuation must agree on the cached light at the stair.
#[test]
fn stair_daylight_tracks_the_clock() {
    let mut w = layered("...>...", &[]);
    w.enter_zone_at(LOWER, Some(stairwell()), p(2)).unwrap();
    assert_eq!(w.light_at(p(2)), 50);
    w.advance_time(12 * 360_000).unwrap();
    let mut copy = resume_stairs(&w, layered("...>...", &[]));
    assert_eq!(w.light_at(p(2)), copy.light_at(p(2)));
    assert!(copy.light_at(p(2)) < 5);
    copy.advance_time(12 * 360_000).unwrap();
    assert_eq!(copy.light_at(p(2)), 50);
}

/// A stair is a floor for the light of BN 4852a1b25e (`build_sunlight_cache`
/// passes only where the square above has no floor). Look from below at noon
/// under a lamp and under the open sky: both stairs stay dark. The floor below
/// has no wall, because the wall of this catalog has no roof.
#[test]
fn no_light_comes_down_a_stair_with_the_current_rules() {
    for row in ["i!idiii", "...>..."] {
        let mut w = start(row, 3, &[], true);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_senses(Calendar::new(0, 12, 30).unwrap()).unwrap();
        w.enable_layered_floors(None).unwrap();
        w.enter_zone_at(LOWER, Some(fresh("iiuiiii", 2)), p(2))
            .unwrap();
        assert_eq!(w.light_at(p(2)), 0, "{row}");
    }
}

/// The listener upstairs cannot see the survivor. A late shot, after a
/// quiet minute away, starts a new paid pursuit and crosses after a save.
#[test]
fn loud_stair_sound_restarts_a_parked_pursuit() {
    let fresh = || layered("iiidiii", &[(0, "listener")]);
    let mut w = fresh();
    w.enter_zone_at(LOWER, Some(stairwell()), p(2)).unwrap();
    w.advance_time(6545).unwrap();
    w.emit_sound(p(2), 55).unwrap();
    assert_eq!(w.approaching_monsters(), 0);
    w.emit_sound(p(2), 100).unwrap();
    assert_eq!(w.approaching_monsters(), 1);
    let mut copy = resume_stairs(&w, fresh());
    copy.enter_zone_at("valley", None, p(3)).unwrap();
    assert_eq!(copy.sound_at(p(3)), 82);
    assert_eq!(copy.sound_at(p(0)), 73);
    copy.advance_time(300).unwrap();
    assert_eq!(copy.sound_at(p(3)), 0);
    let mut copy = resume_stairs(&w, fresh());
    for current in [&mut w, &mut copy] {
        current.apply(Action::Step(East));
        current
            .advance_time(6545 + 399 - current.elapsed_moves() as u32)
            .unwrap();
        assert!(current.monsters().is_empty());
        current.advance_time(1).unwrap();
        assert_eq!(
            current.monster_origin(&current.monsters()[0]),
            ("valley", 0)
        );
        assert_eq!(current.monsters()[0].position, p(2));
    }
    assert_eq!(saved(&w), saved(&copy));
    resume_stairs(&w, fresh());
}

/// A save cannot invent a stair, duplicate a signal path, move a remote
/// sound away from its landing or put the hearing clock before departure.
#[test]
fn invalid_stair_links_and_remote_clocks_are_rejected() {
    let fresh = || layered("iiidiii", &[(0, "listener")]);
    let mut w = fresh();
    w.advance_time(50).unwrap();
    w.enter_zone_at(LOWER, Some(stairwell()), p(2)).unwrap();
    w.advance_time(200).unwrap();
    w.emit_sound(p(2), 100).unwrap();
    let mut wrong = saved(&w);
    wrong["senses"]["passages"][0]["down"]["x"] = json!(2);
    let mut repeated = saved(&w);
    let first = repeated["senses"]["passages"][0].clone();
    repeated["senses"]["passages"]
        .as_array_mut()
        .unwrap()
        .push(first);
    let mut clock = saved(&w);
    clock["lifecycle"]["pursuits"]["valley"]["heard_at"] = json!(0);
    let mut sound = saved(&w);
    sound["senses"]["zones"]["valley"]["sounds"][0]["position"]["x"] = json!(1);
    for invalid in [wrong, repeated, clock, sound] {
        let mut base = fresh();
        let before = saved(&base);
        assert!(base
            .restore_snapshot(&serde_json::from_value(invalid).unwrap(), |_| Ok(
                stairwell()
            ))
            .is_err());
        assert_eq!(saved(&base), before);
    }
}

/// Current-wave surface crossings tighten border pursuit radius to 8 tiles
/// and cap multi-zone surface drift at 2 regions from origin, while `0.209.0`
/// retains the legacy 24-tile pursuit radius.
#[test]
fn surface_pursuit_tightens_range_and_caps_multi_zone_chain_drift() {
    let row = ".".repeat(24);
    let make = |wave: crt_core::Wave, monsters: &[(u16, &str)]| {
        let mut w = fresh(&row, 23);
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor {
            strength: 20,
            dexterity: 20,
            melee: 10,
            ..Survivor::new(catalog())
        })
        .unwrap();
        w.enable_injuries().unwrap();
        w.seed_combat(42);
        w.enable_combat().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_lifecycle(51).unwrap();
        w.enable_advanced_tactics().unwrap();
        for &(x, name) in monsters {
            w.spawn_monster(p(x), name).unwrap();
        }
        w
    };
    let open = || fresh(&row, 0);

    // Distance 5 pursues, distance 13 does not on Wave::CURRENT.
    let mut cur = make(crt_core::Wave::CURRENT, &[(18, "hunter"), (10, "hunter")]);
    cur.enter_zone_at("frontier/1/0", Some(open()), p(0))
        .unwrap();
    assert_eq!(cur.approaching_monsters(), 1);
    cur.apply(Action::Step(East));
    cur.advance_time(900).unwrap();
    assert_eq!(cur.monsters().len(), 1);
    assert_eq!(cur.monster_origin(&cur.monsters()[0]), ("valley", 0));

    // Walk to the east edge of frontier/1/0 and pull the migrant into frontier/2/0 (drift 2).
    while cur.player().x < 23 {
        assert_eq!(cur.apply(Action::Step(East)), Outcome::Moved);
    }
    while cur.monsters()[0].position.x < 17 {
        cur.apply(Action::Wait);
    }
    cur.enter_zone_at("frontier/2/0", Some(open()), p(0))
        .unwrap();
    assert_eq!(cur.approaching_monsters(), 1);
    cur.apply(Action::Step(East));
    cur.advance_time(1200).unwrap();
    assert_eq!(cur.monsters().len(), 1);
    assert_eq!(cur.monster_origin(&cur.monsters()[0]), ("valley", 0));

    // A third surface hop (`frontier/2/0 -> frontier/3/0`, drift 3 > 2) is capped.
    while cur.player().x < 23 {
        assert_eq!(cur.apply(Action::Step(East)), Outcome::Moved);
    }
    while cur.monsters()[0].position.x < 17 {
        cur.apply(Action::Wait);
    }
    cur.enter_zone_at("frontier/3/0", Some(open()), p(0))
        .unwrap();
    assert_eq!(
        cur.approaching_monsters(),
        0,
        "surface pursuit must not chain past 2 regions from origin"
    );

    // Pre-wave 0.209.0 retains the legacy 24-tile pursuit radius.
    let mut old = make(
        crt_core::Wave::of_release("0.209.0").unwrap(),
        &[(10, "hunter")],
    );
    old.enter_zone_at("frontier/1/0", Some(open()), p(0))
        .unwrap();
    assert_eq!(old.approaching_monsters(), 1);
}
