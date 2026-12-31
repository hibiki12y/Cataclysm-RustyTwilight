//! BN 10803 saves the deck of each part as `mount_dz`. The parts of all decks
//! are in one vehicle on the floor of its pivot.
use super::*;
use crt_core::{overmap::Vertical, vehicles::VehicleAction, Direction, MapLibrary};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

/// A short double-decker bus, two squares wide. Its stairs are at (2, 1).
fn bus() -> Value {
    let (data, _) = checkout();
    let known = data.vehicle_catalog().unwrap().parts();
    let part = |id: &str, [x, y, z]: [i16; 3]| {
        json!({"id": id, "base": {"typeid": known[id].item},
            "mount_dx": x, "mount_dy": y, "mount_dz": z})
    };
    let mut parts = Vec::new();
    for x in 0..4 {
        for y in 0..2 {
            parts.push(part("frame_horizontal_2", [x, y, 0]));
            parts.push(part("frame_horizontal_2", [x, y, 1]));
            let [low, high] = match (x, y) {
                (2, 1) => ["vehicle_stairs", "vehicle_stair_landing"],
                (0, _) => ["seat", "trunk_floor"],
                _ => ["aisle_horizontal", "aisle_horizontal"],
            };
            parts.push(part(low, [x, y, 0]));
            parts.push(part(high, [x, y, 1]));
        }
    }
    parts[3]["items"] = json!([{"typeid": "rock", "charges": 1}]);
    json!({"type": "bus_double_decker", "name": "Twins", "posx": 4, "posy": 5, "faceDir": 0,
        "pivot": [0, 0, 0], "parts": parts,
        "labels": [{"x": 0, "y": 1, "z": 0, "text": "below"}, {"x": 0, "y": 1, "z": 1, "text": "above"}]})
}

/// The bus on a street. The survivor and a follower stand at these squares.
fn street(survivor: [i32; 3], friend: [i32; 3]) -> Files {
    let files = Files::new();
    files.write(
        "test.sav",
        json!({"turn":43200,"player":{"id":1,"name":"Explorer","abs_pos":survivor,
        "in_vehicle":survivor[2]==1,"str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[]}),
    );
    files.write("master.gsav", json!({"active_missions":[]}));
    let layers: Vec<_> = (-10..=10)
        .map(|z: i32| match z.signum() {
            -1 => json!([["empty_rock", 32400]]),
            0 => json!([["field", 32400]]),
            _ => json!([["open_air", 32400]]),
        })
        .collect();
    files.write("o.-1.-1", json!({"layers":layers,"npcs":[{
        "name":"River","id":2,"abs_pos":friend,"my_fac":"no_faction","myclass":"NC_SCAVENGER",
        "in_vehicle":friend[0] < -4,"attitude":3,"str_max":9,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],"body":{"torso":{"hp_cur":50,"hp_max":88}}}]}));
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[bus()]}]));
    files
}

fn import(files: &Files) -> BnSave {
    let (data, _) = checkout();
    let save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    // The checkpoint of a game holds the import.
    serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap()
}

fn drawn(save: &BnSave) -> World<'static> {
    let (data, maps) = checkout();
    let mut w = save.build_nearby_with_seed(data, 7).unwrap();
    w.import_bn_save(save).unwrap();
    w.enable_monster_tactics().unwrap();
    w.enable_advanced_tactics().unwrap();
    w.enable_lifecycle(7).unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    if save.has_vehicle_cables() {
        w.enable_vehicle_cables().unwrap();
    }
    save.populate_nearby_drawing(&mut w, maps, 7).unwrap();
    w
}

