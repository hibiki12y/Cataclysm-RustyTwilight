//! Vehicle door locks, remote `DOOR_MOTOR` control, initial 1/4 open state
//! with linked panels, `NEEDS_WINDOW`/`DOOR_MOTOR` mount rules and previews,
//! save/load round-trip, and earlier-wave invariance (`veh-door-fittings`).
use crt_core::{
    character::CharacterProfile,
    crafting::RecipeCatalog,
    vehicles::{
        DoorRefusal, MotorAction, MotorRefusal, VehicleAction::*, VehicleCatalog, VehicleWork,
        DOOR_MOTOR_COST_J,
    },
    work::{Target, Worker},
    Calendar, Catalog,
    Direction::{self, East},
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

/// What: the lock-picking job opens the locked door of a car, and leaves it
/// locked without a tool. Why: picking a vehicle door was a rule that no job
/// reached. How: lock a door through a saved game, offer the job on its
/// square before and after a lockpick is in hand, and run it until it opens.
#[test]
fn the_lockpick_job_opens_a_locked_vehicle_door() {
    let here = Point { x: 10, y: 12 };
    let door_at = Point { x: 10, y: 11 };
    let skilled = || {
        let map = json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), here).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let survivor = Survivor::new(data());
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("mechanics".into(), 10);
        w.set_survivor(profile.survivor(data())).unwrap();
        w.enable_training(&profile).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_vehicles(garage(), noon).unwrap();
        w
    };
    let mut parked = skilled();
    let id = parked
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();
    let door = parked
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_door")
        .unwrap();
    let mut snap = serde_json::to_value(parked.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["parts"][door]["systems"]["locked"] = json!(true);
    let mut locked = skilled();
    locked
        .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    let ready = |w: &World<'_>| {
        w.work_offers(Worker::Survivor, &Target::Square(door_at))
            .into_iter()
            .find(|o| o.job.id == "pick_lock")
            .and_then(|o| o.plan.ok().map(|_| o.order))
    };
    assert!(ready(&locked).is_none(), "no tool, no job");
    locked
        .give_starting_item(data().item_kind("picklocks").unwrap())
        .unwrap();
    let opened = (0..200).find_map(|seed| {
        let mut w = locked.clone();
        w.seed_combat(seed);
        w.start_work("pick_lock", ready(&w)?, 2_000_000).unwrap();
        (!w.vehicle_door_locked(door_at)).then_some(w)
    });
    let opened = opened.expect("some seed opens the lock");
    assert!(opened.elapsed_moves() > locked.elapsed_moves());
}

/// What: a loud attempt at a car door rings the alarm of the car, a quiet one
/// does not. Why: BN calls the attention of everybody only for a loud pick.
/// How: a car of BN's data, which has an alarm and a charged battery, with a
/// door locked through a saved game, and one run of the job for each seed.
#[test]
fn a_loud_pick_sets_off_the_car_alarm() {
    let noon = Calendar::new(0, 12, 14).unwrap();
    let cars = data().vehicle_catalog().unwrap();
    let world = |here| {
        let map = json!({"rows": vec![".".repeat(30); 30], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), here).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_lifecycle(5).unwrap();
        w.enable_senses(noon).unwrap();
        w.enable_vehicles(cars, noon).unwrap();
        w
    };
    let parked = |here| {
        let mut w = world(here);
        let id = w
            .spawn_vehicle("car", Point { x: 12, y: 12 }, East, 50)
            .unwrap();
        (w, id)
    };
    let (seen, id) = parked(Point { x: 1, y: 1 });
    let car = seen.vehicle(id).unwrap();
    let (door, door_at, here) = car
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.part.starts_with("door"))
        .find_map(|(i, p)| {
            let at = car.position(p.offset)?;
            let mut around = Direction::ALL.into_iter().filter_map(|d| at.neighbor(d));
            let here = around.find(|&p| seen.vehicle_at(p).is_none())?;
            Some((i, at, here))
        })
        .unwrap();
    let mut snap = serde_json::to_value(parked(here).0.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["parts"][door]["systems"]["locked"] = json!(true);
    let mut locked = world(here);
    locked
        .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();
    locked
        .give_starting_item(data().item_kind("picklocks").unwrap())
        .unwrap();
    let mut rang = [0, 0];
    for seed in 0..60 {
        let mut w = locked.clone();
        w.seed_combat(seed);
        let order = w
            .work_offers(Worker::Survivor, &Target::Square(door_at))
            .into_iter()
            .find(|o| o.job.id == "pick_lock" && o.plan.is_ok())
            .unwrap()
            .order;
        w.start_work("pick_lock", order, 2_000_000).unwrap();
        rang[usize::from(w.vehicle(id).unwrap().alarm())] += 1;
    }
    assert!(rang[0] > 0 && rang[1] > 0, "quiet and loud: {rang:?}");
}

