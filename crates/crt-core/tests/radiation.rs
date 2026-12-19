//! BN ground readings are in mSv/h. An existing body dose, gas in the air
//! and the physical contents of the pack must remain distinct across saves.
use crt_core::{
    overmap::SiteCatalog, Action, Calendar, Catalog, FieldKind, MapLibrary, MapSpec, Outcome,
    Point, RadiationProtection, Scan, Survivor, World, WorldSnapshot,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
};

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}
fn catalog() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}
fn fixture(amount: u16) -> (Catalog, MapLibrary, SiteCatalog) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let data = json!([
        {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
        {"type":"GENERIC","id":"nail"},
        {"type":"trap","id":"tr_blade","name":"blade","symbol":"^","visibility":2,"avoidance":6,"difficulty":0,"action":"blade"},
        {"type":"mapgen","method":"json","nested_mapgen_id":"point","object":{"mapgensize":[2,1],
            "set":[{"point":"radiation","x":1,"y":0,"amount":amount}]}},
        {"type":"mapgen","method":"json","om_terrain":[["west","east"]],"object":{
            "fill_ter":"floor","rows":vec![".".repeat(48);24],"rotation":1,
            "set":[
                {"line":"radiation","x":4,"y":2,"x2":1,"y2":2,"amount":17},
                {"line":"radiation","x":2,"y":0,"x2":2,"y2":0,"amount":9},
                {"square":"radiation","x":3,"y":8,"x2":1,"y2":7,"amount":8},
                {"point":"radiation","x":3,"y":8,"amount":0},
                {"square":"radiation","x":28,"y":4,"x2":29,"y2":5,"amount":[2,8]},
                {"point":"radiation","x":30,"y":4,"repeat":0,"amount":65535}
            ],
            "place_fields":[{"field":"fd_smoke","x":[28,37],"y":[5,10]}],
            "place_traps":[{"trap":"tr_blade","x":[28,37],"y":[8,12]}],
            "place_item":[{"item":"nail","x":[27,33],"y":[6,18],"amount":[1,4]}],
            "place_nested":[{"chunks":["point"],"x":29,"y":4,"rotation":1}]}},
        {"type":"city_building","id":"joined","overmaps":[{"point":[0,0,0],"overmap":"west_north"},{"point":[1,0,0],"overmap":"east_west"}]},
        {"type":"mapgen","method":"json","om_terrain":"outside","object":{"fill_ter":"floor","set":[{"point":"radiation","x":24,"y":0,"amount":2}]}},
        {"type":"mapgen","method":"json","om_terrain":"zero","object":{"fill_ter":"floor","set":[{"point":"radiation","x":5,"y":0,"amount":2,"chance":0}]}},
        {"type":"mapgen","method":"json","om_terrain":"bad_line","object":{"fill_ter":"floor","set":[{"line":"radiation","x":2,"y":0,"amount":2}]}},
        {"type":"mapgen","method":"json","om_terrain":"over","object":{"fill_ter":"floor","set":[{"square":"radiation","x":0,"y":0,"x2":23,"y2":23,"amount":1,"repeat":65535}]}}
    ]);
    let dir = std::env::temp_dir().join(format!(
        "crt-radiation-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("map.json"), data.to_string()).unwrap();
    let (catalog, library) = Catalog::load_with_start_maps(&dir).unwrap();
    let sites = SiteCatalog::load(&dir).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    (catalog, library, sites)
}

fn starting<'a>(data: &'a Catalog, library: &'a MapLibrary, enabled: bool) -> World<'a> {
    let map = library.build_start(data, "east", 42).unwrap().map;
    let mut w = World::new(map, p(18, 5)).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    if enabled {
        w.enable_radiation(7).unwrap();
    }
    w
}
fn equipped() -> World<'static> {
    let (data, _) = catalog();
    let spec: MapSpec =
        serde_json::from_value(json!({"fill_ter":"t_floor","rows":["....","...."]})).unwrap();
    let mut w = World::new(spec.build(data).unwrap(), p(0, 0)).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_radiation(11).unwrap();
    w
}
fn give(w: &mut World, id: &str) -> u64 {
    let k = w.map().catalog().item_kind(id).unwrap();
    w.give_starting_item(k).unwrap()
}
fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}
fn reject(w: &mut World, altered: Value) {
    let input: WorldSnapshot = serde_json::from_value(altered).unwrap();
    let old = snapshot(w);
    assert!(w.restore_snapshot(&input, |_| unreachable!()).is_err());
    assert_eq!(snapshot(w), old);
}

