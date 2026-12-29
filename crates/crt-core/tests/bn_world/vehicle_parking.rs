//! BN parks a vehicle by its pivot even if a mount reaches outside the
//! saved ground. Only the fresh import can find it another parking spot.
use super::*;

const MOVED: &str = "Parked vehicles that did not fit were moved to nearby clear ground.";

/// Face west so the second frame reaches one square north of the pivot.
fn parked(x: u16, y: u16) -> Value {
    json!({"type":"bicycle","name":"Delivery","posx":x,"posy":y,"faceDir":180,
        "pivot":[1,1,0],"is_locked":true,"parts":[
            {"id":"xlframe_vertical_2","base":{"typeid":"xlframe","damaged":2000},"mount_dx":1,"mount_dy":1},
            {"id":"basketsm_bike_rear","base":{"typeid":"bike_basket"},"mount_dx":1,"mount_dy":1,
                "items":[{"typeid":"rock","charges":1}]},
            {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":1,"mount_dy":2}
    ]})
}

fn street(tile: &str) -> Value {
    json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",6],tile,["t_pavement",137]],
        "vehicles":[parked(6,1),parked(9,1)]}])
}

/// A wall cuts one row of a parked vehicle. Compare against a legal BN
/// placement and reload without BN to catch missing parts, locks or cargo.
#[test]
fn an_obstructed_vehicle_moves_whole_and_only_during_import() {
    let files = Files::new();
    let mut row = street("t_brick_wall");
    row[0]["vehicles"][0]["posx"] = json!(5);
    files.map(&row);
    let control = files.load().unwrap();
    assert!(!control.warnings().contains(MOVED));
    row[0]["vehicles"][0]["posx"] = json!(6);
    files.map(&row);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(MOVED));
    let mut expected = serde_json::to_value(&control).unwrap();
    expected["warnings"] = json!(save.warnings());
    assert_eq!(serde_json::to_value(&save).unwrap(), expected);
    let w = start(&save);
    let v = w.vehicle(1).unwrap();
    assert_eq!(v.origin, Point { x: 65, y: 61 });
    assert_eq!(w.vehicle(2).unwrap().origin, Point { x: 69, y: 61 });
    assert_eq!(w.item_id(w.cargo_item(v.cargo[0]).unwrap().kind), "rock");
    assert_eq!(
        w.map().at(Point { x: 66, y: 60 }).unwrap().terrain.id,
        "t_brick_wall"
    );
    drop(files);
    let copy: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
    let mut restored = start(&copy);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(restored.vehicle(1), Some(v));
    let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    bad["vehicles"]["vehicles"][0]["origin"]["x"] = json!(66);
    let error = start(&copy)
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("obstructed mount"),
        "{error:#}"
    );
}

/// A missing submap looks like rock on screen. Only the missing one may
/// prompt a move. Restore its pavement and then its solid rock as controls.
#[test]
fn a_missing_neighbor_is_distinct_from_saved_rock() {
    let files = Files::new();
    let mut row = street("t_pavement");
    row[0]["vehicles"][0]["posy"] = json!(0);
    files.map(&row);
    let save = files.load().unwrap();
    assert_eq!(
        start(&save).vehicle(1).unwrap().origin,
        Point { x: 66, y: 61 }
    );
    assert!(save.warnings().contains(MOVED));
    row.as_array_mut()
        .unwrap()
        .push(json!({"version":30,"coordinates":[-1,-2,0],"terrain":[["t_pavement",144]]}));
    files.map(&row);
    let control = files.load().unwrap();
    assert!(!control.warnings().contains(MOVED));
    assert_eq!(
        start(&control).vehicle(1).unwrap().origin,
        Point { x: 66, y: 60 }
    );
    row[1]["terrain"] = json!([["t_rock", 144]]);
    files.map(&row);
    rejected(&files);
}

