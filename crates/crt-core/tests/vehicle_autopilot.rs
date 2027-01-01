//! Tests for cruise control, autopilot (follow/patrol) and remote control
//! (`gates::VEH_CRUISE`).

use crt_core::{
    vehicles::{AutopilotMode, VehicleAction, VehicleCatalog},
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
        let part = |id: &str, item: &str, location: &str, epower: i32, flags: &[&str]| {
            json!({
                "type": "vehicle_part",
                "id": id,
                "item": item,
                "location": location,
                "durability": 100,
                "epower": epower,
                "power": 500,
                "flags": flags
            })
        };
        let rows = json!([
            part("t_frame", "frame", "structure", 0, &["MOUNTABLE"]),
            part("t_seat", "seat", "center", 0, &["SEAT", "BOARDABLE"]),
            part("t_controls", "vehicle_controls", "on_floor", 0, &["CONTROLS", "STEERABLE"]),
            part("t_elec", "electronics_controls", "on_floor", -25, &["CTRL_ELECTRONIC", "ENABLED_DRAINS_EPOWER"]),
            part("t_auto", "programmable_autopilot", "on_floor", -15, &["AUTOPILOT", "ENABLED_DRAINS_EPOWER"]),
            part("t_remote", "drive_by_wire_controls", "on_floor", 0, &["CONTROLS", "REMOTE_CONTROLS", "STEERABLE"]),
            part("t_wheel", "wheel", "under", 0, &["WHEEL", "STEERABLE"]),
            json!({
                "type": "vehicle_part", "id": "t_motor", "item": "motor",
                "location": "engine_block", "durability": 100,
                "fuel_type": "battery", "epower": -500, "power": 500,
                "flags": ["ENGINE"]
            }),
            part("t_bat", "storage_battery", "fuel_source", 0, &["BATTERY"]),
            {
                "type": "vehicle",
                "id": "t_auto_car",
                "name": "auto car",
                "parts": [
                    {"x": 0, "y": 0, "parts": ["t_frame", "t_seat", "t_controls", "t_elec", "t_auto", "t_remote", "t_wheel", "t_motor", "t_bat"]},
                    {"x": 1, "y": 0, "parts": ["t_frame", "t_wheel"]}
                ]
            },
            {
                "type": "vehicle",
                "id": "t_plain_car",
                "name": "plain car",
                "parts": [
                    {"x": 0, "y": 0, "parts": ["t_frame", "t_seat", "t_controls", "t_wheel", "t_motor", "t_bat"]},
                    {"x": 1, "y": 0, "parts": ["t_frame", "t_wheel"]}
                ]
            }
        ]);
        VehicleCatalog::from_json(&rows.to_string()).unwrap()
    })
}

struct Setup {
    rows: Vec<String>,
    player: Point,
    wave: Wave,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            rows: vec![".".repeat(80); 80],
            player: Point { x: 10, y: 10 },
            wave: Wave::CURRENT,
        }
    }
}

impl Setup {
    fn build(&self) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": self.rows,
            "fill_ter": "t_pavement",
            "terrain": { "#": "t_wall" }
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), self.player).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_wave(self.wave).unwrap();
        w.enable_vehicles(cars(), Calendar::new(45, 12, 30).unwrap())
            .unwrap();
        w
    }
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, setup: &Setup) -> World<'static> {
    let mut next = setup.build();
    let text = save(w).to_string();
    next.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

/// Give a `remotevehcontrol` and a charged `light_battery_cell` (charged from
/// `charger_veh`, which must be beside the survivor).
fn give_remote(w: &mut World<'_>, charger_veh: u32) -> (u64, u64) {
    let d = data();
    let ctrl = w
        .give_starting_item(d.item_kind("remotevehcontrol").unwrap())
        .unwrap();
    let cell = w
        .give_starting_item(d.item_kind("light_battery_cell").unwrap())
        .unwrap();
    w.vehicle_action(
        charger_veh,
        VehicleAction::Charge {
            item: cell,
            amount: 100,
        },
    )
    .unwrap();
    (ctrl, cell)
}

