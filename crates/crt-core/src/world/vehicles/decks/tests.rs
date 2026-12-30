//! Decks at rest, with small data. `roads` drives the bus of the game.
use super::{super::VehicleCatalog, *};
use crate::{
    overmap::{LevelCoord, RegionCoord, Vertical},
    Calendar, Catalog, Direction, MapSpec, Survivor, Wave,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

mod roads;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let tile = |id: &str, cost: u32, flags: &[&str]| {
            json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,"flags":flags})
        };
        let item = |id: &str, kg: u32| {
            json!({"type":"GENERIC","id":id,"name":id,"symbol":"*","weight":kg * 1000,"volume":4})
        };
        Catalog::from_json(
            &json!([
                tile("t_floor", 2, &["FLAT", "TRANSPARENT"]),
                tile("t_open_air", 2, &["NO_FLOOR", "TRANSPARENT"]),
                tile("t_rock", 0, &[]),
                tile("t_wall", 0, &["WALL"]),
                item("frame", 10),
                item("light", 1),
                {"type":"base_weather","id":"default","spring_temp":20,"summer_temp":20,"autumn_temp":20,"winter_temp":20,"base_wind":"0 km/h","base_wind_season_variation":100,"temperature_noise_amplitude":0,"temperature_daily_amplitude":0,"weather_types":["clear"]},
                {"type":"weather_type","id":"clear","precip":"none"}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn part(id: &str, location: &str, flags: &[&str]) -> Value {
    json!({"type":"vehicle_part","id":id,"name":id,"item":"light","location":location,
        "symbol":"x","durability":100,"flags":flags})
}

fn cars() -> VehicleCatalog {
    let at = |x: i32, z: i32, parts: &[&str]| json!({"x":x,"y":0,"z":z,"parts":parts});
    let rows = json!([
        {"type":"vehicle_part","id":"frame","name":"frame","item":"frame","location":"structure",
         "symbol":"+","durability":100,"flags":["INITIAL_PART"]},
        part("aisle", "center", &["AISLE", "BOARDABLE"]),
        part("seat", "center", &["SEAT", "BOARDABLE"]),
        part("wheel", "under", &["WHEEL", "STEERABLE"]),
        part("roof", "roof", &["ROOF"]),
        part("stairs", "center", &["AISLE", "BOARDABLE", "VEHICLE_STAIRS_UP"]),
        part("landing", "center", &["AISLE", "BOARDABLE", "VEHICLE_STAIRS_DOWN"]),
        {"type":"vehicle_part","id":"trunk","name":"trunk","item":"light","location":"on_floor",
         "symbol":"x","durability":100,"flags":["CARGO"],"size":"100 L"},
        {"type":"vehicle","id":"flat","name":"Flat","parts":[at(0,0,&["frame","seat","wheel"])]},
        {"type":"vehicle","id":"bus","name":"Bus","parts":[
            at(0,0,&["frame","seat","wheel"]), at(1,0,&["frame","stairs","wheel"]),
            at(0,1,&["frame","aisle","trunk","roof"]), at(1,1,&["frame","landing","roof"])]}
    ]);
    VehicleCatalog::from_json(&rows.to_string()).unwrap()
}

const HOME: Point = Point { x: 5, y: 5 };

fn yard(wave: Wave) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": vec!["............"; 12], "fill_ter": "t_floor"}))
            .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(&cars(), Calendar::default()).unwrap();
    w.enable_vehicle_cables().unwrap();
    w
}

fn parked(wave: Wave) -> (World<'static>, u32) {
    let mut w = yard(wave);
    let id = w.spawn_vehicle("bus", HOME, Direction::East, 0).unwrap();
    (w, id)
}

fn upstairs() -> String {
    LevelCoord {
        region: RegionCoord::new(0, 0),
        z: 1,
    }
    .zone_id()
}

/// What: a vehicle of two decks is one vehicle on two floors. Why: code that
/// asks for a square of a floor must never see the other deck. How: put one
/// down and ask both decks for their floor, pose and parts.
#[test]
fn each_deck_lies_on_its_own_floor() {
    let (w, id) = parked(Wave::CURRENT);
    let decks: Vec<_> = w.decks(id).collect();
    assert_eq!(decks.len(), 2);
    let [base, upper] = [decks[0], decks[1]];
    assert_eq!((base.id, base.level(), base.base()), (id, 0, id));
    assert_eq!((upper.level(), upper.base()), (1, id));
    assert_eq!(
        (base.zone.as_str(), upper.zone.clone()),
        ("valley", upstairs())
    );
    assert_eq!((upper.origin, upper.facing), (base.origin, base.facing));
    assert!(base.parts.iter().all(|p| p.part != "roof"));
    assert!(upper.parts.iter().all(|p| p.part != "wheel"));
    assert_eq!(w.vehicle_at(HOME).unwrap().id, id);
    // Asked from any deck, the answer is the same vehicle.
    assert!(w.decks(upper.id).map(|v| v.id).eq([id, upper.id]));
}

/// What: a flat vehicle has one deck and nothing new in its save. Why: saves
/// of flat vehicles stay readable by the same release. How: look for the
/// field in the written record.
#[test]
fn a_flat_vehicle_writes_nothing_new() {
    let mut w = yard(Wave::CURRENT);
    let id = w.spawn_vehicle("flat", HOME, Direction::East, 0).unwrap();
    assert_eq!(w.decks(id).count(), 1);
    let v = serde_json::to_value(w.vehicle(id).unwrap()).unwrap();
    assert!(v.get("systems").is_none(), "{v}");
}

/// What: a game that began before decks never gets one. How: ask an older
/// wave for the same prototype.
#[test]
fn an_older_game_has_no_vehicle_with_decks() {
    let mut w = yard(Wave::of_release("0.210.0").unwrap());
    assert!(w.spawn_vehicle("bus", HOME, Direction::East, 0).is_err());
    assert!(w.spawn_vehicle("flat", HOME, Direction::East, 0).is_ok());
}

/// What: a save keeps the decks before anybody was upstairs, and refuses
/// decks that disagree. How: load a snapshot, then break one field at a time.
#[test]
fn decks_survive_a_save_and_must_agree() {
    let (w, id) = parked(Wave::CURRENT);
    let snap = w.snapshot().unwrap();
    let mut next = yard(Wave::CURRENT);
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    let shape = |w: &World<'_>| w.decks(id).cloned().collect::<Vec<_>>();
    assert_eq!(shape(&next), shape(&w));

    let whole = serde_json::to_value(&snap).unwrap();
    for (field, wrong) in [
        ("facing", json!(Direction::South)),
        ("zone", json!("level/0/0/2")),
        ("engine_on", json!(true)),
        ("systems", json!({"deck":{"base":2,"level":1}})),
        ("systems", json!({"deck":{"base":1,"level":2}})),
        ("systems", json!({})),
    ] {
        let mut forged = whole.clone();
        let list = forged["vehicles"]["vehicles"].as_array_mut().unwrap();
        list[1][field] = wrong.clone();
        let Ok(forged) = serde_json::from_value(forged) else {
            panic!("unreadable {field}")
        };
        let mut next = yard(Wave::CURRENT);
        assert!(
            next.restore_snapshot(&forged, |_| unreachable!()).is_err(),
            "{field} {wrong}"
        );
    }
}

fn reload(w: &World<'static>) -> World<'static> {
    let snap = w.snapshot().unwrap();
    let mut next = yard(Wave::CURRENT);
    next.restore_snapshot(&snap, |_| unreachable!()).unwrap();
    assert_eq!(
        serde_json::to_value(next.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snap).unwrap()
    );
    next
}

const STAIRS: Point = Point { x: 6, y: 5 };

fn walk_to_stairs(w: &mut World<'static>) {
    w.player = STAIRS;
    w.refresh_vehicle_sight();
}

/// What: the survivor goes up and down in a standing bus, and a save on each
/// deck opens. Why: the upper floor does not exist before. How: climb both
/// ways, and look at floor, square, cost and the reloaded game.
#[test]
fn the_survivor_climbs_both_ways() {
    let (mut w, id) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    assert_eq!(w.vehicle_stairs(Vertical::Down), None);
    assert!(matches!(w.vehicle_stairs(Vertical::Up), Some(Ok(_))));
    let before = w.elapsed_moves();
    w.climb_vehicle(Vertical::Up, None, None).unwrap();
    assert_eq!((w.active_zone(), w.player), (upstairs().as_str(), STAIRS));
    assert_eq!(w.elapsed_moves() - before, 100);
    assert!(w.boarded_vehicle().is_none());
    assert!(w.foothold(HOME).is_some());
    // Beside the deck there is only air.
    assert!(w
        .map()
        .at(Point { x: 5, y: 7 })
        .unwrap()
        .terrain
        .flags
        .contains("NO_FLOOR"));
    let mut w = reload(&w);
    w.climb_vehicle(Vertical::Down, None, None).unwrap();
    assert_eq!((w.active_zone(), w.player), ("valley", STAIRS));
    assert_eq!(w.vehicle_at(STAIRS).unwrap().id, id);
    reload(&w);
}

/// What: stairs without a working counterpart lead nowhere and say why. Why:
/// BN does nothing then, and the survivor needs a reason. How: break the
/// stairs, the frame above and put a roof on the lower end.
#[test]
fn broken_or_covered_stairs_name_the_reason() {
    let (mut w, id) = parked(Wave::CURRENT);
    walk_to_stairs(&mut w);
    let upper = w.decks(id).nth(1).unwrap().id;
    let broken = |w: &World<'_>, deck: u32, part: &str| {
        let mut w = w.clone();
        let parts = &mut w.vehicle_mut(deck).parts;
        let hit = parts
            .iter_mut()
            .find(|p| p.part == part && p.offset == [1, 0]);
        hit.unwrap().hp = 0;
        w.refresh_vehicle_sight();
        w.vehicle_stairs(Vertical::Up)
    };
    for (deck, part) in [
        (id, "stairs"),
        (id, "frame"),
        (upper, "landing"),
        (upper, "frame"),
    ] {
        assert_eq!(
            broken(&w, deck, part),
            Some(Err(StairBlock::Broken)),
            "{part}"
        );
    }
    let mut lone = w.clone();
    lone.vehicle_mut(upper)
        .parts
        .retain(|p| p.part != "landing");
    assert_eq!(
        lone.vehicle_stairs(Vertical::Up),
        Some(Err(StairBlock::Unpaired))
    );
    w.player = HOME;
    assert_eq!(w.vehicle_stairs(Vertical::Up), None);
}