/// The leading mount has signed local y = -1 or 120. Test both paths that
/// used to fail, with and without a spawn waiting on the new parking spot.
#[test]
fn a_vehicle_at_the_area_edge_fits_before_queued_spawns() {
    for (path, sy, y, facing, expected) in [
        ("maps/-1.-1.0/-1.-3.0.map", -6, 0, 180, 1),
        ("maps/-1.0.0/-1.1.0.map", 3, 11, 0, 118),
    ] {
        let files = Files::new();
        let mut home = map();
        home[0]["vehicles"] = json!([]);
        files.map(&home);
        let file = files.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut edge = street("t_pavement");
        edge[0]["coordinates"] = json!([-1, sy, 0]);
        edge[0]["vehicles"] = json!([parked(6, y)]);
        edge[0]["vehicles"][0]["faceDir"] = json!(facing);
        for spawns in [
            json!([["mon_zombie", 1, 6, expected % 12, -1, -1, false, "NONE"]]),
            json!([]),
        ] {
            let count = spawns.as_array().unwrap().len();
            edge[0]["spawns"] = spawns;
            fs::write(&file, edge.to_string()).unwrap();
            let save = files.load().unwrap();
            let w = start(&save);
            assert!(save.warnings().contains(MOVED));
            assert_eq!(w.vehicle(1).unwrap().origin, Point { x: 66, y: expected });
            assert_eq!(w.monsters().len(), 1 + count);
            assert!(w
                .monsters()
                .iter()
                .all(|m| w.vehicle_at(m.position).is_none()));
        }
    }
}

fn rejected(files: &Files) {
    let error = files.load().unwrap_err();
    assert!(
        format!("{error:#}").contains("obstructed mount"),
        "{error:#}"
    );
}

/// BN can save the end of one vehicle over a parked neighbor across an
/// area border. Only the projecting vehicle can move. Compare both loaded
/// vehicles with a legal placement, then protect the same square with a link.
#[test]
fn a_vehicle_can_withdraw_from_a_parked_neighbor_across_the_border() {
    let files = travel::border();
    let other = files.0.join("maps/0.-1.0/0.-1.0.map");
    let mut east = street("t_pavement");
    east[0]["coordinates"] = json!([0, -1, 0]);
    east[0]["vehicles"] = json!([parked(0, 3)]);
    fs::write(&other, east.to_string()).unwrap();
    let mut west = street("t_pavement");
    west[0]["vehicles"] = json!([parked(10, 3)]);
    west[0]["vehicles"][0]["faceDir"] = json!(270);
    files.map(&west);
    let control = files.load().unwrap();
    assert!(!control.warnings().contains(MOVED));
    let expected = layered(&control);
    assert_eq!(expected.vehicle(1).unwrap().origin, Point { x: 118, y: 63 });
    assert_eq!(expected.vehicle(2).unwrap().origin, Point { x: 0, y: 63 });

    west[0]["vehicles"][0]["posx"] = json!(11);
    files.map(&west);
    let save = files.load().unwrap();
    assert!(save.warnings().contains(MOVED));
    let w = layered(&save);
    for id in [1, 2] {
        assert_eq!(w.vehicle(id), expected.vehicle(id));
    }
    east[0]["vehicles"][0]["velocity"] = json!(90);
    fs::write(&other, east.to_string()).unwrap();
    rejected(&files);
    east[0]["vehicles"][0]["velocity"] = json!(0);
    east[0]["furniture"] = json!([[8, 8, "f_cable_connector"]]);
    east[0]["active_furniture"] =
        json!([[8,8],["vehicle_connector",{"connected_vehicles":[[0,-9,0]]}]]);
    fs::write(&other, east.to_string()).unwrap();
    rejected(&files);
}

/// A wall does not authorize repairing a collision inside one saved area.
/// Put a second car on the pivot and require the original mount rejection.
#[test]
fn a_collision_in_the_same_area_is_not_a_parking_problem() {
    let files = Files::new();
    let mut row = street("t_brick_wall");
    row[0]["vehicles"][1] = parked(6, 2);
    files.map(&row);
    rejected(&files);
}

/// Both cars prefer the same space. Fleet order must break the tie without
/// losing a vehicle or producing a different import when the save is read again.
#[test]
fn two_obstructed_vehicles_reserve_different_spaces() {
    let files = Files::new();
    let mut row = street("t_brick_wall");
    row[0]["terrain"] = json!([
        ["t_pavement", 4],
        "t_brick_wall",
        "t_pavement",
        "t_chainfence",
        ["t_pavement", 137]
    ]);
    row[0]["traps"] = json!([[3, 0, "tr_beartrap"]]);
    row[0]["vehicles"] = json!([parked(4, 1), parked(6, 1)]);
    files.map(&row);
    let save = files.load().unwrap();
    let w = start(&save);
    assert_eq!(w.vehicle(1).unwrap().origin, Point { x: 65, y: 61 });
    assert_eq!(w.vehicle(2).unwrap().origin, Point { x: 67, y: 61 });
    assert_eq!(
        serde_json::to_vec(&save).unwrap(),
        serde_json::to_vec(&files.load().unwrap()).unwrap()
    );
}

