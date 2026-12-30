//! Work on a vehicle and its starter beside an enemy that never moves and
//! never strikes. BN's `ACT_VEHICLE` and `ACT_START_ENGINES` stop for it and
//! go on after the answer `No`.
use crt_core::{
    vehicles::{Start, VehicleAction, VehicleReport, VehicleWork},
    Calendar, Catalog, Direction, Disturbed, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

const HERE: Point = Point { x: 12, y: 12 };

fn floor() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec![".".repeat(32); 32], "fill_ter": "t_pavement"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), HERE).unwrap()
}

fn yard(wave: Wave) -> World<'static> {
    let mut w = floor();
    w.enable_wave(wave).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), noon)
        .unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_vehicle_assembly().unwrap();
    w
}

/// A car around which `ready` finds something to do.
fn with_car<T>(
    wave: Wave,
    ready: impl Fn(&mut World<'static>, u32) -> Option<T>,
) -> (World<'static>, u32, T) {
    for (x, y) in (5..22).flat_map(|x| (5..22).map(move |y| (x, y))) {
        let mut w = yard(wave);
        let Ok(car) = w.spawn_vehicle("car", Point { x, y }, Direction::East, 100) else {
            continue;
        };
        if let Some(found) = ready(&mut w, car) {
            return (w, car, found);
        }
    }
    panic!("no place for a car");
}

fn watch(w: &mut World<'_>) {
    let from = w.player();
    let near = |v: u16| v.saturating_sub(5)..=v + 5;
    let squares = near(from.y).flat_map(|y| near(from.x).map(move |x| Point { x, y }));
    let at = squares
        .filter(|at| from.x.abs_diff(at.x).max(from.y.abs_diff(at.y)) > 2)
        .find(|&at| w.can_see(at) && w.vehicle_at(at).is_none())
        .expect("a square in sight");
    w.spawn_monster(at, "debug_mon").unwrap();
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The same game, opened from its save.
fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    let state = serde_json::from_value(saved(w)).unwrap();
    fresh.restore_snapshot(&state, |_| Ok(floor())).unwrap();
    assert_eq!(saved(&fresh), saved(w));
    fresh
}

/// A car door, tire or other part beside the survivor that comes off with a
/// wrench and a jack.
fn mechanic(wave: Wave) -> (World<'static>, u32, usize) {
    with_car(wave, |w, car| {
        for tool in ["wrench", "jack", "hacksaw", "screwdriver"] {
            let west = w.player().neighbor(Direction::West).unwrap();
            w.place_single_by_id(west, tool).ok()?;
        }
        let parts = w.vehicle(car)?.parts.len();
        (0..parts).rev().find(|&index| {
            let mut trial = w.clone();
            let before = trial.elapsed_moves();
            let work = VehicleWork::Remove(index);
            trial.vehicle_work(car, work, recipes(), &skills()).is_ok()
                && trial.elapsed_moves() - before > 1000
        })
    })
}

fn recipes() -> &'static crt_core::crafting::RecipeCatalog {
    data().recipe_catalog().unwrap()
}

fn skills() -> BTreeMap<String, u8> {
    let names = ["mechanics", "fabrication", "electronics"];
    names.map(|name| (name.to_owned(), 10)).into()
}

fn at_wheel(wave: Wave) -> (World<'static>, u32) {
    let (w, car, ()) = with_car(wave, |w, car| {
        w.vehicle_action(car, VehicleAction::Board).ok()?;
        w.clone()
            .vehicle_action(car, VehicleAction::Start)
            .ok()
            .map(drop)
    });
    (w, car)
}