/// Exercise the original axis ordering and zero-length line exception, a
/// cropped, rotated child overwriting its parent, and the facing of its OMT.
#[test]
fn radiation_survives_nested_rotations_and_site_assembly() {
    let (data, maps, sites) = fixture(811);
    let a = maps.build_start(&data, "west", 42).unwrap().map;
    assert_eq!(a.irradiated_squares().count(), 9);
    assert_eq!(a.initial_radiation(p(21, 1)), Some(0));
    for x in 2..=4 {
        assert_eq!(a.initial_radiation(p(21, x)), Some(17));
    }
    assert_eq!(a.initial_radiation(p(23, 2)), Some(9));
    assert_eq!(a.initial_radiation(p(15, 3)), Some(0));
    assert_eq!(a.initial_radiation(p(0, 24)), None);
    let b = maps.build_start(&data, "east", 42).unwrap();
    assert_eq!(b.map.irradiated_squares().count(), 4);
    assert_eq!(b.map.initial_radiation(p(18, 5)), Some(811));
    let floor = sites
        .build_floor(&data, &maps, "joined", 0, 42)
        .unwrap()
        .generated;
    assert_eq!(floor.map.irradiated_squares().count(), 13);
    assert_eq!(floor.map.initial_radiation(p(29, 5)), Some(811));
    let (other, library, _) = fixture(0);
    let clean = library.build_start(&other, "east", 42).unwrap();
    assert_eq!(clean.map.initial_radiation(p(18, 5)), Some(0));
    assert_eq!(b.spawns, clean.spawns);
    assert_eq!(b.map.initial_traps(), clean.map.initial_traps());
    assert_eq!(b.map.initial_fields(), clean.map.initial_fields());
}

/// Refuse unsafe coordinates, missing endpoints, invalid chance and a
/// repeated area whose expansion would exceed the shared mapgen budget.
#[test]
fn radiation_generation_is_bounded() {
    let (data, maps, _) = fixture(1);
    for id in ["outside", "zero", "bad_line", "over"] {
        assert!(maps.build_start(&data, id, 42).is_err(), "{id}");
    }
}

/// BN's toxic dump contains the inclusive rectangle (3,3) through (21,16).
/// Every square draws a separate value in the specified range.
#[test]
fn actual_dump_is_irradiated_only_inside_the_fence() {
    let (data, maps) = catalog();
    let first = maps.build_start(data, "toxic_dump", 42).unwrap().map;
    let again = maps.build_start(data, "toxic_dump", 42).unwrap().map;
    assert!(first.irradiated_squares().eq(again.irradiated_squares()));
    assert_eq!(first.irradiated_squares().count(), 266);
    assert!(first
        .irradiated_squares()
        .all(|(q, n)| (3..=21).contains(&q.x)
            && (3..=16).contains(&q.y)
            && (20..=60).contains(&n)));
    assert!(first.irradiated_squares().any(|(_, n)| n == 60));
    assert!(first.irradiated_squares().any(|(_, n)| n == 20));
}

