//! Tow lines with the BN vehicles and the BN heavy duty tow cable: attach,
//! follow, snap, break, detach and cross a road seam.
use crt_core::{
    overmap::Frontier,
    vehicles::{CableOption, Vehicle, VehicleAction::*, VehicleCatalog},
    Calendar, Catalog, DamageType,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const CABLE: &str = "hd_tow_cable";

fn data() -> &'static Catalog {
    static C: OnceLock<(Catalog, crt_core::MapLibrary)> = OnceLock::new();
    &C.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap()
    })
    .0
}
fn maps() -> &'static crt_core::MapLibrary {
    static M: OnceLock<crt_core::MapLibrary> = OnceLock::new();
    M.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap().1
    })
}
fn cars() -> &'static VehicleCatalog {
    data().vehicle_catalog().unwrap()
}
fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn square(size: usize, player: Point, walls: &[Point]) -> World<'static> {
    let mut rows = vec![".".repeat(size); size];
    for wall in walls {
        rows[wall.y as usize].replace_range(wall.x as usize..=wall.x as usize, "#");
    }
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_pavement","terrain":{"#":"t_wall"}}),
    )
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.set_manual_pickup(true);
    w.set_survivor(Survivor::new(data())).unwrap();
    w
}

/// A game with vehicles and cables, under the given rules.
fn game(size: usize, player: Point, walls: &[Point], wave: bool) -> World<'static> {
    let mut w = square(size, player, walls);
    if wave {
        w.enable_wave(Wave::CURRENT).unwrap();
    }
    w.enable_vehicles(cars(), Calendar::default()).unwrap();
    w.enable_vehicle_cables().unwrap();
    w
}

fn spawn(w: &mut World<'_>, name: &str, at: Point) -> u32 {
    w.spawn_vehicle(name, at, East, 100).unwrap()
}

fn cable(w: &mut World<'_>) -> u64 {
    w.give_starting_item(data().item_kind(CABLE).unwrap())
        .unwrap()
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'_>, fresh: impl Fn() -> World<'static>) -> World<'static> {
    let mut copy = fresh();
    copy.restore_snapshot(&serde_json::from_value(state(w)).unwrap(), |_| {
        Ok(square(24, p(15, 15), &[]))
    })
    .unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn tow_option(w: &World<'_>, tower: u32, towed: u32) -> Option<CableOption> {
    w.vehicle_cable_options(tower)
        .into_iter()
        .find(|o| o.tow && o.other == towed)
}

fn attach(w: &mut World<'_>, tower: u32, towed: u32) {
    let option = tow_option(w, tower, towed).unwrap();
    w.vehicle_cable_action(tower, option).unwrap();
}

/// The square of the vehicle's end of the line.
fn hook(v: &Vehicle) -> Point {
    let part = v
        .parts
        .iter()
        .find(|part| part.part == CABLE && part.hp > 0)
        .unwrap();
    v.position(part.offset).unwrap()
}

fn gap(w: &World<'_>) -> u16 {
    let at = |id| hook(w.vehicle(id).unwrap());
    at(1).x.abs_diff(at(2).x).max(at(1).y.abs_diff(at(2).y))
}

fn hooks(w: &World<'_>) -> usize {
    w.vehicles()
        .flat_map(|v| &v.parts)
        .filter(|part| part.part == CABLE && part.hp > 0)
        .count()
}

/// Sit in the seat of `id` and start it.
fn start(w: &mut World<'_>, id: u32) {
    w.vehicle_action(id, Board).unwrap();
    w.vehicle_action(id, Start).unwrap();
}

fn drive(w: &mut World<'_>, id: u32, throttle: i8) {
    w.vehicle_action(id, Drive { steer: 0, throttle }).unwrap();
}

/// A car with a bicycle straight behind it on one row.
fn convoy() -> World<'static> {
    let mut w = game(64, p(10, 8), &[], true);
    spawn(&mut w, "car", p(12, 10));
    spawn(&mut w, "bicycle", p(7, 10));
    w
}
fn open() -> World<'static> {
    game(64, p(10, 8), &[], true)
}

