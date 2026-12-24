//! Tests for `npc-hub-transport` (`gates::NPC_HUB_TRANSPORT`):
//! - Vehicles completely inside the elevator move with cargo to the destination floor.
//! - Straddling or destination-blocking vehicles refuse with a clear reason.
//! - Creatures on the destination elevator tiles are pushed aside.
//! - Hub perimeter railroad exits connect on cardinal edges.
//! - Pre-wave (`0.209.0`) worlds keep hub elevator vehicle transport disabled.

use crate::{Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn catalog() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_for_mission(&root).unwrap()
    })
}

fn older() -> Wave {
    Wave::of_release("0.209.0").unwrap()
}

fn bare_floor(rows: &[&str], player: Point) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {
            ".": "t_floor",
            "E": "t_elevator",
            "#": "t_wall",
            "=": "t_railroad_track",
        }
    }))
    .unwrap();
    World::new(spec.build(catalog()).unwrap(), player).unwrap()
}

fn floor(rows: &[&str], player: Point, wave: Wave) -> World<'static> {
    let mut w = bare_floor(rows, player);
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(catalog())).unwrap();
    w.enable_vehicles(catalog().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    w
}

/// A vehicle completely inside the elevator footprint moves to the destination
/// floor with its cargo intact, while creatures on the destination footprint
/// are pushed aside to open adjacent tiles.
#[test]
fn lift_moves_inside_vehicle_and_pushes_destination_creatures() {
    let rows = vec![
        "............",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "............",
    ];
    let mut upper = floor(&rows, Point { x: 1, y: 1 }, Wave::CURRENT);
    let fresh = upper.clone();
    let mut lower = bare_floor(&rows, Point { x: 1, y: 1 });
    lower
        .spawn_monster(Point { x: 5, y: 2 }, "mon_player_blob")
        .unwrap();
    let start_zone = upper.active_zone().to_owned();
    upper.enter_zone("hub_b2", Some(lower)).unwrap();
    upper.enter_zone(&start_zone, None).unwrap();

    upper
        .spawn_vehicle("bicycle", Point { x: 5, y: 2 }, Direction::East, 100)
        .unwrap();
    let from = upper.elevator_tiles(Point { x: 5, y: 2 });
    assert_eq!(from.len(), 16);

    let moved = upper
        .move_lift_vehicles("hub_b2", (0, 0), &from, &from)
        .unwrap();
    assert_eq!(moved, vec![1]);
    assert_eq!(upper.vehicle(1).unwrap().zone, "hub_b2");
    assert_eq!(upper.vehicle(1).unwrap().origin, Point { x: 5, y: 2 });

    // Snapshot round-trip keeps the moved vehicle on hub_b2.
    let snap = upper.snapshot().unwrap();
    let mut lower_copy = bare_floor(&rows, Point { x: 1, y: 1 });
    lower_copy
        .spawn_monster(Point { x: 5, y: 2 }, "mon_player_blob")
        .unwrap();
    let mut restored = fresh;
    restored
        .restore_snapshot(&snap, |id| {
            assert_eq!(id, "hub_b2");
            Ok(lower_copy.clone())
        })
        .unwrap();
    assert_eq!(restored.vehicle(1).unwrap().zone, "hub_b2");
    assert_eq!(restored.vehicle(1).unwrap().origin, Point { x: 5, y: 2 });

    // Entering hub_b2 confirms the creature was pushed off the elevator tiles.
    upper.enter_zone("hub_b2", None).unwrap();
    assert_eq!(upper.monsters().len(), 1);
    let mpos = upper.monsters()[0].position;
    assert!(!from.contains(&(mpos.x, mpos.y)));
}

/// Moving a vehicle while the survivor is boarded inside it is refused so
/// `boarded_vehicle` can never point into a parked zone.
#[test]
fn lift_refuses_boarded_vehicle() {
    let rows = vec![
        "............",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "............",
    ];
    let mut upper = floor(&rows, Point { x: 5, y: 1 }, Wave::CURRENT);
    let lower = bare_floor(&rows, Point { x: 1, y: 1 });
    let start_zone = upper.active_zone().to_owned();
    upper.enter_zone("hub_b2", Some(lower)).unwrap();
    upper.enter_zone(&start_zone, None).unwrap();

    upper
        .spawn_vehicle("bicycle", Point { x: 5, y: 2 }, Direction::East, 100)
        .unwrap();
    upper.apply(crate::Action::Step(Direction::South));
    upper
        .vehicle_action(1, crate::vehicles::VehicleAction::Board)
        .unwrap();
    let from = upper.elevator_tiles(Point { x: 5, y: 2 });
    let err = upper
        .move_lift_vehicles("hub_b2", (0, 0), &from, &from)
        .unwrap_err();
    assert!(err.to_string().contains("boarded vehicle"));
    assert_eq!(upper.vehicle(1).unwrap().zone, start_zone);
}

