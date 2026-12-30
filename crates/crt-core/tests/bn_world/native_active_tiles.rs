//! BN saves a clock and the parameters of every active furniture tile. An
//! import carries each one on from there.
use super::*;
use crt_core::{mods::ModIndex, vehicles::VehicleAction};
use std::{path::Path, sync::OnceLock};

const NOON: u32 = 43_200;
/// The square of the first device, and of the second.
const FIRST: Point = Point { x: 62, y: 62 };

fn jumping() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        ModIndex::discover(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods"))
            .unwrap()
            .resolve(&["jump_pad"])
            .unwrap()
            .load_with_maps()
            .unwrap()
            .0
    })
}

/// One indoor submap with a furniture and its saved tile on (2,2), (3,2)...
fn import(turn: u32, version: u8, tiles: &[(&str, Value)], data: &Catalog) -> BnSave {
    let files = Files::new();
    let mut input = map();
    input[0]["version"] = json!(version);
    input[0]["items"] = json!([]);
    input[0]["vehicles"] = json!([]);
    let mut furniture = vec![];
    let mut active = vec![];
    for (x, (id, tile)) in (2..).zip(tiles) {
        furniture.push(json!([x, 2, id]));
        if !tile.is_null() {
            active.extend([json!([x, 2]), tile.clone()]);
        }
    }
    input[0]["furniture"] = json!(furniture);
    input[0]["active_furniture"] = json!(active);
    files.map(&input);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(turn);
        s["active_monsters"] = json!([]);
    });
    BnSave::load_world(&files.0.join("test.sav"), data).unwrap()
}

fn battery(stored: u32) -> (&'static str, Value) {
    (
        "f_battery",
        json!(["battery", {"stored": stored, "max_stored": 10000}]),
    )
}

fn solar(last: i64) -> (&'static str, Value) {
    (
        "f_solar_unit",
        json!(["solar", {"last_updated": last, "power": 80}]),
    )
}

fn lamp(last: i64) -> (&'static str, Value) {
    (
        "f_floor_lamp_on",
        json!(["steady_consumer", {"last_updated": last, "power": 3, "consume_every": 300,
            "transform": {"id": "f_floor_lamp", "msg": ""}}]),
    )
}

fn pad(last: i64, ticks: i32) -> (&'static str, Value) {
    (
        "f_jumppad",
        json!(["countdown", {"last_updated": last, "timer": 5, "ticks": ticks,
            "transform": {"id": "f_null", "msg": ""}}]),
    )
}

/// A campaign without weather: the sun is exact and the wind is 1 m/s.
fn still<'a>(save: &BnSave, data: &'a Catalog) -> World<'a> {
    let mut w = save.build_nearby(data).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.populate_residents(None, 81).unwrap();
    w.finish_start_observation().unwrap();
    w
}

fn stored(w: &World) -> u64 {
    w.grid().unwrap().stored_kj
}

fn furniture<'a>(w: &World<'a>, x: u16) -> Option<&'a str> {
    let at = Point { x, ..FIRST };
    w.map().at(at).unwrap().furniture.map(|f| f.id.as_str())
}

fn saved(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Restores a snapshot into a fresh world of the same import.
fn resume<'a>(save: &BnSave, data: &'a Catalog, value: &Value) -> anyhow::Result<World<'a>> {
    let mut w = still(save, data);
    w.restore_snapshot(&serde_json::from_value(value.clone())?, |_| unreachable!())?;
    Ok(w)
}