/// What: both decks of a saved bus arrive with their own parts, cargo and
/// labels, and the survivor climbs its stairs. Why: before `mount_dz` was read
/// the parts of both decks would have lain on one floor. How: import the bus
/// with the survivor in its aisle, go upstairs, save and load there.
#[test]
fn a_double_decker_bus_arrives_with_both_decks() {
    let files = street([-6, -6, 0], [-1, -1, 0]);
    let save = import(&files);
    drop(files);
    let mut w = drawn(&save);
    assert_eq!(save.world_position(w.player()), Some([-6, -6, 0]));
    let decks: Vec<_> = w.decks(1).cloned().collect();
    assert_eq!(decks.len(), 2);
    let [low, high] = [&decks[0], &decks[1]];
    assert_eq!((low.level(), high.level()), (0, 1));
    assert_eq!((low.parts.len(), high.parts.len()), (16, 16));
    assert_eq!((low.origin, low.facing), (high.origin, high.facing));
    assert!(low.cargo.is_empty());
    let cargo = w.cargo_item(high.cargo[0]).unwrap();
    assert_eq!(w.item_id(cargo.kind), "rock");
    let label = |v: &crt_core::vehicles::Vehicle| {
        let mut texts = v
            .parts
            .iter()
            .filter_map(|p| p.systems.label().map(str::to_owned));
        (texts.next(), texts.next())
    };
    assert_eq!(label(low), (Some("below".into()), None));
    assert_eq!(label(high), (Some("above".into()), None));

    let (_, maps) = checkout();
    w.climb_vehicle(Vertical::Up, Some(maps), None).unwrap();
    assert_eq!(w.elevation(), 1);
    assert_eq!(w.vehicle_at(w.player()).unwrap().id, high.id);
    let snapshot = w.snapshot().unwrap();
    let mut other = drawn(&save);
    other.redraw_native_areas(&snapshot, maps).unwrap();
    other
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    other
        .climb_vehicle(Vertical::Down, Some(maps), None)
        .unwrap();
    assert_eq!(other.elevation(), 0);
}

/// A game that is made as the client makes it: the world, then the way up.
fn started(files: &Files) -> (World<'static>, BnSave) {
    let (data, maps) = checkout();
    let mut save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    let mut w = drawn(&save);
    save.send_upstairs(&mut w, Some(maps));
    (w, save)
}

impl Files {
    fn body(&self) -> Value {
        let text = fs::read_to_string(self.0.join("test.sav")).unwrap();
        serde_json::from_str(text.split_once('\n').unwrap().1).unwrap()
    }
}

fn told(save: &BnSave) -> bool {
    save.warnings().iter().any(|w| w.contains("upper"))
}