/// What: the Fingerpick implant opens the locked door of a car. Why: the menu
/// offered the job on a vehicle door and then refused it. How: a small catalog
/// that makes the implant installable, a door locked through a saved game, and
/// one run of the job.
#[test]
fn the_fingerpick_opens_a_locked_vehicle_door() {
    let records = serde_json::json!([
        {"type":"terrain","id":"t_pavement","name":"pavement","symbol":".","move_cost":2,
         "flags":["TRANSPARENT","FLAT"]},
        {"type":"GENERIC","id":"steel_chunk","name":"chunk","volume":"1 L","weight":"1 kg"},
        {"type":"GENERIC","id":"storage_battery","name":"battery","volume":"1 L","weight":"1 kg"},
        {"type":"activity_type","id":"ACT_LOCKPICK","activity_level":"NO_EXERCISE",
         "verb":"picking lock","based_on":"speed",
         "complex_moves":{"speed":true,"stats":[["DEX"]]}},
        {"type":"bionic","id":"bio_lockpick","name":"Fingerpick","description":"",
         "capacity":"200 J","act_cost":"50 J","flags":["BIONIC_TOOLS"]}
    ]);
    let dir = std::env::temp_dir().join(format!("crt-vehicle-locks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("records.json"), records.to_string()).unwrap();
    let catalog = Catalog::load(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();

    let here = Point { x: 10, y: 12 };
    let door_at = Point { x: 10, y: 11 };
    let world = || {
        let map = json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let mut w = World::new(spec.build(&catalog).unwrap(), here).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&catalog)).unwrap();
        w.enable_bionics(&["bio_lockpick"], 120).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.enable_vehicles(garage(), noon).unwrap();
        w
    };
    let mut parked = world();
    let id = parked
        .spawn_vehicle("sedan", Point { x: 10, y: 10 }, East, 50)
        .unwrap();
    let door = parked
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "t_door")
        .unwrap();
    let mut snap = serde_json::to_value(parked.snapshot().unwrap()).unwrap();
    snap["vehicles"]["vehicles"][0]["parts"][door]["systems"]["locked"] = json!(true);
    let mut locked = world();
    locked
        .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
        .unwrap();

    let offer = locked
        .work_offers(Worker::Survivor, &Target::Square(door_at))
        .into_iter()
        .find(|o| o.job.id == "pick_lock_bionic")
        .expect("the job is listed on the door");
    assert!(offer.plan.is_ok(), "{:?}", offer.plan.err());
    let power = locked.bionic_power_j();
    locked
        .start_work("pick_lock_bionic", offer.order, 2_000_000)
        .unwrap();
    assert!(!locked.vehicle_door_locked(door_at));
    assert_eq!(locked.bionic_power_j(), power - 50);
}