/// What: the time between the saved clock and the save is paid once, and the
/// stored charge is not paid again. Why: BN's first update after a load does
/// exactly this. How: one battery of 100 kJ (or as given) and one device,
/// with numbers from `active_tile_data.cpp`, then the same file reloaded.
#[test]
fn devices_catch_up_from_their_saved_clock_once() {
    let turbine = |last: i64| {
        (
            "f_wind_turbine_rotor",
            json!(["wind", {"last_updated": last, "power": 603}]),
        )
    };
    let weak = (
        "f_solar_unit",
        json!(["solar", {"last_updated": NOON - 1, "power": 40}]),
    );
    let plutonium = (
        "f_grid_plut_generator",
        json!(["steady_consumer", {"last_updated": 42000, "power": -100, "consume_every": 300}]),
    );
    let noon = i64::from(NOON);
    for (turn, bank, devices, expected) in [
        (NOON, 100, vec![solar(noon - 1)], 148),
        (NOON, 100, vec![solar(noon)], 100),
        (NOON, 100, vec![solar(noon - 601)], 196),
        (NOON, 100, vec![solar(noon - 3600)], 388),
        (NOON, 100, vec![weak], 124),
        (NOON, 100, vec![solar(50_000)], 100),
        (300, 100, vec![solar(-5)], 100),
        (NOON, 9990, vec![solar(noon - 1)], 10000),
        (NOON, 100, vec![turbine(noon - 601)], 642),
        (NOON, 100, vec![turbine(noon - 1), turbine(noon - 1)], 460),
        (NOON, 100, vec![lamp(42_000)], 88),
        (NOON, 100, vec![lamp(43_800)], 106),
        (0, 100, vec![lamp(-300)], 97),
        (NOON, 100, vec![plutonium], 500),
    ] {
        let mut tiles = vec![battery(bank)];
        tiles.extend(devices);
        let save = import(turn, 30, &tiles, data());
        let w = still(&save, data());
        assert_eq!(stored(&w), expected, "{tiles:?}");
        let snapshot = saved(&w);
        assert_eq!(saved(&resume(&save, data(), &snapshot).unwrap()), snapshot);
    }
}

/// What: later production comes at BN's calendar boundaries, not after whole
/// elapsed minutes. Why: a panel saved one second before 12:00 pays then.
/// How: import at 43199 and 43201, wait across the boundaries, and resume in
/// the middle.
#[test]
fn production_follows_the_calendar_after_the_import() {
    for (turn, waits) in [
        (NOON - 1, [(0, 100), (1, 148), (599, 148), (1, 196)]),
        (NOON + 1, [(0, 100), (598, 100), (1, 148), (600, 196)]),
    ] {
        let tiles = [battery(100), solar(i64::from(turn))];
        let save = import(turn, 30, &tiles, data());
        let mut w = still(&save, data());
        for (seconds, expected) in waits {
            w.advance_time(seconds * 100).unwrap();
            assert_eq!(stored(&w), expected, "{turn}+{seconds}");
            let mut resumed = resume(&save, data(), &saved(&w)).unwrap();
            assert_eq!(saved(&resumed), saved(&w));
            resumed.advance_time(100).unwrap();
            let mut on = w.clone();
            on.advance_time(100).unwrap();
            assert_eq!(saved(&resumed), saved(&on));
        }
    }
}

/// What: BN runs the devices of a grid one by one and switches furniture at
/// the end. Why: the order of the squares decides whether a lamp is paid.
/// How: an empty bank, a lamp and a panel in both orders, then a watcher.
#[test]
fn catch_up_follows_the_order_of_the_squares() {
    let last = i64::from(NOON - 1);
    let dark = still(
        &import(NOON, 30, &[battery(0), lamp(last), solar(last)], data()),
        data(),
    );
    assert_eq!(
        (stored(&dark), furniture(&dark, 63)),
        (48, Some("f_floor_lamp"))
    );
    let lit = still(
        &import(NOON, 30, &[battery(0), solar(last), lamp(last)], data()),
        data(),
    );
    assert_eq!(
        (stored(&lit), furniture(&lit, 64)),
        (45, Some("f_floor_lamp_on"))
    );
    assert_eq!(
        saved(&dark)["settlement"]["zones"]["valley"]["changes"],
        json!({})
    );
    for (bank, expected) in [(4, "f_floor_lamp"), (5, "f_floor_lamp_on")] {
        let watcher = (
            "f_floor_lamp",
            json!(["charge_watcher", {"last_updated": NOON, "min_power": 5,
                "transform": {"id": "f_floor_lamp_on", "msg": ""}}]),
        );
        let w = still(&import(NOON, 30, &[battery(bank), watcher], data()), data());
        assert_eq!(furniture(&w, 63), Some(expected));
        assert_eq!(stored(&w), u64::from(bank));
    }
}

/// What: a watcher without a next furniture removes its square. Why: BN
/// queues the transform without asking whether there is one. How: a bank at
/// and below the minimum.
#[test]
fn a_watcher_without_a_next_furniture_removes_itself() {
    for (bank, expected) in [(4, Some("f_floor_lamp")), (5, None)] {
        let watcher = (
            "f_floor_lamp",
            json!(["charge_watcher", {"last_updated": NOON, "min_power": 5,
                "transform": {"id": "f_null", "msg": ""}}]),
        );
        let save = import(NOON, 30, &[battery(bank), watcher], data());
        let w = still(&save, data());
        assert_eq!(furniture(&w, 63), expected, "{bank}");
        resume(&save, data(), &saved(&w)).unwrap();
    }
}

