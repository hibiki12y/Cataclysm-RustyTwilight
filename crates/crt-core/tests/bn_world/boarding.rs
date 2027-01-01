//! Native vehicle seats link three saved records. The passenger id alone
//! can outlive an unboarding and must never confer control of the vehicle.
use super::*;
use crt_core::vehicles::VehicleAction::{Board, Brake, Climb, Drive, Exit, Start, Stop};
use crt_core::Wave;

fn vehicle() -> Value {
    let part = |id: &str, item: &str, x, y| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y});
    let mut bike = json!({"type":"bicycle_electric","name":"Dawn","posx":5,"posy":5,
            "faceDir":0,"pivot":[3,1,0],"velocity":358,"engine_on":true,
            "parts":[part("xlframe_vertical_2","xlframe",3,1),part("saddle_pedal","saddle",3,1),
                part("foot_pedals","foot_crank",3,1),part("wheel_bicycle","wheel_bicycle",4,1),
                part("wheel_bicycle_rear","wheel_bicycle",2,1),part("seat","seat",3,2),
                part("basketsm_bike_rear","bike_basket",2,1),
                part("engine_electric_tiny","motor_tiny",3,1),part("small_storage_battery","small_storage_battery",3,1)]});
    for (seat, person) in [(1, 1), (5, 2)] {
        bike["parts"][seat]["passenger_id"] = json!(person);
        bike["parts"][seat]["flags"] = json!(1);
    }
    bike["parts"][6]["items"] = json!([{"typeid":"rock","charges":1}]);
    bike["parts"][8]["base"]["charges"] = json!(125);
    bike
}
fn source(vehicle: Value, control: bool, follows: bool) -> Files {
    let f = Files::new();
    f.write(
        "test.sav",
        json!({"turn":43200,"player":{"id":1,"name":"Driver","abs_pos":[-7,-7,0],
    "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[7],
    "in_vehicle":true,"controlling_vehicle":control}}),
    );
    f.write("o.-1.-1",json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{
        "name":"River","id":2,"abs_pos":[-7,-6,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "in_vehicle":true,"controlling_vehicle":false,"attitude":if follows{3}else{1},"str_max":9,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],"body":{"torso":{"hp_cur":50,"hp_max":88}}}]}));
    f.map(&json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],"vehicles":[vehicle]}]));
    f
}
fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// BN stores a target even with the switch off. Round-trip the starting
/// bike through the import and checkpoint before turning it back on.
#[test]
fn an_imported_cruise_switch_keeps_its_target_while_off() {
    for on in [true, false] {
        let mut bike = vehicle();
        bike["cruise_on"] = json!(on);
        bike["cruise_velocity"] = json!(358);
        let save = source(bike, true, true).load().unwrap();
        let save: BnSave = serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap();
        let world = start(&save);
        assert_eq!(world.vehicle_cruise(1), on.then_some(2));
        let mut restored = start(&save);
        restored
            .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.vehicle_cruise(1), on.then_some(2));
        restored.toggle_vehicle_cruise(1).unwrap();
        assert_eq!(restored.vehicle_cruise(1), (!on).then_some(2));
    }
}