/// The checkpoint of the start holds the import, and the snapshot the rest.
fn reload(save: &BnSave, w: &World<'_>) -> World<'static> {
    let (_, maps) = checkout();
    let save: BnSave = serde_json::from_slice(&serde_json::to_vec(save).unwrap()).unwrap();
    let snapshot = w.snapshot().unwrap();
    let mut other = drawn(&save);
    other.redraw_native_areas(&snapshot, maps).unwrap();
    other
        .restore_snapshot(&snapshot, |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_value(other.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    other
}

/// What: the survivor, a follower and a zombie start on the very squares of
/// the upper deck where BN saved them, without a warning, and a checkpoint of
/// that start opens. Why: BN does not save open air, so the import once left
/// all of them downstairs. How: save all three upstairs, start and reload.
#[test]
fn people_on_the_upper_deck_start_there() {
    let files = street([-6, -6, 1], [-7, -6, 1]);
    let mut body = files.body();
    body["active_monsters"] = json!([{"typeid":"mon_zombie","pos_abs":[-5,-6,1],"hp":80}]);
    files.write("test.sav", body);
    let (w, save) = started(&files);
    assert!(!told(&save), "{:?}", save.warnings());
    for w in [&w, &reload(&save, &w)] {
        assert_eq!(w.elevation(), 1);
        assert_eq!(
            save.world_position(w.player()).map(|p| [p[0], p[1]]),
            Some([-6, -6])
        );
        let friend = w.npc(1).unwrap();
        assert_eq!(friend.zone, w.active_zone());
        assert_eq!(friend.position.x + 1, w.player().x);
        assert_eq!(friend.duty, crt_core::community::Duty::Follow);
        assert_eq!(w.monsters().len(), 1);
        assert_eq!(w.monsters()[0].position.x, w.player().x + 1);
        assert_eq!(w.vehicle_at(w.player()).unwrap().level(), 1);
    }
}

/// What: a zombie on the upper deck starts there while the survivor starts in
/// the aisle below it. Why: nobody has visited that floor, so it has no list of
/// creatures yet. How: save only the zombie upstairs, start, reload and climb.
#[test]
fn a_creature_upstairs_waits_for_the_survivor() {
    let (_, maps) = checkout();
    let files = street([-6, -6, 0], [-1, -1, 0]);
    let mut body = files.body();
    body["active_monsters"] = json!([{"typeid":"mon_zombie","pos_abs":[-5,-7,1],"hp":80}]);
    files.write("test.sav", body);
    let (w, save) = started(&files);
    assert!(!told(&save), "{:?}", save.warnings());
    assert_eq!((w.elevation(), w.monsters().len()), (0, 0));
    let mut w = reload(&save, &w);
    w.climb_vehicle(Vertical::Up, Some(maps), None).unwrap();
    assert_eq!(w.monsters().len(), 1);
}

/// What: who stood below the survivor keeps the square, although it was lent
/// to the survivor on the way. Why: the lowest deck is only a stop. How: save
/// the follower right below the survivor.
#[test]
fn who_is_below_the_survivor_stays_there() {
    let (w, save) = started(&street([-6, -6, 1], [-6, -6, 0]));
    assert!(!told(&save), "{:?}", save.warnings());
    let friend = w.npc(1).unwrap();
    assert_eq!(w.elevation(), 1);
    assert_ne!(friend.zone, w.active_zone());
    assert_eq!(friend.position, w.player());
    reload(&save, &w);
}

/// What: a driver at the controls of the upper deck goes on driving there at
/// the saved speed, and the follower keeps the seat downstairs. Why: the
/// vehicle rests while its driver waits below, and must not stay so. How: add
/// wheels below and an engine, a battery and controls above, let the bus roll
/// at 358 cm/s, start, reload and drive one turn.
#[test]
fn a_driver_upstairs_goes_on_driving() {
    let files = street([-7, -7, 1], [-8, -7, 0]);
    let mut body = files.body();
    body["player"]["controlling_vehicle"] = json!(true);
    files.write("test.sav", body);
    let mut car = bus();
    let parts = car["parts"].as_array_mut().unwrap();
    let part = |id: &str, item: &str, [x, y, z]: [i16; 3]| {
        json!({"id": id, "base": {"typeid": item},
            "mount_dx": x, "mount_dy": y, "mount_dz": z})
    };
    for at in [[0, 0, 0], [0, 1, 0], [3, 0, 0], [3, 1, 0]] {
        parts.push(part("wheel_mount_medium", "wheel_mount_medium", at));
        parts.push(part("wheel", "wheel", at));
    }
    let same = |p: &&mut Value, at: [i16; 3], id: &str| {
        p["id"] == id && json!([p["mount_dx"], p["mount_dy"], p["mount_dz"]]) == json!(at)
    };
    let below = parts
        .iter_mut()
        .find(|p| same(p, [0, 0, 0], "seat"))
        .unwrap();
    below["passenger_id"] = json!(2);
    below["flags"] = json!(1);
    parts.retain_mut(|p| !same(&p, [1, 0, 1], "aisle_horizontal"));
    let mut seat = part("seat", "seat", [1, 0, 1]);
    seat["passenger_id"] = json!(1);
    seat["flags"] = json!(1);
    parts.push(seat);
    parts.push(part("controls", "vehicle_controls", [1, 0, 1]));
    parts.push(part("engine_electric", "motor", [3, 0, 1]));
    let mut cell = part("storage_battery", "storage_battery", [3, 1, 1]);
    cell["base"]["charges"] = json!(1000);
    parts.push(cell);
    car["engine_on"] = json!(true);
    car["velocity"] = json!(358);
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[car]}]));
    let (w, save) = started(&files);
    let bad = |t: &&String| t.contains("ontrols") || t.contains("engine") || t.contains("upper");
    assert_eq!(save.warnings().iter().find(bad), None);
    let mut w = reload(&save, &w);
    assert_eq!(w.elevation(), 1);
    assert!(!w.passenger_only());
    assert_eq!(w.boarded_vehicle().unwrap().level(), 1);
    let low = w.vehicle(1).unwrap();
    assert_eq!((low.engine_on, low.speed), (true, 2));
    assert!(w.is_vehicle_passenger(1));
    let x = w.player().x;
    w.drive_native_vehicle(VehicleAction::Drive {
        steer: 0,
        throttle: 0,
    })
    .unwrap();
    assert_eq!((w.elevation(), w.player().x), (1, x + 2));
    assert_eq!(w.npc(1).unwrap().position.x, x + 1);
}