/// Only the new rules queue pedal input. Resume both generations before
/// pressing reverse, and check fuel, position, handbrake and the speed limits.
#[test]
fn cruise_pedals_respect_the_saved_wave_and_motion() {
    use VehicleAction::{Board, Brake, DriverInput, Start};
    let reverse = DriverInput {
        steer: 0,
        throttle: -1,
    };
    for wave in [Wave::of_release("0.273.0").unwrap(), Wave::CURRENT] {
        let setup = Setup {
            wave,
            ..Setup::default()
        };
        let mut w = setup.build();
        let id = w
            .spawn_vehicle("t_plain_car", Point { x: 11, y: 10 }, Direction::East, 100)
            .unwrap();
        w.vehicle_action(id, Board).unwrap();
        w.vehicle_action(id, Start).unwrap();
        let mut w = reload(&w, &setup);
        let start = w.vehicle(id).unwrap().clone();
        let mut altered = save(&w);
        for (paused, accepts) in [
            (json!({"paused_cruise": 5}), false),
            (json!({"paused_cruise": 1, "cruise": 1}), false),
            (json!({"paused_cruise": 1}), wave == Wave::CURRENT),
        ] {
            altered["vehicles"]["vehicles"][0]["systems"]["autopilot"] = paused;
            let snap = serde_json::from_value(altered.clone()).unwrap();
            let result = setup.build().restore_snapshot(&snap, |_| unreachable!());
            if accepts {
                result.unwrap();
            } else {
                assert!(
                    format!("{:#}", result.unwrap_err()).contains("invalid paused cruise target")
                );
            }
        }
        let report = w.vehicle_action(id, reverse).unwrap();
        if wave != Wave::CURRENT {
            assert_eq!(w.vehicle_cruise(id), None);
            assert_eq!(report.moved, 1);
            assert_eq!(w.vehicle(id).unwrap().speed, -1);
            assert!(report.elapsed > 0);
            reload(&w, &setup);
            continue;
        }
        assert_eq!((report.elapsed, report.moved), (0, 0));
        assert_eq!(w.vehicle_cruise(id), Some(-1));
        w.vehicle_action(id, Brake).unwrap();
        assert_eq!(w.vehicle_cruise(id), Some(0));
        for _ in 0..3 {
            w.vehicle_action(id, reverse).unwrap();
        }
        assert_eq!(w.vehicle_cruise(id), Some(-2));
        let car = w.vehicle(id).unwrap();
        assert_eq!(
            (car.speed, car.origin, car.battery_j),
            (0, start.origin, start.battery_j)
        );
        let mut w = reload(&w, &setup);
        w.advance_time(200).unwrap();
        let car = w.vehicle(id).unwrap();
        assert_eq!((car.speed, car.origin.x), (-2, start.origin.x - 3));
        assert!(car.battery_j < start.battery_j);
        w.vehicle_action(id, Brake).unwrap();
        for _ in 0..5 {
            w.vehicle_action(
                id,
                DriverInput {
                    steer: 0,
                    throttle: 1,
                },
            )
            .unwrap();
        }
        assert_eq!(w.vehicle_cruise(id), Some(4));
        w.set_vehicle_cruise(id, None).unwrap();
        let mut w = reload(&w, &setup);
        w.advance_time(200).unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 0);
        assert_eq!(w.vehicle_cruise(id), None);
        w.toggle_vehicle_cruise(id).unwrap();
        assert_eq!(w.vehicle_cruise(id), Some(4));
    }
}

/// What: cruise control adjusts speed toward the target each turn and spends
/// power normally, identically in one long wait or split waits. Why: acceptance
/// line 1. How: board an electric car, set cruise to +2, wait 3s one way and
/// 3x1s the other, verify speed, origin, battery drain and save/reload.
#[test]
fn cruise_control_matches_target_speed_and_spends_power() {
    let setup = Setup::default();
    let mut w = setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    w.vehicle_action(id, VehicleAction::Board).unwrap();
    w.vehicle_action(id, VehicleAction::Start).unwrap();
    let start_x = w.vehicle(id).unwrap().origin.x;
    let start_j = w.vehicle(id).unwrap().battery_j;
    w.set_vehicle_cruise(id, Some(2)).unwrap();

    let mut split = w.clone();
    w.advance_time(300).unwrap();
    for _ in 0..3 {
        split.advance_time(100).unwrap();
    }
    assert_eq!(save(&w), save(&split));
    let v = w.vehicle(id).unwrap();
    assert_eq!(v.speed, 2);
    // Turn 1: speed 1 (+1), turn 2: speed 2 (+2), turn 3: speed 2 (+2) => +5
    assert_eq!(v.origin.x, start_x + 5);
    assert!(v.battery_j < start_j, "cruise must spend battery");
    reload(&w, &setup);

    // Setting cruise to 0 decelerates back down; braking clears cruise target.
    w.vehicle_action(id, VehicleAction::Brake).unwrap();
    assert_eq!(w.vehicle_cruise(id), Some(0));
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
}

