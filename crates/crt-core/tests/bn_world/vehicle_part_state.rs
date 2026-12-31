//! What BN saves on the parts of a vehicle: open doors, lamp and device
//! switches, blood, labels, and who stands on its floor.
use super::*;
use crt_core::{vehicles::VehicleAction::ToggleLights, Calendar, DamageType, MOVES_PER_TURN};

const SECOND: u32 = MOVES_PER_TURN;
/// The square of the survivor. A vehicle at `posx` 6 starts east of it.
const HERE: Point = Point { x: 65, y: 65 };

fn part(id: &str, item: &str, x: i16, y: i16) -> Value {
    json!({"id":id,"base":{"typeid":item},"mount_dx":x,"mount_dy":y})
}
fn frame(x: i16, y: i16) -> Value {
    part("frame_vertical", "frame", x, y)
}
fn battery(x: i16, y: i16, charges: u32) -> Value {
    let mut row = part("storage_battery", "storage_battery", x, y);
    // BN keeps no cell in an empty battery.
    if charges > 0 {
        row["base"]["contents"] = json!({"items":[{"typeid":"battery","charges":charges}]});
    }
    row
}
fn switched(id: &str, item: &str, x: i16, y: i16, on: bool) -> Value {
    let mut row = part(id, item, x, y);
    row["enabled"] = json!(on);
    row
}
/// A frame on each mount of a row, the battery on the first, then `parts`.
fn row(charges: u32, mounts: i16, parts: Vec<Value>) -> Vec<Value> {
    let mut all: Vec<_> = (0..mounts).map(|x| frame(x, 0)).collect();
    all.push(battery(0, 0, charges));
    all.extend(parts);
    all
}
fn vehicle(posx: u8, posy: u8, heading: u16, parts: Vec<Value>) -> Value {
    json!({"type":"none","posx":posx,"posy":posy,"faceDir":heading,"parts":parts})
}

/// Two saved submaps side by side, so that a beam of 12 squares has room.
fn source(terrain: &str, vehicles: Vec<Value>) -> Files {
    let files = Files::new();
    files.write("test.sav", json!({"turn":43200,"player":{
        "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "stamina":8000,"active_missions":[7]
    }}));
    let area = |x: i8, vehicles: Vec<Value>| json!({"version":30,"coordinates":[x,-1,0],"terrain":[[terrain,144]],"vehicles":vehicles});
    files.map(&json!([area(-1, vehicles), area(-2, vec![])]));
    files
}

fn load(parts: Vec<Value>) -> BnSave {
    source("t_pavement", vec![vehicle(6, 5, 0, parts)])
        .load()
        .unwrap()
}

fn game(save: &BnSave, seed: u64) -> anyhow::Result<World<'static>> {
    let mut w = save.build_nearby(data())?;
    w.import_bn_save(save)?;
    w.enable_environment(save.calendar(), seed)?;
    w.enable_food_temperature()?;
    w.enable_vehicles(data().vehicle_catalog()?, save.calendar())?;
    w.enable_vehicle_assembly()?;
    w.enable_vehicle_refrigeration()?;
    w.enable_compartment_cooling()?;
    w.enable_vehicle_cables()?;
    save.populate_nearby(&mut w)?;
    Ok(w)
}

fn snapshot(w: &World) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn restore(save: &BnSave, seed: u64, state: &Value) -> anyhow::Result<World<'static>> {
    let mut w = game(save, seed)?;
    w.restore_snapshot(&serde_json::from_value(state.clone())?, |_| unreachable!())?;
    Ok(w)
}

/// Save, load into a new game and require the same bytes.
fn resume(save: &BnSave, seed: u64, w: &World) -> World<'static> {
    let state = snapshot(w);
    let next = restore(save, seed, &state).unwrap();
    assert_eq!(snapshot(&next).to_string(), state.to_string());
    next
}

/// The part ids of vehicle 1 whose lamps are lit by themselves.
fn lit(w: &World) -> Vec<String> {
    let parts = snapshot(w)["vehicles"]["vehicles"][0]["parts"].clone();
    parts
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["systems"].get("lit").is_some())
        .map(|p| p["part"].as_str().unwrap().to_owned())
        .collect()
}

