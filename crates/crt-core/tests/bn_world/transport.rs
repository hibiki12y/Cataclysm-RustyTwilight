//! Cross the same saved strip used by the walking tests with a live mount
//! or a complete vehicle. No transition may create another source map.
use super::*;
use crt_core::{
    vehicles::VehicleAction::{Board, Brake, Drive, Start},
    Direction::{East, NorthEast, West},
};

fn mounted(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_combat_effects().unwrap();
    w.enable_lifecycle(81).unwrap();
    w.enable_mobility(0).unwrap();
    w.enable_environment(save.calendar(), 9).unwrap();
    w.enable_thermoregulation().unwrap();
    w.enable_hazard_fields().unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut w).unwrap();
    w.enable_web_fields().unwrap();
    w.enable_resident_webs().unwrap();
    w.enable_animal_mounts(save.base_height().unwrap()).unwrap();
    w.enable_animal_care().unwrap();
    w.enable_mounted_travel().unwrap();
    w
}

fn state(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn horse_border(terrain: &str) -> (BnSave, World<'static>, u64) {
    let files = border();
    files.write("test.sav", json!({"turn":43200,"player":{
        "id":1,"name":"Rider","abs_pos":[-61,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"skills":{"survival":1},"inv":[{"typeid":"horse_tack"}],"worn":[{"typeid":"backpack"}]
    },"active_monsters":[{"typeid":"mon_horse","pos_abs":[-60,-7,0],"hp":41,"friendly":-1,
        "inv":[{"typeid":"rock"}]}]}));
    fs::write(
        files.0.join("maps/0.-1.0/0.-1.0.map"),
        json!([{"version":30,"coordinates":[0,-1,0],
        "terrain":[["t_floor",60],terrain,["t_floor",83]]}])
        .to_string(),
    )
    .unwrap();
    let save = files.load().unwrap();
    let mut w = mounted(&save);
    let tack = w.animal_care(&w.monsters()[0]).unwrap().tack_id.unwrap();
    w.toggle_animal_tack(East).unwrap();
    w.mount_animal(East).unwrap();
    assert!(w.ride_native_horizontal(East).is_err());
    for _ in 0..59 {
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    }
    assert_eq!(w.map().absolute_position(w.player()), Some([-1, -7, 0]));
    (save, w, tack)
}

/// Restore after each leg. The horse carries its original gear and returns
/// to its home slot, leaving no duplicate animal or extra saddle behind.
#[test]
fn horse_and_tack_keep_their_original_identity() {
    let (save, mut w, tack) = horse_border("t_stairs_down");
    let slot = w.monster_origin(w.ridden_animal().unwrap()).1;
    let before = w.elapsed_moves();
    for (dir, zone) in [(East, "bn/0/-72/0"), (West, "valley")] {
        w.ride_native_horizontal(dir).unwrap();
        assert_eq!(w.active_zone(), zone);
        let mut restored = mounted(&save);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(state(&w), state(&restored));
        w = restored;
        let horse = w.ridden_animal().unwrap();
        assert_eq!(w.monster_origin(horse), ("valley", slot));
        assert_eq!((horse.position, horse.hp), (w.player(), 41));
        assert_eq!(w.animal_care(horse).unwrap().tack_id, Some(tack));
        assert!(w.instance(tack).is_none() && w.cargo_item(tack).is_some());
        assert_eq!(w.monsters().len(), 1);
        if dir == East {
            assert!(w.travel_native(Vertical::Down).is_err());
            // A second visitor claiming this same home would duplicate the
            // rider's animal, its cargo and any physical saddle on reload.
            let mut forged = state(&w);
            let local = forged["mounts"]["slot"].as_u64().unwrap();
            let visitors = &mut forged["lifecycle"]["zones"][zone]["visitors"];
            visitors[(local + 1).to_string()] = visitors[local.to_string()].clone();
            let mut fresh = mounted(&save);
            let initial = state(&fresh);
            let snapshot = serde_json::from_value(forged).unwrap();
            assert!(fresh
                .restore_snapshot(&snapshot, |_| unreachable!())
                .is_err());
            assert_eq!(state(&fresh), initial);
        } else {
            assert_eq!(state(&w)["mounts"]["slot"], slot);
        }
    }
    assert_eq!(w.elapsed_moves() - before, 24);
    w.dismount_animal(West).unwrap();
    w.toggle_animal_tack(East).unwrap();
    assert!(w.instance(tack).is_some() && w.cargo_item(tack).is_none());
}

/// A rejected landing or an old walking command must leave the complete
/// mounted state, clock, player and both populations untouched.
#[test]
fn riding_cannot_slide_into_a_different_lane_or_use_a_walking_command() {
    for terrain in ["t_water_dp", "t_rock"] {
        let (_, mut w, _) = horse_border(terrain);
        let before = state(&w);
        assert!(w.travel_native_horizontal(East).is_err());
        for dir in [East, NorthEast, West] {
            assert!(w.ride_native_horizontal(dir).is_err());
            assert_eq!(state(&w), before);
        }
    }
}

fn drive(throttle: i8) -> crt_core::vehicles::VehicleAction {
    Drive { steer: 0, throttle }
}

fn car_border(cells: Option<Value>) -> World<'static> {
    let files = border();
    files.write(
        "o.0.-1",
        json!({"layers":vec![json!([["field",32400]]);21]}),
    );
    let path = files.0.join("maps/0.-1.0/0.-1.0.map");
    if let Some(cells) = cells {
        fs::write(path, cells.to_string()).unwrap();
    } else {
        fs::remove_file(path).unwrap();
    }
    let save = files.load().unwrap();
    let mut w = layered(&save);
    for _ in 0..58 {
        assert_eq!(w.apply(Action::Step(East)), Outcome::Moved);
    }
    let id = w
        .spawn_vehicle("car", Point { x: 117, y: 67 }, East, 50)
        .unwrap();
    w.vehicle_action(id, Board).unwrap();
    w.vehicle_action(id, Start).unwrap();
    w
}

/// The car sweeps all occupied lanes. A wall in a side lane, a parked
/// bicycle or a missing saved neighbor cannot take fuel or time.
#[test]
fn vehicle_checks_every_lane_before_changing_maps() {
    let clear = json!([{"version":30,"coordinates":[0,-1,0],"terrain":[["t_floor",144]]}]);
    let mut w = car_border(Some(clear.clone()));
    let mut local = w.clone();
    let stop = local.vehicle_action(1, drive(1)).unwrap();
    assert_eq!((stop.edge, stop.moved), (Some(East), 0));
    assert_eq!(local.active_zone(), "valley");
    let crossing = w.drive_native_vehicle(drive(1)).unwrap();
    assert_eq!(
        (crossing.edge, crossing.moved, crossing.elapsed),
        (Some(East), 6, 600)
    );
    assert_eq!(w.active_zone(), "bn/0/-72/0");
    w.drive_native_vehicle(Brake).unwrap();
    w.drive_native_vehicle(drive(-1)).unwrap();
    assert_eq!(w.active_zone(), "valley");
    assert_eq!(w.boarded_vehicle().unwrap().origin, Point { x: 117, y: 67 });
    let mut wall = clear.clone();
    wall[0]["terrain"] = json!([["t_floor", 98], "t_rock", ["t_floor", 45]]);
    let mut bike = clear;
    bike[0]["vehicles"] = map()[0]["vehicles"].take();
    bike[0]["vehicles"][0]["posx"] = json!(2);
    for cells in [Some(wall), Some(bike), None] {
        let mut w = car_border(cells);
        let before = state(&w);
        assert!(w.drive_native_vehicle(drive(1)).is_err());
        assert_eq!(state(&w), before);
    }
}

/// At speed four the brakes still roll two squares. An open southern
/// border must allow that crossing and a reverse to the north. At a missing
/// neighbor, driving must fail freely and braking must still stop locally.
#[test]
fn braking_can_stop_on_the_last_saved_tile_or_cross_a_clear_border() {
    use Direction::{North, South};
    for connected in [true, false] {
        let files = Files::new();
        files.write("test.sav",json!({"turn":43200,"player":{
            "id":1,"name":"Cyclist","abs_pos":[-7,-61,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000
        }}));
        files.write(
            "o.-1.-1",
            json!({"layers":vec![json!([["field",32400]]);21]}),
        );
        for y in -3i32..=if connected { 0 } else { -1 } {
            let folder = files.0.join(format!("maps/-1.{}.0", y.div_euclid(32)));
            fs::create_dir_all(&folder).unwrap();
            let cells = json!([{"version":30,"coordinates":[-1,2*y,0],"terrain":[["t_floor",144]]},
                {"version":30,"coordinates":[-1,2*y+1,0],"terrain":[["t_floor",144]]}]);
            fs::write(folder.join(format!("-1.{y}.0.map")), cells.to_string()).unwrap();
        }
        let save = files.load().unwrap();
        let mut w = layered(&save);
        let id = w
            .spawn_vehicle("bicycle_electric", Point { x: 66, y: 59 }, South, 100)
            .unwrap();
        w.vehicle_action(id, Board).unwrap();
        w.vehicle_action(id, Start).unwrap();
        for n in 0..16 {
            w.drive_native_vehicle(drive(i8::from(n < 4))).unwrap();
        }
        assert_eq!(w.player(), Point { x: 66, y: 117 });
        let before = state(&w);
        let charge = w.vehicle(id).unwrap().battery_j;
        assert!(w
            .drive_native_vehicle(Drive {
                steer: 1,
                throttle: 0
            })
            .is_err());
        assert_eq!(state(&w), before);
        if !connected {
            assert!(w.drive_native_vehicle(drive(0)).is_err());
            assert_eq!(state(&w), before);
        }
        let report = w.drive_native_vehicle(Brake).unwrap();
        assert_eq!(report.edge, Some(South));
        assert_eq!(w.vehicle(id).unwrap().battery_j, charge);
        if connected {
            assert_eq!((report.moved, report.elapsed), (4, 200));
            assert_eq!(w.active_zone(), "bn/-72/0/0");
            assert_eq!(w.player(), Point { x: 66, y: 1 });
            w.drive_native_vehicle(Brake).unwrap();
            let reverse = w.drive_native_vehicle(drive(-1)).unwrap();
            assert_eq!(reverse.edge, Some(North));
        } else {
            assert_eq!((report.moved, report.elapsed), (1, 100));
            assert_eq!(w.vehicle(id).unwrap().speed, 0);
        }
        assert_eq!(w.active_zone(), "valley");
        assert_eq!(w.player(), Point { x: 66, y: 118 });
    }
}

/// Driving a tracked car across the origin and reversing moves one marker
/// between overmap tiles. A failed crossing must not move it.
#[test]
fn tracking_follows_the_chassis_across_a_saved_border() {
    let mut w = car_border(Some(
        json!([{"version":30,"coordinates":[0,-1,0],"terrain":[["t_floor",144]]}]),
    ));
    let tracked = |w: &World| {
        w.tracked_vehicles()
            .map(|(at, v)| (at, v.id))
            .collect::<Vec<_>>()
    };
    assert!(w.toggle_vehicle_tracking(1).unwrap());
    assert_eq!(tracked(&w), vec![([-1, -1, 0], 1)]);
    let mut local = w.clone();
    assert_eq!(local.vehicle_action(1, drive(1)).unwrap().moved, 0);
    assert_eq!(tracked(&local), tracked(&w));
    w.drive_native_vehicle(drive(1)).unwrap();
    assert_eq!(tracked(&w), vec![([0, -1, 0], 1)]);
    w.drive_native_vehicle(Brake).unwrap();
    w.drive_native_vehicle(drive(-1)).unwrap();
    assert_eq!(tracked(&w), vec![([-1, -1, 0], 1)]);
    assert!(!w.toggle_vehicle_tracking(1).unwrap());
    assert!(tracked(&w).is_empty());
}