/// Importing a changed origin or modifying the dose before the first
/// second must fail atomically. Legacy campaigns have no radiation layer.
#[test]
fn radiation_binds_only_new_campaigns_to_their_background() {
    let (data, maps, _) = fixture(400);
    let (other, changed, _) = fixture(401);
    let mut w = starting(&data, &maps, true);
    let original = snapshot(&w);
    let mut altered = original.clone();
    altered["environment"]["exposure"]["radiation"] = json!(9);
    reject(&mut w, altered);
    let mut old = starting(&data, &maps, false);
    let mut wrong = starting(&other, &changed, true);
    reject(&mut wrong, original.clone());
    reject(&mut old, original);
    assert!(snapshot(&old)["environment"].get("radiation").is_none());
    old.advance_time(5000).unwrap();
    assert_eq!(old.radiation_at(old.player()), None);
    assert_eq!(old.exposure().unwrap().radiation, 0);
    let mut compatible = starting(&other, &changed, false);
    compatible
        .restore_snapshot(&old.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
}

/// Gas leaves permanent local fallout. A fractional turn, a trip to a
/// second map and a reload must never shift exposure or spread between maps.
#[test]
fn dose_and_fallout_follow_the_same_clock_after_a_partial_turn() {
    let (data, maps, _) = fixture(400);
    let mut w = starting(&data, &maps, true);
    let here = w.player();
    w.add_field(p(0, 0), FieldKind::NuclearGas, 1).unwrap();
    let mut direct = w.clone();
    w.advance_time(99).unwrap();
    assert_eq!(w.exposure().unwrap().radiation, 7);
    let mut restored = starting(&data, &maps, true);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    restored.advance_time(1901).unwrap();
    direct.advance_time(2000).unwrap();
    assert_eq!(snapshot(&direct), snapshot(&restored));
    assert!(direct.exposure().unwrap().radiation > 7);
    let deposit = direct.radiation_at(p(0, 0)).unwrap();
    assert!((1..=20).contains(&deposit));
    let new = || World::new(maps.build_start(&data, "west", 42).unwrap().map, p(1, 1)).unwrap();
    direct.enter_zone("west", Some(new())).unwrap();
    assert_eq!(direct.radiation_at(p(0, 0)), Some(0));
    let mut reprise = starting(&data, &maps, true);
    reprise
        .restore_snapshot(&direct.snapshot().unwrap(), |id| {
            assert_eq!(id, "west");
            Ok(new())
        })
        .unwrap();
    reprise.enter_zone("valley", None).unwrap();
    assert_eq!(reprise.radiation_at(here), Some(400));
    assert_eq!(reprise.radiation_at(p(0, 0)), Some(deposit));
    let mut altered = snapshot(&restored);
    altered["environment"]["radiation"]["deposits"]["valley"]["576"] = json!(1);
    reject(&mut restored, altered);
}

/// Use an actual charged light cell after an incompatible one. Inspect the
/// ground, the survivor and the implanted dosimeter, then reject empty scans.
#[test]
fn a_handheld_counter_and_a_dosimeter_pay_their_own_supplies() {
    let mut w = equipped();
    w.enable_bionics(&["bio_power_storage", "bio_geiger"], 100)
        .unwrap();
    give(&mut w, "cobalt_60");
    let meter = give(&mut w, "geiger_off");
    let other = give(&mut w, "medium_battery_cell");
    w.set_initial_charge(other, 8).unwrap();
    assert_eq!(w.item_radiation(), 1);
    assert!(w.scan_radiation(Scan::Ground).is_err());
    let empty = give(&mut w, "light_battery_cell");
    w.set_initial_charge(empty, 0).unwrap();
    let id = give(&mut w, "light_battery_cell");
    w.set_initial_charge(id, 2).unwrap();
    let mut new = w.clone();
    let body = w.scan_radiation(Scan::Implant).unwrap();
    assert_eq!((body.level, body.spent), (11, 100));
    assert_eq!((w.bionic_power_j(), w.elapsed_moves()), (0, 0));
    assert!(w.scan_radiation(Scan::Implant).is_err());
    let ground = w.scan_radiation(Scan::Ground).unwrap();
    assert_eq!(
        (ground.level, ground.meter, ground.cell),
        (0, Some(meter), Some(id))
    );
    assert_eq!(w.battery(id).unwrap().charges, 1);
    new.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(new.radiation_reading(), w.radiation_reading());
    assert_eq!(new.scan_radiation(Scan::Body).unwrap().items, Some(1));
    assert_eq!(new.battery(id).unwrap().charges, 0);
    assert_eq!(new.battery(other).unwrap().charges, 8);
    let old = snapshot(&new);
    assert!(new.scan_radiation(Scan::Ground).is_err());
    assert_eq!(snapshot(&new), old);
    let mut malformed = old;
    malformed["environment"]["radiation"]["last"]["cell"] = json!(meter);
    reject(&mut new, malformed);
}

/// Test an inventory source with actual BN suits. Protection applies only
/// while worn, and the emitted dose cannot silently become negative.
#[test]
fn radioactive_items_and_worn_suits_change_the_dose() {
    let dose = |suit: Option<&str>, protection| {
        let mut w = equipped();
        for _ in 0..10 {
            give(&mut w, "cobalt_60");
        }
        assert_eq!(w.item_radiation(), 10);
        if let Some(id) = suit {
            let armor = give(&mut w, id);
            let kind = w.instance(armor).unwrap().kind;
            assert_eq!(w.radiation_protection(), RadiationProtection::None);
            assert_eq!(w.apply(Action::ToggleInstance(armor)), Outcome::Worn(kind));
        }
        assert_eq!(w.radiation_protection(), protection);
        w.advance_time(20000).unwrap();
        w.exposure().unwrap().radiation
    };
    let normal = dose(None, RadiationProtection::None);
    let resistant = dose(Some("aep_suit"), RadiationProtection::Resistant);
    let proof = dose(Some("hazmat_suit"), RadiationProtection::Immune);
    assert!(normal > resistant && resistant > proof);
    assert_eq!(proof, 11);
}