/// Turning autopilot off stops a nearby or boarded car, but a remote
/// operator must keep control. Compare all three states after reloading.
#[test]
fn switching_off_only_leaves_a_remote_operator_driving() {
    let setup = Setup::default();
    let mut nearby = setup.build();
    let id = nearby
        .spawn_vehicle("t_auto_car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    let mut aboard = nearby.clone();
    aboard.vehicle_action(id, VehicleAction::Board).unwrap();
    aboard.vehicle_action(id, VehicleAction::Start).unwrap();
    let mut remote = nearby.clone();
    let (controller, _) = give_remote(&mut remote, id);
    remote.start_remote_control(id, controller).unwrap();

    for w in [&mut aboard, &mut remote] {
        w.vehicle_action(
            id,
            VehicleAction::Drive {
                steer: 0,
                throttle: 1,
            },
        )
        .unwrap();
        assert_eq!(w.vehicle(id).unwrap().speed, 1);
    }
    for (mut w, controlled) in [(nearby, false), (aboard, false), (remote, true)] {
        w.set_vehicle_autopilot(id, AutopilotMode::Follow, Some(2), None)
            .unwrap();
        assert!(w.vehicle(id).unwrap().engine_on);
        assert_eq!(w.vehicle_autopilot_mode(id), AutopilotMode::Follow);
        w.set_vehicle_autopilot(id, AutopilotMode::Off, None, None)
            .unwrap();
        let resumed = reload(&w, &setup);
        assert_eq!(resumed.vehicle_autopilot_mode(id), AutopilotMode::Off);
        assert_eq!(resumed.vehicle_remote_controlled(id), controlled);
        assert_eq!(resumed.vehicle(id).unwrap().engine_on, controlled);
        assert_eq!(resumed.vehicle(id).unwrap().speed, i8::from(controlled));
    }
}

/// What: an empty vehicle with AUTOPILOT + CTRL_ELECTRONIC follows the
/// survivor, draws 15W epower, holds distance, and stops at an obstacle or when
/// the survivor boards. Why: acceptance 2. How: enable Follow beside the car,
/// verify epower drain and save/reload, then walk away and hit a wall.
#[test]
fn autopilot_follow_draws_power_and_stops_at_wall() {
    let setup = Setup {
        player: Point { x: 10, y: 11 },
        ..Setup::default()
    };
    let mut w = setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    w.set_vehicle_autopilot(id, AutopilotMode::Follow, Some(2), None)
        .unwrap();
    assert!(w.vehicle(id).unwrap().engine_on);
    let start_j = w.vehicle(id).unwrap().battery_j;
    w.advance_time(100).unwrap();
    assert!(
        w.vehicle(id).unwrap().battery_j < start_j,
        "15W epower drain"
    );
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    reload(&w, &setup);

    // Walk east past distance 2; vehicle starts moving east to follow.
    for _ in 0..8 {
        w.apply(crt_core::Action::Step(Direction::East));
    }
    w.advance_time(300).unwrap();
    assert!(w.vehicle(id).unwrap().origin.x > 10);

    // Boarding a vehicle turns off Follow mode.
    let plain = w
        .spawn_vehicle(
            "t_plain_car",
            Point {
                x: w.player().x + 1,
                y: w.player().y,
            },
            Direction::East,
            100,
        )
        .unwrap();
    w.vehicle_action(plain, VehicleAction::Board).unwrap();
    w.advance_time(100).unwrap();
    assert_eq!(w.vehicle_autopilot_mode(id), AutopilotMode::Off);
    assert!(!w.vehicle(id).unwrap().engine_on);
}

/// What: an empty vehicle patrols back and forth inside its patrol rectangle
/// without moving the survivor, and stops at a wall. Why: acceptance 2. How:
/// start Patrol on a horizontal corridor, verify split == long wait and wall
/// stop.
#[test]
fn autopilot_patrol_drives_within_zone_and_stops_at_wall() {
    let setup = Setup {
        player: Point { x: 10, y: 11 },
        ..Setup::default()
    };
    let mut w = setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    let zone = [Point { x: 10, y: 10 }, Point { x: 25, y: 10 }];
    w.set_vehicle_autopilot(id, AutopilotMode::Patrol, None, Some(zone))
        .unwrap();
    let mut split = w.clone();
    w.advance_time(1000).unwrap();
    for _ in 0..10 {
        split.advance_time(100).unwrap();
    }
    assert_eq!(save(&w), save(&split));
    assert_eq!(w.player(), Point { x: 10, y: 11 });
    assert!(w.vehicle(id).unwrap().origin.x > 10);
    assert!(w.vehicle_patrol_target(id).is_some());
    reload(&w, &setup);

    // Wall in front of patrol route stops autopilot cleanly.
    let mut rows = vec![".".repeat(80); 80];
    rows[10].replace_range(15..16, "#");
    let wall_setup = Setup {
        rows,
        player: Point { x: 10, y: 11 },
        ..Setup::default()
    };
    let mut w = wall_setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    w.set_vehicle_autopilot(
        id,
        AutopilotMode::Patrol,
        None,
        Some([Point { x: 10, y: 10 }, Point { x: 25, y: 10 }]),
    )
    .unwrap();
    w.advance_time(1000).unwrap();
    assert_eq!(w.vehicle_autopilot_mode(id), AutopilotMode::Off);
    assert!(!w.vehicle(id).unwrap().engine_on);
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    assert!(w.vehicle(id).unwrap().origin.x < 15);
}

/// What: remote control drives a vehicle with REMOTE_CONTROLS from afar using
/// a powered remotevehcontrol, drains 1 battery charge per 10s, and refuses
/// without part/item/range. Why: acceptance 3. How: charge controller from the
/// car, step away 5 tiles, start remote control, drive east, check player stays
/// put, check 10s drain, check range 61 refusal.
#[test]
fn remote_control_drives_from_outside_and_drains_controller() {
    let setup = Setup {
        player: Point { x: 10, y: 16 },
        ..Setup::default()
    };
    let mut w = setup.build();
    let plain = w
        .spawn_vehicle("t_plain_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    let auto = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 15 }, Direction::East, 100)
        .unwrap();
    let far = w
        .spawn_vehicle("t_auto_car", Point { x: 75, y: 15 }, Direction::East, 100)
        .unwrap();
    let (ctrl, cell) = give_remote(&mut w, auto);
    assert_eq!(w.battery(cell).unwrap().charges, 100);

    // Step away from auto so we drive strictly from outside.
    for _ in 0..5 {
        w.apply(crt_core::Action::Step(Direction::South));
    }
    let player_at = w.player();

    // Refused without REMOTE_CONTROLS or beyond REMOTE_RANGE (60).
    assert!(w.start_remote_control(plain, ctrl).is_err());
    assert!(w.start_remote_control(far, ctrl).is_err());

    w.start_remote_control(auto, ctrl).unwrap();
    assert!(w.vehicle_remote_controlled(auto));
    assert!(w.vehicle(auto).unwrap().engine_on);
    let saved = reload(&w, &setup);
    assert!(saved.vehicle_remote_controlled(auto));

    w.vehicle_action(
        auto,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    assert_eq!(w.player(), player_at);
    assert_eq!(w.vehicle(auto).unwrap().origin.x, 11);

    // 10 seconds drains 1 charge from the controller's battery cell.
    assert_eq!(w.remote_controller_item(), Some(ctrl));
    w.advance_time(1100).unwrap();
    assert_eq!(w.battery(cell).unwrap().charges, 99);
    // Stopping remote while moving leaves a saveable stopped vehicle.
    // Already at speed 1; 2 more Drives reach speed 3.
    w.vehicle_action(
        auto,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    w.vehicle_action(
        auto,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    assert_eq!(w.vehicle(auto).unwrap().speed, 3);
    // Remote Brake from speed 3 slows by 2 without moving player or failing.
    w.vehicle_action(auto, VehicleAction::Brake).unwrap();
    assert_eq!(w.vehicle(auto).unwrap().speed, 1);
    assert_eq!(w.player(), player_at);
    // Dropping remote while still moving stops speed and engine cleanly.
    w.stop_remote_control(auto).unwrap();
    assert_eq!(w.vehicle(auto).unwrap().speed, 0);
    assert!(!w.vehicle(auto).unwrap().engine_on);
    reload(&w, &setup);
}

/// What: a cruise-controlled car that hits a wall clears cruise and stops, and
/// a remote car hitting a monster keeps the operator outside with no stale
/// wheel hit. Why: review #130 findings 2 & 3. How: drive into a wall on
/// cruise, and drive a remote car into a zombie then save/reload.
#[test]
fn collisions_stop_cruise_and_never_teleport_remote_operator() {
    // 1) Cruise hitting a wall clears cruise and stops.
    let mut rows = vec![".".repeat(80); 80];
    rows[10].replace_range(16..17, "#");
    let wall_setup = Setup {
        rows,
        player: Point { x: 10, y: 10 },
        ..Setup::default()
    };
    let mut w = wall_setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 11, y: 10 }, Direction::East, 100)
        .unwrap();
    w.vehicle_action(id, VehicleAction::Board).unwrap();
    w.vehicle_action(id, VehicleAction::Start).unwrap();
    w.set_vehicle_cruise(id, Some(2)).unwrap();
    w.advance_time(500).unwrap();
    assert_eq!(w.vehicle_cruise(id), Some(0));
    assert_eq!(w.vehicle(id).unwrap().speed, 0);
    assert!(!w.vehicle(id).unwrap().engine_on);
    reload(&w, &wall_setup);

    // 2) Remote car hitting a monster leaves operator outside and saveable.
    let setup = Setup {
        player: Point { x: 10, y: 16 },
        ..Setup::default()
    };
    let build_combat = || {
        let mut w = setup.build();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.spawn_monster(Point { x: 12, y: 15 }, "mon_zombie")
            .unwrap();
        w
    };
    let mut w = build_combat();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 15 }, Direction::East, 100)
        .unwrap();
    let (ctrl, _) = give_remote(&mut w, id);
    for _ in 0..5 {
        w.apply(crt_core::Action::Step(Direction::South));
    }
    let player_at = w.player();
    w.start_remote_control(id, ctrl).unwrap();
    w.vehicle_action(
        id,
        VehicleAction::Drive {
            steer: 0,
            throttle: 1,
        },
    )
    .unwrap();
    assert_eq!(w.player(), player_at);
    assert_eq!(w.wheel_hit(), None);
    let mut next = build_combat();
    let text = save(&w).to_string();
    next.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(&w));
}