/// What: a portal that BN makes from another saved type is kept and reported.
/// Why: below submap version 30 BN replaces the tile with the definition of
/// the furniture. How: a lamp's consumer saved on a portal.
#[test]
fn an_old_tile_on_a_portal_becomes_its_record() {
    let tiles = [("t_dimensional_portal_linked", lamp(i64::from(NOON - 1)).1)];
    let save = import(NOON, 29, &tiles, data());
    let kept = serde_json::to_value(&save).unwrap();
    let state = &kept["nearby"]["conditions"]["devices"][0]["state"];
    assert_eq!(
        (&state["type"], &state["load_radius"], &state["bionic_tap"]),
        (&json!("portal"), &json!(2), &json!(true))
    );
    assert!(save.warnings().iter().any(|w| w.starts_with("Portals and")));
    resume(&save, data(), &saved(&still(&save, data()))).unwrap();
}

/// What: a saved tile of another type than its furniture. Why: BN replaces it
/// below submap version 30 and keeps it in version 30. How: a lamp's consumer
/// saved on a panel, and a battery saved on a panel.
#[test]
fn another_saved_type_follows_the_submap_version() {
    let on_panel = ("f_solar_unit", lamp(i64::from(NOON - 1)).1);
    for (version, expected) in [(29, 148), (30, 100)] {
        let save = import(NOON, version, &[battery(100), on_panel.clone()], data());
        assert_eq!(stored(&still(&save, data())), expected, "{version}");
    }
    let bank_on_panel = ("f_solar_unit", battery(500).1);
    let save = import(NOON, 29, &[battery(100), bank_on_panel], data());
    assert_eq!(stored(&still(&save, data())), 100);
}

/// What: a jump pad goes on from its saved rest. Why: BN stores `ticks`, -1
/// for a pad that has not started, and may store more than its timer. How:
/// the mod Jump Pad, waits to the last second, and a reload in the middle.
#[test]
fn countdowns_continue_from_the_saved_rest() {
    let noon = i64::from(NOON);
    for (ticks, last, left) in [
        (4, noon - 1, 3),
        (-1, noon - 1, 4),
        (8, noon - 1, 7),
        (4, noon + 100, 104),
    ] {
        let save = import(NOON, 30, &[pad(last, ticks)], jumping());
        let mut w = still(&save, jumping());
        w.advance_time((left - 1) * 100).unwrap();
        assert_eq!(furniture(&w, 62), Some("f_jumppad"), "{ticks} {last}");
        let mut resumed = resume(&save, jumping(), &saved(&w)).unwrap();
        assert_eq!(saved(&resumed), saved(&w));
        resumed.advance_time(100).unwrap();
        assert_eq!(furniture(&resumed, 62), None, "{ticks} {last}");
        let after = saved(&resumed);
        assert_eq!(saved(&resume(&save, jumping(), &after).unwrap()), after);
    }
    let due = still(&import(NOON, 30, &[pad(noon - 5, 3)], jumping()), jumping());
    assert_eq!(furniture(&due, 62), None);
    assert!(saved(&due)["settlement"]["zones"]["valley"]
        .get("timers")
        .is_none());
}

/// What: a restore refuses energy and deadlines that the import cannot have.
/// Why: the catch-up is part of the start and must not be edited. How: change
/// one value of the first snapshot, or a later deadline, and compare with the
/// unchanged file.
#[test]
fn caught_up_state_cannot_be_forged() {
    let tiles = [battery(100), solar(i64::from(NOON - 1))];
    let save = import(NOON, 30, &tiles, data());
    let w = still(&save, data());
    let original = saved(&w);
    resume(&save, data(), &original).unwrap();
    let banks = "/settlement/zones/valley/banks";
    for charge in [100, 147] {
        let mut altered = original.clone();
        let bank = altered.pointer_mut(banks).unwrap().as_object_mut().unwrap();
        *bank.values_mut().next().unwrap() = json!(charge);
        assert!(resume(&save, data(), &altered).is_err(), "{charge}");
    }
    let save = import(NOON, 30, &[pad(i64::from(NOON - 1), 4)], jumping());
    let mut w = still(&save, jumping());
    let timers = "/settlement/zones/valley/timers";
    for later in [false, true] {
        let original = saved(&w);
        resume(&save, jumping(), &original).unwrap();
        for end in [u64::from(later), 60] {
            let mut altered = original.clone();
            let timer = altered
                .pointer_mut(timers)
                .unwrap()
                .as_object_mut()
                .unwrap();
            *timer.values_mut().next().unwrap() = json!(end);
            assert!(resume(&save, jumping(), &altered).is_err(), "{end}");
        }
        w.advance_time(100).unwrap();
    }
}

