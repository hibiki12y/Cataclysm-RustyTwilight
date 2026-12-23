//! Wind turbines, water wheels, reactors and rain funnels on vehicles. The
//! numbers follow BN `vehicle::power_parts` and `vehicle::update_time`.
use crt_core::{
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, Catalog,
    Direction::East,
    MapLibrary, MapSpec, Point, Survivor, Wave, Weather, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const SECOND: u32 = 100;

fn data() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        Catalog::load_for_mission(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn cars() -> &'static VehicleCatalog {
    static C: OnceLock<VehicleCatalog> = OnceLock::new();
    C.get_or_init(|| {
        let cables =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/vehicleparts/cables.json");
        let cables: Value =
            serde_json::from_str(&std::fs::read_to_string(cables).unwrap()).unwrap();
        let jumper = cables
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "jumper_cable")
            .unwrap()
            .clone();
        let part = |id: &str, item: &str, location: &str, extra: Value| {
            let mut row = json!({"type":"vehicle_part","id":id,"item":item,"location":location,
                "symbol":"#","durability":50,"flags":[]});
            for (key, value) in extra.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let car = |id: &str, extra: Value| {
            let mut parts = vec![json!("frame"), json!("cell")];
            parts.extend(extra.as_array().unwrap().clone());
            json!({"type":"vehicle","id":id,"name":id,"parts":[{"x":0,"y":0,"parts":parts}]})
        };
        let rows = json!([
            jumper,
            part("frame", "frame", "structure", json!({})),
            part("cell", "storage_battery", "fuel_source", json!({})),
            part(
                "turbine",
                "wind_turbine",
                "on_roof",
                json!({"epower":67,"flags":["WIND_TURBINE"]})
            ),
            part(
                "wheel",
                "water_wheel",
                "center",
                json!({"epower":240,"flags":["WATER_WHEEL"]})
            ),
            part(
                "minireactor",
                "minireactor",
                "engine_block",
                json!({"epower":100000,"power":100,"fuel_type":"plut_cell","flags":["REACTOR"]})
            ),
            part(
                "plut_generator",
                "plut_generator_item",
                "center",
                json!({"epower":333,"power":100,"fuel_type":"plut_cell","flags":["PERPETUAL"]})
            ),
            part(
                "lamp",
                "frame",
                "armor",
                json!({"epower":-10,"flags":["CONE_LIGHT"]})
            ),
            part(
                "funnel",
                "funnel",
                "on_roof",
                json!({"size":"75 L","flags":["FUNNEL"]})
            ),
            part("tank", "jerrycan", "center", json!({"flags":["FLUIDTANK"]})),
            car("mill", json!(["turbine"])),
            car("boat", json!(["wheel"])),
            car("atomic", json!(["minireactor", "lamp"])),
            car("sealed", json!(["plut_generator"])),
            car("barrel", json!(["funnel", "tank"])),
            car(
                "fuelled",
                json!(["funnel", {"part":"tank","fuel":"gasoline"}])
            ),
            car(
                "clean",
                json!(["funnel", {"part":"tank","fuel":"water_clean"}])
            ),
            car("plain", json!([])),
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

fn calendar() -> Calendar {
    Calendar::new(45, 12, 30).unwrap()
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// Pavement with a roofed square at (12,10) and flowing water at (14,10).
fn map() -> World<'static> {
    let mut rows = vec![".".repeat(40); 32];
    rows[10].replace_range(12..13, "f");
    rows[10].replace_range(14..15, "w");
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_pavement",
        "terrain":{"f":"t_floor","w":"t_water_moving_sh"}}))
    .unwrap();
    World::new(spec.build(data()).unwrap(), p(9, 9)).unwrap()
}

fn game(wave: Wave, seed: u64) -> World<'static> {
    let mut w = map();
    w.enable_wave(wave).unwrap();
    w.set_manual_pickup(true);
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(calendar(), seed).unwrap();
    w.enable_vehicles(cars(), calendar()).unwrap();
    w.enable_vehicle_cables().unwrap();
    w
}

fn weather(seed: u64, second: u64) -> Weather {
    data().weather_at(calendar(), seed, second * u64::from(SECOND))
}

fn state(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(value: Value, wave: Wave, seed: u64) -> anyhow::Result<World<'static>> {
    let mut copy = game(wave, seed);
    copy.restore_snapshot(&serde_json::from_value(value)?, |_| Ok(map()))?;
    Ok(copy)
}

fn resume(w: &World<'_>, seed: u64) -> World<'static> {
    let copy = load(state(w), Wave::CURRENT, seed).unwrap();
    assert_eq!(state(&copy), state(w));
    copy
}

fn advance(w: &mut World<'_>, seconds: u32) {
    w.advance_time(seconds * SECOND).unwrap();
}

fn joules(w: &World<'_>) -> u64 {
    w.vehicle(1).unwrap().battery_j
}

/// A new world with one vehicle beside the survivor, empty of charge.
fn parked(name: &str, at: Point, seed: u64) -> World<'static> {
    let mut w = game(Wave::CURRENT, seed);
    w.spawn_vehicle(name, at, East, 0).unwrap();
    w
}

/// BN rounds the output of a turbine for each sample.
fn turbine(seed: u64, second: u64) -> u64 {
    (67. * (f64::from(weather(seed, second).wind_kmh) * (1. / 3.6))).round() as u64
}

fn windy() -> u64 {
    (0..100)
        .find(|&s| turbine(s, 0) > 0 && turbine(s, 0) != turbine(s, 3600))
        .unwrap()
}

/// What: wind power follows the wind of each minute, for a vehicle that the
/// survivor left in another zone too. Why: an absence must give what a
/// continuous game gives. How: add 67 W times m/s over two hours and compare
/// one long wait, many short ones, a parked zone and a resumed save.
#[test]
fn a_turbine_follows_the_wind_of_each_minute_also_in_absence() {
    let seed = windy();
    let w = parked("mill", p(10, 10), seed);
    let expected = (0..5).map(|m| turbine(seed, m * 60) * 60).sum::<u64>();
    let mut long = w.clone();
    advance(&mut long, 300);
    assert_eq!(joules(&long), expected);
    let mut short = w.clone();
    for _ in 0..10 {
        advance(&mut short, 7);
    }
    let mut short = resume(&short, seed);
    advance(&mut short, 230);
    assert_eq!(joules(&short), expected);
    let mut away = w.clone();
    away.enter_zone("town", Some(map())).unwrap();
    advance(&mut away, 300);
    assert_eq!(joules(&away), expected);
    assert_eq!(
        long.vehicle_power_sources(1).unwrap().wind,
        Some(turbine(seed, 300))
    );
}

/// What: a turbine under a roof gives nothing. Why: BN asks `is_outside`.
/// How: the same vehicle on a floor with a roof stays empty.
#[test]
fn a_roof_stops_a_turbine() {
    let seed = windy();
    let mut w = game(Wave::CURRENT, seed);
    w.spawn_vehicle("mill", p(12, 10), East, 0).unwrap();
    advance(&mut w, 120);
    assert_eq!(joules(&w), 0);
    assert_eq!(w.vehicle_power_sources(1).unwrap().wind, Some(0));
}

/// What: a water wheel works on flowing water only, and less when damaged.
/// Why: BN asks the `CURRENT` flag and scales by health. How: 240 W on the
/// river, nothing on dry ground, 120 W at half health after a reload.
#[test]
fn a_water_wheel_needs_flowing_water() {
    let seed = 42;
    let mut wet = parked("boat", p(14, 10), seed);
    wet.restore_snapshot(&wet.snapshot().unwrap(), |_| Ok(map()))
        .unwrap();
    advance(&mut wet, 100);
    assert_eq!(joules(&wet), 240 * 100);
    assert_eq!(wet.vehicle_power_sources(1).unwrap().water_wheel, Some(240));
    let mut dry = parked("boat", p(10, 10), seed);
    advance(&mut dry, 100);
    assert_eq!(joules(&dry), 0);
    let mut saved = state(&parked("boat", p(14, 10), seed));
    saved["vehicles"]["vehicles"][0]["parts"][2]["hp"] = json!(25);
    let mut hurt = load(saved, Wave::CURRENT, seed).unwrap();
    advance(&mut hurt, 100);
    assert_eq!(joules(&hurt), 120 * 100);
}

fn give(w: &mut World<'_>, name: &str) -> u64 {
    w.give_starting_item(data().item_kind(name).unwrap())
        .unwrap()
}

/// What: loading and switching a reactor, then burning fuel only while the
/// battery is short. Why: BN triggers a reactor on demand, one plutonium
/// charge is 500 reactor charges and each of those 100 kJ. How: fill the
/// battery, wait, then draw 10 W and count the fuel; save in between.
#[test]
fn a_reactor_burns_fuel_only_for_a_short_battery() {
    let seed = 42;
    let mut w = parked("atomic", p(10, 10), seed);
    let part = w.vehicle_reactors(1)[0].part;
    assert!(w.load_reactor(1, part).is_err(), "no fuel carried");
    give(&mut w, "plut_cell");
    // The stack holds five item charges; the reactor takes 20 at most.
    assert_eq!(w.load_reactor(1, part).unwrap(), 5);
    let fuel = |w: &World<'_>| w.vehicle_reactors(1)[0].charges;
    assert_eq!(fuel(&w), 2500);
    advance(&mut w, 100);
    assert_eq!((fuel(&w), joules(&w)), (2500, 0), "the reactor is off");
    w.toggle_reactors(1).unwrap();
    assert_eq!(w.vehicle_power_sources(1).unwrap().reactor, Some(100_000));
    let full = w.vehicle_capacity(1).unwrap() * 1000;
    advance(&mut w, 1000);
    assert_eq!(joules(&w), full);
    let burnt = (full / 100_000) as u32;
    assert_eq!(fuel(&w), 2500 - burnt);
    let mut w = resume(&w, seed);
    advance(&mut w, 3600);
    assert_eq!(fuel(&w), 2500 - burnt, "a full battery costs nothing");
    w.vehicle_action(1, VehicleAction::ToggleLights).unwrap();
    // 10 W for 30000 s are 300 kJ, three reactor charges.
    let before = fuel(&w);
    advance(&mut w, 30_000);
    let w = resume(&w, seed);
    assert_eq!(joules(&w), full);
    assert!(
        (before - fuel(&w)).abs_diff(3) <= 1,
        "{}",
        before - fuel(&w)
    );
    assert!(w.vehicle(1).unwrap().lights_on);
}

/// What: a reactor that runs out or breaks gives nothing and goes off. Why:
/// BN "reactor dies" disables all reactors that cannot work. How: run one
/// with a single charge, then break it in the save.
#[test]
fn an_empty_or_broken_reactor_stops() {
    let seed = 42;
    let mut w = parked("atomic", p(10, 10), seed);
    let mut saved = state(&w);
    let part = w.vehicle_reactors(1)[0].part;
    saved["vehicles"]["vehicles"][0]["parts"][part]["fuel"] = json!("plut_cell");
    saved["vehicles"]["vehicles"][0]["parts"][part]["charges"] = json!(1);
    w = load(saved, Wave::CURRENT, seed).unwrap();
    w.toggle_reactors(1).unwrap();
    advance(&mut w, 30);
    assert_eq!(joules(&w), 100_000);
    assert!(!w.vehicle_reactors(1)[0].on);
    let mut saved = state(&w);
    saved["vehicles"]["vehicles"][0]["battery_j"] = json!(0);
    let hurt = &mut saved["vehicles"]["vehicles"][0]["parts"][part];
    hurt["hp"] = json!(0);
    hurt.as_object_mut()
        .unwrap()
        .insert("systems".into(), json!({"generator":{"on":true}}));
    hurt["fuel"] = Value::Null;
    hurt["charges"] = json!(0);
    let mut w = load(saved, Wave::CURRENT, seed).unwrap();
    assert_eq!(w.vehicle_power_sources(1).unwrap().reactor, Some(0));
    advance(&mut w, 30);
    assert_eq!(joules(&w), 0);
    assert!(!w.vehicle_reactors(1)[0].on);
    assert!(w.toggle_reactors(1).is_err());
}

/// What: the plutonium generator needs no fuel and no switch. Why: BN
/// `PERPETUAL`. How: 333 W for 100 s.
#[test]
fn a_plutonium_generator_runs_by_itself() {
    let mut w = parked("sealed", p(10, 10), 42);
    assert!(w.vehicle_reactors(1).is_empty());
    advance(&mut w, 100);
    assert_eq!(joules(&w), 33_300);
}

/// What: a reactor charges a vehicle on the other end of a cable. Why: BN
/// adds the demand of connected vehicles. How: connect an empty car, wait,
/// and compare one long wait with two halves around a save.
#[test]
fn a_reactor_charges_a_connected_vehicle() {
    let seed = 42;
    let mut w = parked("atomic", p(10, 10), seed);
    w.spawn_vehicle("plain", p(8, 10), East, 0).unwrap();
    give(&mut w, "plut_cell");
    give(&mut w, "jumper_cable");
    let part = w.vehicle_reactors(1)[0].part;
    w.load_reactor(1, part).unwrap();
    let cable = w.vehicle_cable_options(1).remove(0);
    w.vehicle_cable_action(1, cable).unwrap();
    w.toggle_reactors(1).unwrap();
    let full = w.vehicle_capacity(1).unwrap() * 1000;
    let mut halves = w.clone();
    advance(&mut w, 2000);
    assert_eq!(joules(&w), full);
    assert_eq!(w.vehicle(2).unwrap().battery_j, full);
    assert_eq!(
        w.vehicle_reactors(1)[0].charges,
        2500 - (2 * full / 100_000) as u32
    );
    advance(&mut halves, 17);
    let mut halves = resume(&halves, seed);
    advance(&mut halves, 1983);
    assert_eq!(state(&halves), state(&w));
}

/// The first seed whose first twenty minutes all have at least light rain,
/// or none of it.
fn rain_seed(raining: bool) -> u64 {
    (0..100_000)
        .find(|&s| {
            (0..20).all(|m| {
                let w = weather(s, m * 60);
                (w.rain && !w.acidic && w.precipitation > 1) == raining
            })
        })
        .unwrap()
}

/// BN collects area times depth, at 1, 4, 6 or 8 mm/h and 250 g a charge.
fn rain(seed: u64, minutes: u64) -> u32 {
    let area = std::f64::consts::PI * 300. * 300.;
    (0..minutes)
        .map(|m| {
            let w = weather(seed, m * 60);
            let rate = [0., 1., 4., 6., 8.][usize::from(w.precipitation)];
            area * rate * 60. / 3600. / 250_000.
        })
        .sum::<f64>() as u32
}

fn tank(w: &World<'_>) -> (Option<String>, u32) {
    let part = &w.vehicle(1).unwrap().parts[3];
    (part.fuel.clone(), part.charges)
}

/// What: a funnel fills the tank under it while rain falls on it. Why: BN
/// `update_time`. How: twenty minutes of rain, resumed in the middle; nothing
/// under a roof and nothing in dry weather.
#[test]
fn a_funnel_collects_rain_only_outdoors_in_rain() {
    let seed = rain_seed(true);
    let mut w = parked("barrel", p(10, 10), seed);
    advance(&mut w, 610);
    let mut w = resume(&w, seed);
    advance(&mut w, 590);
    assert!(rain(seed, 20) > 0);
    assert_eq!(tank(&w), (Some("water".into()), rain(seed, 20)));
    let mut roofed = game(Wave::CURRENT, seed);
    roofed.spawn_vehicle("barrel", p(12, 10), East, 0).unwrap();
    advance(&mut roofed, 1200);
    assert_eq!(tank(&roofed).1, 0);
    let dry = rain_seed(false);
    let mut w = parked("barrel", p(10, 10), dry);
    advance(&mut w, 1200);
    assert_eq!(tank(&w).1, 0);
}

/// What: rain never enters another liquid. Why: BN `can_reload`. How: a tank
/// of gasoline stays as it is. BN tops up clean water as raw water.
#[test]
fn rain_does_not_mix_with_other_liquids() {
    let seed = rain_seed(true);
    for (car, kept) in [("fuelled", "gasoline"), ("clean", "water")] {
        let mut w = game(Wave::CURRENT, seed);
        w.spawn_vehicle(car, p(10, 10), East, 50).unwrap();
        let before = tank(&w);
        assert!(before.1 > 0);
        advance(&mut w, 1200);
        assert_eq!(tank(&w).0.as_deref(), Some(kept));
        let added = if car == "clean" { rain(seed, 20) } else { 0 };
        assert_eq!(tank(&w).1, before.1 + added);
    }
}

/// What: a campaign of an earlier release does not change. Why: the rules
/// belong to this release. How: in wave 2 no source gives anything, mapgen
/// fuel stays away, the new actions are refused and a save with a reactor
/// switched on is refused.
#[test]
fn an_earlier_campaign_has_no_generators() {
    let old = Wave::of_release("0.209.0").unwrap();
    let seed = rain_seed(true);
    for (car, at) in [
        ("mill", p(10, 10)),
        ("boat", p(14, 10)),
        ("atomic", p(10, 10)),
        ("sealed", p(10, 10)),
        ("barrel", p(10, 10)),
    ] {
        let mut w = game(old, seed);
        w.spawn_vehicle(car, at, East, 0).unwrap();
        let parts = w.vehicle(1).unwrap().parts.clone();
        advance(&mut w, 600);
        assert_eq!(
            (joules(&w), &w.vehicle(1).unwrap().parts),
            (0, &parts),
            "{car}"
        );
        assert!(w.vehicle_power_sources(1).is_none());
        assert!(w.toggle_reactors(1).is_err());
        assert!(!state(&w).to_string().contains("generator\":"));
    }
    let mut w = game(old, seed);
    w.spawn_vehicle("atomic", p(10, 10), East, 100).unwrap();
    assert!(w.vehicle(1).unwrap().parts.iter().all(|p| p.fuel.is_none()));
    let mut saved = state(&w);
    saved["vehicles"]["vehicles"][0]["parts"][2]["systems"] = json!({"generator":{"on":true}});
    assert!(load(saved, old, seed).is_err());
}

/// What: a new game spawns reactors with fuel, and a save that gives a state
/// to the wrong part is refused. Why: BN `init_state`; a save is untrusted.
/// How: spawn at half and full fuel and edit saved parts.
#[test]
fn spawned_fuel_and_saved_state_are_checked() {
    let mut w = game(Wave::CURRENT, 42);
    w.spawn_vehicle("atomic", p(10, 10), East, 50).unwrap();
    assert_eq!(w.vehicle_reactors(1)[0].charges, 5000);
    let good = state(&w);
    let part = w.vehicle_reactors(1)[0].part;
    for (index, state) in [
        (0, json!({"on":true})),
        (part, json!({"used_j":100_000})),
        (part, json!({"rain":1})),
    ] {
        let mut bad = good.clone();
        bad["vehicles"]["vehicles"][0]["parts"][index]["systems"] = json!({"generator":state});
        assert!(load(bad, Wave::CURRENT, 42).is_err(), "{index}");
    }
    let mut bad = good.clone();
    bad["vehicles"]["vehicles"][0]["parts"][part]["charges"] = json!(10_001);
    assert!(load(bad, Wave::CURRENT, 42).is_err());
}

/// Two atomic cars that mapgen asks for, one by a symbol of the map and one
/// by `place_vehicles`, each with half of its fuel.
fn atomic_lot() -> (Catalog, MapLibrary) {
    let item =
        |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg"});
    let mut rows = vec![".".repeat(24); 24];
    rows[4].replace_range(4..5, "V");
    let car = json!({"vehicle":"atomic","chance":100,"status":0,"fuel":50,"rotation":0});
    let mut placed = car.clone();
    placed["x"] = json!(18);
    placed["y"] = json!(18);
    let content = json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2,
            "max_volume":"1000 L"},
        {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2,
            "max_volume":"1000 L"},
        item("scrap"),
        {"type":"TOOL","id":"core","name":"core","volume":"1 L","weight":"1 kg",
            "max_charges":10000},
        {"type":"vehicle_part","id":"frame","item":"scrap","location":"structure",
            "durability":40},
        {"type":"vehicle_part","id":"reactor","item":"core","location":"engine_block",
            "durability":40,"epower":1000,"power":100,"fuel_type":"plut_cell",
            "flags":["REACTOR"]},
        {"type":"vehicle","id":"atomic","name":"atomic",
            "parts":[{"x":0,"y":0,"parts":["frame","reactor"]}]},
        {"type":"mapgen","method":"json","om_terrain":"lot","object":{"fill_ter":"floor",
            "rows":rows,"vehicles":{"V":car},"place_vehicles":[placed]}},
    ]);
    let root = std::env::temp_dir().join(format!(
        "crt-vehicle-generators-{}",
        std::process::id()
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), content.to_string()).unwrap();
    let loaded = Catalog::load_with_start_maps(&root).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    loaded
}