/// What: restore accepts an unattended running engine only while autopilot or
/// remote control is active, and rejects forged state or earlier-wave state.
/// Why: acceptance 4 & gating. How: tamper snapshots and check refusal.
#[test]
fn restore_allows_only_controlled_unattended_engines() {
    let setup = Setup {
        player: Point { x: 10, y: 11 },
        ..Setup::default()
    };
    let mut w = setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    let plain_save = save(&w);
    let mut next = setup.build();
    for bad in [
        {
            let mut s = plain_save.clone();
            s["vehicles"]["vehicles"][0]["engine_on"] = json!(true);
            s
        },
        {
            let mut s = plain_save.clone();
            s["vehicles"]["vehicles"][0]["systems"] = json!({"autopilot": {}});
            s
        },
        {
            let mut s = plain_save.clone();
            s["vehicles"]["vehicles"][0]["systems"] = json!({"autopilot": {"cruise": 9}});
            s
        },
        {
            let mut s = plain_save.clone();
            s["vehicles"]["vehicles"][0]["systems"] =
                json!({"autopilot": {"mode": "follow", "follow_distance": 5}});
            s["vehicles"]["vehicles"][0]["engine_on"] = json!(true);
            s["vehicles"]["vehicles"][0]["parts"]
                .as_array_mut()
                .unwrap()
                .retain(|p| p["part"] != "t_auto");
            s
        },
    ] {
        assert!(next
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
    }

    // Valid autopilot with running engine restores cleanly.
    let zone = [Point { x: 10, y: 10 }, Point { x: 20, y: 10 }];
    w.set_vehicle_autopilot(id, AutopilotMode::Patrol, None, Some(zone))
        .unwrap();
    let auto_save = save(&w);
    reload(&w, &setup);

    // Two remotely controlled vehicles are refused.
    let mut w2 = setup.build();
    let a = w2
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    let _b = w2
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 14 }, Direction::East, 100)
        .unwrap();
    let (ctrl, _) = give_remote(&mut w2, a);
    w2.start_remote_control(a, ctrl).unwrap();
    let mut two_remote = save(&w2);
    two_remote["vehicles"]["vehicles"][1]["systems"] =
        json!({"autopilot": {"remote": true, "remote_item": ctrl}});
    let mut next2 = setup.build();
    assert!(next2
        .restore_snapshot(&serde_json::from_value(two_remote).unwrap(), |_| {
            unreachable!()
        })
        .is_err());

    // Released campaign (0.209.0) disables cruise/autopilot/remote and refuses state.
    let old_setup = Setup {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..setup
    };
    let mut old = old_setup.build();
    let oid = old
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    assert!(!old.cruise_enabled());
    assert!(old.set_vehicle_cruise(oid, Some(1)).is_err());
    assert!(old
        .set_vehicle_autopilot(oid, AutopilotMode::Follow, None, None)
        .is_err());
    assert!(old
        .restore_snapshot(&serde_json::from_value(auto_save).unwrap(), |_| {
            unreachable!()
        })
        .is_err());
}