/// Start in motion, then coast with the same follower and actual cargo.
/// Reconstruct the starting fleet from its serialized baseline without BN.
#[test]
fn native_boarding_uses_the_true_pivot_and_seat_and_keeps_the_follower() {
    let files = source(vehicle(), true, true);
    let save = files.load().unwrap();
    let encoded = serde_json::to_vec(&save).unwrap();
    drop(files);
    let save: BnSave = serde_json::from_slice(&encoded).unwrap();
    let mut w = start(&save);
    let car = w.boarded_vehicle().unwrap();
    assert_eq!(
        (car.id, car.engine_on, car.speed, car.battery_j),
        (1, true, 2, 125000)
    );
    assert_eq!(w.player(), car.origin);
    assert_eq!(car.parts[1].offset, [0, 0]);
    assert_eq!(car.parts[5].offset, [0, 1]);
    assert!(!w.passenger_only() && w.is_vehicle_passenger(1));
    assert_eq!(w.elapsed_moves(), 0);
    let cargo = car.cargo[0];
    let before = snapshot(&w);
    assert!(w.vehicle_action(1, Exit).is_err());
    assert_eq!(snapshot(&w), before);
    w.drive_native_vehicle(Drive {
        steer: 0,
        throttle: 0,
    })
    .unwrap();
    assert_eq!(save.world_position(w.player()), Some([-5, -7, 0]));
    assert_eq!(
        save.world_position(w.npc(1).unwrap().position),
        Some([-5, -6, 0])
    );
    // At a steady two squares per second the electric drive draws 50% of 1 kJ.
    assert_eq!(w.boarded_vehicle().unwrap().battery_j, 124_500);
    let mut restored = start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&restored), snapshot(&w));
    for action in [Brake, Stop, Exit] {
        restored.vehicle_action(1, action).unwrap();
    }
    assert!(!restored.is_vehicle_passenger(1));
    assert_eq!(restored.vehicle(1).unwrap().cargo, [cargo]);
    assert_eq!(
        restored.item_id(restored.cargo_item(cargo).unwrap().kind),
        "rock"
    );
}

/// A nonzero pivot leaves two riders on distinct off-axis mounts at 45°.
/// Reopen both the native import and a checkpoint with each release's origin.
#[test]
fn diagonal_seats_follow_the_imported_pivot() {
    let mut bike = vehicle();
    bike["faceDir"] = json!(45);
    bike["pivot"] = json!([3, 0, 0]);
    bike["posx"] = json!(6);
    bike["parts"][5]["mount_dx"] = json!(4);
    let files = source(bike, true, true);
    let imported = files.load().unwrap();
    drop(files);
    let current = serde_json::to_value(imported).unwrap();
    let mut old = current.clone();
    rewind(&mut old, "0.277.0");
    // The old square-ring rotation put both seats a row farther south.
    let origin = &mut old["nearby"]["fleet"][0]["origin"]["y"];
    *origin = json!(origin.as_u64().unwrap() - 1);
    for source in [current, old] {
        let save: BnSave = serde_json::from_value(source).unwrap();
        let world = start(&save);
        let mut resumed = start(&save);
        resumed
            .restore_snapshot(
                &serde_json::from_value(snapshot(&world)).unwrap(),
                |_| unreachable!(),
            )
            .unwrap();
        for w in [&world, &resumed] {
            let v = w.boarded_vehicle().unwrap();
            assert_eq!(v.mount_at(w.player()), Some([0, 1]));
            assert_eq!(save.world_position(w.player()), Some([-7, -7, 0]));
            assert!(w.is_vehicle_passenger(1));
            let passenger = w.npc(1).unwrap().position;
            assert_eq!(v.mount_at(passenger), Some([1, 2]));
            assert_eq!(save.world_position(passenger), Some([-7, -6, 0]));
        }
    }
}

/// A passenger sitting at a working steering wheel cannot move the vehicle
/// until leaving the seat and explicitly boarding as a driver.
#[test]
fn native_boarding_never_promotes_an_idle_passenger_on_reload() {
    let save = source(vehicle(), false, true).load().unwrap();
    let w = start(&save);
    assert!(w.passenger_only());
    let mut altered = snapshot(&w);
    altered["vehicles"]
        .as_object_mut()
        .unwrap()
        .remove("passenger_only");
    let mut next = start(&save);
    assert!(next
        .restore_snapshot(
            &serde_json::from_value(altered).unwrap(),
            |_| unreachable!()
        )
        .is_err());
    assert_eq!(snapshot(&next), snapshot(&w));
    next.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let car = next.boarded_vehicle().unwrap();
    assert_eq!((car.engine_on, car.speed), (false, 0));
    assert!(next.passenger_only());
    for action in [
        Start,
        Brake,
        Drive {
            steer: 0,
            throttle: 1,
        },
    ] {
        assert!(next.vehicle_action(1, action).is_err());
        assert_eq!(snapshot(&w), snapshot(&next));
    }
    for action in [Exit, Board, Start] {
        next.vehicle_action(1, action).unwrap();
    }
    assert!(!next.passenger_only() && next.boarded_vehicle().unwrap().engine_on);
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&next.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&next), snapshot(&resumed));
}

