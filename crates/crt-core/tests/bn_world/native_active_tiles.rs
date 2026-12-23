//! BN saves a clock and the parameters of every active furniture tile. An
//! import carries each one on from there.
use super::*;
use crt_core::mods::ModIndex;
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
    let tiles = [battery(100), link([0, 0, 0]), portal];
    let save = import(NOON, 30, &tiles, data());
    let warning = "Portals and links to other grids are kept as records only. They do not work.";
    assert_eq!(save.warnings().iter().filter(|w| *w == warning).count(), 1);
    let kept = serde_json::to_value(&save).unwrap();
    assert_eq!(
        kept["nearby"]["conditions"]["devices"],
        json!([
            {"position": {"x": 63, "y": 62}, "last": NOON - 1, "state": {"type": "grid_link",
                "linked": true, "paused": false,
                "target": {"dimension": "", "position": [0, 0, 0]}}},
            {"position": {"x": 64, "y": 62}, "last": NOON - 1, "state": {"type": "portal",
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