/// BN `iuse::tow_attach` costs 15 moves at each end, puts one part of the
/// cable on both vehicles and uses the cable up. The one cable stays in the
/// registry, and the whole line survives a save.
#[test]
fn attaching_takes_the_cable_and_thirty_moves() {
    let mut w = convoy();
    let item = cable(&mut w);
    let option = tow_option(&w, 1, 2).unwrap();
    assert!(!option.disconnect);
    assert_eq!(option.reach, 24);
    let report = w.vehicle_cable_action(1, option).unwrap();
    assert_eq!(report.elapsed, 30);
    assert!(w.instance(item).is_none());
    assert!(w.cargo_item(item).is_some());
    let line = &w.vehicle_tows()[0];
    assert_eq!((line.tower, line.towed, line.item), (1, 2, item));
    assert_eq!(hooks(&w), 2);
    resume(&w, open);
}

/// BN `do_towing_move`: after a square of the tower, the towed vehicle moves
/// one square if the hooks are 8 or more apart, and two from 12 on. The test
/// repeats that rule from the first gap, saves in the middle and ends with the
/// bicycle behind the car.
#[test]
fn towed_vehicle_follows_once_the_line_is_taut() {
    let mut w = convoy();
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    let start_x = w.vehicle(2).unwrap().origin.x;
    let (mut distance, mut moved) = (gap(&w), 0_u16);
    for turn in 0..14 {
        drive(&mut w, 1, i8::from(turn == 0));
        distance += 1;
        let steps = match distance {
            0..=7 => 0,
            8..=11 => 1,
            _ => 2,
        };
        distance -= steps;
        moved += steps;
        assert_eq!(gap(&w), distance, "turn {turn}");
        assert_eq!(w.vehicle(2).unwrap().origin, p(start_x + moved, 10));
        if turn == 7 {
            w = resume(&w, open);
        }
    }
    assert!(moved > 0);
    assert_eq!(distance, 7);
    assert_eq!(w.vehicle(2).unwrap().speed, 0);
}

/// BN `thrust` does not accelerate a tower that rolls forward with fewer than
/// 4 W per kilogram of both vehicles. A pedalled bicycle cannot pull a car
/// beyond the first square a turn, though alone it gets faster.
#[test]
fn mass_of_both_vehicles_limits_the_speed() {
    let mut free = game(64, p(11, 9), &[], true);
    spawn(&mut free, "bicycle", p(12, 10));
    start(&mut free, 1);
    drive(&mut free, 1, 1);
    drive(&mut free, 1, 1);
    assert_eq!(free.vehicle(1).unwrap().speed, 2);

    let mut w = game(64, p(11, 9), &[], true);
    spawn(&mut w, "bicycle", p(12, 10));
    spawn(&mut w, "car", p(7, 10));
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    assert!(w.vehicle_tow_struggles(1));
    drive(&mut w, 1, 1);
    drive(&mut w, 1, 1);
    assert_eq!(w.vehicle(1).unwrap().speed, 1);
    w.vehicle_action(1, Brake).unwrap();
    assert_eq!(w.vehicle(1).unwrap().speed, 0);

    // A car pulls a bicycle without any trouble.
    let mut w = convoy();
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    drive(&mut w, 1, 1);
    drive(&mut w, 1, 1);
    assert!(!w.vehicle_tow_struggles(1));
    assert_eq!(w.vehicle(1).unwrap().speed, 2);
}

