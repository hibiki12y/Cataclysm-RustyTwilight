//! Use the normal BN catalog, mount actions, gate transfer and restore code.
use super::*;
use crate::catalog::checkout::data;
use crate::{
    character::CharacterProfile, Calendar, Direction, FieldKind, GeneratedMap, MapSpec, Outcome,
    Spawn, SpawnKind, Survivor,
};
use serde_json::{json, Value};

const EAST: &str = "frontier/1/0";
const HOME: Point = Point { x: 4, y: 1 };
const FAR: Point = Point { x: 0, y: 1 };

fn region(terrain: &str, animal: Option<Point>) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".....","x....","....."],"fill_ter":"t_floor","terrain":{"x":terrain}
    }))
    .unwrap();
    let spawns = animal
        .into_iter()
        .map(|position| Spawn::new(SpawnKind::Monster, "mon_horse", position, 1))
        .collect();
    World::from_frontier(
        GeneratedMap {
            map: spec.build(data()).unwrap(),
            spawns,
        },
        42,
        Point { x: 3, y: 1 },
    )
    .unwrap()
}

fn initial(travel: bool) -> World<'static> {
    let mut w = region("t_floor", Some(HOME));
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 0);
    profile.skills.insert("survival".into(), 1);
    w.enable_training(&profile).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_needs().unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(42).unwrap();
    let calendar = Calendar::new(0, 12, 30).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(calendar, 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.enable_animal_mounts(175).unwrap();
    w.enable_animal_care().unwrap();
    if travel {
        w.enable_mounted_travel().unwrap();
    }
    for name in ["cattlefodder", "horse_tack"] {
        let id = w.place_single_by_id(HOME, name).unwrap();
        assert!(matches!(w.pickup(id), Outcome::PickedUp(_)));
    }
    w
}

fn ride(mut w: World<'static>) -> World<'static> {
    w.feed_animal(Direction::East).unwrap();
    w.toggle_animal_tack(Direction::East).unwrap();
    w.mount_animal(Direction::East).unwrap();
    w
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World) -> World<'static> {
    let mut restored = initial(true);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |id| {
            assert_eq!(id, EAST);
            Ok(region("t_floor", None))
        })
        .unwrap();
    assert_eq!(state(w), state(&restored));
    restored
}

/// Change maps twice with the same horse. Stop to remove its tack on the
/// far side, save while dismounted, remount, and check the original slot.
#[test]
fn mounted_travel_preserves_the_original_horse_and_gear_after_a_round_trip() {
    let mut w = ride(initial(true));
    let index = w.ridden_index().unwrap();
    w.zombies[index].hp -= 13;
    let info = w.animal_care(w.ridden_animal().unwrap()).unwrap();
    let tack = info.tack_id.unwrap();
    let origin = w.monster_origin(w.ridden_animal().unwrap()).1;
    let hp = w.ridden_animal().unwrap().hp;
    let weight = info.weight_mg;
    let start = w.elapsed_moves();
    let cost = w
        .ride_across_boundary(EAST, Some(region("t_floor", None)), FAR)
        .unwrap();
    assert_eq!(cost, 12);
    w.advance_travel(cost).unwrap();
    assert_eq!(w.elapsed_moves(), start + 12);
    assert!(w.zones.parked["valley"].monsters.is_empty());
    let mut w = reload(&w);
    assert_eq!(
        w.monster_origin(w.ridden_animal().unwrap()),
        ("valley", origin)
    );
    assert_eq!(w.player(), FAR);
    w.dismount_animal(Direction::East).unwrap();
    w.toggle_animal_tack(Direction::West).unwrap();
    assert_eq!(w.instance(tack).unwrap().position, None);
    let mut w = reload(&w);
    w.toggle_animal_tack(Direction::West).unwrap();
    w.mount_animal(Direction::West).unwrap();
    let cost = w.ride_across_boundary("valley", None, HOME).unwrap();
    w.advance_travel(cost).unwrap();
    let w = reload(&w);
    let horse = w.ridden_animal().unwrap();
    assert_eq!(
        (horse.hp, horse.position, horse.spawn_index),
        (hp, HOME, origin)
    );
    assert_eq!(w.monster_origin(horse), ("valley", origin));
    let returned = w.animal_care(horse).unwrap();
    assert_eq!((returned.weight_mg, returned.tack_id), (weight, Some(tack)));
    assert!(returned.tame && returned.well_fed_seconds < info.well_fed_seconds);
    assert!(w.zones.parked[EAST].monsters.is_empty());
    assert_eq!(w.monsters().len(), 1);
}

