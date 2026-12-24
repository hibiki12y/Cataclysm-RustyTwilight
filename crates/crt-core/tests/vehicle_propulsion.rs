//! Watercraft buoyancy, boat/amphibious drag, rail tracking, and water-exit
//! warning tests for `gates::VEH_WATERCRAFT` (V07:water, V07:rail).
use crt_core::{
    vehicles::{PropulsionMode, VehicleAction::*, VehicleCatalog},
    Action, Calendar, Catalog,
    Direction::East,
    MapSpec, Point, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn vehicles_json() -> Value {
    json!([
        {"type":"vehicle_part","id":"frame","item":"light_plate","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"heavy_frame","item":"heavy_plate","location":"structure","symbol":"+",
            "durability":100,"flags":["MOUNTABLE","INITIAL_PART"]},
        {"type":"vehicle_part","id":"hull","item":"light_hull","location":"under","symbol":"=",
            "durability":100,"flags":["FLOATS"]},
        {"type":"vehicle_part","id":"seat","item":"light_plate","symbol":"#","durability":50,
            "flags":["SEAT","BOARDABLE","CONTROLS"]},
        {"type":"vehicle_part","id":"motor","item":"light_plate","symbol":"*","durability":80,
            "power":50,"energy_consumption":40,"fuel_type":"muscle","flags":["ENGINE"]},
        {"type":"vehicle_part","id":"tank","item":"can","symbol":"O","durability":40,"flags":["FLUIDTANK"]},
        {"type":"vehicle_part","id":"wheel","item":"tire","symbol":"0","durability":60,
            "flags":["WHEEL","STEERABLE"]},
        {"type":"vehicle_part","id":"rail_wheel","item":"tire","symbol":"0","durability":60,
            "flags":["WHEEL","RAIL","STEERABLE"]},
        {"type":"vehicle_part","id":"cargo_box","item":"light_plate","symbol":"=","durability":60,
            "size":200,"flags":["CARGO"]},
        {"type":"vehicle","id":"boat","name":"boat","parts":[
            {"x":0,"y":0,"parts":["frame","hull","seat","motor","cargo_box"]},
            {"x":1,"y":0,"parts":["frame","hull"]}]},
        {"type":"vehicle","id":"heavy_boat","name":"heavy_boat","parts":[
            {"x":0,"y":0,"parts":["heavy_frame","hull","seat","motor",{"part":"tank","fuel":"oil"}]},
            {"x":1,"y":0,"parts":["heavy_frame","hull"]}]},
        {"type":"vehicle","id":"amphib","name":"amphib","parts":[
            {"x":0,"y":0,"parts":["frame","hull","seat","motor","cargo_box","wheel"]},
            {"x":1,"y":0,"parts":["frame","hull","wheel"]}]},
        {"type":"vehicle","id":"car","name":"car","parts":[
            {"x":0,"y":0,"parts":["frame","seat","motor",{"part":"tank","fuel":"oil"},"wheel"]},
            {"x":1,"y":0,"parts":["frame","wheel"]}]},
        {"type":"vehicle","id":"railcar","name":"railcar","parts":[
            {"x":0,"y":0,"parts":["frame","seat","motor",{"part":"tank","fuel":"oil"},"rail_wheel"]},
            {"x":1,"y":0,"parts":["frame","rail_wheel"]}]},
        {"type":"vehicle","id":"mixed_rail","name":"mixed_rail","parts":[
            {"x":0,"y":0,"parts":["frame","seat","motor",{"part":"tank","fuel":"oil"},"rail_wheel"]},
            {"x":1,"y":0,"parts":["frame","wheel"]}]}
    ])
}

fn vehicle_catalog() -> VehicleCatalog {
    VehicleCatalog::from_json(&vehicles_json().to_string()).unwrap()
}

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let things = json!([
            {"type":"terrain","id":"t_road","name":"road","symbol":".","move_cost":2,"flags":["TRANSPARENT","FLAT"]},
            {"type":"terrain","id":"t_water_dp","name":"deep water","symbol":"~","move_cost":0,
                "flags":["TRANSPARENT","LIQUID","SWIMMABLE","DEEP_WATER"]},
            {"type":"terrain","id":"t_water_sh","name":"shallow water","symbol":"~","move_cost":4,
                "flags":["TRANSPARENT","LIQUID","SWIMMABLE"]},
            {"type":"terrain","id":"t_toxic","name":"toxic sludge","symbol":"!","move_cost":4,
                "flags":["TRANSPARENT","LIQUID"]},
            {"type":"terrain","id":"t_rail","name":"railroad track","symbol":"=","move_cost":2,
                "flags":["TRANSPARENT","RAIL"]},
            {"type":"terrain","id":"t_wall","name":"wall","symbol":"#","move_cost":0,"flags":["WALL"]},
            {"type":"GENERIC","id":"light_plate","name":"light plate","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"heavy_plate","name":"heavy plate","volume":"1 L","weight":"1000 kg"},
            {"type":"GENERIC","id":"lead_block","name":"lead block","volume":"1 L","weight":"2000 kg"},
            {"type":"GENERIC","id":"light_hull","name":"light hull","volume":"1 L","weight":"10 kg"},
            {"type":"GENERIC","id":"tire","name":"tire","volume":"1 L","weight":"5 kg"},
            {"type":"AMMO","id":"oil","name":"oil","phase":"liquid","volume":"250 ml","weight":"200 g",
                "count":250,"stack_size":250,"ammo_type":"oil"},
            {"type":"CONTAINER","id":"can","name":"can","volume":"10 L","weight":"1 kg","contains":"10 L",
                "seals":true,"watertight":true}
        ]);
        Catalog::from_json(&things.to_string()).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn world_with(rows: Vec<String>, player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_road",
        "terrain": {
            ".": "t_road",
            "~": "t_water_dp",
            "s": "t_water_sh",
            "!": "t_toxic",
            "=": "t_rail",
            "#": "t_wall"
        }
    }))
    .unwrap();
    let mut world = World::new(spec.build(catalog()).unwrap(), player).unwrap();
    world.enable_wave(wave).unwrap();
    world
        .enable_vehicles(&vehicle_catalog(), Calendar::default())
        .unwrap();
    world
}

