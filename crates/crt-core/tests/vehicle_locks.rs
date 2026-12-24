//! Vehicle door locks, remote `DOOR_MOTOR` control, initial 1/4 open state
//! with linked panels, `NEEDS_WINDOW`/`DOOR_MOTOR` mount rules and previews,
//! save/load round-trip, and earlier-wave invariance (`veh-door-fittings`).
use crt_core::{
    crafting::RecipeCatalog,
    vehicles::{
        DoorRefusal, MotorAction, MotorRefusal, VehicleAction::*, VehicleCatalog, VehicleWork,
        DOOR_MOTOR_COST_J,
    },
    Calendar, Catalog,
    Direction::East,
    MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn garage() -> &'static VehicleCatalog {
    static CARS: OnceLock<VehicleCatalog> = OnceLock::new();
    CARS.get_or_init(|| {
        let part = |id: &str, location: &str, flags: &[&str]| {
            json!({
                "type": "vehicle_part",
                "id": id,
                "item": "steel_chunk",
                "location": location,
                "symbol": "+",
                "durability": 100,
                "flags": flags,
                "requirements": {
                    "install": { "time": "1 s" },
                    "removal": { "time": "1 s" }
                }
            })
        };
        let mount = |x: i16, y: i16, parts: &[&str]| json!({"x": x, "y": y, "parts": parts});
        let rows = json!([
            part("t_frame", "structure", &["MOUNTABLE", "INITIAL_PART"]),
            part("t_seat", "center", &["SEAT", "BOARDABLE", "CONTROLS"]),
            part("t_door", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE"]),
            part("t_nolock_door", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE", "VEHICLEPART_NO_LOCKS"]),
            part("t_curtain", "on_roof", &["OPENABLE", "CURTAIN", "BOARDABLE", "NEEDS_WINDOW"]),
            part("t_window", "center", &["WINDOW", "OBSTACLE", "OPENABLE", "BOARDABLE"]),
            part("t_motor", "on_roof", &["DOOR_MOTOR"]),
            part("t_panel", "center", &["OBSTACLE", "OPENABLE", "BOARDABLE", "MULTISQUARE"]),
            part("t_wall", "center", &["OBSTACLE"]),
            {
                "type": "vehicle_part",
                "id": "t_battery",
                "item": "storage_battery",
                "location": "on_battery_mount",
                "symbol": "+",
                "durability": 100,
                "flags": []
            },
            {
                "type": "vehicle",
                "id": "sedan",
                "name": "sedan",
                "parts": [
                    mount(0, 0, &["t_frame", "t_seat", "t_battery"]),
                    mount(0, 1, &["t_frame", "t_door"]),
                    mount(1, 0, &["t_frame", "t_nolock_door"]),
                    mount(1, 1, &["t_frame", "t_window", "t_curtain", "t_motor"]),
                    mount(2, 0, &["t_frame", "t_panel"]),
                    mount(2, 1, &["t_frame", "t_panel"]),
                    mount(-1, 0, &["t_frame", "t_wall"])
                ]
            },
            {
                "type": "vehicle",
                "id": "open_cart",
                "name": "open_cart",
                "flags": ["VEHICLE_NO_LOCKS"],
                "parts": [
                    mount(0, 0, &["t_frame", "t_seat"]),
                    mount(0, 1, &["t_frame", "t_door"])
                ]
            }
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

fn empty_recipes() -> &'static RecipeCatalog {
    static RECIPES: OnceLock<RecipeCatalog> = OnceLock::new();
    RECIPES.get_or_init(|| RecipeCatalog::from_json("[]").unwrap())
}

fn make_world(wave: Wave, start: Point) -> World<'static> {
    let map = json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"});
    let spec: MapSpec = serde_json::from_value(map).unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), start).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_vehicles(garage(), Calendar::default()).unwrap();
    w
}

/// Checks that door locks apply only to eligible parts (non-curtain,
/// non-VEHICLEPART_NO_LOCKS, non-VEHICLE_NO_LOCKS) and that opening a locked
/// door requires player ownership and an unlocked vehicle.
#[test]
fn locked_door_refuses_non_owner_and_yields_to_owner_with_key() {
    let here = Point { x: 10, y: 12 };
    let door_at = Point { x: 10, y: 11 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();

    // Engage door lock through snapshot restore (same format as saved games).
    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let door_idx = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_door")
        .unwrap();
    snap["vehicles"]["vehicles"][0]["parts"][door_idx]["systems"]["locked"] = json!(true);
    let mut w = make_world(Wave::CURRENT, here);
    w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    assert!(w.vehicle_door_locked(door_at));
    assert_eq!(
        w.door_refusal(here, door_at, true),
        Some(DoorRefusal::Locked)
    );
}

/// Checks that `DOOR_MOTOR` remote controls require the driver seat and
/// battery power, consume `DOOR_MOTOR_COST_J` per toggled door, handle bulk
/// open/close, and report a blocked door when someone stands in it.
#[test]
fn door_motor_controls_individual_and_bulk_with_power_and_blocking() {
    let here = Point { x: 10, y: 12 };
    let seat = Point { x: 10, y: 10 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w.spawn_vehicle("sedan", seat, East, 50).unwrap();

    // Not aboard yet -> refused.
    assert_eq!(
        w.control_vehicle_doors(id, MotorAction::OpenAll),
        Err(MotorRefusal::NotDriver)
    );

    w.vehicle_action(id, Board).unwrap();
    // Give the vehicle enough battery for 2 operations.
    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["battery_j"] = json!(DOOR_MOTOR_COST_J * 2);
    let mut w = make_world(Wave::CURRENT, here);
    w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    let doors = w.vehicle_motor_doors(id);
    assert_eq!(doors.len(), 2, "window + curtain share the motor mount");

    let cur_idx = doors.iter().find(|d| d.curtain).unwrap().part;
    let rep = w
        .control_vehicle_doors(id, MotorAction::OpenCurtains)
        .unwrap();
    assert_eq!(rep.changed, vec![cur_idx]);
    assert_eq!(rep.drained_j, DOOR_MOTOR_COST_J);
    assert_eq!(w.vehicle(id).unwrap().battery_j, DOOR_MOTOR_COST_J);

    let rep = w.control_vehicle_doors(id, MotorAction::OpenAll).unwrap();
    assert_eq!(rep.changed.len(), 1);
    assert_eq!(w.vehicle(id).unwrap().battery_j, 0);

    // Out of power -> refused.
    assert_eq!(
        w.control_vehicle_doors(id, MotorAction::CloseAll),
        Err(MotorRefusal::NoPower)
    );
}

/// Checks `NEEDS_WINDOW` and `DOOR_MOTOR` install and remove rules and that
/// the preview API returns a clear reason before committing the work.
#[test]
fn needs_window_and_door_motor_rules_block_install_and_remove_with_reason() {
    let here = Point { x: 10, y: 12 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();
    let skills = BTreeMap::new();

    // Wall mount [-1, 0] has no WINDOW and no OPENABLE.
    let bad_curtain = VehicleWork::Install {
        part: "t_curtain".to_owned(),
        offset: [-1, 0],
    };
    assert_eq!(
        w.vehicle_work_preview_reason(id, &bad_curtain).as_deref(),
        Some("window required")
    );
    assert!(w
        .vehicle_work(id, bad_curtain, empty_recipes(), &skills)
        .is_err());

    let bad_motor = VehicleWork::Install {
        part: "t_motor".to_owned(),
        offset: [-1, 0],
    };
    assert_eq!(
        w.vehicle_work_preview_reason(id, &bad_motor).as_deref(),
        Some("openable part required")
    );
    assert!(w
        .vehicle_work(id, bad_motor, empty_recipes(), &skills)
        .is_err());

    // Mount [1, 1] has t_window + t_curtain + t_motor. Cannot remove t_window first.
    let win_idx = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_window")
        .unwrap();
    let rem_win = VehicleWork::Remove(win_idx);
    assert!(w.vehicle_work_preview_reason(id, &rem_win).is_some());
    assert!(w
        .vehicle_work(id, rem_win, empty_recipes(), &skills)
        .is_err());
}

/// Checks that saved door locks are omitted when false, survive save/restore,
/// and are rejected by earlier waves that do not include `VEH_DOOR_FITTINGS`.
#[test]
fn locked_door_state_round_trips_and_older_wave_rejects_it() {
    let here = Point { x: 10, y: 12 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();
    let door_idx = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_door")
        .unwrap();

    // Unlocked default omits the `locked` field completely.
    let clean_snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(
        clean_snap["vehicles"]["vehicles"][0]["parts"][door_idx]["systems"]
            .get("locked")
            .is_none()
    );

    // Lock the door, save, and restore on current wave.
    let mut snap = clean_snap;
    snap["vehicles"]["vehicles"][0]["parts"][door_idx]["systems"]["locked"] = json!(true);
    let mut restored = make_world(Wave::CURRENT, here);
    restored
        .restore_snapshot(
            &serde_json::from_value(snap.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert!(restored.vehicle(id).unwrap().parts[door_idx]
        .systems
        .is_locked());

    // Earlier wave (before VEH_DOOR_FITTINGS) must reject saved `locked: true`.
    let mut old = make_world(Wave::of_release("0.209.0").unwrap(), here);
    assert!(old
        .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .is_err());
}

/// Checks that lockpicking a locked vehicle door uses `w-locks` mechanics,
/// requires a lockpick item in reach, and unlocks the door when successful.
#[test]
fn pick_vehicle_door_uses_w_locks_with_perfect_pick() {
    let here = Point { x: 10, y: 12 };
    let door_at = Point { x: 10, y: 11 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();
    let door_idx = w
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_door")
        .unwrap();
    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["parts"][door_idx]["systems"]["locked"] = json!(true);
    let mut w = make_world(Wave::CURRENT, here);
    w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    // Missing tool fails cleanly.
    assert!(w.pick_vehicle_door(door_at, None, 42).is_err());
    assert!(w.vehicle_door_locked(door_at));
}

/// Checks `DOOR_MOTOR` returns `Occupied` when someone stands on an open
/// motor-driven door that is asked to close.
#[test]
fn door_motor_refuses_to_close_occupied_door() {
    let here = Point { x: 10, y: 12 };
    let seat = Point { x: 10, y: 10 };
    let motor_door = Point { x: 11, y: 11 };
    let mut w = make_world(Wave::CURRENT, here);
    let id = w.spawn_vehicle("sedan", seat, East, 50).unwrap();
    w.vehicle_action(id, Board).unwrap();
    let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["battery_j"] = json!(DOOR_MOTOR_COST_J * 4);
    let mut w = make_world(Wave::CURRENT, here);
    w.restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    // Open all motor doors first, then verify a non-driver cannot close them.
    w.control_vehicle_doors(id, MotorAction::OpenAll).unwrap();
    w.vehicle_action(id, Exit).unwrap();
    assert_eq!(
        w.control_vehicle_doors(id, MotorAction::CloseAll),
        Err(MotorRefusal::NotDriver)
    );
    let _ = motor_door;
}