/// What: portals and links to other grids are kept and do nothing. Why: they
/// are not ported yet. How: check every saved value in the import, then two
/// linked, unpaused grid links that would pay upkeep in BN after 300 s.
#[test]
fn portals_and_grid_links_are_records_only() {
    let link = |target: [i32; 3]| {
        (
            "f_power_portal_linked",
            json!(["grid_link", {"last_updated": NOON - 1, "linked": true, "paused": false,
                "target_dim_id": "", "target_pos": target}]),
        )
    };
    let portal = (
        "t_dimensional_portal_linked",
        json!(["portal", {"last_updated": NOON - 1, "linked": true, "allow_bionic_tap": true,
            "one_way": true, "load_radius": 2, "linkable_item_flag": "FLAG",
            "dynamic_special": "special", "target_dim_id": "other", "target_pos": [1, 2, -3]}]),
    );
    // Each link points at the square of the other, so BN would pay upkeep.
    let tiles = [battery(100), link([-8, -10, 0]), link([-9, -10, 0]), portal];
    let save = import(NOON, 30, &tiles, data());
    let warning = "Portals and links to other grids are kept as records only. They do not work.";
    assert_eq!(save.warnings().iter().filter(|w| *w == warning).count(), 1);
    let kept = serde_json::to_value(&save).unwrap();
    assert_eq!(
        kept["nearby"]["conditions"]["devices"],
        json!([
            {"position": {"x": 63, "y": 62}, "last": NOON - 1, "state": {"type": "grid_link",
                "linked": true, "paused": false,
                "target": {"dimension": "", "position": [-8, -10, 0]}}},
            {"position": {"x": 64, "y": 62}, "last": NOON - 1, "state": {"type": "grid_link",
                "linked": true, "paused": false,
                "target": {"dimension": "", "position": [-9, -10, 0]}}},
            {"position": {"x": 65, "y": 62}, "last": NOON - 1, "state": {"type": "portal",
                "linked": true, "bionic_tap": true, "one_way": true, "load_radius": 2,
                "item_flag": "FLAG", "special": "special",
                "target": {"dimension": "other", "position": [1, 2, -3]}}},
        ])
    );
    let save: BnSave = serde_json::from_value(kept.clone()).unwrap();
    let mut w = still(&save, data());
    w.advance_time(60_000).unwrap();
    assert_eq!(stored(&w), 100);
    assert_eq!(furniture(&w, 63), Some("f_power_portal_linked"));
    assert_eq!(serde_json::to_value(&save).unwrap(), kept);
    resume(&save, data(), &saved(&w)).unwrap();
}

/// What: an import of an earlier release keeps its rules. Why: released saves
/// replay unchanged. How: the old shape has no records; nothing is caught up,
/// a panel under a roof gives nothing, and records cannot be added by hand.
#[test]
fn earlier_imports_do_not_catch_up() {
    let tiles = [battery(100), solar(i64::from(NOON - 3600))];
    let current = serde_json::to_value(import(NOON, 30, &tiles, data())).unwrap();
    for release in ["0.206.0", "0.208.0", "0.209.0"] {
        let mut old = current.clone();
        rewind(&mut old, release);
        let forged: anyhow::Result<()> = serde_json::from_value::<BnSave>(old.clone())
            .map_err(anyhow::Error::from)
            .and_then(|save| save.build_nearby(data()).map(drop));
        assert!(forged.is_err(), "{release}");
        old["nearby"]["conditions"]
            .as_object_mut()
            .unwrap()
            .remove("devices");
        let save: BnSave = serde_json::from_value(old).unwrap();
        let mut w = still(&save, data());
        assert_eq!(stored(&w), 100);
        w.advance_time(60_000).unwrap();
        assert_eq!(stored(&w), 100);
        let snapshot = saved(&w);
        assert!(snapshot["settlement"]["zones"]["valley"]
            .get("timers")
            .is_none());
        assert_eq!(saved(&resume(&save, data(), &snapshot).unwrap()), snapshot);
    }
    let mut unwired = current;
    unwired.as_object_mut().unwrap().remove("wiring");
    assert!(serde_json::from_value::<BnSave>(unwired)
        .map_err(anyhow::Error::from)
        .and_then(|save| save.build_nearby(data()).map(drop))
        .is_err());
}