/// A stale id, another rider, a wrong level, a broken seat and duplicated
/// claims must all leave the original bicycle parked and accessible on foot.
#[test]
fn native_boarding_ignores_stale_and_conflicting_passenger_ids() {
    for (path, value) in [
        ("/parts/1/flags", json!(0)),
        ("/parts/1/passenger_id", json!(3)),
        ("/parts/1/mount_dx", json!(2)),
        ("/parts/5/passenger_id", json!(1)),
    ] {
        let mut bike = vehicle();
        *bike.pointer_mut(path).unwrap() = value;
        check_foot(bike);
    }
    let mut bike = vehicle();
    bike["parts"][1]["z_offset"] = json!(1);
    check_foot(bike);
    let mut bike = vehicle();
    bike["parts"][1]["base"]["damaged"] = json!(4000);
    check_foot(bike);
}
fn check_foot(bike: Value) {
    let save = source(bike, true, true).load().unwrap();
    assert!(save
        .warnings()
        .iter()
        .any(|s| s.contains("No matching working BN seat")));
    let w = start(&save);
    assert!(w.boarded_vehicle().is_none() && !w.is_vehicle_passenger(1));
    let car = w.vehicle(1).unwrap();
    assert!(!car.occupies(w.player()) && !car.occupies(w.npc(1).unwrap().position));
    assert_eq!((car.speed, car.engine_on, car.cargo.len()), (0, false, 1));
}

/// Exercise both signed speed limits and contradictory saved motion.
/// A non-follower may not be recruited just because the seat names them.
#[test]
fn native_boarding_bounds_motion_and_leaves_unrecruited_people_on_foot() {
    for (velocity, expected) in [
        (i32::MIN, -2),
        (-149, -1),
        (-90, -1),
        (-89, 0),
        (89, 0),
        (90, 1),
        (268, 1),
        (269, 2),
        (500, 3),
        (630, 4),
        (i32::MAX, 4),
    ] {
        let mut bike = vehicle();
        bike["velocity"] = json!(velocity);
        let save = source(bike, true, false).load().unwrap();
        let w = start(&save);
        let car = w.boarded_vehicle().unwrap();
        assert_eq!(car.speed, expected);
        assert!(car.engine_on && !w.is_vehicle_passenger(1));
        assert!(!car.occupies(w.npc(1).unwrap().position));
    }
    for (key, value, passenger, engine) in [
        ("is_locked", true, true, false),
        ("engine_on", false, false, false),
        ("skidding", true, false, true),
    ] {
        let mut bike = vehicle();
        bike[key] = json!(value);
        let save = source(bike, true, true).load().unwrap();
        let w = start(&save);
        let car = w.boarded_vehicle().unwrap();
        assert_eq!(
            (w.passenger_only(), car.engine_on, car.speed),
            (passenger, engine, 0)
        );
    }
}