/// Checks that a buoyant `FLOATS` boat moves on deep water, while an overweight
/// hull and a non-floating land car are rejected from entering deep water.
#[test]
fn buoyant_floats_vehicle_drives_on_deep_water_and_overweight_cannot() {
    let mut rows = vec!["~".repeat(12); 8];
    rows[1] = ".".repeat(12);
    let mut w = world_with(rows, p(2, 1), Wave::CURRENT);
    let boat = w.spawn_vehicle("boat", p(2, 2), East, 100).unwrap();
    assert_eq!(w.vehicle_can_float(boat), Some(true));
    assert_eq!(w.vehicle_propulsion_mode(boat), Some(PropulsionMode::Boat));
    w.vehicle_action(boat, Board).unwrap();
    w.vehicle_action(boat, Start).unwrap();
    let moved = w
        .vehicle_action(
            boat,
            Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert!(moved.moved >= 1);

    let mut rows = vec![".".repeat(12); 8];
    rows[2].replace_range(6..12, "~~~~~~");
    let mut w2 = world_with(rows, p(4, 1), Wave::CURRENT);
    let heavy = w2.spawn_vehicle("heavy_boat", p(2, 2), East, 100).unwrap();
    assert_eq!(w2.vehicle_can_float(heavy), Some(false));
    let car = w2.spawn_vehicle("car", p(4, 2), East, 100).unwrap();
    assert_eq!(w2.vehicle_can_float(car), Some(false));
    w2.vehicle_action(car, Board).unwrap();
    w2.vehicle_action(car, Start).unwrap();
    let hit = w2
        .vehicle_action(
            car,
            Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert!(hit.collision);
}

/// Checks that a wheelless boat cannot drive on dry land, and an amphibious
/// vehicle runs on both land and water with surface-appropriate drag.
#[test]
fn boat_stays_off_land_and_amphibious_switches_drag() {
    let rows = vec!["......~~~~~~".to_owned(); 8];
    let mut w = world_with(rows, p(5, 3), Wave::CURRENT);
    let boat = w.spawn_vehicle("boat", p(6, 3), East, 100).unwrap();
    w.vehicle_action(boat, Board).unwrap();
    w.vehicle_action(boat, Start).unwrap();
    let blocked = w
        .vehicle_action(
            boat,
            Drive {
                steer: 0,
                throttle: -1,
            },
        )
        .unwrap();
    assert_eq!(blocked.moved, 0);
    assert!(blocked.collision);
    w.vehicle_action(boat, Exit).unwrap();

    let amphib_land = w.spawn_vehicle("amphib", p(2, 5), East, 100).unwrap();
    assert_eq!(
        w.vehicle_propulsion_mode(amphib_land),
        Some(PropulsionMode::Amphibious)
    );
    let land_drag = w.vehicle_effective_drag(amphib_land).unwrap();
    let amphib_water = w.spawn_vehicle("amphib", p(7, 5), East, 100).unwrap();
    let water_drag = w.vehicle_effective_drag(amphib_water).unwrap();
    assert_eq!(land_drag, 2.0);
    assert!(water_drag > land_drag);
}

/// Checks that rail vehicles run only on `RAIL` tiles, reject turns that swing
/// wheels off the track, and refuse mixed rail/non-rail wheel setups.
#[test]
fn rail_vehicle_stays_on_rails_and_rejects_invalid_turn() {
    let mut rows = vec![".".repeat(12); 8];
    rows[2] = "=".repeat(12);
    let mut w = world_with(rows, p(2, 1), Wave::CURRENT);
    let rail = w.spawn_vehicle("railcar", p(2, 2), East, 100).unwrap();
    let mixed = w.spawn_vehicle("mixed_rail", p(2, 5), East, 100).unwrap();
    assert_eq!(w.vehicle_can_use_rails(rail), Some(true));
    assert_eq!(w.vehicle_propulsion_mode(rail), Some(PropulsionMode::Rail));
    assert_eq!(w.vehicle_can_use_rails(mixed), Some(false));

    w.vehicle_action(rail, Board).unwrap();
    w.vehicle_action(rail, Start).unwrap();
    let ok = w
        .vehicle_action(
            rail,
            Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert_eq!(ok.moved, 1);

    let bad_turn = w.vehicle_action(
        rail,
        Drive {
            steer: 1,
            throttle: 0,
        },
    );
    assert!(bad_turn.is_err());
    assert!(bad_turn
        .unwrap_err()
        .to_string()
        .contains("rails do not allow"));
}

/// Checks that exiting a boat over water onto a non-swimmable liquid tile
/// reports a warning in `VehicleReport::warning`.
#[test]
fn exit_over_water_warns_on_non_swimmable_tile() {
    let mut rows = vec!["!".repeat(10); 8];
    rows[2].replace_range(2..4, "~~");
    let mut w = world_with(rows, p(2, 1), Wave::CURRENT);
    let boat = w.spawn_vehicle("boat", p(2, 2), East, 100).unwrap();
    w.vehicle_action(boat, Board).unwrap();
    let exit = w.vehicle_action(boat, Exit).unwrap();
    assert_eq!(exit.warning.as_deref(), Some("You cannot swim there!"));

    let mut shore_rows = vec![".".repeat(10); 8];
    shore_rows[2].replace_range(2..4, "~~");
    let mut w_shore = world_with(shore_rows, p(2, 1), Wave::CURRENT);
    let shore_boat = w_shore.spawn_vehicle("boat", p(2, 2), East, 100).unwrap();
    w_shore.vehicle_action(shore_boat, Board).unwrap();
    let shore_exit = w_shore.vehicle_action(shore_boat, Exit).unwrap();
    assert_eq!(shore_exit.warning, None);
}

/// Checks that heavy cargo pushes a buoyant boat over its displacement limit so
/// `vehicle_can_float` turns false and deep-water entry is blocked.
#[test]
fn heavy_cargo_sinks_boat_and_blocks_deep_water() {
    let mut rows = vec![".".repeat(12); 8];
    rows[2].replace_range(6..12, "~~~~~~");
    let mut w = world_with(rows, p(4, 1), Wave::CURRENT);
    let boat = w.spawn_vehicle("amphib", p(4, 2), East, 100).unwrap();
    assert_eq!(w.vehicle_can_float(boat), Some(true));
    let lead = w.place_single_by_id(p(3, 1), "lead_block").unwrap();
    let _ = w.apply(Action::Pickup(lead));
    w.vehicle_action(boat, Store(lead)).unwrap();
    assert_eq!(w.vehicle_can_float(boat), Some(false));
    let metrics = w.vehicle_water_metrics(boat).unwrap();
    assert!(metrics.mass_kg >= 2000.0);
    // Deep-water entry is blocked once cargo pushes mass past buoyancy.
    w.vehicle_action(boat, Board).unwrap();
    w.vehicle_action(boat, Start).unwrap();
    let blocked = w
        .vehicle_action(
            boat,
            Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
    assert!(blocked.collision);
}

/// Checks that games before `gates::VEH_WATERCRAFT` leave propulsion queries
/// disabled and do not change legacy behavior.
#[test]
fn pre_wave_disables_watercraft_and_rail_queries() {
    let mut w = world_with(
        vec![".".repeat(10); 8],
        p(2, 1),
        Wave::of_release("0.209.0").unwrap(),
    );
    let boat = w.spawn_vehicle("boat", p(2, 2), East, 100).unwrap();
    let rail = w.spawn_vehicle("railcar", p(2, 5), East, 100).unwrap();
    assert_eq!(w.vehicle_can_float(boat), None);
    assert_eq!(w.vehicle_propulsion_mode(boat), None);
    assert_eq!(w.vehicle_effective_drag(boat), None);
    assert_eq!(w.vehicle_can_use_rails(rail), None);
}