/// The vehicle of the cable tests stands next to the player on this square.
const CAR: [i32; 3] = [-6, -7, 0];
/// The absolute square of the first device.
const CONNECTOR: [i32; 3] = [-10, -10, 0];

fn connector(vehicles: &[[i32; 3]]) -> (&'static str, Value) {
    (
        "f_cable_connector",
        json!(["vehicle_connector", {"last_updated": NOON, "connected_vehicles": vehicles}]),
    )
}

/// A chassis with a battery of this charge, a headlight and, as asked, a
/// cable to the grid at `CONNECTOR`.
fn car(charge: u32, cables: usize) -> Value {
    let [x, y, z] = CONNECTOR;
    // An empty battery holds nothing. BN reads a stack of 0 as the default 100.
    let cell = json!([{"typeid":"battery","charges":charge}]);
    let cell = if charge == 0 { json!([]) } else { cell };
    let mut parts = vec![
        json!({"id":"frame_vertical","base":{"typeid":"frame"},"mount_dx":0,"mount_dy":0}),
        json!({"id":"storage_battery","mount_dx":0,"mount_dy":0,
            "base":{"typeid":"storage_battery","contents":{"items":cell}}}),
        json!({"id":"headlight","base":{"typeid":"car_headlight"},"mount_dx":0,"mount_dy":0}),
    ];
    for _ in 0..cables {
        parts.push(
            json!({"id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
            "mount_dx":0,"mount_dy":0,"flags":32,
            "target_first_x":x,"target_first_y":y,"target_first_z":z,
            "target_second_x":x,"target_second_y":y,"target_second_z":z}),
        );
    }
    json!({"type":"none","posx":6,"posy":5,"faceDir":0,"parts":parts})
}

/// One submap with furniture on (2,2), (3,2)... and vehicles.
fn parked(tiles: &[(&str, Value)], vehicles: &[Value]) -> BnSave {
    let files = Files::new();
    let mut input = map();
    input[0]["items"] = json!([]);
    input[0]["vehicles"] = json!(vehicles);
    let mut furniture = vec![];
    let mut active = vec![];
    for (x, (id, tile)) in (2..).zip(tiles) {
        furniture.push(json!([x, 2, id]));
        active.extend([json!([x, 2]), tile.clone()]);
    }
    input[0]["furniture"] = json!(furniture);
    input[0]["active_furniture"] = json!(active);
    files.map(&input);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(NOON);
        s["active_monsters"] = json!([]);
    });
    BnSave::load_world(&files.0.join("test.sav"), data()).unwrap()
}

/// `still` with the vehicle rules that cables need.
fn linked(save: &BnSave) -> World<'static> {
    rigged(save, false)
}

/// The same with the weather and the food clock of a real campaign, which
/// make vehicles and grids take turns.
fn living(save: &BnSave) -> World<'static> {
    rigged(save, true)
}

fn rigged(save: &BnSave, weather: bool) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    w.enable_lifecycle(81).unwrap();
    if weather {
        w.enable_environment(save.calendar(), 81).unwrap();
        w.enable_food_temperature().unwrap();
    }
    w.enable_senses(save.calendar()).unwrap();
    w.enable_layered_floors(None).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    if weather {
        w.enable_vehicle_refrigeration().unwrap();
    }
    w.enable_vehicle_cables().unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.populate_residents(None, 81).unwrap();
    w.finish_start_observation().unwrap();
    w
}