/// Power cables may form a ring, and a drive of the tower drops its own and
/// then those of the vehicle that the line drags away: three here for three
/// vehicles.
#[test]
fn a_tied_drive_drops_the_cables_of_both_ends() {
    let mut w = game(64, p(12, 11), &[], true);
    spawn(&mut w, "car", p(22, 10));
    spawn(&mut w, "bicycle", p(11, 10));
    spawn(&mut w, "bicycle", p(12, 12));
    for _ in 0..3 {
        w.give_starting_item(data().item_kind("jumper_cable_heavy").unwrap())
            .unwrap();
    }
    cable(&mut w);
    let power = |w: &mut World<'_>, from, to| {
        let option = w
            .vehicle_cable_options(from)
            .into_iter()
            .find(|o| !o.tow && !o.disconnect && o.other == to)
            .unwrap();
        w.vehicle_cable_action(from, option).unwrap();
    };
    power(&mut w, 2, 3);
    for _ in 0..6 {
        w.apply(crt_core::Action::Step(East));
    }
    power(&mut w, 1, 2);
    power(&mut w, 1, 3);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    let report = w
        .vehicle_action(
            1,
            Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert_eq!(report.produced.len(), 3);
    assert_eq!(w.vehicle_tows().len(), 1);
}

fn walled() -> World<'static> {
    game(64, p(20, 8), &[p(12, 10)], true)
}

/// BN `tow_cable_too_far` snaps the line at 25 squares. A wall holds the
/// bicycle back, so the line holds at 24 and drops exactly one cable at the
/// bicycle's end at 25.
#[test]
fn line_snaps_at_twenty_five_and_leaves_one_cable() {
    let mut w = walled();
    spawn(&mut w, "car", p(22, 10));
    spawn(&mut w, "bicycle", p(8, 10));
    let item = cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    let mut at = hook(w.vehicle(2).unwrap());
    let mut throttle = 1;
    while !w.vehicle_tows().is_empty() {
        let before = gap(&w);
        assert!(before < 25);
        at = hook(w.vehicle(2).unwrap());
        drive(&mut w, 1, throttle);
        throttle = 0;
        if w.vehicle_tows().is_empty() {
            assert_eq!(before, 24);
        } else {
            at = hook(w.vehicle(2).unwrap());
        }
    }
    assert_eq!(hooks(&w), 0);
    assert_eq!(w.instance(item).unwrap().position, Some(at));
    assert!(w.cargo_item(item).is_none());
    resume(&w, walled);
}

/// A hook is a part with 120 health. BN drops one cable where it breaks,
/// takes the other hook off and leaves the broken part.
#[test]
fn breaking_a_hook_drops_the_one_cable() {
    let mut w = convoy();
    let item = cable(&mut w);
    attach(&mut w, 1, 2);
    let towed = w.vehicle(2).unwrap();
    let part = towed.parts.iter().position(|p| p.part == CABLE).unwrap();
    let at = hook(towed);
    w.damage_vehicle_part(2, part, DamageType::Bash, 200)
        .unwrap();
    assert!(w.vehicle_tows().is_empty());
    assert_eq!(hooks(&w), 0);
    assert_eq!(w.vehicle(2).unwrap().parts[part].hp, 0);
    assert!(w.vehicle(1).unwrap().parts.iter().all(|p| p.part != CABLE));
    assert_eq!(w.instance(item).unwrap().position, Some(at));
    resume(&w, open);
}

/// A trailer on its own weighs more than three tonnes. Foot pedals give less
/// than one watt a kilogram of both, so BN does not move at all.
#[test]
fn a_tower_without_any_acceleration_does_not_start() {
    let mut w = game(64, p(11, 9), &[], true);
    spawn(&mut w, "bicycle", p(12, 10));
    spawn(&mut w, "truck_trailer", p(4, 10));
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    for throttle in [1, -1] {
        let saved = state(&w);
        let error = w
            .vehicle_action(1, Drive { steer: 0, throttle })
            .unwrap_err();
        assert!(error.to_string().contains("too heavy"), "{error}");
        assert_eq!(state(&w), saved);
    }
}

/// BN turns a towed vehicle through its own steering. A trailer has none, so
/// it keeps its heading although the car pulls from another row.
#[test]
fn a_towed_vehicle_without_steering_rolls_straight() {
    let mut w = game(64, p(22, 17), &[], true);
    spawn(&mut w, "car", p(24, 19));
    spawn(&mut w, "truck_trailer", p(12, 12));
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    let before = w.vehicle(2).unwrap().clone();
    for turn in 0..8 {
        drive(&mut w, 1, i8::from(turn == 0));
    }
    let after = w.vehicle(2).unwrap();
    assert_eq!(after.facing, before.facing);
    assert_ne!(after.origin, before.origin);
    assert_eq!(after.origin.y, before.origin.y);
}