fn index(w: &World, id: &str) -> usize {
    let parts = &w.vehicle(1).unwrap().parts;
    parts.iter().position(|p| p.part == id).unwrap()
}

/// BN saves `open` on every part. An open door lets one see and walk through,
/// a closed one does not, and on a part that cannot open the value means
/// nothing. A broken door keeps it. Put an opaque door next to the survivor
/// and ask about that square and the one behind it, also after a reload.
#[test]
fn an_open_door_arrives_open() {
    let door_at = Point { x: 66, y: 65 };
    let behind = Point { x: 67, y: 65 };
    for open in [true, false] {
        let mut door = part("door_opaque", "frame", 0, 0);
        door["open"] = json!(open);
        let mut beam = frame(0, 0);
        beam["open"] = json!(true);
        let save = load(vec![beam, door]);
        let w = resume(&save, 1, &game(&save, 1).unwrap());
        let parts = &w.vehicle(1).unwrap().parts;
        assert!(!parts[0].systems.is_open());
        assert_eq!(parts[1].systems.is_open(), open);
        assert_eq!(w.foothold(door_at).is_some(), open);
        assert_eq!(w.walk_cost(HERE, door_at).is_some(), open);
        assert_eq!(w.sees(HERE, behind), open);
    }
    let mut door = part("door_opaque", "frame", 0, 0);
    door["open"] = json!(true);
    door["base"]["damaged"] = json!(4000);
    let save = load(vec![frame(0, 0), door]);
    let w = game(&save, 1).unwrap();
    assert!(w.vehicle(1).unwrap().parts[1].systems.is_open());
}

/// BN saves a switch for each lamp. A headlight (100 W) and a dashboard
/// (25 W) are on, the aisle lights (10 W) off: 125 J leave the 1000 J battery
/// each second and both lamps die in the eighth, never to come back. However
/// the eight seconds are divided, and with a reload, the state is the same.
#[test]
fn lit_lamps_draw_only_their_own_power() {
    let lamps = |aisle: bool| {
        row(
            1,
            4,
            vec![
                switched("headlight", "car_headlight", 1, 0, !aisle),
                switched("dashboard", "vehicle_dashboard", 2, 0, !aisle),
                switched("aisle_lights", "flashlight", 3, 0, aisle),
            ],
        )
    };
    let save = load(lamps(false));
    let mut w = game(&save, 1).unwrap();
    assert_eq!(lit(&w), ["headlight", "dashboard"]);
    let ahead = Point { x: 71, y: 65 };
    assert!(!w.vehicle(1).unwrap().lights_on && w.vehicle_illuminates(ahead));
    w.advance_time(3 * SECOND).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j, 625);
    let mut w = resume(&save, 1, &w);
    w.advance_time(5 * SECOND).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j, 0);
    assert!(lit(&w).is_empty() && !w.vehicle_illuminates(ahead));
    let mut once = game(&save, 1).unwrap();
    once.advance_time(8 * SECOND).unwrap();
    let mut steps = game(&save, 1).unwrap();
    for _ in 0..8 {
        steps.advance_time(SECOND).unwrap();
    }
    assert_eq!(snapshot(&once), snapshot(&w));
    assert_eq!(snapshot(&steps), snapshot(&w));
    let save = load(lamps(true));
    let mut w = game(&save, 1).unwrap();
    w.advance_time(99 * SECOND).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j, 10);
    w.advance_time(SECOND).unwrap();
    assert!(lit(&w).is_empty());
}