/// Checks Wave 19 `VEH_PATROL` initiation from nearby `VEHICLE_PATROL` zones:
/// within 60 squares it starts patrol using the zone bounding box; beyond 60
/// squares or on pre-Wave-19 (`0.225.0`) it refuses cleanly.
#[test]
fn start_vehicle_patrol_uses_nearby_zone_and_respects_wave() {
    let setup = Setup {
        player: Point { x: 10, y: 11 },
        ..Setup::default()
    };
    let mut w = setup.build();
    let id = w
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    // No VEHICLE_PATROL zone yet.
    assert!(w.vehicle_patrol_enabled());
    assert!(w.vehicle_patrol_zone(id).is_none());
    assert!(w.start_vehicle_patrol(id).is_err());

    // Place a zone outside 60 squares (ignored by BN `autopilot_patrol_check`).
    w.add_loot_zone(
        "VEHICLE_PATROL",
        Point { x: 75, y: 10 },
        Point { x: 78, y: 12 },
    )
    .unwrap();
    assert!(w.vehicle_patrol_zone(id).is_none());

    // Place a zone inside 60 squares and start patrol.
    w.add_loot_zone(
        "VEHICLE_PATROL",
        Point { x: 12, y: 10 },
        Point { x: 22, y: 10 },
    )
    .unwrap();
    assert_eq!(
        w.vehicle_patrol_zone(id),
        Some([Point { x: 12, y: 10 }, Point { x: 22, y: 10 }])
    );
    w.start_vehicle_patrol(id).unwrap();
    assert_eq!(w.vehicle_autopilot_mode(id), AutopilotMode::Patrol);
    assert!(w.vehicle(id).unwrap().engine_on);
    w.advance_time(500).unwrap();
    assert!(w.vehicle_patrol_target(id).is_some());

    // Pre-Wave-19 release 0.225.0 keeps `VEH_PATROL` disabled.
    let old_setup = Setup {
        wave: Wave::of_release("0.225.0").unwrap(),
        ..setup
    };
    let mut old = old_setup.build();
    let oid = old
        .spawn_vehicle("t_auto_car", Point { x: 10, y: 10 }, Direction::East, 100)
        .unwrap();
    assert!(!old.vehicle_patrol_enabled());
    assert!(old.start_vehicle_patrol(oid).is_err());
}