/// Put foot pedals on the first `count` mounts of the car, each with `hp`.
/// The pedals on the seat come first.
fn add_pedals(saved: &mut Value, hp: &[u64]) {
    let parts = saved["vehicles"]["vehicles"][0]["parts"]
        .as_array_mut()
        .unwrap();
    let mut mounts = vec![json!([0, 0])];
    for part in parts.iter() {
        if !mounts.contains(&part["offset"]) {
            mounts.push(part["offset"].clone());
        }
    }
    let pedals = parts
        .iter()
        .find(|part| part["part"] == "engine_inline4")
        .unwrap()
        .clone();
    // The car loses its own engine.
    for part in parts.iter_mut() {
        if part["part"] == "engine_inline4" {
            part["hp"] = json!(0);
        }
    }
    for (mount, &hp) in mounts.into_iter().zip(hp) {
        let mut new = pedals.clone();
        new["part"] = json!("foot_pedals");
        new["offset"] = mount;
        new["hp"] = json!(hp);
        parts.push(new);
    }
}

/// The given world with the saved state, edited by hand.
fn edited(mut fresh: World<'static>, saved: Value) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    fresh
}

/// BN runs the car alternator only beside a working engine, and the mass of
/// the car counts, not only that of the bicycle behind it. With its engine
/// broken and one set of pedals the car keeps all 1600 W: enough to start,
/// too little for more than one square a turn.
#[test]
fn a_dead_alternator_costs_nothing_and_the_tower_has_weight() {
    let w = convoy();
    let mut saved = state(&w);
    add_pedals(&mut saved, &[50]);
    let mut w = edited(open(), saved);
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    assert!(w.vehicle_tow_struggles(1));
    drive(&mut w, 1, 1);
    drive(&mut w, 1, 1);
    assert_eq!(w.vehicle(1).unwrap().speed, 1);
}

fn peopled() -> World<'static> {
    let mut w = open();
    let people = crt_core::community::CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"friend","name_suffix":"friend","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    w.enable_community(&people).unwrap();
    w
}

/// Whether the car with these pedals struggles once the player is aboard, with
/// or without a follower in another seat.
fn struggles_with(hp: &[u64], follower: bool) -> bool {
    let mut w = peopled();
    spawn(&mut w, "car", p(12, 10));
    spawn(&mut w, "bicycle", p(7, 10));
    cable(&mut w);
    if follower {
        let npc = w.spawn_npc("friend", p(11, 8)).unwrap();
        w.interact_npc(npc, crt_core::community::NpcAction::Follow)
            .unwrap();
    }
    let mut saved = state(&w);
    add_pedals(&mut saved, hp);
    let mut w = edited(peopled(), saved);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    w.vehicle_tow_struggles(1)
}

/// BN adds the weight of every seated passenger. The test takes pedals health
/// off until the car only just pulls with the player alone. One point is worth
/// less than a follower weighs, so a follower then makes it struggle.
#[test]
fn a_seated_follower_counts_as_mass() {
    let mut hp = vec![50; 12];
    assert!(!struggles_with(&hp, false), "too few pedals");
    loop {
        let mut less = hp.clone();
        let Some(one) = less.iter_mut().rev().find(|hp| **hp > 1) else {
            panic!("pedals never struggle");
        };
        *one -= 1;
        if struggles_with(&less, false) {
            break;
        }
        hp = less;
    }
    assert!(struggles_with(&hp, true));
}

/// A convoy whose survivor can wear a pack to carry the heavy cable.
fn packer() -> World<'static> {
    let mut w = open();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w
}