/// Each lamp has the shape of its BN flag, and weak ones end where BN light
/// fades below 3.5: dashboard (bonus 10) 2 squares, aisle lights (30) 6,
/// atomic light (5) 1. A headlight (8000) is a cone of 45 degrees that goes on
/// past the 12 squares of older games, a half circle floodlight also lights to
/// the side. Turn each to all headings.
#[test]
fn each_lamp_lights_its_own_shape() {
    const AT: Point = Point { x: 54, y: 66 };
    let lamp = |id: &str, item: &str, heading| {
        let parts = vec![
            frame(0, 0),
            battery(0, 0, 100),
            switched(id, item, 0, 0, true),
        ];
        let car = vehicle(6, 6, heading, parts);
        let files = Files::new();
        files.write(
            "test.sav",
            json!({"turn":43200,"player":{"id":1,"name":"Mechanic",
            "abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000,
            "active_missions":[7]}}),
        );
        let area = |x: i8, vehicles: Vec<Value>| json!({"version":30,"coordinates":[x,-1,0],"terrain":[["t_pavement",144]],"vehicles":vehicles});
        files.map(&json!([area(-1, vec![]), area(-2, vec![car])]));
        let save = files.load().unwrap();
        game(&save, 1).unwrap()
    };
    let at = |w: &World, dx: i16, dy: i16| {
        w.vehicle_illuminates(Point {
            x: AT.x.checked_add_signed(dx).unwrap(),
            y: AT.y.checked_add_signed(dy).unwrap(),
        })
    };
    for (id, item, reach) in [
        ("dashboard", "vehicle_dashboard", 2),
        ("aisle_lights", "flashlight", 6),
        ("atomic_light", "atomic_light", 1),
        ("atomic_lamp", "atomic_lamp", 6),
    ] {
        let w = lamp(id, item, 0);
        assert_eq!(w.vehicle(1).unwrap().origin, AT);
        for d in [1, -1] {
            assert!(at(&w, d * reach, 0), "{id}");
            assert!(!at(&w, d * (reach + 1), 0), "{id}");
        }
    }
    let headlight = lamp("headlight", "car_headlight", 0);
    assert!(at(&headlight, 13, 0) && at(&headlight, 17, 0) && at(&headlight, 5, 2));
    assert!(!at(&headlight, 4, 2) && !at(&headlight, -1, 0) && !at(&headlight, 0, 3));
    for (step, [x, y]) in [
        [1, 0],
        [1, 1],
        [0, 1],
        [-1, 1],
        [-1, 0],
        [-1, -1],
        [0, -1],
        [1, -1],
    ]
    .into_iter()
    .enumerate()
    {
        let heading = step as u16 * 45;
        let cone = lamp("headlight", "car_headlight", heading);
        assert!(at(&cone, 4 * x, 4 * y), "{heading}");
        assert!(!at(&cone, -4 * x, -4 * y), "{heading}");
        assert!(!at(&cone, -4 * y, 4 * x), "{heading}");
        let half = lamp("directed_floodlight", "directed_floodlight", heading);
        assert!(at(&half, -4 * y, 4 * x), "{heading}");
        assert!(!at(&half, -4 * x, -4 * y), "{heading}");
    }
}

/// Two vehicles joined by a BN jumper cable, the first with an enabled
/// headlight and an empty battery.
fn cabled(charges: u32) -> BnSave {
    let clip = |x: i32, pivot_y: i32| {
        json!({"id":"jumper_cable","base":{"typeid":"jumper_cable","charges":3,"active":true},
            "mount_dx":0,"mount_dy":0,"flags":0,
            "target_first_x":x,"target_first_y":-7,"target_first_z":0,
            "target_second_x":x,"target_second_y":pivot_y,"target_second_z":0})
    };
    let mut a = clip(-3, -8);
    a["mount_dx"] = json!(3);
    a["mount_dy"] = json!(1);
    let mut b = clip(-6, -7);
    b["mount_dy"] = json!(1);
    let first = json!({"type":"none","posx":6,"posy":5,"faceDir":0,"pivot":[3,1,0],"parts":[
        frame(3,1),a,battery(3,1,0),switched("headlight","car_headlight",3,1,true)]});
    let second = json!({"type":"none","posx":9,"posy":4,"faceDir":0,"parts":[
        frame(0,0),frame(0,1),battery(0,0,charges),b]});
    source("t_pavement", vec![first, second]).load().unwrap()
}

