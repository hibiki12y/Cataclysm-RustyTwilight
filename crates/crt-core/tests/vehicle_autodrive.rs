//! Tests for destination-directed vehicle autodrive (`gates::VEH_AUTODRIVE`).

use crt_core::{
    vehicles::{AutodriveStop, VehicleAction, VehicleCatalog, AUTODRIVE_MAX_NODES},
    Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn cars() -> &'static VehicleCatalog {
    static CARS: OnceLock<VehicleCatalog> = OnceLock::new();
    CARS.get_or_init(|| {
        let part = |id: &str, item: &str, location: &str, flags: &[&str]| {
            json!({
                "type": "vehicle_part",
                "id": id,
                "item": item,
                "location": location,
                "durability": 100,
                "epower": 0,
                "power": 500,
                "flags": flags
            })
        };
        let rows = json!([
            part("t_frame", "frame", "structure", &["MOUNTABLE"]),
            part("t_seat", "seat", "center", &["SEAT", "BOARDABLE"]),
            part("t_controls", "vehicle_controls", "on_floor", &["CONTROLS", "STEERABLE"]),
            part("t_wheel", "wheel", "under", &["WHEEL", "STEERABLE"]),
            json!({
                "type": "vehicle_part", "id": "t_motor", "item": "motor",
                "location": "engine_block", "durability": 100,
                "fuel_type": "battery", "epower": -500, "power": 500,
                "flags": ["ENGINE"]
            }),
            part("t_bat", "storage_battery", "fuel_source", &["BATTERY"]),
            {
                "type": "vehicle",
                "id": "t_long_car",
                "name": "long car",
                "parts": [
                    {"x": 0, "y": 0, "parts": ["t_frame", "t_seat", "t_controls", "t_wheel", "t_motor", "t_bat"]},
                    {"x": 1, "y": 0, "parts": ["t_frame", "t_wheel"]},
                    {"x": 2, "y": 0, "parts": ["t_frame", "t_wheel"]}
                ]
            }
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

fn fresh_world(rows: Vec<String>, player: Point, wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_dirt",
        "terrain": {"#": "t_wall_wood"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), player).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_combat().unwrap();
    w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 7)
        .unwrap();
    w.enable_vehicles(cars(), Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    w
}

fn setup(rows: Vec<String>, player: Point, wave: Wave) -> (World<'static>, u32) {
    let mut w = fresh_world(rows, player, wave);
    let id = w
        .spawn_vehicle(
            "t_long_car",
            Point {
                x: player.x + 1,
                y: player.y,
            },
            Direction::East,
            100,
        )
        .unwrap();
    w.vehicle_action(id, VehicleAction::Board).unwrap();
    w.vehicle_action(id, VehicleAction::Start).unwrap();
    (w, id)
}

/// Checks that autodrive routes around a wall using whole-body 45-degree steps,
/// refuses to start when sealed off, and respects the A* node expansion cap.
#[test]
fn autodrive_routes_whole_body_and_refuses_impossible_or_capped_paths() {
    let mut rows = vec![".".repeat(24); 24];
    // Vertical wall blocking direct east travel from (3, 10) to (12, 10), with a gap at y=4.
    for (y, row) in rows.iter_mut().enumerate() {
        if (6..=14).contains(&y) {
            row.replace_range(8..9, "#");
        }
    }
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    let goal = Point { x: 12, y: 10 };
    assert!(w.plan_autodrive_path(id, goal, 2).is_none());
    assert!(w
        .plan_autodrive_path(id, goal, AUTODRIVE_MAX_NODES)
        .is_some());

    w.start_autodrive(id, goal).unwrap();
    let mut reason = None;
    for _ in 0..80 {
        reason = w.step_autodrive(id).unwrap();
        if reason.is_some() {
            break;
        }
    }
    assert_eq!(reason, Some(AutodriveStop::Arrived));
    assert_eq!(w.vehicle(id).unwrap().origin, goal);
    assert_eq!(
        w.vehicle_autodrive_stop_reason(id),
        Some(AutodriveStop::Arrived)
    );

    // Completely sealed destination must refuse to start.
    let mut sealed = vec![".".repeat(20); 20];
    sealed[10].replace_range(12..15, "###");
    sealed[11].replace_range(12..15, "#.#");
    sealed[12].replace_range(12..15, "###");
    let (mut w, id) = setup(sealed, Point { x: 3, y: 11 }, Wave::CURRENT);
    assert!(w.start_autodrive(id, Point { x: 13, y: 11 }).is_err());
    assert!(w.vehicle_autodrive_destination(id).is_none());
}

/// Checks that saving and restoring mid-drive yields the exact same path and
/// arrival, and that idle vehicles omit `autodrive` from snapshots.
#[test]
fn autodrive_round_trips_mid_drive_and_omits_when_idle() {
    let rows = vec![".".repeat(20); 20];
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    let idle_json: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(!idle_json.to_string().contains("\"autodrive\""));

    let goal = Point { x: 14, y: 6 };
    w.start_autodrive(id, goal).unwrap();
    let start_j = w.vehicle(id).unwrap().battery_j;
    for _ in 0..3 {
        assert_eq!(w.step_autodrive(id).unwrap(), None);
    }
    assert!(
        w.vehicle(id).unwrap().battery_j < start_j,
        "autodrive must spend engine power on each step"
    );
    let snap = w.snapshot().unwrap();
    let mut r = fresh_world(rows, Point { x: 3, y: 10 }, Wave::CURRENT);
    r.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        r.vehicle_autodrive_destination(id),
        Some((w.active_zone(), goal))
    );

    let run = |world: &mut World<'static>| -> Vec<Point> {
        let mut trace = Vec::new();
        for _ in 0..40 {
            let stop = world.step_autodrive(id).unwrap();
            trace.push(world.vehicle(id).unwrap().origin);
            if stop == Some(AutodriveStop::Arrived) {
                break;
            }
        }
        trace
    };
    assert_eq!(run(&mut w), run(&mut r));
    assert_eq!(w.vehicle(id).unwrap().origin, goal);
}

/// Checks that autodrive stops with explicit reasons for a visible hostile,
/// a newly blocked path, and driver damage, and stays gated off on `0.209.0`.
#[test]
fn autodrive_stops_for_hostile_obstacle_damage_and_respects_wave() {
    let rows = vec![".".repeat(20); 20];

    // Visible hostile monster stops autodrive immediately.
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    w.start_autodrive(id, Point { x: 12, y: 10 }).unwrap();
    w.spawn_monster(Point { x: 7, y: 10 }, "mon_zombie")
        .unwrap();
    assert_eq!(
        w.step_autodrive(id).unwrap(),
        Some(AutodriveStop::HostileSpotted)
    );
    assert_eq!(
        w.vehicle_autodrive_stop_reason(id),
        Some(AutodriveStop::HostileSpotted)
    );

    // Pre-wave release 0.209.0 keeps autodrive disabled and rejects tampered snapshots.
    if let Some(old) = Wave::of_release("0.209.0") {
        let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, old);
        assert!(!w.autodrive_enabled());
        assert!(w.start_autodrive(id, Point { x: 12, y: 10 }).is_err());

        let (mut cur, cid) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
        cur.start_autodrive(cid, Point { x: 12, y: 10 }).unwrap();
        let mut tampered: Value = serde_json::to_value(cur.snapshot().unwrap()).unwrap();
        tampered["wave"] = serde_json::to_value(old).unwrap();
        let snap: crt_core::WorldSnapshot = serde_json::from_value(tampered).unwrap();
        let mut old_fresh = fresh_world(rows.clone(), Point { x: 3, y: 10 }, old);
        assert!(old_fresh
            .restore_snapshot(&snap, |_| unreachable!())
            .is_err());
    }

    // Unboarded vehicle cannot be stepped (must not teleport driver back).
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    w.start_autodrive(id, Point { x: 12, y: 10 }).unwrap();
    w.vehicle_action(id, VehicleAction::Stop).unwrap();
    w.vehicle_action(id, VehicleAction::Exit).unwrap();
    assert!(w.step_autodrive(id).is_err());

    // Damaged driver stops immediately with AutodriveStop::Damaged.
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    w.start_autodrive(id, Point { x: 12, y: 10 }).unwrap();
    let mut val: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    val["vehicles"]["vehicles"][0]["systems"]["autodrive"]["start_hp"] = json!(w.hp() + 1);
    let snap: crt_core::WorldSnapshot = serde_json::from_value(val).unwrap();
    let mut r = fresh_world(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    r.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(r.step_autodrive(id).unwrap(), Some(AutodriveStop::Damaged));

    // Newly blocked path stops immediately with AutodriveStop::Blocked.
    let mut sealed = vec![".".repeat(20); 20];
    sealed[10].replace_range(12..15, "###");
    sealed[11].replace_range(12..15, "#.#");
    sealed[12].replace_range(12..15, "###");
    let (mut w, id) = setup(sealed.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    w.start_autodrive(id, Point { x: 8, y: 10 }).unwrap();
    let mut val: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    val["vehicles"]["vehicles"][0]["systems"]["autodrive"]["destination"] =
        json!({"x": 13, "y": 11});
    let snap: crt_core::WorldSnapshot = serde_json::from_value(val).unwrap();
    let mut r = fresh_world(sealed, Point { x: 3, y: 10 }, Wave::CURRENT);
    r.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(r.step_autodrive(id).unwrap(), Some(AutodriveStop::Blocked));

    // Exhausted battery stops with AutodriveStop::NoPower.
    let (mut w, id) = setup(rows.clone(), Point { x: 3, y: 10 }, Wave::CURRENT);
    w.start_autodrive(id, Point { x: 12, y: 10 }).unwrap();
    let mut val: Value = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    val["vehicles"]["vehicles"][0]["battery_j"] = json!(0);
    let snap: crt_core::WorldSnapshot = serde_json::from_value(val).unwrap();
    let mut r = fresh_world(rows, Point { x: 3, y: 10 }, Wave::CURRENT);
    r.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(r.step_autodrive(id).unwrap(), Some(AutodriveStop::NoPower));
}

/// Checks that autodrive enforces driver/control guards (dead driver and
/// passenger-only rider), sheds `UNMOUNT_ON_MOVE` jumper cables on move, and
/// pulls a towed vehicle through `systems.step` while keeping the save
/// reloadable.
#[test]
fn autodrive_checks_guards_passengers_and_towing() {
    let rows = vec![".".repeat(32); 24];
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_pavement",
    }))
    .unwrap();
    let base = || {
        let mut w = World::new(spec.build(data()).unwrap(), Point { x: 9, y: 8 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        w.enable_environment(cal, 7).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), cal)
            .unwrap();
        w.enable_vehicle_cables().unwrap();
        w
    };
    let mut w = base();
    let car = w
        .spawn_vehicle("car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    let bike = w
        .spawn_vehicle("bicycle", Point { x: 6, y: 10 }, Direction::East, 0)
        .unwrap();
    let parked = w
        .spawn_vehicle("bicycle", Point { x: 11, y: 13 }, Direction::East, 0)
        .unwrap();
    w.give_starting_item(data().item_kind("hd_tow_cable").unwrap())
        .unwrap();
    w.give_starting_item(data().item_kind("jumper_cable_heavy").unwrap())
        .unwrap();
    let tow = w
        .vehicle_cable_options(car)
        .into_iter()
        .find(|o| o.tow && o.other == bike)
        .expect("tow option");
    w.vehicle_cable_action(car, tow).unwrap();
    let jumper = w
        .vehicle_cable_options(car)
        .into_iter()
        .find(|o| !o.tow && !o.disconnect && o.other == parked)
        .expect("jumper cable option");
    w.vehicle_cable_action(car, jumper).unwrap();
    assert!(w
        .vehicle_cable_options(car)
        .iter()
        .any(|o| !o.tow && o.disconnect && o.other == parked));
    w.vehicle_action(car, VehicleAction::Board).unwrap();
    w.vehicle_action(car, VehicleAction::Start).unwrap();

    // Dead driver cannot start autodrive.
    let no_inj = || {
        let mut d = World::new(spec.build(data()).unwrap(), Point { x: 9, y: 8 }).unwrap();
        d.enable_wave(Wave::CURRENT).unwrap();
        d.set_survivor(Survivor::new(data())).unwrap();
        let cal = Calendar::new(0, 12, 14).unwrap();
        d.enable_vehicles(data().vehicle_catalog().unwrap(), cal)
            .unwrap();
        d
    };
    let mut dead = no_inj();
    dead.spawn_vehicle("car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    dead.vehicle_action(1, VehicleAction::Board).unwrap();
    dead.vehicle_action(1, VehicleAction::Start).unwrap();
    let mut dead_snap = serde_json::to_value(dead.snapshot().unwrap()).unwrap();
    dead_snap["hp"] = json!(0);
    let mut dead = no_inj();
    dead.restore_snapshot(
        &serde_json::from_value(dead_snap).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(dead.hp(), 0);
    assert!(dead.start_autodrive(1, Point { x: 20, y: 10 }).is_err());

    // Passenger-only rider cannot start autodrive.
    let mut rider = no_inj();
    let rcar = rider
        .spawn_vehicle("car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    rider.vehicle_action(rcar, VehicleAction::Board).unwrap();
    rider.vehicle_action(rcar, VehicleAction::Start).unwrap();
    rider.vehicle_action(rcar, VehicleAction::Release).unwrap();
    assert!(rider.passenger_only());
    assert!(rider.start_autodrive(rcar, Point { x: 20, y: 10 }).is_err());

    // Active autodrive sheds UNMOUNT_ON_MOVE cables, pulls the towed bicycle,
    // and reloads cleanly.
    let bike_before = w.vehicle(bike).unwrap().origin;
    let car_before = w.vehicle(car).unwrap().origin;
    w.start_autodrive(car, Point { x: 20, y: 10 }).unwrap();
    for _ in 0..10 {
        if w.step_autodrive(car).unwrap().is_some() {
            break;
        }
    }
    assert!(w.vehicle(car).unwrap().origin.x > car_before.x);
    assert!(w.vehicle(bike).unwrap().origin.x > bike_before.x);
    assert!(!w
        .vehicle_cable_options(car)
        .iter()
        .any(|o| !o.tow && o.disconnect && o.other == parked));
    let saved = w.snapshot().unwrap();
    let mut reloaded = base();
    reloaded
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(
        reloaded.vehicle(bike).unwrap().origin,
        w.vehicle(bike).unwrap().origin
    );
}