/// Taking the hook off is BN's part removal of 500 moves and gives the cable
/// back.
#[test]
fn detaching_returns_the_cable() {
    let mut w = packer();
    spawn(&mut w, "car", p(12, 10));
    spawn(&mut w, "bicycle", p(7, 10));
    let item = cable(&mut w);
    let bag = w
        .give_starting_item(data().item_kind("backpack").unwrap())
        .unwrap();
    let worn = w.apply(crt_core::Action::ToggleInstance(bag));
    assert!(matches!(worn, crt_core::Outcome::Worn(_)), "{worn:?}");
    attach(&mut w, 1, 2);
    let option = tow_option(&w, 1, 2).unwrap();
    assert!(option.disconnect);
    let report = w.vehicle_cable_action(1, option).unwrap();
    assert_eq!(report.elapsed, 500);
    assert_eq!(report.produced, [item]);
    assert!(w.instance(item).is_some());
    assert!(w.vehicle_tows().is_empty());
    assert!(w.vehicles().flat_map(|v| &v.parts).all(|p| p.part != CABLE));
    resume(&w, packer);
}

/// BN removes a part even when the survivor cannot carry it. The cable then
/// lies on the ground.
#[test]
fn detaching_without_room_leaves_the_cable_on_the_ground() {
    let mut w = convoy();
    let item = cable(&mut w);
    attach(&mut w, 1, 2);
    let option = tow_option(&w, 1, 2).unwrap();
    let report = w.vehicle_cable_action(1, option).unwrap();
    assert_eq!(report.produced, [item]);
    assert_eq!(w.instance(item).unwrap().position, Some(w.player()));
    assert!(w.vehicle_tows().is_empty());
    resume(&w, open);
}

/// A vehicle has one line at most, so it cannot be tied twice and no chain
/// or ring can form. The player stands beside all three vehicles, and every
/// pair is offered before the first line is tied.
#[test]
fn a_tied_vehicle_takes_no_second_line() {
    let mut w = game(64, p(9, 8), &[], true);
    spawn(&mut w, "car", p(12, 10));
    spawn(&mut w, "bicycle", p(7, 9));
    spawn(&mut w, "bicycle", p(10, 7));
    cable(&mut w);
    cable(&mut w);
    let pairs = [(1, 3), (2, 1), (2, 3), (3, 1), (3, 2)];
    for (from, to) in pairs {
        assert!(tow_option(&w, from, to).is_some(), "{from} {to}");
    }
    attach(&mut w, 1, 2);
    for (from, to) in pairs {
        assert!(
            tow_option(&w, from, to).map_or(true, |o| o.disconnect),
            "{from} {to}"
        );
    }
}