/// A destination-floor vehicle inside `dest_tiles` blocks the elevator and
/// refuses without moving the source-floor vehicle.
#[test]
fn lift_refuses_destination_blocking_vehicle() {
    let rows = vec![
        "............",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "............",
    ];
    let mut upper = floor(&rows, Point { x: 1, y: 1 }, Wave::CURRENT);
    let lower = bare_floor(&rows, Point { x: 1, y: 1 });
    let start_zone = upper.active_zone().to_owned();
    upper.enter_zone("hub_b2", Some(lower)).unwrap();
    upper
        .spawn_vehicle("bicycle", Point { x: 5, y: 2 }, Direction::East, 100)
        .unwrap();
    upper.enter_zone(&start_zone, None).unwrap();
    upper
        .spawn_vehicle("bicycle", Point { x: 6, y: 2 }, Direction::East, 100)
        .unwrap();
    let from = upper.elevator_tiles(Point { x: 5, y: 2 });
    let err = upper
        .move_lift_vehicles("hub_b2", (0, 0), &from, &from)
        .unwrap_err();
    assert!(err.to_string().contains("blocking the elevator"));
    assert_eq!(upper.vehicle(2).unwrap().zone, start_zone);
}

/// A straddling vehicle on the source floor or any vehicle on the destination
/// floor refuses the lift move with a clear blocking message.
#[test]
fn lift_refuses_straddling_and_blocking_vehicles() {
    let rows = vec![
        "............",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "....EEEE....",
        "............",
    ];
    let mut upper = floor(&rows, Point { x: 1, y: 1 }, Wave::CURRENT);
    let lower = bare_floor(&rows, Point { x: 1, y: 1 });
    let start_zone = upper.active_zone().to_owned();
    upper.enter_zone("hub_b2", Some(lower)).unwrap();
    upper.enter_zone(&start_zone, None).unwrap();

    // Place a vehicle right on the edge so part of it sticks outside `from`.
    upper
        .spawn_vehicle("bicycle", Point { x: 4, y: 2 }, Direction::East, 100)
        .unwrap();
    let from = upper.elevator_tiles(Point { x: 5, y: 2 });
    let err = upper
        .move_lift_vehicles("hub_b2", (0, 0), &from, &from)
        .unwrap_err();
    assert!(err.to_string().contains("blocking the elevator"));
    assert_eq!(upper.vehicle(1).unwrap().zone, start_zone);

    // Pre-wave worlds keep lift vehicle transport disabled.
    let mut old_upper = floor(&rows, Point { x: 1, y: 1 }, older());
    let old_lower = bare_floor(&rows, Point { x: 1, y: 1 });
    let old_zone = old_upper.active_zone().to_owned();
    old_upper.enter_zone("hub_b2", Some(old_lower)).unwrap();
    old_upper.enter_zone(&old_zone, None).unwrap();
    let err = old_upper
        .move_lift_vehicles("hub_b2", (0, 0), &from, &from)
        .unwrap_err();
    assert!(err.to_string().contains("disabled"));
}

/// Hub perimeter rail tracks are reported on the cardinal edges they touch.
#[test]
fn hub_rail_exits_match_perimeter_tracks() {
    let rows = vec!["...=...", "...=...", "=======", "...=...", "...=..."];
    let w = floor(&rows, Point { x: 0, y: 0 }, Wave::CURRENT);
    let exits = w.map().hub_rail_exits();
    assert!(exits.contains(&(Direction::North, Point { x: 3, y: 0 })));
    assert!(exits.contains(&(Direction::South, Point { x: 3, y: 4 })));
    assert!(exits.contains(&(Direction::West, Point { x: 0, y: 2 })));
    assert!(exits.contains(&(Direction::East, Point { x: 6, y: 2 })));
}