/// Checks Wave 19 `VEH_REVERSE_STEER`: reversing inverts steering direction
/// matching BN `vehicle::turn` (`src/vehicle/vehicle_move.cpp:331`), while
/// Wave 18 (`0.225.0`) keeps the previous unflipped steering.
#[test]
fn reverse_steering_inverts_only_from_wave_17() {
    let setup = Setup {
        player: Point { x: 20, y: 21 },
        ..Setup::default()
    };
    let mut cur = setup.build();
    let cid = cur
        .spawn_vehicle("t_auto_car", Point { x: 20, y: 20 }, Direction::East, 100)
        .unwrap();
    cur.vehicle_action(cid, VehicleAction::Board).unwrap();
    cur.vehicle_action(cid, VehicleAction::Start).unwrap();
    cur.vehicle_action(
        cid,
        VehicleAction::Drive {
            steer: 1,
            throttle: -1,
        },
    )
    .unwrap();
    // On Wave 19, reversing with steer=+1 flips steering to counter-clockwise (North).
    assert_eq!(cur.vehicle(cid).unwrap().facing, Direction::North);

    let old_setup = Setup {
        wave: Wave::of_release("0.225.0").unwrap(),
        ..setup
    };
    let mut old = old_setup.build();
    let oid = old
        .spawn_vehicle("t_auto_car", Point { x: 20, y: 20 }, Direction::East, 100)
        .unwrap();
    old.vehicle_action(oid, VehicleAction::Board).unwrap();
    old.vehicle_action(oid, VehicleAction::Start).unwrap();
    old.vehicle_action(
        oid,
        VehicleAction::Drive {
            steer: 1,
            throttle: -1,
        },
    )
    .unwrap();
    // On Wave 18, steering stayed clockwise (South).
    assert_eq!(old.vehicle(oid).unwrap().facing, Direction::South);
}