/// Failed destinations must leave no orphan animal or registered map.
/// Include wrong edges, a resident actor, deep water and pre-travel rules.
#[test]
fn mounted_travel_rejects_illegal_boundaries_without_changing_either_actor() {
    let mut w = ride(initial(true));
    let before = state(&w);
    for (id, terrain, at, actor) in [
        (EAST, "t_floor", FAR, Some(FAR)),
        (EAST, "t_water_dp", FAR, None),
        (EAST, "t_wall", FAR, None),
        (EAST, "t_floor", HOME, None),
        ("frontier/2/0", "t_floor", FAR, None),
        ("level/0/0/-1", "t_floor", FAR, None),
    ] {
        assert!(
            w.ride_across_boundary(id, Some(region(terrain, actor)), at)
                .is_err(),
            "{id} {terrain}"
        );
        assert_eq!(state(&w), before);
    }
    assert!(w
        .enter_zone_at(EAST, Some(region("t_floor", None)), FAR)
        .is_err());
    let mut old = ride(initial(false));
    let prior = state(&old);
    assert!(old
        .ride_across_boundary(EAST, Some(region("t_floor", None)), FAR)
        .is_err());
    assert_eq!(state(&old), prior);
    let mut fresh = initial(false);
    assert!(fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// The landing web catches the mount first. The reverse gate cannot be
/// used to evade it, and a later fatal burn must drop the same saddle once.
#[test]
fn mounted_travel_keeps_landing_webs_and_death_on_the_destination_map() {
    let mut w = ride(initial(true));
    let tack = w
        .animal_care(w.ridden_animal().unwrap())
        .unwrap()
        .tack_id
        .unwrap();
    let cost = w
        .ride_across_boundary(EAST, Some(region("t_floor", None)), FAR)
        .unwrap();
    w.advance_travel(cost).unwrap();
    w.add_field(FAR, FieldKind::Web, 3).unwrap();
    let cost = w.ride_across_boundary("valley", None, HOME).unwrap();
    w.advance_travel(cost).unwrap();
    let mut w = reload(&w);
    let cost = w.ride_across_boundary(EAST, None, FAR).unwrap();
    w.advance_travel(cost).unwrap();
    assert_eq!((w.webbed(), w.mount_webbed()), (0, 3));
    let before = state(&w);
    assert!(w.ride_across_boundary("valley", None, HOME).is_err());
    assert_eq!(state(&w), before);
    let mut w = reload(&w);
    w.add_field(FAR, FieldKind::Fire, 3).unwrap();
    let i = w.ridden_index().unwrap();
    w.zombies[i].hp = 1;
    w.advance_time(100).unwrap();
    assert!(!w.is_riding());
    let w = reload(&w);
    assert!(w.monsters().is_empty());
    assert_eq!(w.instance(tack).unwrap().position, Some(FAR));
    assert_eq!(
        w.instances()
            .filter(|it| w.item_id(it.kind) == "horse_tack")
            .count(),
        1
    );
    assert_eq!(w.corpses().next().unwrap().position, FAR);
}

/// A real dissector at the far gate must strike the animal only once.
/// Reload on that trap and verify the same wounded horse can return.
#[test]
fn mounted_travel_charges_a_landing_trap_to_the_live_mount() {
    let mut start = initial(true);
    start.enable_ranged().unwrap();
    start.enable_traps(8).unwrap();
    let armed = || {
        let mut area = region("t_floor", None);
        area.map.initial_traps.push(crate::TrapPlacement {
            position: FAR,
            id: "tr_dissector",
        });
        area
    };
    let mut w = ride(start.clone());
    let health = w.hp();
    let horse = w.ridden_animal().unwrap().hp;
    let cost = w.ride_across_boundary(EAST, Some(armed()), FAR).unwrap();
    w.advance_travel(cost).unwrap();
    assert_eq!(w.hp(), health);
    let wound = w.ridden_animal().unwrap().hp;
    assert!(wound < horse);
    assert_eq!(
        w.trap_event().unwrap().monster.as_deref(),
        Some("mon_horse")
    );
    let mut restored = start.clone();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(armed()))
        .unwrap();
    assert_eq!(state(&w), state(&restored));
    let cost = restored.ride_across_boundary("valley", None, HOME).unwrap();
    restored.advance_travel(cost).unwrap();
    start
        .restore_snapshot(&restored.snapshot().unwrap(), |_| Ok(armed()))
        .unwrap();
    assert_eq!(start.ridden_animal().unwrap().hp, wound);
    assert_eq!(start.hp(), health);
}

/// What: mounting an animal that stands on a passable vehicle tile is refused
/// on the current wave.
/// Why: `vehicles/save.rs` rejects saves where the rider overlaps a vehicle.
/// How: spawn a passable vehicle frame on `HOME` beside the survivor and call
/// `mount_animal(Direction::East)`.
#[test]
fn cannot_mount_animal_on_vehicle_tile() {
    for wave in [
        crate::Wave::CURRENT,
        crate::Wave::of_release("0.209.0").unwrap(),
    ] {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".......",".......","......."],"fill_ter":"t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 2, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        let survivor = Survivor::new(data());
        w.set_survivor(survivor).unwrap();
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("survival".into(), 1);
        w.enable_training(&profile).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_needs().unwrap();
        w.enable_monster_tactics().unwrap();
        w.enable_advanced_tactics().unwrap();
        w.enable_lifecycle(42).unwrap();
        let calendar = Calendar::new(0, 12, 30).unwrap();
        w.enable_senses(calendar).unwrap();
        w.enable_mobility(0).unwrap();
        w.enable_environment(calendar, 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        w.enable_web_fields().unwrap();
        w.enable_animal_mounts(175).unwrap();
        w.enable_animal_care().unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), calendar)
            .unwrap();
        let bike = Point { x: 4, y: 1 };
        let seat = Point { x: 3, y: 1 };
        w.spawn_vehicle("bicycle_plastic", bike, Direction::East, 0)
            .unwrap();
        w.spawn_monster(Point { x: 0, y: 0 }, "mon_horse").unwrap();
        w.zombies.last_mut().unwrap().position = seat;
        assert!(w.vehicle_at(seat).is_some());
        let err = w.mount_animal(Direction::East).unwrap_err().to_string();
        assert!(err.contains("animal out of reach"), "{err}");
        assert!(!w.is_riding());
    }
}