/// Neither a second occupant on the same mount nor a forged motion or
/// passenger field may slip through the source or live snapshot validator.
#[test]
fn native_boarding_rejects_mismatched_sources_and_snapshots() {
    let save = source(vehicle(), true, true).load().unwrap();
    for (path, change) in [
        ("seat", json!(5)),
        ("vehicle", json!(2)),
        ("controlling", json!(false)),
        ("speed", json!(-3)),
        ("passengers", json!({"2":1})),
        ("passengers", json!({"77":5})),
    ] {
        let mut raw = serde_json::to_value(&save).unwrap();
        raw["nearby"]["boarding"][path] = change;
        assert!(
            serde_json::from_value::<BnSave>(raw)
                .unwrap()
                .validate()
                .is_err(),
            "{path}"
        );
    }
    let initial = start(&save);
    for (path, change) in [
        ("passenger_only", json!(true)),
        ("passengers", json!({"1":[0,0]})),
    ] {
        let mut changed = snapshot(&initial);
        changed["vehicles"][path] = change;
        let mut target = start(&save);
        assert!(target
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
        assert_eq!(snapshot(&target), snapshot(&initial));
    }
}

/// Broken links cannot grant a driver or passenger a seat, even if
/// the part still marks it occupied. No adjacent safe exit means refusal.
#[test]
fn native_boarding_checks_actor_flags_and_requires_a_safe_fallback() {
    let f = source(vehicle(), true, true);
    for (file, key) in [("test.sav", "player"), ("o.-1.-1", "npcs")] {
        let row = fs::read_to_string(f.0.join(file)).unwrap();
        let mut row: Value = serde_json::from_str(row.split_once('\n').unwrap().1).unwrap();
        if key == "player" {
            row[key]["in_vehicle"] = json!(false);
        } else {
            row[key][0].as_object_mut().unwrap().remove("in_vehicle");
        }
        f.write(file, row);
    }
    let save = f.load().unwrap();
    let w = start(&save);
    assert!(w.boarded_vehicle().is_none() && !w.is_vehicle_passenger(1));
    let bike = w.vehicle(1).unwrap();
    assert!(!bike.occupies(w.player()) && !bike.occupies(w.npc(1).unwrap().position));
    let traps = [(4, 4), (5, 4), (6, 4), (4, 6), (6, 6)].map(|(x, y)| json!([x, y, "tr_beartrap"]));
    f.map(
        &json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",144]],
        "vehicles":[vehicle()],"traps":traps}]),
    );
    let error = f.load().unwrap_err();
    assert!(
        error.to_string().contains("no safe adjacent exit"),
        "{error:#}"
    );
}

/// A locked driver's seat remains unavailable after a passenger gets out
/// and reloads. Unknown parts in a serialized source fail before power lookup.
#[test]
fn native_boarding_checks_locks_and_part_ids_on_restore() {
    let mut bike = vehicle();
    bike["is_locked"] = json!(true);
    let save = source(bike, true, true).load().unwrap();
    let mut w = start(&save);
    assert!(w.passenger_only());
    w.vehicle_action(1, Exit).unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(resumed.vehicle_action(1, Board).is_err());
    assert_eq!(snapshot(&w), snapshot(&resumed));

    let save = source(vehicle(), true, true).load().unwrap();
    let mut raw = serde_json::to_value(save).unwrap();
    raw["nearby"]["fleet"][0]["parts"][0]["part"] = json!("missing_native_part");
    let bad: BnSave = serde_json::from_value(raw).unwrap();
    let mut w = bad.build_nearby(data()).unwrap();
    w.import_bn_save(&bad).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), bad.calendar())
        .unwrap();
    assert!(bad.populate_nearby(&mut w).is_err());
}

/// BN can save a SWAT zombie inside a truck. Preserve its original slot
/// through a reload. A broken aisle or a bare frame holds a monster only since
/// monsters can stand on any vehicle square.
#[test]
fn a_native_monster_can_stand_in_its_original_vehicle_aisle() {
    let f = Files::new();
    let mut cells = map();
    let truck = &mut cells[0]["vehicles"][0];
    truck["type"] = json!("truck_swat_mapextra");
    truck["faceDir"] = json!(270);
    truck["posx"] = json!(1);
    truck["posy"] = json!(1);
    truck["parts"] = json!([
        {"id":"xlframe_vertical_2","base":{"typeid":"xlframe"},"mount_dx":-1,"mount_dy":1},
        {"id":"aisle_horizontal","base":{"typeid":"sheet_metal","damaged":670},"mount_dx":-1,"mount_dy":1}
    ]);
    f.map(&cells);
    let save = f.load().unwrap();
    let w = start(&save);
    let square = w.monsters()[0].position;
    assert_eq!(save.world_position(square), Some([-10, -10, 0]));
    assert!(w.vehicle(1).unwrap().occupies(square));
    let original = snapshot(&w);
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&resumed), original);
    let mut bad = original.clone();
    bad["vehicles"]["vehicles"][0]["parts"][1]["hp"] = json!(0);
    // In current rules a monster may stand on a broken aisle; an invalid HP is still refused.
    assert!(start(&save)
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_ok());
    let mut bad = original.clone();
    bad["vehicles"]["vehicles"][0]["parts"][1]["hp"] = json!(9999);
    assert!(resumed
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(snapshot(&resumed), original);
    // A broken aisle and a bare frame: the games of 0.209.0 refuse both.
    // Since then a monster may stand on any square of a vehicle, as in BN.
    for broken in [true, false] {
        let parts = &mut cells[0]["vehicles"][0]["parts"];
        if broken {
            parts[1]["base"]["damaged"] = json!(4000);
        } else {
            parts.as_array_mut().unwrap().pop();
        }
        f.map(&cells);
        let save = f.load().unwrap();
        assert_eq!(start(&save).monsters()[0].position, square);
        let mut old = serde_json::to_value(save).unwrap();
        let fields = old.as_object_mut().unwrap();
        for key in ["kcal_limit", "next_try", "cough_until", "atlas"] {
            fields.remove(key);
        }
        old["wave"] = serde_json::to_value(Wave::of_release("0.209.0").unwrap()).unwrap();
        let old: BnSave = serde_json::from_value(old).unwrap();
        let mut w = old.build_nearby(data()).unwrap();
        w.import_bn_save(&old).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), old.calendar())
            .unwrap();
        let error = old.populate_nearby(&mut w).unwrap_err();
        assert!(error.to_string().contains("overlaps a monster"), "{error}");
    }
}