/// BN can save a switched-on lamp on an empty battery or on a broken part.
/// Such a lamp arrives off and the import succeeds; an atomic lamp needs no
/// battery, and a headlight fed through a cable is lit and drains the other
/// vehicle.
#[test]
fn lamps_without_power_start_dark() {
    let mut broken = switched("headlight", "car_headlight", 3, 0, true);
    broken["base"]["damaged"] = json!(4000);
    for (charges, lamp, expected) in [
        (
            0,
            switched("headlight", "car_headlight", 1, 0, true),
            vec!["atomic_lamp"],
        ),
        (5, broken, vec!["atomic_lamp"]),
    ] {
        let atomic = switched("atomic_lamp", "atomic_lamp", 2, 0, true);
        let save = load(row(charges, 4, vec![lamp, atomic]));
        let w = resume(&save, 1, &game(&save, 1).unwrap());
        assert_eq!(lit(&w), expected);
    }
    let save = cabled(1);
    let mut w = game(&save, 1).unwrap();
    assert_eq!(lit(&w), ["headlight"]);
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.vehicle(2).unwrap().battery_j, 900);
    let mut w = resume(&save, 1, &w);
    w.advance_time(9 * SECOND).unwrap();
    assert!(lit(&w).is_empty());
    assert!(lit(&game(&cabled(0), 1).unwrap()).is_empty());
}

/// `L` turns off whatever shines, also lamps that BN had switched one by one,
/// and the next press turns every lamp on: 100 + 25 + 10 W from the battery
/// and the atomic lamp by itself. An atomic lamp works without a battery, and
/// a vehicle that shines cannot be folded.
#[test]
fn the_light_switch_ends_the_imported_lamps() {
    let lamps = |charges| {
        row(
            charges,
            5,
            vec![
                switched("headlight", "car_headlight", 1, 0, true),
                switched("dashboard", "vehicle_dashboard", 2, 0, true),
                switched("aisle_lights", "flashlight", 3, 0, false),
                switched("atomic_lamp", "atomic_lamp", 4, 0, true),
            ],
        )
    };
    let save = load(lamps(100));
    let mut w = game(&save, 1).unwrap();
    let fold = |w: &mut World| w.fold_vehicle(1).unwrap_err().to_string();
    assert!(fold(&mut w).contains("park and leave"));
    w.vehicle_action(1, ToggleLights).unwrap();
    assert!(lit(&w).is_empty() && !w.vehicle(1).unwrap().shines());
    assert!(!fold(&mut w).contains("park and leave"));
    let mut w = resume(&save, 1, &w);
    let before = w.vehicle(1).unwrap().battery_j;
    w.vehicle_action(1, ToggleLights).unwrap();
    assert!(w.vehicle(1).unwrap().lights_on);
    assert_eq!(lit(&w), ["atomic_lamp"]);
    assert_eq!(before - w.vehicle(1).unwrap().battery_j, 135);
    resume(&save, 1, &w);

    let save = load(row(
        0,
        2,
        vec![switched("atomic_lamp", "atomic_lamp", 1, 0, true)],
    ));
    let mut w = game(&save, 1).unwrap();
    w.vehicle_action(1, ToggleLights).unwrap();
    assert!(!w.vehicle(1).unwrap().shines());
    w.vehicle_action(1, ToggleLights).unwrap();
    assert_eq!(lit(&w), ["atomic_lamp"]);
    assert!(!w.vehicle(1).unwrap().lights_on);

    let save = load(row(10, 1, vec![]));
    let mut w = game(&save, 1).unwrap();
    let before = snapshot(&w);
    assert!(w.vehicle_action(1, ToggleLights).is_err());
    assert_eq!(snapshot(&w), before);
}

/// A lamp that breaks goes out at once and stays off: only the dashboard's
/// 25 W are left.
#[test]
fn a_broken_lamp_goes_out() {
    let save = load(row(
        1,
        3,
        vec![
            switched("headlight", "car_headlight", 1, 0, true),
            switched("dashboard", "vehicle_dashboard", 2, 0, true),
        ],
    ));
    let mut w = game(&save, 1).unwrap();
    let ahead = Point { x: 71, y: 65 };
    assert!(w.vehicle_illuminates(ahead));
    let headlight = index(&w, "headlight");
    w.damage_vehicle_part(1, headlight, DamageType::Bash, u16::MAX)
        .unwrap();
    assert_eq!(lit(&w), ["dashboard"]);
    assert!(!w.vehicle_illuminates(ahead));
    let mut w = resume(&save, 1, &w);
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j, 975);
}