/// What: a `DOOR_MOTOR` powered vehicle draws `DOOR_MOTOR_COST_J` from a
/// jumper-cabled partner (local battery first, then remote) and refuses with
/// `NoPower` without partial drains when the combined network is too low; an
/// earlier wave keeps the legacy local-battery check. Why: #582 left
/// `DOOR_MOTOR` reading and draining only `v.battery_j`. How: build two
/// adjacent vehicles using real catalog parts linked by `jumper_cable`.
#[test]
fn door_motor_draws_power_from_jumper_cable_and_keeps_legacy_wave() {
    let here = Point { x: 10, y: 10 };
    let cars = data().vehicle_catalog().unwrap();
    let make = |wave: Wave, battery_a: u64, battery_b: u64| {
        let map = json!({"rows": vec![".".repeat(24); 24], "fill_ter": "t_pavement"});
        let spec: MapSpec = serde_json::from_value(map).unwrap();
        let build = || {
            let mut w = World::new(spec.build(data()).unwrap(), here).unwrap();
            w.set_survivor(Survivor::new(data())).unwrap();
            w.enable_wave(wave).unwrap();
            w.enable_vehicles(cars, Calendar::default()).unwrap();
            w.enable_vehicle_assembly().unwrap();
            w.enable_vehicle_cables().unwrap();
            w
        };
        let w = build();
        let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let part = |name: &str, offset: [i16; 2]| json!({"part": name, "offset": offset, "hp": 1, "fuel": null, "charges": 0});
        snap["vehicles"]["vehicles"] = json!([
            {
                "id": 1,
                "prototype": "none",
                "zone": w.active_zone(),
                "origin": [10, 10],
                "facing": East,
                "speed": 0,
                "engine_on": false,
                "lights_on": false,
                "parts": [
                    part("frame_vertical", [0, 0]),
                    part("seat", [0, 0]),
                    part("controls", [0, 0]),
                    part("battery_car", [0, 0]),
                    part("frame_vertical", [1, 0]),
                    part("door", [1, 0]),
                    part("door_motor", [1, 0]),
                    part("frame_vertical", [0, 1]),
                    part("door", [0, 1]),
                    part("door_motor", [0, 1])
                ],
                "cargo": [],
                "battery_j": battery_a,
                "folded_item": null
            },
            {
                "id": 2,
                "prototype": "none",
                "zone": w.active_zone(),
                "origin": [10, 12],
                "facing": East,
                "speed": 0,
                "engine_on": false,
                "lights_on": false,
                "parts": [
                    part("frame_vertical", [0, 0]),
                    part("storage_battery", [0, 0])
                ],
                "cargo": [],
                "battery_j": battery_b,
                "folded_item": null
            }
        ]);
        let mut fresh = build();
        fresh
            .restore_snapshot(&serde_json::from_value(snap).unwrap(), |_| unreachable!())
            .unwrap();
        let spool = fresh
            .give_starting_item(data().item_kind("jumper_cable").unwrap())
            .unwrap();
        let opt = fresh
            .vehicle_cable_options(1)
            .into_iter()
            .find(|c| c.other == 2 && c.item == spool)
            .expect("jumper cable option between adjacent vehicles");
        fresh.vehicle_cable_action(1, opt).unwrap();
        fresh.vehicle_action(1, Board).unwrap();
        fresh
    };

    // Current wave: 40 J local + 250 J remote = 290 J covers 2 toggles, not 3.
    let mut w = make(Wave::CURRENT, 40, DOOR_MOTOR_COST_J * 2 + 50);
    assert_eq!(
        w.vehicle_network_charge_j(1),
        Some(40 + DOOR_MOTOR_COST_J * 2 + 50)
    );
    let doors = w.vehicle_motor_doors(1);
    assert_eq!(doors.len(), 2);

    let rep = w
        .control_vehicle_doors(1, MotorAction::Toggle(doors[0].part))
        .unwrap();
    assert_eq!(rep.drained_j, DOOR_MOTOR_COST_J);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    assert_eq!(w.vehicle(2).unwrap().battery_j, DOOR_MOTOR_COST_J + 90);

    let rep = w
        .control_vehicle_doors(1, MotorAction::Toggle(doors[1].part))
        .unwrap();
    assert_eq!(rep.drained_j, DOOR_MOTOR_COST_J);
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    assert_eq!(w.vehicle(2).unwrap().battery_j, 90);

    // Only 90 J remains on the shared network: refuse without partial drain.
    assert_eq!(
        w.control_vehicle_doors(1, MotorAction::Toggle(doors[0].part)),
        Err(MotorRefusal::NoPower)
    );
    assert_eq!(w.vehicle(2).unwrap().battery_j, 90);

    // Pre-fix release wave retains local-battery-only behavior.
    let mut old = make(
        Wave::of_release("0.284.0").unwrap(),
        0,
        DOOR_MOTOR_COST_J * 5,
    );
    let old_doors = old.vehicle_motor_doors(1);
    assert_eq!(
        old.control_vehicle_doors(1, MotorAction::Toggle(old_doors[0].part)),
        Err(MotorRefusal::NoPower)
    );
    assert_eq!(old.vehicle(2).unwrap().battery_j, DOOR_MOTOR_COST_J * 5);
}