fn road(walls: &'static [Point]) -> World<'static> {
    game(120, p(113, 59), walls, true)
}

/// The vehicle at x 117 faces the eastern seam with `behind` following it in
/// row `lane`.
fn at_the_seam(ahead: &str, behind: &str, lane: u16, blocked: bool) -> (World<'static>, Frontier) {
    let plan = Frontier::new(42);
    let mut w = road(&[]);
    let mut dest = square(24, p(15, 15), &[]);
    let region = crt_core::overmap::RegionCoord::new(1, 0);
    let entry = plan.entry(region, dest.map(), East).unwrap();
    if blocked {
        // A wall in the entrance column, in the lane of the follower.
        dest = square(24, p(15, 15), &[p(1, entry.y + lane - 60)]);
    }
    w.enter_zone("frontier/1/0", Some(dest)).unwrap();
    w.enter_zone("valley", None).unwrap();
    spawn(&mut w, ahead, p(117, 60));
    spawn(&mut w, behind, p(112, lane));
    (w, plan)
}

/// Both vehicles of a line arrive in the next region with the same distance
/// between them, or both stay because one of them cannot. The bicycle rolls in
/// row 64, which the car does not cover, so the wall there stops it alone: the
/// car without a line crosses.
#[test]
fn a_crossing_takes_both_vehicles_or_neither() {
    for (blocked, tied) in [(false, true), (true, true), (true, false)] {
        let (mut w, plan) = at_the_seam("car", "bicycle", 64, blocked);
        if tied {
            cable(&mut w);
            attach(&mut w, 1, 2);
        }
        start(&mut w, 1);
        let apart = tied.then(|| gap(&w));
        let saved = state(&w);
        let result = plan.drive_vehicle(&mut w, maps(), 0, 1);
        if blocked && tied {
            let error = format!("{:#}", result.unwrap_err());
            assert!(error.contains("blocked vehicle entrance"), "{error}");
            assert_eq!(state(&w), saved);
        } else {
            result.unwrap();
            assert_eq!(w.active_zone(), "frontier/1/0");
            if tied {
                assert!(w.vehicles().all(|v| v.zone == "frontier/1/0"));
                assert_eq!(Some(gap(&w)), apart);
                assert_eq!(w.vehicle_tows().len(), 1);
                resume(&w, || road(&[]));
            }
        }
    }
}

/// The origin of a vehicle need not lie under a part. With the rear and middle
/// of the towed bicycle gone, its origin is west of its last mount, and the
/// crossing must still put it on the new map.
#[test]
fn a_towed_origin_behind_every_mount_crosses_too() {
    let (w, plan) = at_the_seam("car", "bicycle", 60, false);
    let mut saved = state(&w);
    saved["vehicles"]["vehicles"][1]["parts"]
        .as_array_mut()
        .unwrap()
        .retain(|part| part["offset"][0] == 1);
    let mut w = road(&[]);
    w.restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
        Ok(square(24, p(15, 15), &[]))
    })
    .unwrap();
    cable(&mut w);
    attach(&mut w, 1, 2);
    start(&mut w, 1);
    plan.drive_vehicle(&mut w, maps(), 0, 1).unwrap();
    assert_eq!(w.active_zone(), "frontier/1/0");
    resume(&w, || road(&[]));
}

/// The towed vehicle cannot drive off the map alone while its tower stays.
#[test]
fn a_towed_vehicle_does_not_leave_its_tower() {
    let (mut w, plan) = at_the_seam("car", "bicycle", 60, false);
    cable(&mut w);
    attach(&mut w, 2, 1);
    start(&mut w, 1);
    let saved = state(&w);
    let error = plan.drive_vehicle(&mut w, maps(), 0, 1).unwrap_err();
    assert!(error.to_string().contains("tower"), "{error}");
    assert_eq!(state(&w), saved);
}

/// A game that started before the rules offers no tow line and saves no new
/// field.
#[test]
fn an_earlier_campaign_has_no_towing() {
    let mut w = game(64, p(10, 8), &[], false);
    spawn(&mut w, "car", p(12, 10));
    spawn(&mut w, "bicycle", p(7, 10));
    let item = cable(&mut w);
    assert!(!w.is_vehicle_cable(item));
    assert!(w.vehicle_cable_options(1).is_empty());
    let text = state(&w).to_string();
    assert!(
        !text.contains("\"tows\"") && !text.contains("tow_hook"),
        "{text}"
    );
    resume(&w, || game(64, p(10, 8), &[], false));
}

/// A save cannot make or lose a cable: a line needs a hook at each end and
/// its cable, and a hook needs its line.
#[test]
fn restore_refuses_a_broken_tow_line() {
    let mut w = convoy();
    cable(&mut w);
    attach(&mut w, 1, 2);
    let good = state(&w);
    let lines = "/vehicles/cables/tows";
    let changes: [&dyn Fn(&mut Value); 4] = [
        &|s| *s.pointer_mut(lines).unwrap() = json!([]),
        &|s| s.pointer_mut(lines).unwrap()[0]["towed"] = json!(1),
        &|s| s.pointer_mut(lines).unwrap()[0]["item"] = json!(999),
        &|s| {
            let parts = &mut s["vehicles"]["vehicles"][1]["parts"];
            parts.as_array_mut().unwrap().pop();
        },
    ];
    for (i, change) in changes.iter().enumerate() {
        let mut bad = good.clone();
        change(&mut bad);
        assert_ne!(bad, good, "{i}");
        let mut copy = open();
        let snapshot = serde_json::from_value(bad).unwrap();
        assert!(
            copy.restore_snapshot(&snapshot, |_| Ok(open())).is_err(),
            "{i}"
        );
    }
}