/// A device that BN had on and CRT has no rules for is named once for each
/// kind and left off. A stereo has rules and plays. `enabled` on a frame, a
/// muffler or the purifier, which is always on, says nothing.
#[test]
fn devices_without_a_rule_start_off() {
    let mut parts = row(
        100,
        8,
        vec![
            switched("mountable_heater", "mountable_heater", 1, 0, true),
            switched("mountable_heater", "mountable_heater", 2, 0, true),
            switched("plow", "v_plow_item", 3, 0, true),
            switched("plow", "v_plow_item", 4, 0, true),
            switched("stereo", "stereo", 5, 0, true),
            switched("muffler", "muffler", 6, 0, true),
            switched("water_purifier", "water_purifier", 7, 0, true),
        ],
    );
    // BN also has `enabled` on parts that are no device.
    parts[0]["enabled"] = json!(true);
    let save = source("t_pavement", vec![vehicle(1, 8, 0, parts)])
        .load()
        .unwrap();
    let notices: Vec<_> = save
        .warnings()
        .iter()
        .filter_map(|s| s.strip_prefix("This vehicle device starts switched off: "))
        .collect();
    assert_eq!(notices, ["mountable_heater."]);
    let w = game(&save, 1).unwrap();
    let playing = w.vehicle_speaker(1, crt_core::vehicles::Speaker::Stereo);
    assert!(playing.unwrap().on);
    resume(&save, 1, &w);
}

/// Labels are saved at mount coordinates and blood on each part. Both must
/// arrive on the same square of a vehicle with a pivot, for two headings, and
/// no value that BN can write may refuse the save.
#[test]
fn labels_and_blood_stay_on_their_mount() {
    for (heading, at) in [(0, Point { x: 67, y: 65 }), (90, Point { x: 66, y: 66 })] {
        let mut seat = part("seat", "seat", 3, 1);
        seat["blood"] = json!(250);
        let mut dry = frame(2, 1);
        dry["blood"] = json!(-5);
        let mut soaked = frame(4, 1);
        soaked["blood"] = json!(3_000_000_000_u64);
        let label = |x: i64, y: i64, z: i64, text: &str| json!({"x":x,"y":y,"z":z,"text":text});
        let mut car = vehicle(6, 5, heading, vec![dry, frame(3, 1), seat, soaked]);
        car["pivot"] = json!([2, 1, 0]);
        car["labels"] = json!([
            label(3, 1, 0, "<color_red>gas</color>\nCafé"),
            label(3, 1, 0, "second"),
            label(2, 1, 0, ""),
            label(4, 1, 1, "upstairs"),
            label(9, 9, 0, "nowhere"),
            label(i64::from(i32::MIN), 1, 0, "far"),
        ]);
        let save = source("t_floor", vec![car]).load().unwrap();
        assert!(save
            .warnings()
            .contains("A vehicle label without a part was omitted."));
        let w = resume(&save, 1, &game(&save, 1).unwrap());
        assert_eq!(w.vehicle_label(at), Some("gas Café"));
        assert_eq!(w.vehicle_stain(at), 250);
        let parts = &w.vehicle(1).unwrap().parts;
        assert_eq!(parts[1].offset, [1, 0]);
        assert_eq!(parts[1].systems.label(), Some("gas Café"));
        assert_eq!(
            parts.iter().map(|p| p.systems.blood()).collect::<Vec<_>>(),
            [0, 0, 250, i32::MAX as u32]
        );
        assert_eq!(
            parts.iter().filter(|p| p.systems.label().is_some()).count(),
            1
        );
    }
}