/// What: without the maps that draw the floor above, everybody starts on the
/// lowest deck and a warning tells so. Why: nobody may be moved in silence.
/// How: ask for the way up without maps.
#[test]
fn a_floor_that_cannot_be_made_is_told() {
    let (data, _) = checkout();
    let files = street([-6, -6, 1], [-7, -6, 1]);
    let mut save = BnSave::load_world(&files.0.join("test.sav"), data).unwrap();
    let mut w = drawn(&save);
    save.send_upstairs(&mut w, None);
    assert!(told(&save));
    assert_eq!(w.elevation(), 0);
    let friend = w.npc(1).unwrap();
    assert_ne!(friend.position, w.player());
    for at in [w.player(), friend.position] {
        assert_eq!(w.vehicle_at(at).map(|v| v.id), Some(1));
    }
    reload(&save, &w);
}

/// What: a parked bus moves whole when a wall on the floor above cuts its
/// upper deck. Why: only the lowest deck was compared with the ground before.
/// How: save a wall over the first square of the bus, and open air as control.
#[test]
fn a_wall_upstairs_moves_the_whole_bus() {
    let place = |tile: &str| {
        let files = street([-1, -1, 0], [-1, -2, 0]);
        let dir = files.0.join("maps/-1.-1.1");
        fs::create_dir_all(&dir).unwrap();
        let upper = json!([{"version":30,"coordinates":[-1,-1,1],
            "terrain":[["t_open_air",64],tile,["t_open_air",79]]}]);
        fs::write(dir.join("-1.-1.1.map"), upper.to_string()).unwrap();
        let save = import(&files);
        assert_eq!(save.floor_heights(), [0, 1]);
        let w = drawn(&save);
        let origins: Vec<_> = w.decks(1).map(|v| v.origin).collect();
        assert_eq!(origins[0], origins[1]);
        origins[0]
    };
    let open = place("t_open_air");
    assert_eq!(open, Point { x: 64, y: 65 });
    assert_ne!(place("t_brick_wall"), open);
}

/// What: a bus turned by its saved heading keeps its decks over each other.
/// Why: BN turns every part around one pivot. How: save the bus with a heading
/// to the south, and compare the headings of both decks.
#[test]
fn both_decks_turn_together() {
    let files = street([-1, -1, 0], [-1, -2, 0]);
    let mut car = bus();
    car["faceDir"] = json!(90);
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[car]}]));
    let w = drawn(&import(&files));
    assert!(w.decks(1).all(|v| v.facing == Direction::South));
    assert_eq!(w.decks(1).count(), 2);
}

/// What: a BN vehicle whose `mount_dz` values leave an empty floor gap between
/// decks is rejected on import. Why: BN decks must be contiguous z-levels. How:
/// shift all upper-deck parts from `mount_dz = 1` to `mount_dz = 2` and assert
/// `BnSave::load_world` refuses it.
#[test]
fn a_bn_vehicle_with_gapped_decks_is_refused() {
    let files = street([-1, -1, 0], [-1, -2, 0]);
    let mut car = bus();
    for part in car["parts"].as_array_mut().unwrap() {
        if part["mount_dz"] == 1 {
            part["mount_dz"] = json!(2);
        }
    }
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[car]}]));
    let (data, _) = checkout();
    let err = BnSave::load_world(&files.0.join("test.sav"), data)
        .unwrap_err()
        .to_string();
    assert!(err.contains("deck"), "{err}");
}

/// What: a BN vehicle whose upper deck does not touch the lowest deck at any
/// shared `(x, y)` mount is rejected on import. Why: decks must remain
/// connected in 3D so no floating deck can be imported. How: shift the upper
/// deck's `mount_dx` away from the lower deck and assert `BnSave::load_world`
/// refuses it with `"disconnected vehicle decks"`.
#[test]
fn a_bn_vehicle_with_disconnected_decks_is_refused() {
    let files = street([-1, -1, 0], [-1, -2, 0]);
    let mut car = bus();
    for part in car["parts"].as_array_mut().unwrap() {
        if part["mount_dz"] == 1 {
            let x = part["mount_dx"].as_i64().unwrap();
            part["mount_dx"] = json!(x + 6);
        }
    }
    files.map(&json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]],"vehicles":[car]}]));
    let (data, _) = checkout();
    let err = format!(
        "{:#}",
        BnSave::load_world(&files.0.join("test.sav"), data).unwrap_err()
    );
    assert!(err.contains("disconnected vehicle decks"), "{err}");
}
