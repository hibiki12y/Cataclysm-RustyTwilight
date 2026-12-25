//! What BN ties to a vehicle: a rack, a tow line, the alarm, a crew seat,
//! loot zones and the time of a summoned vehicle. The survivor stands at
//! (65, 65) and BN's bubble starts 72 squares west and north of the origin.
use super::*;
use crt_core::{vehicles::Vehicle, MOVES_PER_TURN};

const TURN: u32 = MOVES_PER_TURN;

fn part(id: &str, item: &str, x: i16, y: i16) -> Value {
    json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y})
}
fn frame(x: i16, y: i16) -> Value {
    part("frame_vertical", "frame", x, y)
}
fn vehicle(posx: u8, posy: u8, parts: Vec<Value>) -> Value {
    json!({"type":"none","posx":posx,"posy":posy,"faceDir":0,"parts":parts})
}

fn source(vehicles: Vec<Value>) -> Files {
    let files = Files::new();
    files.write(
        "test.sav",
        json!({"turn":43200,"levx":-6,"levy":-6,"om_x":0,"om_y":0,"player":{
            "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
            "per_max":8,"stamina":8000,"active_missions":[7]
        }}),
    );
    let area = |x: i8, vehicles: Vec<Value>| json!({"version":30,"coordinates":[x,-1,0],"terrain":[["t_pavement",144]],"vehicles":vehicles});
    files.map(&json!([area(-1, vehicles), area(-2, vec![])]));
    files
}

fn game(save: &BnSave) -> World<'static> {
    let mut w = save.build_nearby(data()).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_environment(save.calendar(), 1).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    w.enable_vehicle_assembly().unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    w.enable_compartment_cooling().unwrap();
    w.enable_vehicle_cables().unwrap();
    save.populate_nearby(&mut w).unwrap();
    w
}

fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Save, load into a new game and require the same bytes.
fn resume(save: &BnSave, w: &World) -> World<'static> {
    let state = snapshot(w);
    let mut next = game(save);
    next.restore_snapshot(
        &serde_json::from_value(state.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(snapshot(&next).to_string(), state.to_string());
    next
}

fn cargo_of(w: &World, v: &Vehicle) -> Vec<String> {
    let name = |&id: &u64| w.item_id(w.cargo_item(id).unwrap().kind).to_owned();
    v.cargo.iter().map(name).collect()
}

fn mounts(v: &Vehicle) -> Vec<(&str, [i16; 2])> {
    v.parts
        .iter()
        .map(|p| (p.part.as_str(), p.offset))
        .collect()
}

fn lying(w: &World, at: Point) -> Vec<String> {
    let items = w.items_at(at).iter();
    items.map(|(i, _)| w.item_id(*i).to_owned()).collect()
}

/// A rack with three places. The bicycle on it had its frames at x 0 and -1,
/// which BN writes into `carry`, and BN has moved them beside the racks.
fn loaded_rack() -> Value {
    let mut parts = Vec::new();
    for y in 0..2 {
        parts.push(frame(0, y));
        let mut rack = part("bike_rack", "bike_rack", 0, y);
        rack["flags"] = json!(8);
        parts.push(rack);
    }
    for (y, record) in [(0, "X  0 90Racked bicycle"), (1, "  -1 90Racked bicycle")] {
        let mut carried = frame(-1, y);
        carried["flags"] = json!(4);
        carried["carry"] = json!([record]);
        parts.push(carried);
    }
    let mut basket = part("basketsm_bike_rear", "bike_basket", -1, 1);
    basket["flags"] = json!(4);
    basket["carry"] = json!(["  -1 90Racked bicycle"]);
    basket["items"] = json!([{"typeid":"rock","charges":1}]);
    parts.push(basket);
    vehicle(8, 4, parts)
}

/// BN merges a racked vehicle into its carrier. The import takes it out as a
/// vehicle of its own with its old mounts, name and cargo, and unloading puts
/// it on the ground with all of them, also after a reload.
#[test]
fn a_racked_vehicle_arrives_whole_and_unloads() {
    let files = source(vec![loaded_rack()]);
    let save = files.load().unwrap();
    let mut w = resume(&save, &game(&save));
    let carrier = w.vehicle(1).unwrap();
    assert_eq!(carrier.parts.len(), 4);
    assert!(carrier.cargo.is_empty());
    assert_eq!(w.racked_vehicles(1).len(), 1);
    let rack = w.racked_vehicles(1)[0].0;
    w.unrack_vehicle(1, rack).unwrap();
    let w = resume(&save, &w);
    assert!(w.racked_vehicles(1).is_empty());
    let bike = w.vehicle(2).unwrap();
    assert_eq!(
        bike.identity.as_ref().unwrap().name.as_deref(),
        Some("Racked bicycle")
    );
    assert_eq!(
        mounts(bike),
        [
            ("frame_vertical", [0, 0]),
            ("frame_vertical", [-1, 0]),
            ("basketsm_bike_rear", [-1, 0]),
        ]
    );
    assert_eq!(cargo_of(&w, bike), ["rock"]);
}

/// Two cars with one cable each. The towed one names the square of the
/// tower's hook in BN bubble coordinates.
fn hooked(x: u8, towed_by: Option<[i32; 3]>) -> Value {
    let mut car = vehicle(
        x,
        2,
        vec![frame(0, 0), part("hd_tow_cable", "hd_tow_cable", 0, 0)],
    );
    car["other_tow_point"] = json!(towed_by.unwrap_or([0, 0, 0]));
    car
}

/// The line holds both vehicles after the import and after a reload.
#[test]
fn a_tow_line_joins_both_vehicles() {
    // The tower stands at absolute (-10, -10), bubble (62, 62).
    let files = source(vec![hooked(2, None), hooked(6, Some([62, 62, 0]))]);
    let save = files.load().unwrap();
    let w = resume(&save, &game(&save));
    let [line] = w.vehicle_tows() else {
        panic!("no tow line");
    };
    assert_eq!((line.tower, line.towed), (1, 2));
    assert_eq!(cargo_item_id(&w, line.item), "hd_tow_cable");
}

fn cargo_item_id(w: &World, id: u64) -> String {
    w.item_id(w.cargo_item(id).unwrap().kind).to_owned()
}

/// Without its partner the cable comes off, lies beside the vehicle and the
/// import says so.
#[test]
fn a_tow_cable_without_a_partner_comes_off() {
    let files = source(vec![hooked(6, Some([62, 62, 0]))]);
    let save = files.load().unwrap();
    assert!(save.warnings().iter().any(|w| w.contains("tow cable")));
    let w = resume(&save, &game(&save));
    assert!(w.vehicle_tows().is_empty());
    assert_eq!(mounts(w.vehicle(1).unwrap()), [("frame_vertical", [0, 0])]);
    // posx 6 of the submap west of the survivor's square.
    assert_eq!(lying(&w, Point { x: 66, y: 62 }), ["hd_tow_cable"]);
}

/// The alarm keeps ringing, the seat keeps its crew member and the zone keeps
/// its square on the mount, all through a checkpoint.
#[test]
fn alarm_crew_and_zone_stay_through_a_checkpoint() {
    let mut seat = part("seat", "seat", 0, 0);
    seat["crew_id"] = json!(2);
    let mut parts = vec![frame(0, 0), seat];
    parts.push(part("vehicle_alarm", "processor", 0, 0));
    let mut battery = part("storage_battery", "storage_battery", 0, 0);
    battery["base"]["contents"] = json!({"items":[{"typeid":"battery","charges":500}]});
    parts.push(battery);
    let mut car = vehicle(8, 4, parts);
    car["is_alarm_on"] = json!(true);
    car["is_locked"] = json!(true);
    car["zones"] = json!([{"point":[0,0,0],"zone":{"name":"Trunk","type":"LOOT_FOOD",
        "faction":"your_followers","invert":false,"enabled":true,"is_vehicle":true,
        "start":[-4,-8,0],"end":[-4,-8,0]}}]);
    let save = source(vec![car]).load().unwrap();
    let w = resume(&save, &game(&save));
    let v = w.vehicle(1).unwrap();
    assert!(v.alarm() && v.locked());
    let resident = w.npcs().find(|n| n.template == "bn_resident_2").unwrap().id;
    assert_eq!(v.crew_seat(resident), Some([0, 0]));
    let zone = w.loot_zones().find(|z| z.name() == "Trunk").unwrap();
    assert_eq!(zone.kind(), "LOOT_FOOD");
    let at = Point { x: 68, y: 64 };
    assert_eq!(w.loot_zone_squares(zone), [at]);
}

/// BN takes one turn from a summoned vehicle each turn and removes it on the
/// turn after the last. Its cargo stays on the ground.
#[test]
fn a_summoned_vehicle_disappears_when_its_time_ends() {
    let mut basket = part("basketsm_bike_rear", "bike_basket", 0, 0);
    basket["items"] = json!([{"typeid":"rock","charges":1}]);
    let mut bike = vehicle(8, 4, vec![frame(0, 0), basket]);
    bike["summon_time_limit"] = json!(10);
    let save = source(vec![bike]).load().unwrap();
    let mut w = game(&save);
    let at = w.vehicle(1).unwrap().position([0, 0]).unwrap();
    w.advance_time(10 * TURN).unwrap();
    let mut w = resume(&save, &w);
    assert!(w.vehicle_at(at).is_some());
    assert!(lying(&w, at).is_empty());
    w.advance_time(TURN).unwrap();
    assert!(w.vehicle_at(at).is_none());
    assert_eq!(lying(&w, at), ["rock"]);
    let w = resume(&save, &w);
    assert!(w.vehicle_at(at).is_none());
}

/// A campaign from before this wave keeps its imports as they were: no crew,
/// no zone, no timer and the carried parts stay on the carrier.
#[test]
fn an_older_campaign_does_not_change() {
    let mut bike = vehicle(8, 8, vec![frame(0, 0)]);
    bike["summon_time_limit"] = json!(10);
    let files = source(vec![loaded_rack(), bike]);
    let mut record = serde_json::to_value(files.load().unwrap()).unwrap();
    record["wave"] = json!(2);
    record.as_object_mut().unwrap().remove("atlas");
    let save: BnSave = serde_json::from_value(record).unwrap();
    let w = game(&save);
    assert_eq!(w.vehicles().count(), 2);
    assert_eq!(w.vehicle(1).unwrap().parts.len(), 7);
    assert_eq!(w.vehicle(2).unwrap().summoned_until(), None);
    let text = snapshot(&w).to_string();
    assert!(!text.contains("summoned") && !text.contains("racked"));
    resume(&save, &w);
}

/// A follower on a seat of a parked car, with the survivor elsewhere, stays on
/// it as in BN. The seat has the car around it, so there is no other place.
#[test]
fn a_passenger_keeps_the_seat_of_a_parked_car() {
    let mut parts = Vec::new();
    for x in -1..=1 {
        parts.extend((-1..=1).map(|y| frame(x, y)));
    }
    let mut seat = part("seat", "seat", 0, 0);
    seat["flags"] = json!(1);
    seat["passenger_id"] = json!(2);
    parts.push(seat);
    let files = source(vec![vehicle(8, 4, parts)]);
    files.write(
        "o.-1.-1",
        json!({"layers":vec![json!([["field",32399],["house_01",1]]);21],
        "npcs":[{"name":"Neighbor","id":2,"abs_pos":[-4,-8,0],"my_fac":"your_followers",
            "myclass":"NC_SCAVENGER","attitude":3,"in_vehicle":true,"str_max":9,
            "chatbin":{"first_topic":"TALK_FRIEND"},"inv":[],
            "body":{"torso":{"hp_cur":43,"hp_max":87}}}]}),
    );
    let save = files.load().unwrap();
    let w = resume(&save, &game(&save));
    let rider = w.npcs().find(|n| n.template == "bn_resident_2").unwrap();
    assert_eq!(rider.position, Point { x: 68, y: 64 });
}

/// A car that BN saved while it followed its owner, with the engine on.
fn following(engine_on: bool) -> Value {
    let mut car = vehicle(
        8,
        4,
        vec![
            frame(0, 0),
            frame(1, 0),
            part("seat", "seat", 0, 0),
            part("controls", "vehicle_controls", 0, 0),
            part("controls_electronic", "electronics_controls", 0, 0),
            part("programmable_autopilot", "programmable_autopilot", 1, 0),
            part("wheel_mount_medium", "wheel_mount_medium", 0, 0),
            part("wheel_mount_medium", "wheel_mount_medium", 1, 0),
            part("wheel", "wheel", 0, 0),
            part("wheel", "wheel", 1, 0),
            {
                let mut engine = part("engine_electric", "motor", 1, 0);
                engine["base"] = json!({"typeid":"motor"});
                engine
            },
            {
                let mut cell = part("storage_battery", "storage_battery", 0, 0);
                cell["ammo_amount"] = json!(1000);
                cell["base"] = json!({"typeid":"storage_battery","charges":1000,
                    "curammo":"battery"});
                cell
            },
        ],
    );
    car["is_following"] = json!(true);
    car["follow_distance"] = json!(9);
    car["engine_on"] = json!(engine_on);
    car
}

/// BN keeps `is_following` with its distance. The import turns the autopilot
/// on again, so the car goes on after the survivor, also after a resume. With
/// the engine off it stays parked.
#[test]
fn a_following_car_from_bn_goes_on() {
    use crt_core::vehicles::AutopilotMode;
    for (engine_on, mode) in [(true, AutopilotMode::Follow), (false, AutopilotMode::Off)] {
        let files = source(vec![following(engine_on)]);
        let save = files.load().unwrap();
        let w = game(&save);
        assert_eq!(w.vehicle_autopilot_mode(1), mode, "{engine_on}");
        let w = resume(&save, &w);
        assert_eq!(w.vehicle_autopilot_mode(1), mode, "{engine_on}");
        if engine_on {
            assert!(w.vehicle(1).unwrap().engine_on);
        }
    }
}