/// BN leaves boats on lakes. Import a canoe whose four squares are deep
/// water, unload its rock from the shore and reload. Rules without
/// boating refuse the paddler's seat without spending time, and a canoe that
/// a save moved. A canoe that BN put on rock is always invalid.
#[test]
fn an_imported_boat_stays_moored_on_deep_water() {
    let f = Files::new();
    let mut cells = map();
    cells[0]["terrain"] = json!([
        ["t_floor", 53],
        "t_door_c",
        ["t_floor", 18],
        ["t_water_dp", 72]
    ]);
    let part =
        |id: &str, item: &str, x| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":0});
    let mut parts = Vec::new();
    for x in -1..=2 {
        parts.push(part("frame_wood_horizontal", "frame_wood", x));
        parts.push(part("boat_board", "boat_board", x));
        if x == 0 {
            parts.push(part("seat_wood_light", "frame_wood_light", x));
            parts.push(part("hand_paddles", "hand_paddles", x));
            let mut chest = part("wood box", "frame_wood", x);
            chest["items"] = json!([{"typeid":"rock","charges":1}]);
            parts.push(chest);
        }
    }
    cells[0]["vehicles"] = json!([{"type":"canoe","posx":5,"posy":6,"faceDir":0,"parts":parts}]);
    f.map(&cells);
    let save = f.load().unwrap();
    let mut w = start(&save);
    let canoe = w.vehicle(1).unwrap().clone();
    for x in -1..=2 {
        let square = w.map().at(canoe.position([x, 0]).unwrap()).unwrap();
        assert_eq!(square.terrain.id, "t_water_dp");
    }
    // Earlier releases refuse the paddles. Now the canoe takes its driver,
    // who still sits there after a reload.
    let mut raw = serde_json::to_value(&save).unwrap();
    rewind(&mut raw, "0.209.0");
    let old_save: BnSave = serde_json::from_value(raw).unwrap();
    let mut old = start(&old_save);
    let before = snapshot(&old);
    assert_eq!(
        old.vehicle_action(1, Board).unwrap_err().to_string(),
        "cannot operate a boat on deep water"
    );
    assert_eq!(snapshot(&old), before);
    let mut crew = start(&save);
    crew.vehicle_action(1, Board).unwrap();
    let mut seated = start(&save);
    seated
        .restore_snapshot(&crew.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(snapshot(&seated), snapshot(&crew));
    assert_eq!(seated.vehicle(1), crew.vehicle(1));
    let rock = canoe.cargo[0];
    w.vehicle_action(1, crt_core::vehicles::VehicleAction::Retrieve(rock))
        .unwrap();
    let mut resumed = start(&save);
    resumed
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    let after = snapshot(&w);
    assert_eq!(snapshot(&resumed), after);
    assert_eq!(resumed.vehicle(1).unwrap().origin, canoe.origin);
    // Without boating a canoe that moved is a changed save.
    let mut drifted = before;
    let row = drifted
        .pointer_mut("/vehicles/vehicles/0/origin/y")
        .unwrap();
    *row = json!(row.as_u64().unwrap() + 1);
    let error = start(&old_save)
        .restore_snapshot(
            &serde_json::from_value(drifted).unwrap(),
            |_| unreachable!(),
        )
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("obstructed mount"),
        "{error:#}"
    );
    cells[0]["terrain"][3] = json!(["t_rock", 72]);
    f.map(&cells);
    assert!(f
        .load()
        .unwrap_err()
        .to_string()
        .contains("obstructed mount"));
}