/// What: mapgen vehicles keep reactor fuel, and about one reactor in four
/// starts switched on. Why: BN `init_state` fills every reactor; the liquid
/// tank rules must not empty it. How: make the lot with liquid tanks on for
/// many seeds, count the reactors and resume the last game.
#[test]
fn mapgen_fuels_reactors_and_switches_some_on() {
    let (data, maps) = atomic_lot();
    let lot = |seed: u64| {
        let start = maps.build_start(&data, "lot", seed).unwrap();
        World::from_sector(start, seed).unwrap()
    };
    let game = |seed: u64| {
        let mut w = lot(seed);
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Calendar::default())
            .unwrap();
        w.enable_tank_liquids().unwrap();
        w
    };
    let mut on = [0; 2];
    let mut fuels = std::collections::BTreeSet::new();
    for seed in 0..40 {
        let mut w = game(seed);
        w.populate_vehicle_sections(None, seed).unwrap();
        let ids = w.vehicles().map(|v| v.id).collect::<Vec<_>>();
        assert_eq!(ids.len(), 2, "{seed}");
        for (i, id) in ids.into_iter().enumerate() {
            let reactor = w.vehicle_reactors(id).remove(0);
            assert!(
                (4000..=6000).contains(&reactor.charges),
                "{seed} {}",
                reactor.charges
            );
            on[i] += u32::from(reactor.on);
            fuels.insert(reactor.charges);
        }
        if seed == 39 {
            let mut copy = game(seed);
            copy.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(lot(seed)))
                .unwrap();
            assert_eq!(state(&copy), state(&w));
        }
    }
    // One in four of 40 for each way of placing, with room for chance.
    assert!(on.iter().all(|n| (3..=20).contains(n)), "{on:?}");
    assert!(fuels.len() > 10, "{fuels:?}");
}