/// Restores into a fresh world and checks that it saves the same bytes.
fn reload(save: &BnSave, w: &World) -> World<'static> {
    let value = saved(w);
    let mut fresh = rigged(save, w.vehicle_refrigeration_enabled());
    fresh
        .restore_snapshot(
            &serde_json::from_value(value.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(saved(&fresh), value);
    fresh
}

fn charge(w: &World) -> u64 {
    w.vehicle(1).unwrap().battery_j
}

/// What: a connector feeds the grid from its vehicle and fills the vehicle
/// with what the banks cannot take. Why: BN's `distribution_grid::mod_resource`
/// draws the banks first and then the connected vehicle. How: a lamp that is
/// 12 kJ behind on 5 kJ of bank, and a panel tick on a full bank.
#[test]
fn a_connector_draws_from_and_fills_its_vehicle() {
    let discharge = [battery(5), lamp(i64::from(NOON - 1200)), connector(&[CAR])];
    let save = parked(&discharge, &[car(100, 0)]);
    let w = linked(&save);
    assert_eq!((stored(&w), charge(&w)), (0, 93_000));
    assert_eq!(furniture(&w, 63), Some("f_floor_lamp_on"));
    assert_eq!(w.grid().unwrap().available_kj(), 93);
    reload(&save, &w);
    // Without the list the car stays full and the lamp goes out.
    let loose = [battery(5), lamp(i64::from(NOON - 1200)), connector(&[])];
    let w = linked(&parked(&loose, &[car(100, 0)]));
    assert_eq!((stored(&w), charge(&w)), (0, 100_000));
    assert_eq!(furniture(&w, 63), Some("f_floor_lamp"));

    let full = [
        battery(10_000),
        solar(i64::from(NOON - 1)),
        connector(&[CAR]),
    ];
    let save = parked(&full, &[car(100, 0)]);
    let w = linked(&save);
    assert_eq!((stored(&w), charge(&w)), (10_000, 148_000));
    reload(&save, &w);
}

/// What: the grid cable of a vehicle reaches the batteries of the grid, with
/// no entry at the connector, and the energy is exact. Why: BN's two
/// relations are independent. How: an empty car with its headlight on for a
/// minute, in one action and in sixty, with a reload between.
#[test]
fn a_grid_cable_powers_the_lights_of_an_empty_car() {
    let tiles = [connector(&[]), battery(100)];
    let save = parked(&tiles, &[car(0, 1)]);
    let mut w = living(&save);
    assert_eq!(w.grid_cables().len(), 1);
    assert_eq!(w.vehicle_network_charge_j(1), Some(100_000));
    // The grid has no entry, so it sees its banks alone.
    assert_eq!(w.grid().unwrap().available_kj(), 100);
    let car = w.vehicle(1).unwrap().position([0, 0]).unwrap();
    let ahead = Point {
        x: car.x + 2,
        ..car
    };
    assert!(!w.vehicle_illuminates(ahead));
    w.vehicle_action(1, VehicleAction::ToggleLights).unwrap();
    assert!(w.vehicle_illuminates(ahead));
    let watts = {
        let before = w.vehicle_network_charge_j(1).unwrap();
        w.advance_time(100).unwrap();
        before - w.vehicle_network_charge_j(1).unwrap()
    };
    assert!(watts > 0);
    let start = w.vehicle_network_charge_j(1).unwrap();
    let mut long = w.clone();
    long.advance_time(6_000).unwrap();
    assert_eq!(long.vehicle_network_charge_j(1), Some(start - 60 * watts));
    assert!(long.vehicle(1).unwrap().lights_on);
    let mut short = w;
    for i in 0..60 {
        short.advance_time(100).unwrap();
        if i == 30 {
            short = reload(&save, &short);
        }
    }
    assert_eq!(
        saved(&short)["vehicles"]["cables"],
        saved(&long)["vehicles"]["cables"]
    );
    assert_eq!(stored(&short), stored(&long));
    assert_eq!(charge(&short), charge(&long));
    assert!(reload(&save, &long).vehicle_illuminates(ahead));
}

/// What: a car with an empty battery and a cooler that the grid feeds starts
/// a campaign with the cooler on. Why: BN takes the draw from the grid and
/// leaves the cooler on; the grid exists only after the vehicles. How: a
/// minifridge on a grid cable, with a charged bank and with an empty one.
#[test]
fn a_cooler_runs_from_a_grid_cable() {
    for (bank, running) in [(100, true), (0, false)] {
        let mut fridge = car(0, 1);
        fridge["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"minifridge",
            "base":{"typeid":"minifridge"},"enabled":true,"mount_dx":0,"mount_dy":0}));
        let save = parked(&[connector(&[]), battery(bank)], &[fridge]);
        let w = living(&save);
        let cooling = !w.vehicle(1).unwrap().cooling_parts.is_empty();
        assert_eq!(cooling, running, "{bank}");
        reload(&save, &w);
    }
}

