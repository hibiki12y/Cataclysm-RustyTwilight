use super::*;
use crate::catalog::checkout::checkout as source;
use crate::{
    community::{CommunityCatalog, NpcAction},
    overmap::{Frontier, RegionCoord},
    vehicles::VehicleAction::{Board, Brake, Drive, Exit, Start, Store},
    Calendar, Cell,
    Direction::East,
    Map, Survivor, TrapPlacement, WorldSnapshot,
};
use serde_json::{json, Value};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn plain(size: u16, start: Point, traps: &[(Point, &'static str)]) -> World<'static> {
    let data = &source().0;
    let cell = Cell {
        terrain: data.terrain("t_pavement").unwrap(),
        furniture: None,
    };
    let mut map = Map::from_cells(data, size, size, vec![cell; usize::from(size).pow(2)]);
    for &(position, id) in traps {
        assert!(data.trap(id).is_some());
        map.initial_traps.push(TrapPlacement { position, id });
    }
    let mut w = World::new(map, start).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w
}
fn enable(w: &mut World<'_>, seed: u64, modern: bool) {
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.enable_vehicles(source().0.vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w.enable_traps(seed).unwrap();
    if modern {
        w.enable_vehicle_hazards(seed).unwrap();
    }
}
fn bike(pos: Point, trap: &'static str, seed: u64, modern: bool) -> World<'static> {
    let mut w = plain(32, p(9, 9), &[(pos, trap)]);
    enable(&mut w, seed, modern);
    w.spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
    w
}
fn start(w: &mut World<'_>) {
    w.vehicle_action(1, Board).unwrap();
    w.vehicle_action(1, Start).unwrap();
}
fn drive(w: &mut World<'_>, throttle: i8) -> u8 {
    w.vehicle_action(1, Drive { steer: 0, throttle })
        .unwrap()
        .moved
}
fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reload(mut initial: World<'static>, w: &World<'_>) -> World<'static> {
    let input = serde_json::from_value(save(w)).unwrap();
    initial
        .restore_snapshot(&input, |_| unreachable!())
        .unwrap();
    assert_eq!(save(&initial), save(w));
    initial
}

/// Run over the same nail board under two campaign revisions. Only the
/// enabled wheel breaks. A stranded rider can leave and recover real cargo.
#[test]
fn punctures_stop_the_actual_wheel_and_preserve_legacy_drives() {
    let pos = p(12, 10);
    for modern in [false, true] {
        let initial = bike(pos, "tr_nailboard", 42, modern);
        let mut w = initial.clone();
        let item = w.place_single_by_id(p(10, 9), "rock").unwrap();
        w.vehicle_action(1, Store(item)).unwrap();
        start(&mut w);
        assert!(w.wheel_hit().is_none());
        let before = w.vehicle(1).unwrap().clone();
        assert_eq!(drive(&mut w, 1), 1);
        let mut w = reload(initial, &w);
        let v = w.vehicle(1).unwrap();
        assert_eq!(v.cargo, [item]);
        assert!(w.cargo_item(item).is_some());
        if !modern {
            assert_eq!(v.speed, 1);
            assert_eq!(v.parts, before.parts);
            assert!(w.wheel_hit().is_none());
            continue;
        }
        let hit = w.wheel_hit().unwrap();
        assert_eq!((hit.position, hit.before, hit.after), (pos, 40, 0));
        assert_eq!(v.parts[hit.part].part, "wheel_bicycle");
        assert_eq!(v.parts.iter().filter(|p| p.hp == 0).count(), 1);
        assert_eq!(w.vehicle_speed_limit(1), Some(0));
        assert_eq!((v.speed, v.engine_on), (0, false));
        assert_eq!(w.known_trap(pos).unwrap().id, "tr_nailboard");
        w.vehicle_action(1, Start).unwrap();
        let stopped = save(&w);
        assert!(w
            .vehicle_action(
                1,
                Drive {
                    steer: 0,
                    throttle: 1
                }
            )
            .is_err());
        assert_eq!(save(&w), stopped);
        w.vehicle_action(1, super::super::VehicleAction::Stop)
            .unwrap();
        w.vehicle_action(1, Exit).unwrap();
        assert!(w.boarded_vehicle().is_none());
        assert!(w.wheel_hit().is_none());
        assert_eq!(w.vehicle(1).unwrap().cargo, [item]);
    }
}

/// Hit an intermediate square at speed, brake through a second wheel lane
/// and rotate in place. The first broken wheel interrupts further travel.
#[test]
fn every_paid_wheel_square_counts_in_both_directions_and_turns() {
    let mut fast = bike(p(15, 10), "tr_caltrops", 42, true);
    start(&mut fast);
    assert_eq!(drive(&mut fast, 1), 1);
    assert_eq!(drive(&mut fast, 1), 2);
    assert_eq!(drive(&mut fast, 1), 1);
    assert_eq!(fast.player(), p(14, 10));
    let mut reverse = bike(p(8, 10), "tr_beartrap", 42, true);
    start(&mut reverse);
    drive(&mut reverse, -1);
    let hit = reverse.wheel_hit().unwrap();
    assert_eq!(
        reverse.vehicle(1).unwrap().parts[hit.part].part,
        "wheel_bicycle_rear"
    );
    assert_eq!(
        reverse
            .instances()
            .filter(|it| reverse.item_id(it.kind) == "beartrap" && it.position == Some(p(8, 10)))
            .count(),
        1
    );
    assert!(reverse.known_trap(p(8, 10)).is_none());
    let mut turn = bike(p(11, 11), "tr_nailboard", 42, true);
    start(&mut turn);
    let report = turn
        .vehicle_action(
            1,
            Drive {
                steer: 1,
                throttle: 1,
            },
        )
        .unwrap();
    assert_eq!(report.moved, 0);
    assert_eq!(turn.wheel_hit().unwrap().position, p(11, 11));
    let mut brake = bike(p(18, 10), "tr_nailboard", 42, true);
    start(&mut brake);
    for _ in 0..3 {
        drive(&mut brake, 1);
    }
    assert_eq!(brake.vehicle_action(1, Brake).unwrap().moved, 1);
    assert_eq!(brake.wheel_hit().unwrap().position, p(18, 10));
}

/// A stationary wheel and the driver's seat cannot trip an alarm under
/// the frame. Sound comes from the front tire only after it moves there.
#[test]
fn stationary_parts_never_press_a_wheel_switch() {
    let mut w = bike(p(11, 10), "tr_can_alarm", 42, true);
    start(&mut w);
    drive(&mut w, 1);
    assert!(w.wheel_hit().is_none());
    w.vehicle_action(1, Brake).unwrap();
    assert!(w.wheel_hit().is_none());
    let mut w = bike(p(12, 10), "tr_can_alarm", 42, true);
    start(&mut w);
    drive(&mut w, 1);
    assert_eq!(w.sound_at(p(12, 10)), 48);
    assert_eq!(w.wheel_hit().unwrap().after, 40);
    assert_eq!(w.vehicle(1).unwrap().speed, 1);
}

/// The first barrel swaps the placed id. The successor is reconstructed
/// once, and forged wheel ids, unsupported motion and swaps fail atomically.
#[test]
fn shotgun_replacements_and_wheel_feedback_are_checked_on_load() {
    let position = p(12, 10);
    let (initial, w) = (0..12)
        .find_map(|seed| {
            let initial = bike(position, "tr_shotgun_2", seed, true);
            let mut w = initial.clone();
            start(&mut w);
            drive(&mut w, 1);
            w.wheel_hit().is_some().then_some((initial, w))
        })
        .unwrap();
    let w = reload(initial.clone(), &w);
    assert_eq!(w.known_trap(position).unwrap().id, "tr_shotgun_2_1");
    let mut fresh = initial;
    let before = save(&fresh);
    for n in 0..8 {
        let mut input = save(&w);
        match n {
            0 => input["traps"]["areas"]["valley"]["replaced"][0][1] = json!("tr_landmine"),
            1 => input["traps"]["wheels"]["last"]["after"] = json!(1),
            2 => input["traps"]["wheels"]["last"]["part"] = json!(0),
            3 => input["traps"]["wheels"]["last"]["exploded"] = json!(true),
            4 => input["traps"]["wheels"] = Value::Null,
            5 => input["traps"]["wheels"]["last"]["position"]["y"] = json!(5),
            6 => input["traps"]["wheels"]["last"]["vehicle"] = json!(0),
            _ => {
                input["vehicles"]["vehicles"][0]["speed"] = json!(1);
                input["vehicles"]["vehicles"][0]["engine_on"] = json!(true);
            }
        }
        let forged: WorldSnapshot = serde_json::from_value(input).unwrap();
        assert!(
            fresh.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{n}"
        );
        assert_eq!(save(&fresh), before);
    }
}

/// A mine uses the legacy 1,000-power explosion, hits the rider and a nearby
/// monster, and holds its corpse and loot across a terminal save.
#[test]
fn a_wheel_mine_can_end_the_trip_without_losing_bodies_or_cargo() {
    let mut initial = bike(p(12, 10), "tr_landmine_buried", 42, true);
    initial
        .spawn_monster(p(13, 10), "mon_zombie_crawler")
        .unwrap();
    let mut w = initial.clone();
    let item = w.place_single_by_id(p(10, 9), "rock").unwrap();
    w.vehicle_action(1, Store(item)).unwrap();
    start(&mut w);
    let before = w.elapsed_moves();
    drive(&mut w, 1);
    assert_eq!(w.elapsed_moves(), before + 100);
    assert_eq!(w.hp(), 0);
    assert!(w.wheel_hit().unwrap().exploded);
    assert_eq!(w.kills(), 1);
    assert!(w.monsters().is_empty());
    assert!(
        w.vehicle(1)
            .unwrap()
            .parts
            .iter()
            .filter(|p| p.hp == 0)
            .count()
            > 1
    );
    assert_eq!(w.vehicle(1).unwrap().cargo, [item]);
    let w = reload(initial, &w);
    assert_eq!(w.kills(), 1);
    assert!(w.cargo_item(item).is_some());
}

fn people(w: &mut World<'_>) {
    let catalog = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_community(&catalog).unwrap();
}

/// A car crossing either half of a shared road gate never splits across
/// maps. Its occupied seat, stored rock and damaged wheel survive reload.
#[test]
fn departure_and_arrival_keep_driver_cargo_and_passenger_together() {
    for departure in [true, false] {
        let opening = [(p(116, 59), "tr_nailboard")];
        let map = plain(24, p(15, 15), &[]);
        let gate = Frontier::new(42)
            .entry(RegionCoord::new(1, 0), map.map(), East)
            .unwrap();
        let arriving = [(p(2, gate.y - 1), "tr_nailboard")];
        let mut initial = plain(120, p(117, 58), if departure { &opening } else { &[] });
        enable(&mut initial, 42, true);
        people(&mut initial);
        let mut w = initial.clone();
        let neighbor = || plain(24, p(15, 15), if departure { &[] } else { &arriving });
        w.enter_zone("frontier/1/0", Some(neighbor())).unwrap();
        w.enter_zone("valley", None).unwrap();
        w.spawn_vehicle("car", p(117, 60), East, 50).unwrap();
        let friend = w.spawn_npc("friend", p(116, 58)).unwrap();
        w.interact_npc(friend, NpcAction::Follow).unwrap();
        let item = w.place_single_by_id(p(118, 58), "rock").unwrap();
        w.vehicle_action(1, Store(item)).unwrap();
        start(&mut w);
        let report = Frontier::new(42)
            .drive_vehicle(&mut w, &source().1, 0, 1)
            .unwrap();
        assert_eq!(report.edge, Some(East));
        assert_eq!(report.moved, if departure { 0 } else { 6 });
        let zone = if departure { "valley" } else { "frontier/1/0" };
        assert_eq!(w.active_zone(), zone);
        let v = w.boarded_vehicle().unwrap();
        assert_eq!(v.zone, zone);
        assert_eq!(v.cargo, [item]);
        assert_eq!(v.speed, 0);
        assert!(!v.engine_on);
        assert_eq!(w.wheel_hit().unwrap().zone, zone);
        assert_eq!(w.vehicle_speed_limit(1), Some(1));
        assert_eq!(w.npc(friend).unwrap().zone, zone);
        assert!(w.is_vehicle_passenger(friend));
        initial
            .restore_snapshot(&serde_json::from_value(save(&w)).unwrap(), |_| {
                Ok(neighbor())
            })
            .unwrap();
        assert_eq!(save(&initial), save(&w));
        if !departure {
            initial.vehicle_action(1, Start).unwrap();
            assert_eq!(drive(&mut initial, 1), 1);
            assert_eq!(initial.boarded_vehicle().unwrap().speed, 1);
            // The board stays where the front wheel encountered it. Two
            // steps later the rear wheel catches it on the same side.
            assert_eq!(drive(&mut initial, 1), 1);
            assert_eq!(initial.boarded_vehicle().unwrap().speed, 0);
            let rear = initial.wheel_hit().unwrap();
            assert_eq!(rear.position, arriving[0].0);
            assert_ne!(rear.part, w.wheel_hit().unwrap().part);
            assert_eq!(initial.vehicle_speed_limit(1), Some(0));
        }
    }
}

/// A blocked lane aborts the crossing before the departure wheel can
/// consume its trap, fuel or contact roll. The previous checkpoint survives.
#[test]
fn rejected_road_does_not_charge_or_trigger_the_departure_wheel() {
    let mut w = plain(120, p(117, 58), &[(p(116, 59), "tr_beartrap")]);
    enable(&mut w, 42, true);
    let mut next = plain(24, p(15, 15), &[]);
    let gate = Frontier::new(42)
        .entry(RegionCoord::new(1, 0), next.map(), East)
        .unwrap();
    next.spawn_monster(p(2, gate.y - 1), "mon_zombie").unwrap();
    w.enter_zone("frontier/1/0", Some(next)).unwrap();
    w.enter_zone("valley", None).unwrap();
    w.spawn_vehicle("car", p(117, 60), East, 50).unwrap();
    start(&mut w);
    let before = save(&w);
    assert!(Frontier::new(42)
        .drive_vehicle(&mut w, &source().1, 0, 1)
        .is_err());
    assert_eq!(save(&w), before);
}

/// A rear tire detonates beside an occupied seat. The follower stays a
/// single NPC and a dead passenger never occupies a restored seat.
#[test]
fn passengers_take_blast_damage_at_their_new_seat() {
    let mut initial = plain(32, p(10, 8), &[(p(8, 9), "tr_landmine")]);
    enable(&mut initial, 42, true);
    people(&mut initial);
    let mut w = initial.clone();
    w.spawn_vehicle("car", p(10, 10), East, 50).unwrap();
    let rider = w.spawn_npc("friend", p(9, 8)).unwrap();
    w.interact_npc(rider, NpcAction::Follow).unwrap();
    start(&mut w);
    let before = w.npc(rider).unwrap().clone();
    assert!(w.is_vehicle_passenger(rider));
    drive(&mut w, 1);
    assert!(w.wheel_hit().unwrap().exploded);
    let after = w.npc(rider).unwrap();
    assert_eq!(after.position.x, before.position.x + 1);
    assert!(
        after.hp < before.hp,
        "{:?} -> {:?}",
        before.position,
        after.position
    );
    assert_eq!(after.alive(), w.is_vehicle_passenger(rider));
    let w = reload(initial, &w);
    assert_eq!(w.npcs().count(), 1);
}

/// Inspect all native definitions and pin the two legacy damage channels.
/// An armor rating blocks the fragment and pressure independently.
#[test]
fn native_wheel_data_and_legacy_explosion_values() {
    let data = &source().0;
    assert_eq!(
        data.traps().filter(|t| t.vehicle_data.is_some()).count(),
        30
    );
    let mine = data
        .trap("tr_landmine")
        .unwrap()
        .vehicle_data
        .as_ref()
        .unwrap();
    let stats = explosion(mine);
    assert_eq!(
        (
            stats.damage,
            stats.radius,
            stats.fragment_damage,
            stats.fragment_range
        ),
        (133, 1, 133, 2)
    );
    let gun = data
        .trap("tr_shotgun_2")
        .unwrap()
        .vehicle_data
        .as_ref()
        .unwrap();
    assert_eq!(gun.set_trap.as_deref(), Some("tr_shotgun_2_1"));
    assert_eq!(gun.chance, 70);
    let parts = data.vehicle_catalog().unwrap().parts();
    let (id_of_armor, armor) = parts
        .iter()
        .find(|(_, d)| d.flags.contains("ARMOR") && d.bullet_resist > 33 && d.bash_resist > 0)
        .unwrap();
    let mut w = plain(24, p(1, 1), &[]);
    enable(&mut w, 1, true);
    let id = w.spawn_vehicle("bicycle", p(12, 12), East, 0).unwrap();
    let mut v = w.vehicle(id).unwrap().clone();
    v.parts = vec![VehiclePart::new(id_of_armor, [0, 0], armor.durability)];
    let cars = data.vehicle_catalog().unwrap();
    w.strike_part(&mut v, cars, 0, Blow::new(DamageType::Bullet, 33, 0));
    assert_eq!(v.parts[0].hp, armor.durability);
    w.strike_part(&mut v, cars, 0, Blow::new(DamageType::Bash, 133, 0));
    assert_eq!(
        v.parts[0].hp,
        armor
            .durability
            .saturating_sub(133u16.saturating_sub(armor.bash_resist))
    );
}

/// A working TRAP_PROOF module shields its own square. Breaking that
/// module restores the ordinary tire contact without changing the trap.
#[test]
fn trap_proof_is_local_and_requires_a_working_part() {
    let parts = source().0.vehicle_catalog().unwrap().parts();
    let (id, def) = parts
        .iter()
        .find(|(_, d)| d.flags.contains("TRAP_PROOF"))
        .unwrap();
    for active in [true, false] {
        let mut w = bike(p(12, 10), "tr_landmine", 42, true);
        w.vehicle_mut(1).parts.push(VehiclePart::new(
            id,
            [1, 0],
            if active { def.durability } else { 0 },
        ));
        w.refresh_vehicle_sight();
        start(&mut w);
        drive(&mut w, 1);
        assert_eq!(w.wheel_hit().is_none(), active);
        assert_eq!(w.hp() > 0, active);
    }
}

/// A leading wheel crosses a mine directly on the destination line. At
/// contact the driver's seat is still on the departure side of the gate.
#[test]
fn a_seam_blast_hits_the_triggering_mount_at_the_instant_of_contact() {
    let plan = Frontier::new(42);
    let mut initial = plain(120, p(117, 58), &[]);
    enable(&mut initial, 42, true);
    let mut w = initial.clone();
    let gate = plan
        .entry(
            RegionCoord::new(1, 0),
            plain(24, p(15, 15), &[]).map(),
            East,
        )
        .unwrap();
    let contact = p(0, gate.y - 1);
    let neighbor = || plain(24, p(15, 15), &[(contact, "tr_landmine")]);
    w.enter_zone("frontier/1/0", Some(neighbor())).unwrap();
    w.enter_zone("valley", None).unwrap();
    w.spawn_vehicle("car", p(117, 60), East, 50).unwrap();
    start(&mut w);
    let before = w.hp();
    let report = plan.drive_vehicle(&mut w, &source().1, 0, 1).unwrap();
    let hit = w.wheel_hit().unwrap();
    assert_eq!(report.edge, Some(East));
    assert_eq!(hit.position, contact);
    assert!(hit.exploded && hit.after < hit.before);
    assert_eq!(w.boarded_vehicle().unwrap().speed, 0);
    assert_eq!(w.hp(), before);
    initial
        .restore_snapshot(&serde_json::from_value(save(&w)).unwrap(), |_| {
            Ok(neighbor())
        })
        .unwrap();
    assert_eq!(save(&initial), save(&w));
}

/// A tool deployed beside a real bicycle must use the ordinary wheel path.
/// Restore the first shot with the original setup and the second barrel intact.
#[test]
fn deployment_shotgun_becomes_a_wheel_hazard_and_survives_reload() {
    let mut w = plain(32, p(11, 9), &[]);
    // Seed 8 fires the 70% shot on the first contact.
    enable(&mut w, 8, true);
    let data = &source().0;
    w.enable_trap_deployment(data.recipe_catalog().unwrap())
        .unwrap();
    w.spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
    let id = w
        .give_starting_item(data.item_kind("shotgun_trap").unwrap())
        .unwrap();
    let initial = w.clone();
    let pos = p(12, 10);
    assert!(w.deploy_trap(p(11, 10), id, false).is_err());
    assert_eq!(save(&w), save(&initial));
    assert_eq!(w.deploy_trap(pos, id, false).unwrap(), Some(pos));
    let mut w = reload(initial.clone(), &w);
    start(&mut w);
    assert_eq!(drive(&mut w, 1), 1);
    let w = reload(initial, &w);
    let hit = w.wheel_hit().unwrap();
    assert_eq!(hit.position, pos);
    assert_eq!(hit.identified.as_deref(), Some("tr_shotgun_2"));
    assert_eq!(w.known_trap(pos).unwrap().id, "tr_shotgun_2_1");
    assert!(w.instance(id).is_none());
}

/// Board a real car and a bicycle. Only the car has a roof and four
/// enclosing sides. Remove its roof and recheck the same occupied square.
#[test]
fn a_roof_and_four_sides_change_fire_and_gas_contact() {
    use crate::FieldKind::{Acid, Fire, Smoke, ToxicGas};
    for (name, start, covered) in [("car", p(10, 8), true), ("bicycle", p(9, 9), false)] {
        let mut w = plain(32, start, &[]);
        enable(&mut w, 42, true);
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.enable_thermoregulation().unwrap();
        w.enable_hazard_fields().unwrap();
        let id = w.spawn_vehicle(name, p(10, 10), East, 0).unwrap();
        w.vehicle_action(id, Board).unwrap();
        for kind in [Fire, Acid, Smoke, ToxicGas] {
            w.add_field(w.player(), kind, 2).unwrap();
        }
        assert_eq!(w.field_exposure(Acid), 0);
        assert_eq!(w.field_exposure(Fire), u8::from(!covered));
        for kind in [Smoke, ToxicGas] {
            assert_eq!(w.field_exposure(kind), if covered { 0 } else { 2 });
        }
        if covered {
            w.advance_time(100).unwrap();
            assert_eq!(w.damage_taken(), 0);
            assert_eq!(w.exposure().unwrap().poison, 0);
            w.vehicle_mut(id)
                .parts
                .iter_mut()
                .find(|part| part.offset == [0, 0] && part.part == "roof")
                .unwrap()
                .hp = 0;
            w.refresh_vehicle_sight();
            assert_eq!(w.field_exposure(Fire), 1);
            assert_eq!(w.field_exposure(Smoke), 2);
            assert_eq!(w.field_exposure(Acid), 0);
        }
        w.advance_time(100).unwrap();
        assert!(w.damage_taken() > 0);
        assert_eq!(w.exposure().unwrap().poison, 4);
    }
}

/// A parked saddle shields its rider while leaving the web intact. Drive
/// across two squares in one command to verify both contacts tear the silk.
#[test]
fn only_moving_riders_tear_webs() {
    use crate::FieldKind::Web;
    let mut w = plain(32, p(9, 9), &[]);
    enable(&mut w, 42, true);
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_web_fields().unwrap();
    w.spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
    start(&mut w);
    let seat = w.player();
    w.add_field(seat, Web, 2).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.field_exposure(Web), 0);
    assert_eq!(w.field_at(seat, Web), 2);
    assert_eq!(drive(&mut w, 1), 1);
    let along = w.player().neighbor(East).unwrap();
    let end = along.neighbor(East).unwrap();
    w.add_field(along, Web, 2).unwrap();
    w.add_field(end, Web, 3).unwrap();
    assert_eq!(drive(&mut w, 1), 2);
    assert_eq!(w.player(), end);
    assert_eq!(w.field_at(along, Web), 0);
    assert_eq!(w.field_at(end, Web), 0);
    assert_eq!(w.webbed(), 0);
}

/// A trapped recruit stays on foot. A seated passenger leaves stationary
/// silk intact, tears it along each drive step and can be caught on exit.
#[test]
fn resident_webs_distinguish_passengers_from_followers_on_foot() {
    use crate::FieldKind::Web;
    let mut initial = plain(32, p(10, 8), &[]);
    enable(&mut initial, 42, true);
    people(&mut initial);
    initial.enable_environment(Calendar::default(), 2).unwrap();
    initial.enable_thermoregulation().unwrap();
    initial.enable_hazard_fields().unwrap();
    initial.enable_web_fields().unwrap();
    initial.enable_resident_webs().unwrap();
    let mut w = initial.clone();
    w.spawn_vehicle("car", p(10, 10), East, 50).unwrap();
    let rider = w.spawn_npc("friend", p(9, 8)).unwrap();
    w.interact_npc(rider, NpcAction::Follow).unwrap();
    let mut trapped = w.clone();
    trapped.add_field(p(9, 8), Web, 3).unwrap();
    trapped.vehicle_action(1, Board).unwrap();
    assert!(!trapped.is_vehicle_passenger(rider));
    assert_eq!(trapped.npc(rider).unwrap().webbed, 3);
    start(&mut w);
    assert!(w.is_vehicle_passenger(rider));
    let seat = w.npc(rider).unwrap().position;
    w.add_field(seat, Web, 2).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.field_at(seat, Web), 2);
    assert_eq!(w.npc(rider).unwrap().webbed, 0);
    assert_eq!(drive(&mut w, 1), 1);
    let along = w.npc(rider).unwrap().position.neighbor(East).unwrap();
    let end = along.neighbor(East).unwrap();
    w.add_field(along, Web, 1).unwrap();
    w.add_field(end, Web, 3).unwrap();
    assert_eq!(drive(&mut w, 1), 2);
    assert_eq!(w.npc(rider).unwrap().position, end);
    assert_eq!(w.field_at(along, Web), 0);
    assert_eq!(w.field_at(end, Web), 0);
    assert_eq!(w.npc(rider).unwrap().webbed, 0);
    w.vehicle_action(1, Brake).unwrap();
    w.vehicle_action(1, crate::vehicles::VehicleAction::Stop)
        .unwrap();
    let mut preview = w.clone();
    preview.vehicle_action(1, Exit).unwrap();
    let exit = preview.npc(rider).unwrap().position;
    w.add_field(exit, Web, 3).unwrap();
    w.vehicle_action(1, Exit).unwrap();
    assert!(!w.is_vehicle_passenger(rider));
    assert_eq!(w.npc(rider).unwrap().webbed, 3);
    assert_eq!(w.field_at(exit, Web), 0);
    reload(initial, &w);
}

/// A weak wheel blast must leave a remotely powered freezer and lamp on.
/// Destroying their only battery outside the appliance's blast radius
/// must then turn both off immediately, including after a checkpoint.
#[test]
fn vehicle_network_blast_checks_the_supply_after_all_mounts_take_damage() {
    use crate::vehicles::VehicleAction::{ToggleCoolingAt, ToggleLights};
    let mut w = plain(32, p(9, 9), &[]);
    enable(&mut w, 42, true);
    w.enable_needs().unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w.enable_compartment_cooling().unwrap();
    w.enable_vehicle_cables().unwrap();
    let initial = w.clone();
    w.spawn_vehicle("bicycle", p(10, 10), East, 0).unwrap();
    let load = p(8, 9);
    let supply = p(8, 6);
    let data = source().0.vehicle_catalog().unwrap();
    let mut saved = save(&w);
    let cars = saved["vehicles"]["vehicles"].as_array_mut().unwrap();
    for (id, at, energy, names) in [
        (
            2,
            load,
            0,
            &["frame_vertical", "minifreezer", "headlight"][..],
        ),
        (3, supply, 10000, &["frame_vertical", "storage_battery"][..]),
    ] {
        let parts = names
            .iter()
            .map(|&part| {
                json!({
                    "part":part, "offset":[0,0], "hp":data.parts()[part].durability,
                    "fuel":null, "charges":0
                })
            })
            .collect::<Vec<_>>();
        cars.push(json!({"id":id,"prototype":"none","zone":w.active_zone(),
            "origin":at,"facing":East,"speed":0,"engine_on":false,"lights_on":false,
            "parts":parts,"cargo":[],"battery_j":energy,"folded_item":null}));
    }
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    let item = w
        .give_starting_item(source().0.item_kind("jumper_cable").unwrap())
        .unwrap();
    let link = w
        .vehicle_cable_options(2)
        .into_iter()
        .find(|o| o.item == item && o.other == 3)
        .unwrap();
    w.vehicle_cable_action(2, link).unwrap();
    w.vehicle_action(2, ToggleCoolingAt(1)).unwrap();
    w.vehicle_action(2, ToggleLights).unwrap();
    w.vehicle_action(1, Board).unwrap();
    let blast = |damage| ExplosionStats {
        damage,
        radius: 1,
        fuse: 0,
        fragment_damage: 0,
        fragment_range: 0,
        fragment_type: DamageType::Bullet,
        fragment_armor_percent: 300,
    };
    let charge = w.vehicle(3).unwrap().battery_j;
    assert!(charge > 145);
    w.wheel_blast(data, load, load, blast(1));
    assert!(w.vehicle(2).unwrap().lights_on);
    assert!(w.cargo_holds(2)[0].enabled);
    let mut w = reload(initial.clone(), &w);
    w.advance_time(100).unwrap();
    assert_eq!(w.vehicle(3).unwrap().battery_j, charge - 145);
    w.wheel_blast(data, supply, supply, blast(500));
    assert_eq!(w.vehicle_network_charge_j(2), Some(0));
    assert!(!w.vehicle(2).unwrap().lights_on);
    assert!(!w.cargo_holds(2)[0].enabled);
    reload(initial, &w);
}

/// What: floating watercraft report speed limit `4` (matching `drive.rs`)
/// instead of `0` (`No wheel support`), while dry-land boats and pre-gate
/// worlds keep `rolling_limit`.
/// Why: `pirate_ship` displayed `$ 바퀴 지지 불가` on the HUD because
/// `vehicle_speed_limit` skipped `is_watercraft_ready` (`#288`).
/// How: spawn `jetski` on `t_water_dp` (`Wave::CURRENT`), `t_water_sh`
/// (`Wave::CURRENT` vs `0.209.0`), and `t_pavement`, checking
/// `vehicle_speed_limit(1)`.
#[test]
fn floating_boat_reports_full_speed_limit_without_wheels() {
    let data = &source().0;
    let on_terrain = |terrain: &str, wave: crate::Wave| {
        let cell = Cell {
            terrain: data.terrain(terrain).unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 16, 16, vec![cell; 256]);
        let mut w = World::new(map, p(4, 4)).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        enable(&mut w, 42, true);
        w.spawn_vehicle("jetski", p(8, 8), East, 0).unwrap();
        w.vehicle_speed_limit(1)
    };
    assert_eq!(on_terrain("t_water_dp", crate::Wave::CURRENT), Some(4));
    assert_eq!(on_terrain("t_water_sh", crate::Wave::CURRENT), Some(4));
    assert_eq!(on_terrain("t_pavement", crate::Wave::CURRENT), Some(0));
    assert_eq!(
        on_terrain("t_water_sh", crate::Wave::of_release("0.209.0").unwrap()),
        Some(0)
    );
}
