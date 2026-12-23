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

/// A vehicle has one line at most, so it cannot be tied twice and no chain
/// or ring can form.
#[test]
fn a_tied_vehicle_takes_no_second_line() {
    let mut w = convoy();
    spawn(&mut w, "bicycle", p(12, 7));
    cable(&mut w);
    cable(&mut w);
    assert!(tow_option(&w, 1, 3).is_some());
    attach(&mut w, 1, 2);
    for (from, to) in [(1, 3), (2, 1), (2, 3), (3, 1), (3, 2)] {
        assert!(
            tow_option(&w, from, to).map_or(true, |o| o.disconnect),
            "{from} {to}"
        );
    }
}

fn road(walls: &'static [Point]) -> World<'static> {
    game(120, p(113, 59), walls, true)
}

/// The vehicle at x 117 faces the eastern seam with `behind` following it.
fn at_the_seam(ahead: &str, behind: &str, blocked: bool) -> (World<'static>, Frontier) {
    let plan = Frontier::new(42);
    let mut w = road(&[]);
    let mut dest = square(24, p(15, 15), &[]);
    let region = crt_core::overmap::RegionCoord::new(1, 0);
    let entry = plan.entry(region, dest.map(), East).unwrap();
    if blocked {
        // Only the follower reaches the entrance column.
        dest = square(24, p(15, 15), &[p(1, entry.y)]);
    }
    w.enter_zone("frontier/1/0", Some(dest)).unwrap();
    w.enter_zone("valley", None).unwrap();
    spawn(&mut w, ahead, p(117, 60));
    spawn(&mut w, behind, p(112, 60));
    (w, plan)
}

/// Both vehicles of a line arrive in the next region with the same distance
/// between them, or both stay because one of them cannot.
#[test]
fn a_crossing_takes_both_vehicles_or_neither() {
    for blocked in [false, true] {
        let (mut w, plan) = at_the_seam("car", "bicycle", blocked);
        cable(&mut w);
        attach(&mut w, 1, 2);
        start(&mut w, 1);
        let apart = gap(&w);
        let saved = state(&w);
        let result = plan.drive_vehicle(&mut w, maps(), 0, 1);
        if blocked {
            let error = format!("{:#}", result.unwrap_err());
            assert!(error.contains("blocked vehicle entrance"), "{error}");
            assert_eq!(state(&w), saved);
        } else {
            result.unwrap();
            assert_eq!(w.active_zone(), "frontier/1/0");
            assert!(w.vehicles().all(|v| v.zone == "frontier/1/0"));
            assert_eq!(gap(&w), apart);
            assert_eq!(w.vehicle_tows().len(), 1);
            resume(&w, || road(&[]));
        }
    }
}

/// The towed vehicle cannot drive off the map alone while its tower stays.
#[test]
fn a_towed_vehicle_does_not_leave_its_tower() {
    let (mut w, plan) = at_the_seam("car", "bicycle", false);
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