/// What: the player sees each grid cable and can unplug it. Why: the spool is
/// the player's item. How: two cables between one car and one connector; one
/// is taken off, with one entry, and the other one keeps working.
#[test]
fn a_grid_cable_is_listed_and_unplugged() {
    let tiles = [connector(&[CAR, CAR]), battery(100)];
    let save = parked(&tiles, &[car(100, 2)]);
    let mut w = linked(&save);
    let options = w.vehicle_cable_options(1);
    assert_eq!(options.len(), 2);
    let choice = options[0].clone();
    assert_eq!(
        (choice.other, choice.disconnect, choice.cable.as_str()),
        (1, true, "jumper_cable")
    );
    let report = w.vehicle_cable_action(1, choice.clone()).unwrap();
    assert_eq!((report.elapsed, report.produced), (500, vec![choice.item]));
    assert_eq!(w.instance(choice.item).unwrap().position, None);
    assert_eq!(w.tool_charges(choice.item), Some(3));
    assert_eq!(w.grid_cables().len(), 1);
    assert_eq!(w.grid_entries()[0].vehicles, [CAR]);
    let mut w = reload(&save, &w);
    let rest = w.vehicle_cable_options(1);
    let last = rest.into_iter().find(|o| o.disconnect).unwrap();
    w.vehicle_cable_action(1, last).unwrap();
    assert!(w.grid_cables().is_empty() && w.grid_entries().is_empty());
    assert_eq!(w.vehicle_network_charge_j(1), Some(100_000));
    reload(&save, &w);
}

/// What: forged cable state is refused. Why: a checkpoint must not make
/// energy or cables. How: one edit at a time on an accepted snapshot.
#[test]
fn grid_cables_cannot_be_forged() {
    let tiles = [connector(&[CAR]), battery(100)];
    let save = parked(&tiles, &[car(100, 1)]);
    let w = linked(&save);
    let good = saved(&reload(&save, &w));
    for (pointer, value) in [
        ("/vehicles/cables/grid/0/carry_j", json!(1000)),
        ("/vehicles/cables/grid/0/target", json!([0, 0, 0])),
        ("/vehicles/cables/grid/0/item", json!(0)),
        ("/vehicles/cables/grid/0/vehicle", json!(2)),
        (
            "/vehicles/cables/entries/0/vehicles",
            json!([[-6, -7, 0], [-6, -7, 0]]),
        ),
        ("/vehicles/cables/entries/0/connector", json!([0, 0, 0])),
        ("/vehicles/vehicles/0/battery_j", json!(100_001)),
    ] {
        let mut changed = good.clone();
        match changed.pointer_mut(pointer) {
            Some(slot) => *slot = value,
            None => changed["vehicles"]["cables"]["grid"][0]["carry_j"] = value,
        }
        let mut copy = linked(&save);
        let result = copy.restore_snapshot(
            &serde_json::from_value(changed).unwrap(),
            |_| unreachable!(),
        );
        assert!(result.is_err(), "accepted {pointer}");
    }
    // Later the cables may be fewer, but the car has not moved: a drive
    // drops the cable first.
    let mut on = w.clone();
    on.advance_time(100).unwrap();
    let good = saved(&reload(&save, &on));
    let x = good["vehicles"]["vehicles"][0]["origin"]["x"]
        .as_u64()
        .unwrap();
    for (pointer, value) in [
        ("/vehicles/vehicles/0/origin/x", json!(x + 1)),
        ("/vehicles/vehicles/0/facing", json!("south")),
        ("/vehicles/cables/grid/0/rank", json!(1)),
    ] {
        let mut changed = good.clone();
        match changed.pointer_mut(pointer) {
            Some(slot) => *slot = value,
            None => changed["vehicles"]["cables"]["grid"][0]["rank"] = value,
        }
        let snapshot = serde_json::from_value(changed).unwrap();
        let result = linked(&save).restore_snapshot(&snapshot, |_| unreachable!());
        assert!(result.is_err(), "accepted {pointer}");
    }
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.209.0");
    old["nearby"]["conditions"]
        .as_object_mut()
        .unwrap()
        .remove("devices");
    assert!(serde_json::from_value::<BnSave>(old)
        .map_err(anyhow::Error::from)
        .and_then(|save| save.build_nearby(data()).map(drop))
        .is_err());
}

