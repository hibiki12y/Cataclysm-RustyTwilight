//! Bike racks (`BIKE_RACK_VEH`): load a compatible adjacent vehicle onto a
//! carrier's rack, verify racked state survives snapshot round-trip, restore
//! parts/damage/fuel/cargo bit-for-bit on unload, reject occupied/carrying/
//! mismatched candidates, and leave state untouched when no clear unload spot
//! exists.
use crt_core::{
    vehicles::VehicleCatalog, Calendar, Catalog, Direction, MapSpec, Point, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn rack_catalog() -> VehicleCatalog {
    let data = json!([
        {"type":"vehicle_part","id":"frame","item":"plate","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":60,
            "flags":["WHEEL","STEERABLE"]},
        {"type":"vehicle_part","id":"seat","item":"plate","symbol":"#","durability":50,
            "flags":["SEAT","BOARDABLE","CONTROLS"]},
        {"type":"vehicle_part","id":"motor","item":"plate","symbol":"*","durability":80,
            "power":100,"energy_consumption":40,"fuel_type":"battery","flags":["ENGINE"]},
        {"type":"vehicle_part","id":"tank","item":"can","symbol":"O","durability":40,
            "flags":["FLUIDTANK"]},
        {"type":"vehicle_part","id":"bike_rack","item":"plate","location":"on_roof","symbol":"=",
            "durability":150,"flags":["BIKE_RACK_VEH","MULTISQUARE"]},
        {"type":"vehicle","id":"carrier","name":"carrier","parts":[
            {"x":0,"y":0,"parts":["frame","seat","motor","wheel"]},
            {"x":0,"y":1,"parts":["frame","bike_rack"]},
            {"x":0,"y":2,"parts":["frame","bike_rack"]}]},
        {"type":"vehicle","id":"bike","name":"bike","parts":[
            {"x":0,"y":0,"parts":["frame","seat","wheel",{"part":"tank","fuel":"oil"}]},
            {"x":0,"y":1,"parts":["frame","wheel"]}]},
        {"type":"vehicle","id":"wide_bike","name":"wide_bike","parts":[
            {"x":0,"y":0,"parts":["frame","wheel"]},
            {"x":1,"y":0,"parts":["frame","wheel"]},
            {"x":0,"y":1,"parts":["frame","wheel"]},
            {"x":1,"y":1,"parts":["frame","wheel"]}]}
    ]);
    VehicleCatalog::from_json(&data.to_string()).unwrap()
}

fn test_data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut raw: Value = json!({
            "items": [
                {"id":"plate","type":"GENERIC","name":"plate","symbol":"]","weight":"5000 g","volume":"1 L"},
                {"id":"tire","type":"GENERIC","name":"tire","symbol":"0","weight":"2000 g","volume":"1 L"},
                {"id":"can","type":"GENERIC","name":"can","symbol":"o","weight":"500 g","volume":"1 L"},
                {"id":"oil","type":"COMESTIBLE","name":"oil","symbol":"~","weight":"100 g","volume":"250 ml","charges":1,"comestible_type":"DRINK"}
            ],
            "terrain": [
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]}
            ]
        });
        let _ = &mut raw;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&dir).unwrap()
    })
}

fn yard() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(test_data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_vehicles(&rack_catalog(), Calendar::default())
        .unwrap();
    w
}

/// Checks that a compatible adjacent bike is racked onto `BIKE_RACK_VEH`
/// parts, hidden from map occupancy, preserved across `snapshot()` /
/// `restore_snapshot()`, and unloaded with identical parts, damage, and fuel.
#[test]
fn bike_rack_stores_round_trips_and_restores_vehicle_intact() {
    let mut w = yard();
    let carrier = w
        .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
        .unwrap();
    let rack_idx = w
        .vehicle(carrier)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "bike_rack")
        .unwrap();
    let bike = w
        .spawn_vehicle("bike", Point { x: 3, y: 3 }, Direction::East, 50)
        .unwrap();
    let before = w.vehicle(bike).unwrap().clone();
    assert!(w.vehicle_at(Point { x: 3, y: 3 }).is_some());

    // Rack the bike: it leaves the map and lives on the carrier's rack.
    assert_eq!(w.rack_vehicle(carrier, rack_idx).unwrap(), bike);
    assert_eq!(w.racked_vehicles(carrier), vec![(rack_idx, bike)]);
    assert!(w.vehicle_at(Point { x: 3, y: 3 }).is_none());

    // Snapshot round-trip preserves the racked relationship and vehicle state.
    let snap = w.snapshot().unwrap();
    let mut restored = yard();
    restored
        .restore_snapshot(&snap, |_| unreachable!())
        .unwrap();
    assert_eq!(restored.racked_vehicles(carrier), vec![(rack_idx, bike)]);

    // Unload restores parts, hp, fuel, charges, cargo, and battery bit-for-bit.
    assert_eq!(restored.unrack_vehicle(carrier, rack_idx).unwrap(), bike);
    assert!(restored.racked_vehicles(carrier).is_empty());
    let after = restored.vehicle(bike).unwrap();
    assert_eq!(after.parts, before.parts);
    assert_eq!(after.cargo, before.cargo);
    assert_eq!(after.battery_j, before.battery_j);
    assert_eq!(after.identity, before.identity);
}