/// Rain takes one unit of blood each second from parts under the open sky.
/// Pick a seed whose first minutes rain and one whose first minutes are dry:
/// 250 becomes 190 after 60 seconds, 40 is gone, and under a roof nothing
/// changes. One long wait and many short ones give the same state.
#[test]
fn rain_washes_blood_outdoors() {
    let parts = || {
        let mut a = frame(0, 0);
        a["blood"] = json!(250);
        let mut b = frame(1, 0);
        b["blood"] = json!(40);
        vec![a, b]
    };
    let save = load(parts());
    let calendar: Calendar = save.calendar();
    let seed = |rainy: bool| {
        (0..100_000)
            .find(|&seed| {
                (0..3).all(|minute| {
                    let w = data().weather_at(calendar, seed, minute * 60 * u64::from(SECOND));
                    (w.rain && w.precipitation >= 2) == rainy
                })
            })
            .expect("such a seed")
    };
    let wet = seed(true);
    let blood = |w: &World| {
        let parts = &w.vehicle(1).unwrap().parts;
        (parts[0].systems.blood(), parts[1].systems.blood())
    };
    let mut w = game(&save, wet).unwrap();
    w.advance_time(60 * SECOND).unwrap();
    assert_eq!(blood(&w), (190, 0));
    assert_eq!(
        snapshot(&w)["vehicles"]["vehicles"][0]["parts"][1].get("systems"),
        None
    );
    let mut w = resume(&save, wet, &w);
    w.advance_time(90 * SECOND).unwrap();
    let mut once = game(&save, wet).unwrap();
    once.advance_time(150 * SECOND).unwrap();
    let mut steps = game(&save, wet).unwrap();
    for _ in 0..150 {
        steps.advance_time(SECOND).unwrap();
    }
    assert_eq!(blood(&once), (100, 0));
    assert_eq!((blood(&w), blood(&steps)), ((100, 0), (100, 0)));

    let mut dry = game(&save, seed(false)).unwrap();
    dry.advance_time(60 * SECOND).unwrap();
    assert_eq!(blood(&dry), (250, 40));
    let roofed = source("t_floor", vec![vehicle(6, 5, 0, parts())])
        .load()
        .unwrap();
    let mut w = game(&roofed, wet).unwrap();
    w.advance_time(60 * SECOND).unwrap();
    assert_eq!(blood(&w), (250, 40));
}

fn marked() -> Vec<Value> {
    let mut door = part("door_opaque", "frame", 1, 0);
    door["open"] = json!(true);
    let mut beam = frame(0, 0);
    beam["blood"] = json!(9);
    let mut parts = row(
        10,
        2,
        vec![door, switched("dashboard", "vehicle_dashboard", 1, 0, true)],
    );
    parts[0] = beam;
    parts
}

fn forget_part_state(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if let Some(Value::Object(systems)) = fields.get_mut("systems") {
                for name in ["open", "lit", "blood", "label"] {
                    systems.remove(name);
                }
                if systems.is_empty() {
                    fields.remove("systems");
                }
            }
            fields.values_mut().for_each(forget_part_state);
        }
        Value::Array(rows) => rows.iter_mut().for_each(forget_part_state),
        _ => {}
    }
}

/// An import of an earlier release has none of the new fields. It plays as
/// before, saves no `systems`, and its `L` still lights 12 squares ahead with
/// a dashboard. New state under old rules is refused.
#[test]
fn older_imports_keep_their_bytes() {
    let save = load(marked());
    let mut old = serde_json::to_value(&save).unwrap();
    rewind(&mut old, "0.209.0");
    let kept: BnSave = serde_json::from_value(old.clone()).unwrap();
    let error = game(&kept, 1).expect_err("new state under old rules");
    assert!(
        format!("{error:#}").contains("needs the rules of wave"),
        "{error:#}"
    );
    forget_part_state(&mut old);
    let old: BnSave = serde_json::from_value(old).unwrap();
    let mut w = game(&old, 1).unwrap();
    w.advance_time(SECOND).unwrap();
    assert_eq!(w.vehicle(1).unwrap().battery_j, 10_000);
    w.vehicle_action(1, ToggleLights).unwrap();
    assert!(w.vehicle_illuminates(Point { x: 71, y: 65 }));
    let w = resume(&old, 1, &w);
    let fleet = snapshot(&w)["vehicles"]["vehicles"].to_string();
    assert!(!fleet.contains("systems"), "{fleet}");
}