/// What: a connector whose vehicle is gone, and a cable that hangs on no
/// connector. Why: BN leaves both behind when a cable is damaged. How: the
/// import says so for the first; the second keeps its grid.
#[test]
fn stale_connector_lists_are_reported() {
    let tiles = [battery(100), connector(&[[0, 0, 0]])];
    let save = parked(&tiles, &[car(100, 0)]);
    assert!(save
        .warnings()
        .contains("A grid connector without its saved vehicle was left disconnected."));
    let w = linked(&save);
    assert_eq!(w.grid().unwrap().available_kj(), 100);
    reload(&save, &w);
}

/// What: a car that drives off drops its grid cable and leaves the list of
/// the connector. Why: BN's cables are `UNMOUNT_ON_MOVE`. How: the survivor
/// starts in an electric bicycle that hangs on the grid and drives once. BN can
/// also save the car just after it started, so a moving one must load too.
#[test]
fn a_departing_car_drops_its_grid_cable() {
    departs(0);
    departs(358);
}

fn departs(velocity: i32) {
    let [x, y, z] = CONNECTOR;
    let part = |id: &str, item: &str, x, y| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y});
    let mut bike = json!({"type":"bicycle_electric","posx":5,"posy":5,"faceDir":0,
        "pivot":[3,1,0],"engine_on":true,
        "parts":[part("xlframe_vertical_2","xlframe",3,1),part("saddle_pedal","saddle",3,1),
            part("foot_pedals","foot_crank",3,1),part("wheel_bicycle","wheel_bicycle",4,1),
            part("wheel_bicycle_rear","wheel_bicycle",2,1),
            part("engine_electric_tiny","motor_tiny",3,1),
            part("small_storage_battery","small_storage_battery",3,1),
            {"id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
                "mount_dx":3,"mount_dy":1,"flags":32,
                "target_first_x":x,"target_first_y":y,"target_first_z":z,
                "target_second_x":x,"target_second_y":y,"target_second_z":z}]});
    bike["parts"][1]["passenger_id"] = json!(1);
    bike["parts"][1]["flags"] = json!(1);
    bike["parts"][6]["base"]["charges"] = json!(125);
    bike["velocity"] = json!(velocity);
    let pivot = [-7, -7, 0];
    let tile = connector(&[pivot]);
    let files = Files::new();
    let mut input = map();
    input[0]["items"] = json!([]);
    input[0]["vehicles"] = json!([bike]);
    input[0]["furniture"] = json!([[2, 2, tile.0]]);
    input[0]["active_furniture"] = json!([[2, 2], tile.1]);
    files.map(&input);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(NOON);
        s["active_monsters"] = json!([]);
        s["player"]["in_vehicle"] = json!(true);
        s["player"]["controlling_vehicle"] = json!(true);
    });
    // The neighbor of the fixture stands where the rear wheel is.
    let mut overmap: Value = serde_json::from_str(
        std::fs::read_to_string(files.0.join("o.-1.-1"))
            .unwrap()
            .split_once('\n')
            .unwrap()
            .1,
    )
    .unwrap();
    overmap["npcs"][0]["abs_pos"] = json!([-11, -5, 0]);
    files.write("o.-1.-1", overmap);
    let save = BnSave::load_world(&files.0.join("test.sav"), data()).unwrap();
    let w = linked(&save);
    assert_eq!(w.grid_entries()[0].vehicles, [pivot]);
    let spool = w.grid_cables()[0].item;
    let mut w = reload(&save, &w);
    let report = w
        .vehicle_action(
            1,
            VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert_eq!(report.produced, [spool]);
    assert!(w.grid_cables().is_empty() && w.grid_entries().is_empty());
    assert!(w.instance(spool).unwrap().position.is_some());
    assert_eq!(w.imported_grid_cables(), 1);
    reload(&save, &w);
}

/// What: the charge that a grid reads is the sum that a walk from its first
/// vehicle reaches. Why: BN measured 1630 kJ for a bank of 100 next to a
/// cabled car of 1530, and `get_resource` reads the car alone without the
/// cable. How: the same bank and car, with and without the cable.
#[test]
fn a_grid_reads_the_charge_that_its_vehicle_reaches() {
    let tiles = [connector(&[CAR]), battery(100)];
    for (cables, available) in [(1, 1630), (0, 1530)] {
        let save = parked(&tiles, &[car(1530, cables)]);
        let w = linked(&save);
        let grid = w.grid().unwrap();
        assert_eq!((grid.stored_kj, grid.available_kj()), (100, available));
    }
}