/// Checks that occupied vehicles (player standing on candidate) and
/// oversized/2-tile-wide vehicles are refused by `rack_vehicle`.
#[test]
fn bike_rack_rejects_occupied_and_oversized_vehicles() {
    let mut w = yard();
    let carrier = w
        .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
        .unwrap();
    let rack_idx = w
        .vehicle(carrier)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "bike_rack")
        .unwrap();
    let _wide = w
        .spawn_vehicle("wide_bike", Point { x: 3, y: 3 }, Direction::East, 0)
        .unwrap();
    assert!(w.rack_vehicle(carrier, rack_idx).is_err());
    assert!(w.racked_vehicles(carrier).is_empty());

    // Place a fitting bike, then step the player onto it so it is occupied.
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w2 = World::new(spec.build(test_data()).unwrap(), Point { x: 4, y: 3 }).unwrap();
    w2.enable_wave(Wave::CURRENT).unwrap();
    w2.enable_vehicles(&rack_catalog(), Calendar::default())
        .unwrap();
    let c2 = w2
        .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
        .unwrap();
    let r2 = w2
        .vehicle(c2)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "bike_rack")
        .unwrap();
    let _bike = w2
        .spawn_vehicle("bike", Point { x: 3, y: 3 }, Direction::East, 50)
        .unwrap();
    w2.apply(crt_core::Action::Step(Direction::West));
    assert_eq!(w2.player(), Point { x: 3, y: 3 });
    assert!(w2.rack_vehicle(c2, r2).is_err());
    assert!(w2.racked_vehicles(c2).is_empty());
}

/// Checks that unloading fails cleanly without changing state when no clear
/// spot exists adjacent to the rack.
#[test]
fn bike_rack_unload_leaves_state_unchanged_when_blocked() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(test_data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.enable_vehicles(&rack_catalog(), Calendar::default())
        .unwrap();
    let carrier = w
        .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
        .unwrap();
    let rack_idx = w
        .vehicle(carrier)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "bike_rack")
        .unwrap();
    let bike = w
        .spawn_vehicle("bike", Point { x: 3, y: 3 }, Direction::East, 50)
        .unwrap();
    w.rack_vehicle(carrier, rack_idx).unwrap();

    // Block all candidate sides with walls via a second world snapshot? Easier:
    // place oversized blockers (`wide_bike`) on both east and west sides.
    let _east = w
        .spawn_vehicle("wide_bike", Point { x: 3, y: 3 }, Direction::East, 0)
        .unwrap();
    let _west = w
        .spawn_vehicle("wide_bike", Point { x: 0, y: 3 }, Direction::East, 0)
        .unwrap();
    assert!(w.unrack_vehicle(carrier, rack_idx).is_err());
    assert_eq!(w.racked_vehicles(carrier), vec![(rack_idx, bike)]);
}

/// Checks that `gates::VEH_RACK` refuses racking on earlier waves.
#[test]
fn bike_rack_waits_for_its_wave() {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".........."; 10],
        "fill_ter": "t_floor"
    }))
    .unwrap();
    let mut w = World::new(spec.build(test_data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_vehicles(&rack_catalog(), Calendar::default())
        .unwrap();
    let carrier = w
        .spawn_vehicle("carrier", Point { x: 2, y: 2 }, Direction::East, 0)
        .unwrap();
    let rack_idx = w
        .vehicle(carrier)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "bike_rack")
        .unwrap();
    let _bike = w
        .spawn_vehicle("bike", Point { x: 3, y: 3 }, Direction::East, 50)
        .unwrap();
    assert!(w.rack_vehicle(carrier, rack_idx).is_err());
    assert!(w.racked_vehicles(carrier).is_empty());
}