/// Take the field out of every resident row, as a release without it wrote it.
fn forget_dexterity(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if fields.contains_key("follows") {
                if let Some(state) = fields.get_mut("state").and_then(Value::as_object_mut) {
                    state.remove("dexterity");
                }
            }
            fields.values_mut().for_each(forget_dexterity);
        }
        Value::Array(rows) => rows.iter_mut().for_each(forget_dexterity),
        _ => {}
    }
}

/// A resident's dodge starts from the dexterity that BN saved (dex_max), not
/// from the class. It is kept within a byte, and BN's 8 stands in for a save
/// that has none. The imported game saves and opens again.
#[test]
fn a_native_resident_keeps_their_saved_dexterity() {
    for (saved, kept) in [
        (Some(14), 14),
        (Some(-3), 0),
        (Some(100_000), 255),
        (None, 8),
    ] {
        let files = source(vehicle(), true, true);
        let path = files.0.join("o.-1.-1");
        let text = std::fs::read_to_string(&path).unwrap();
        let (_, json) = text.split_once('\n').unwrap();
        let mut overmap: Value = serde_json::from_str(json).unwrap();
        if let Some(dexterity) = saved {
            overmap["npcs"][0]["dex_max"] = json!(dexterity);
        }
        files.write("o.-1.-1", overmap);
        let save = files.load().unwrap();
        let mut w = start(&save);
        let encoded = serde_json::to_value(&save).unwrap().to_string();
        assert!(
            encoded.contains(&format!("\"dexterity\":{kept}")),
            "{saved:?}"
        );
        let state = w.snapshot().unwrap();
        w = start(&save);
        w.restore_snapshot(&state, |_| unreachable!()).unwrap();
        assert_eq!(snapshot(&w), serde_json::to_value(state).unwrap());

        // An import that 0.209.0 stored has no dexterity. It opens, and so
        // does the game that was started from it.
        let mut old = serde_json::to_value(&save).unwrap();
        rewind(&mut old, "0.209.0");
        forget_dexterity(&mut old);
        let old: BnSave = serde_json::from_value(old).unwrap();
        let mut w = start(&old);
        let state = w.snapshot().unwrap();
        w = start(&old);
        w.restore_snapshot(&state, |_| unreachable!()).unwrap();
    }
}