/// Change a valid save so that each new value contradicts its part, its
/// power or its mount. Every such file must be refused.
#[test]
fn a_save_cannot_invent_part_state() {
    let save = load(marked());
    let w = game(&save, 1).unwrap();
    let good = snapshot(&w);
    restore(&save, 1, &good).unwrap();
    let parts = &w.vehicle(1).unwrap().parts;
    assert_eq!(parts[4].part, "dashboard");
    for (at, key, value) in [
        (0, "systems", json!({"lit":"battery"})),
        (4, "systems", json!({"lit":"own"})),
        (4, "hp", json!(0)),
        (0, "systems", json!({"blood":2_147_483_648_u64})),
        (0, "systems", json!({"label":""})),
        (0, "systems", json!({"label":"a\nb"})),
        (0, "systems", json!({"label":"x".repeat(101)})),
    ] {
        let mut bad = good.clone();
        bad["vehicles"]["vehicles"][0]["parts"][at][key] = value.clone();
        assert!(restore(&save, 1, &bad).is_err(), "{at} {key} {value}");
    }
    let mut two = good.clone();
    let parts = &mut two["vehicles"]["vehicles"][0]["parts"];
    parts[1]["systems"] = json!({"label":"a"});
    parts[3]["systems"] = json!({"label":"b","open":true});
    assert!(restore(&save, 1, &two).is_err());
    for (key, value) in [("lights_on", json!(true)), ("battery_j", json!(0))] {
        let mut bad = good.clone();
        bad["vehicles"]["vehicles"][0][key] = value;
        assert!(restore(&save, 1, &bad).is_err(), "{key}");
    }
}

/// BN sets `in_vehicle` for whoever stands on a boardable part, seat or not.
/// Without a seat and without the controls the survivor and a neighbor simply
/// stand on their squares, on a floor or in a doorway, and nobody is aboard.
/// A seat still makes a passenger.
#[test]
fn people_on_a_floor_or_in_a_doorway_stay_there() {
    let cases = [
        ("aisle_vertical", "sheet_metal", false),
        ("door_opaque", "frame", false),
        ("seat", "seat", true),
    ];
    for (id, item, seated) in cases {
        let mount = |id: &str, item: &str, y: i16, who: i32| {
            let mut row = part(id, item, 0, y);
            row["open"] = json!(true);
            row["flags"] = json!(1);
            row["passenger_id"] = json!(who);
            row
        };
        let car = vehicle(
            5,
            5,
            0,
            vec![
                frame(0, 0),
                mount(id, item, 0, 1),
                frame(0, 1),
                mount("aisle_vertical", "sheet_metal", 1, 2),
            ],
        );
        let files = source("t_pavement", vec![car]);
        files.write("test.sav", json!({"turn":43200,"player":{
            "id":1,"name":"Mechanic","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
            "stamina":8000,"active_missions":[7],"in_vehicle":true,"controlling_vehicle":false}}));
        files.write("o.-1.-1",json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{
            "name":"River","id":2,"abs_pos":[-7,-6,0],"my_fac":"no_faction","myclass":"NC_SCAVENGER",
            "in_vehicle":true,"attitude":1,"str_max":9,
            "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],"body":{"torso":{"hp_cur":50,"hp_max":88}}}]}));
        let save = files.load().unwrap();
        let w = resume(&save, 1, &game(&save, 1).unwrap());
        assert_eq!(w.player(), HERE, "{id}");
        assert_eq!(w.npc(1).unwrap().position, Point { x: 65, y: 66 }, "{id}");
        assert_eq!(w.boarded_vehicle().is_some(), seated, "{id}");
        assert_eq!(w.passenger_only(), seated, "{id}");
        let claims = "Unmatched or duplicate BN vehicle seat claims were ignored.";
        assert!(!save.warnings().contains(claims), "{id}");
    }
}

/// What: a headlight that BN mounted to the side shines to that side. Why: the
/// record of the part has its direction, which was not read. How: two imports
/// of a car that faces east, one with the lamp turned to the south.
#[test]
fn an_imported_headlight_keeps_its_direction() {
    let side = Point { x: 66, y: 71 };
    let ahead = Point { x: 71, y: 65 };
    for (direction, lit) in [(0, ahead), (90, side)] {
        let mut lamp = switched("headlight", "car_headlight", 1, 0, true);
        lamp["direction"] = json!(direction);
        let save = load(row(1, 4, vec![lamp]));
        let mut w = save.build_nearby(data()).unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.import_bn_save(&save).unwrap();
        w.enable_senses(save.calendar()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), save.calendar())
            .unwrap();
        w.enable_vehicle_assembly().unwrap();
        save.populate_nearby(&mut w).unwrap();
        for at in [ahead, side] {
            assert_eq!(w.vehicle_illuminates(at), at == lit, "{direction} {at:?}");
        }
        let aim = snapshot(&w)["vehicles"]["vehicles"][0]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|p| p["systems"]["aim"].as_u64());
        assert_eq!(aim, (direction > 0).then_some(direction));
    }
}