/// A cable is stored on just one vehicle once both clips are paired.
/// Make either end the one that needs room, and also test a tow hook.
#[test]
fn neither_end_of_a_saved_connection_can_be_reparked() {
    let files = Files::new();
    for tow in [false, true] {
        let mut row = street("t_pavement");
        for (i, other) in [(0, -3), (1, -6)] {
            let link = if tow {
                json!({"id":"hd_tow_cable","base":{"typeid":"hd_tow_cable"},"mount_dx":1,"mount_dy":1})
            } else {
                json!({"id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
                    "mount_dx":1,"mount_dy":1,"target_first_x":other,"target_first_y":-11,
                    "target_first_z":0,"target_second_x":other,"target_second_y":-11,"target_second_z":0})
            };
            row[0]["vehicles"][i]["parts"]
                .as_array_mut()
                .unwrap()
                .push(link);
        }
        if tow {
            row[0]["vehicles"][1]["other_tow_point"] = json!([-6, -11, 0]);
        }
        files.map(&row);
        assert!(files.load().unwrap().has_vehicle_cables());
        for x in [6, 9] {
            row[0]["terrain"] = json!([["t_pavement", x], "t_brick_wall", ["t_pavement", 143 - x]]);
            files.map(&row);
            rejected(&files);
        }
    }
}

/// Passenger claims, power and towing records bind an otherwise stationary
/// vehicle to the saved square. Never recover it by breaking those records.
#[test]
fn motion_occupants_and_connections_stay_at_the_saved_position() {
    let files = Files::new();
    for (field, value) in [
        ("velocity", json!(1)),
        ("engine_on", json!(true)),
        ("skidding", json!(true)),
        ("is_patrolling", json!(true)),
        ("other_tow_point", json!([1, 2, 0])),
    ] {
        let mut row = street("t_brick_wall");
        row[0]["vehicles"][0][field] = value;
        files.map(&row);
        rejected(&files);
    }
    for (field, value) in [("flags", 1), ("crew_id", 2), ("flags", 4), ("z_offset", 1)] {
        let mut row = street("t_brick_wall");
        row[0]["vehicles"][0]["parts"][0][field] = json!(value);
        files.map(&row);
        rejected(&files);
    }
    let mut row = street("t_brick_wall");
    row[0]["furniture"] = json!([[8, 8, "f_cable_connector"]]);
    row[0]["active_furniture"] =
        json!([[8,8],["vehicle_connector",{"connected_vehicles":[[-6,-11,0]]}]]);
    files.map(&row);
    rejected(&files);
    // A stale connector must not silently acquire a car on the new mount.
    row[0]["active_furniture"][1][1]["connected_vehicles"] = json!([[-7, -12, 0]]);
    files.map(&row);
    let control = serde_json::to_value(files.load().unwrap()).unwrap();
    assert_eq!(
        control["nearby"]["fleet"][0]["origin"],
        json!({"x":67,"y":61})
    );
    edit_native(&files, "test.sav", |body| {
        body["active_monsters"][0]["pos_abs"] = json!([-6, -11, 0])
    });
    files.map(&street("t_brick_wall"));
    rejected(&files);
}

/// A trap and fire bar the side steps. A resident blocks the step south
/// and a second vehicle occupies the south-west. Take the clear diagonal.
#[test]
fn every_mount_needs_clear_ground_and_a_place_in_its_own_submap() {
    let files = Files::new();
    let mut row = street("t_chainfence");
    row[0]["traps"] = json!([[5, 0, "tr_beartrap"]]);
    row[0]["fields"] = json!([7, 0, ["fd_fire", 2, 0]]);
    row[0]["vehicles"][1] = parked(5, 2);
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["abs_pos"] = json!([-6, -10, 0])
    });
    files.map(&row);
    let save = files.load().unwrap();
    assert_eq!(
        start(&save).vehicle(1).unwrap().origin,
        Point { x: 67, y: 62 }
    );
    // The vehicle now spans more than the only saved submap.
    row[0]["vehicles"][0]["parts"][2]["mount_dy"] = json!(13);
    files.map(&row);
    rejected(&files);
}