/// A small electric helicopter two floors above a field. For a pilot the
/// floor between is missing, as BN does not save plain air. A follower sits
/// behind the first seat.
fn helicopter(control: bool) -> Files {
    let part =
        |id: &str, item: &str, x| json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":0});
    let mut parts = vec![
        part("frame_cross", "frame", 0),
        part("seat", "seat", 0),
        part("controls", "vehicle_controls", 0),
        part("frame_cross", "frame", -1),
        part("engine_electric_large", "motor_large", -1),
        part("small_civilian_rotors", "small_helicopter_rotor", -1),
        part("storage_battery", "storage_battery", -1),
        part("frame_cross", "frame", -2),
        part("seat", "seat", -2),
    ];
    for (seat, person) in [(1, 1), (8, 2)] {
        parts[seat]["passenger_id"] = json!(person);
        parts[seat]["flags"] = json!(1);
    }
    parts[6]["base"]["charges"] = json!(50_000);
    let craft = json!({"type":"SmallFlier1","name":"Wasp","posx":5,"posy":5,
        "faceDir":0,"velocity":1788,"engine_on":true,"flying":true,"parts":parts});
    let f = source(vehicle(), control, true);
    let people = f.0.join("o.-1.-1");
    let text = fs::read_to_string(&people).unwrap();
    let (header, body) = text.split_at(text.find('{').unwrap());
    let mut people_there: Value = serde_json::from_str(body).unwrap();
    people_there["npcs"][0]["abs_pos"] = json!([-9, -7, 2]);
    fs::write(&people, format!("{header}{people_there}")).unwrap();
    for z in (0..=2).filter(|&z| z != 1 || !control) {
        let ground = if z == 0 { "t_grass" } else { "t_open_air" };
        for (x, y) in (-2_i32..=1).flat_map(|x| (-2..=1).map(move |y: i32| (x, y))) {
            let mut quad: Vec<Value> = [[0, 0], [0, 1], [1, 0], [1, 1]]
                .iter()
                .map(|[dx, dy]| {
                    json!({"version":30,"coordinates":[2 * x + dx, 2 * y + dy, z],
                        "terrain":[[ground, 144]]})
                })
                .collect();
            if (x, y, z) == (-1, -1, 2) {
                quad[3]["vehicles"] = json!([craft]);
            }
            let (east, south) = (x.div_euclid(32), y.div_euclid(32));
            let folder = f.0.join(format!("maps/{east}.{south}.{z}"));
            fs::create_dir_all(&folder).unwrap();
            let quad = Value::from(quad).to_string();
            fs::write(folder.join(format!("{x}.{y}.{z}.map")), quad).unwrap();
        }
    }
    f.write(
        "test.sav",
        json!({"turn":43200,"player":{"id":1,"name":"Pilot","abs_pos":[-7,-7,2],
            "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,"active_missions":[7],
            "in_vehicle":true,"controlling_vehicle":control,
            "inv":vec![json!({"typeid":"log"}); 3]}}),
    );
    f
}

/// Like `start`, with the rules that open air and construction share.
fn start_aloft(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_settlement(save.calendar()).unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

/// What: a BN save made in the air opens in the air, with the speed and the
/// running engine of the helicopter, and it flies on after a reload. Why: a
/// vehicle that arrives without them falls in its first turn. How: load a
/// pilot at 1788 cm/s, ten squares in a turn, two floors up, then brake and
/// save. A passenger whose autopilot steers keeps the engine too. The saved
/// ground below must come along although no stair joins it: the logs that do
/// not fit into the pockets fell there, and the pilot can land beside them.
/// The follower keeps the seat all the way down.
#[test]
fn a_save_from_the_air_opens_in_the_air() {
    for control in [true, false] {
        let save = helicopter(control).load().unwrap();
        let mut w = start_aloft(&save);
        assert_eq!(w.map().elevation(), 2);
        let floors: &[i32] = if control { &[0, 2] } else { &[0, 1, 2] };
        assert_eq!(save.floor_heights(), floors);
        let car = w.boarded_vehicle().unwrap();
        assert_eq!((car.id, car.engine_on, car.speed), (1, true, 10));
        let report = w.flight_report(1).unwrap();
        assert!(report.flying && report.lift > report.weight, "{report:?}");
        assert_eq!(w.passenger_only(), !control);
        let river = |w: &World| {
            let n = w.npcs().find(|n| n.name == "River").unwrap();
            let gap = (n.position.x + 2, n.position.y) == (w.player().x, w.player().y);
            (n.zone == w.active_zone(), gap, w.is_vehicle_passenger(n.id))
        };
        assert_eq!(river(&w), (true, true, true));
        let below = w.player();
        assert!(w.items_at(below).is_empty());
        if control {
            w.drive_native_vehicle(Brake).unwrap();
            assert_eq!(w.map().elevation(), 2);
        }
        let mut restored = start_aloft(&save);
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(snapshot(&restored), snapshot(&w));
        if control {
            while w.boarded_vehicle().unwrap().speed != 0 {
                w.drive_native_vehicle(Brake).unwrap();
            }
            for z in [1, 0] {
                w.drive_native_vehicle(Climb { up: false }).unwrap();
                assert_eq!(w.map().elevation(), z);
                assert_eq!(river(&w), (true, true, true));
            }
            assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_grass");
            assert!(w
                .items_at(below)
                .iter()
                .any(|&(i, _)| w.item_id(i) == "log"));
        }
    }
}