/// Drive the tower of line 1 to 2 for eight turns and return the towed vehicle
/// before and after.
fn dragged(w: &mut World<'_>) -> (Vehicle, Vehicle) {
    start(w, 1);
    let before = w.vehicle(2).unwrap().clone();
    for turn in 0..8 {
        drive(w, 1, i8::from(turn == 0));
    }
    (before, w.vehicle(2).unwrap().clone())
}

/// BN counts tracks as steering parts. An APC has no STEERABLE part, only
/// treads, and still turns towards a car that pulls from another row.
#[test]
fn a_towed_tracked_vehicle_turns_towards_its_tower() {
    let mut w = game(64, p(22, 17), &[], true);
    spawn(&mut w, "car", p(24, 19));
    spawn(&mut w, "apc", p(12, 12));
    cable(&mut w);
    attach(&mut w, 1, 2);
    let (before, after) = dragged(&mut w);
    // Without steering it would stay in its row, as the trailer above.
    assert_ne!(after.origin.y, before.origin.y);
}

/// BN does not turn a vehicle whose only steering part is an animal hitch with
/// no animal in it, be it a cart handle or a yoke. The trailer, which has no
/// steering of its own, gets one of them in the save.
#[test]
fn a_lone_animal_hitch_does_not_steer_a_towed_vehicle() {
    for hitch in ["cart_handle", "yoke_harness"] {
        let fresh = || game(64, p(22, 17), &[], true);
        let mut w = fresh();
        spawn(&mut w, "car", p(24, 19));
        spawn(&mut w, "truck_trailer", p(12, 12));
        let mut saved = state(&w);
        let parts = saved["vehicles"]["vehicles"][1]["parts"]
            .as_array_mut()
            .unwrap();
        let mut new = parts[0].clone();
        new["part"] = json!(hitch);
        new["hp"] = json!(10);
        parts.push(new);
        let mut w = edited(fresh(), saved);
        cable(&mut w);
        attach(&mut w, 1, 2);
        let (before, after) = dragged(&mut w);
        assert_ne!(after.origin, before.origin, "{hitch}");
        assert_eq!(after.facing, before.facing, "{hitch}");
        assert_eq!(after.origin.y, before.origin.y, "{hitch}");
    }
}

/// BN fixes the pulled end when the line is tied. The hook of the bicycle is in
/// its middle third, so it is dragged sideways. Three frames added ahead put the
/// hook in the rear third; it must still be dragged without turning its back to
/// the car, also after a save.
#[test]
fn the_pulled_end_is_kept_from_the_tying() {
    let mut w = game(64, p(14, 8), &[], true);
    spawn(&mut w, "car", p(16, 10));
    spawn(&mut w, "bicycle", p(7, 10));
    cable(&mut w);
    attach(&mut w, 1, 2);
    let mut saved = state(&w);
    assert_eq!(saved["vehicles"]["cables"]["tows"][0]["pull"], "side");
    let parts = saved["vehicles"]["vehicles"][1]["parts"]
        .as_array_mut()
        .unwrap();
    let front = parts
        .iter()
        .max_by_key(|part| part["offset"][0].as_i64())
        .unwrap()
        .clone();
    for ahead in 1..=3 {
        let mut frame = front.clone();
        frame["part"] = json!("frame_vertical_2");
        frame["offset"][0] = json!(front["offset"][0].as_i64().unwrap() + ahead);
        frame["hp"] = json!(10);
        frame.as_object_mut().unwrap().remove("systems");
        parts.push(frame);
    }
    let mut w = edited(open(), saved);
    let (before, after) = dragged(&mut w);
    assert_ne!(after.origin, before.origin);
    assert_eq!(after.facing, before.facing);
    resume(&w, open);
}