/// Answer `No` until the end. The number of questions and the last report.
fn go_on(
    w: &mut World<'static>,
    answer: impl Fn(&mut World<'static>, &Disturbed) -> VehicleReport,
) -> (u32, VehicleReport) {
    let mut stops = 0;
    let mut last = VehicleReport::default();
    while let Some(rest) = w.take_disturbed() {
        stops += 1;
        assert!(stops < 10_000, "no end");
        assert!(w.can_go_on(&rest));
        let text = serde_json::to_string(&rest).unwrap();
        assert_eq!(serde_json::from_str::<Disturbed>(&text).unwrap(), rest);
        last = answer(w, &rest);
    }
    (stops, last)
}

/// What: disturbed work on a part takes as long as work in peace, and the
/// vehicle changes only at its end.
/// Why: BN pays and changes nothing before the activity ends.
/// How: take the same part off with and without an enemy in sight.
#[test]
fn disturbed_work_on_a_part_ends_like_work_in_peace() {
    let (mut w, car, index) = mechanic(Wave::CURRENT);
    let work = VehicleWork::Remove(index);
    let mut calm = w.clone();
    let start = calm.elapsed_moves();
    let report = calm
        .start_vehicle_work(car, work.clone(), recipes(), &skills())
        .unwrap();
    assert!(!report.interrupted && calm.take_disturbed().is_none());
    let whole = calm.elapsed_moves() - start;

    watch(&mut w);
    let before = w.vehicle(car).unwrap().parts.len();
    let report = w
        .start_vehicle_work(car, work, recipes(), &skills())
        .unwrap();
    assert!(report.interrupted && report.elapsed > 0);
    assert_eq!(w.vehicle(car).unwrap().parts.len(), before);
    let (stops, last) = go_on(&mut w, |w, rest| {
        assert_eq!(w.vehicle(car).unwrap().parts.len(), before);
        w.vehicle_work_on(rest, recipes(), &skills()).unwrap()
    });
    assert!(stops > 1 && !last.interrupted, "{stops}: {last:?}");
    assert_eq!(w.elapsed_moves() - start, whole);
    assert_eq!(last.produced.len(), 1);
    assert_eq!(w.vehicle(car).unwrap().parts.len(), before - 1);
}

/// What: work that the player stopped goes on when the same work is chosen
/// again, also from a save, and other work starts afresh.
/// Why: BN keeps `ACT_VEHICLE` in its backlog.
/// How: stop after a while, wait, save, and add up the time.
#[test]
fn stopped_work_on_a_part_is_taken_up_again() {
    let (mut w, car, index) = mechanic(Wave::CURRENT);
    let work = VehicleWork::Remove(index);
    let mut calm = w.clone();
    let report = calm
        .start_vehicle_work(car, work.clone(), recipes(), &skills())
        .unwrap();
    let whole = report.elapsed;

    watch(&mut w);
    let fresh = w.clone();
    let first = w
        .start_vehicle_work(car, work.clone(), recipes(), &skills())
        .unwrap();
    let rest = w.take_disturbed().unwrap();
    w.apply(crt_core::Action::Wait);
    assert!(!w.can_go_on(&rest));
    let mut w = resume(fresh, &w);
    let again = w
        .start_vehicle_work(car, work, recipes(), &skills())
        .unwrap();
    let mut spent = first.elapsed + again.elapsed;
    while let Some(rest) = w.take_disturbed() {
        let report = w.vehicle_work_on(&rest, recipes(), &skills()).unwrap();
        spent += report.elapsed;
    }
    assert_eq!(spent, whole);
}

/// What: a disturbed starter goes on to the same result at the same time.
/// Why: BN's activity asks, and nothing has happened before its end.
/// How: start the same car with and without an enemy in sight.
#[test]
fn a_disturbed_starter_goes_on() {
    let (mut w, car) = at_wheel(Wave::CURRENT);
    let mut calm = w.clone();
    let start = calm.elapsed_moves();
    let peace = calm.start_engine(car).unwrap();
    assert!(calm.take_disturbed().is_none());

    watch(&mut w);
    let report = w.start_engine(car).unwrap();
    let result = report.ignition.unwrap().result;
    assert_eq!(result, Start::Interrupted);
    assert!(!w.vehicle(car).unwrap().engine_on);
    let (stops, last) = go_on(&mut w, |w, rest| w.start_on(rest).unwrap());
    assert!(stops > 0);
    assert_eq!(last.ignition, peace.ignition);
    assert_eq!(w.elapsed_moves(), calm.elapsed_moves(), "from {start}");
    let on = |w: &World<'_>| w.vehicle(car).unwrap().engine_on;
    assert_eq!(on(&w), on(&calm));
}

/// What: a game of 0.215.0 works to the end without a stop.
/// Why: a started game keeps its rules.
/// How: do both kinds of work beside the same enemy.
#[test]
fn an_older_game_never_stops_work_on_a_vehicle() {
    let old = Wave::of_release("0.215.0").unwrap();
    let (mut w, car, index) = mechanic(old);
    watch(&mut w);
    let work = VehicleWork::Remove(index);
    let report = w
        .start_vehicle_work(car, work, recipes(), &skills())
        .unwrap();
    assert!(!report.interrupted && w.take_disturbed().is_none());

    let (mut w, car) = at_wheel(old);
    watch(&mut w);
    let report = w.start_engine(car).unwrap();
    assert_ne!(report.ignition.unwrap().result, Start::Interrupted);
    assert!(w.take_disturbed().is_none());
}
