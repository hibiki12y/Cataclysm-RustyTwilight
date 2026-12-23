//! Vehicles that mapgen asks for by a symbol of its `vehicles` layer or by `place_vehicles` of a
//! nested map, and the collisions of all vehicles of a new map, as BN's `add_vehicle` settles
//! them.
use crt_core::{
    annotations::{Note, VehicleSource},
    vehicles::{Vehicle, VehicleCatalog},
    Calendar, Catalog, Direction, MapLibrary, Point, Wave, World,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

const fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

struct Data {
    data: Catalog,
    maps: MapLibrary,
}

impl Data {
    fn vehicles(&self) -> &VehicleCatalog {
        self.data.vehicle_catalog().unwrap()
    }
}

/// Terrain, parts and models of the tests, and the maps given.
fn load(extra: Value) -> Data {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let item = |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg"});
    let part = |id: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"scrap","location":location,
            "durability":40,"flags":flags})
    };
    let frames = |id: &str, xs: &[i32]| {
        let parts: Vec<_> = xs.iter().map(|x| json!({"x":x,"y":0,"part":"frame"})).collect();
        json!({"type":"vehicle","id":id,"name":id,"parts":parts})
    };
    let terrain = |id: &str, cost: u16| {
        json!({"type":"terrain","id":id,"name":id,"symbol":".","move_cost":cost,
            "max_volume":"1000 L"})
    };
    let mut content = vec![
        terrain("floor", 2),
        terrain("t_dirt", 2),
        terrain("stone", 0),
        json!({"type":"terrain","id":"wall","name":"wall","symbol":"#","move_cost":0,
            "flags":["NOITEM"],"max_volume":"1000 L",
            "bash":{"str_min":1,"str_max":2,"ter_set":"t_null",
                "items":[{"item":"splinter","count":[2,3]}]}}),
        item("scrap"),
        item("splinter"),
        part("frame", "structure", &[]),
        part("wheel", "under", &["WHEEL", "STABLE"]),
        frames("bar", &[0, 1, 2]),
        frames("one", &[0]),
        json!({"type":"vehicle","id":"shopping_cart","name":"cart","parts":[
            {"x":0,"y":0,"part":"frame"},{"x":0,"y":0,"part":"wheel"}]}),
    ];
    content.extend(extra.as_array().unwrap().clone());
    let root = std::env::temp_dir().join(format!(
        "crt-vehicle-symbols-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("source.json"), Value::Array(content).to_string()).unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    data.vehicle_catalog().unwrap();
    std::fs::remove_dir_all(root).unwrap();
    Data { data, maps }
}

/// A map `id` of 24x24 floor with these rows changed and these further members.
fn map(id: &str, marks: &[(u16, u16, char)], extra: Value) -> Value {
    let mut rows = vec![vec!['.'; 24]; 24];
    for &(x, y, c) in marks {
        rows[usize::from(y)][usize::from(x)] = c;
    }
    let rows: Vec<String> = rows.into_iter().map(|r| r.into_iter().collect()).collect();
    let mut object = json!({"fill_ter":"floor","rows":rows,
        "terrain":{"#":"wall","S":"stone"}});
    object
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({"type":"mapgen","method":"json","om_terrain":id,"object":object})
}

fn whole(model: &str, rotation: i32) -> Value {
    json!({"vehicle":model,"chance":100,"status":0,"rotation":rotation})
}

fn request(model: &str, x: u16, y: u16, rotation: i32) -> Value {
    json!({"vehicle":model,"x":x,"y":y,"chance":100,"status":0,"rotation":rotation})
}

fn world<'a>(d: &'a Data, id: &str, wave: Option<Wave>, seed: u64) -> World<'a> {
    let mut w = World::from_sector(d.maps.build_start(&d.data, id, seed).unwrap(), seed).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_vehicles(d.vehicles(), Calendar::default())
        .unwrap();
    w
}

fn populated<'a>(d: &'a Data, id: &str, seed: u64) -> World<'a> {
    let mut w = world(d, id, Some(Wave::CURRENT), seed);
    w.populate_vehicle_sections(None, seed).unwrap();
    w
}

fn all<'a>(w: &'a World<'_>) -> Vec<&'a Vehicle> {
    w.vehicles().collect()
}

fn squares(v: &Vehicle) -> Vec<Point> {
    let mut list: Vec<Point> = v.parts.iter().map(|p| v.position(p.offset).unwrap()).collect();
    list.sort_by_key(|p| (p.y, p.x));
    list.dedup();
    list
}

fn terrain<'a>(w: &'a World<'_>, at: Point) -> &'a str {
    &w.map().at(at).unwrap().terrain.id
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn symbols(marks: &[(u16, u16, char)], vehicles: Value) -> Data {
    load(json!([map("m", marks, json!({"vehicles":vehicles}))]))
}

/// A symbol places its vehicle on its square with the heading of the record, also from a
/// palette. Each entry of a list is used, `repeat` is ignored and chance 0 places nothing.
#[test]
fn a_symbol_places_its_vehicles() {
    let d = load(json!([
        {"type":"palette","id":"cars","vehicles":{"P":whole("bar", 90)}},
        map("m", &[(5, 6, 'V'), (12, 2, 'P'), (2, 20, 'R'), (20, 20, 'N'), (9, 15, 'L')], json!({
            "palettes":["cars"],
            "vehicles":{
                "V":whole("bar", 90),
                "R":{"vehicle":"one","chance":100,"status":0,"repeat":3},
                "N":{"vehicle":"one","chance":0},
                "L":[whole("one", 0), whole("one", 180)]
            }
        }))
    ]));
    let w = populated(&d, "m", 42);
    for origin in [p(5, 6), p(12, 2)] {
        let v = w.vehicle_at(origin).unwrap();
        assert_eq!((v.origin, v.facing), (origin, Direction::South));
        assert_eq!(squares(v), [0, 1, 2].map(|i| p(origin.x, origin.y + i)));
        assert!(v.parts.iter().all(|part| part.hp == 40));
    }
    assert_eq!(w.vehicle_at(p(2, 20)).unwrap().parts.len(), 1);
    assert!(w.vehicle_at(p(20, 20)).is_none());
    // Two entries meet on one square and become one wreck.
    let wreck = w.vehicle_at(p(9, 15)).unwrap();
    assert!(wreck.is_wreck());
    assert_eq!(wreck.facing, Direction::West);
    assert_eq!(all(&w).len(), 4);
    let ids: Vec<u32> = all(&w).iter().map(|v| v.id).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
}

/// BN's default chance of a mapgen vehicle is 1 percent. 2000 squares give 20 vehicles on
/// average.
#[test]
fn a_missing_chance_is_one_percent() {
    let marks: Vec<_> = (0..500).map(|i| (i % 24, i / 24, 'V')).collect();
    let d = symbols(&marks, json!({"V":{"vehicle":"one","status":0}}));
    let found: usize = (0..4).map(|seed| all(&populated(&d, "m", seed)).len()).sum();
    assert!((5..=45).contains(&found), "{found}");
}

/// The vehicles of a nested map move with its turn but keep their heading, and an entry below
/// its chunk appears as long as it stays in the tile, also through a chunk in a chunk.
#[test]
fn a_nested_map_places_its_vehicles_as_bn_does() {
    let chunk = |id: &str, size: [u16; 2], object: Value| {
        let mut object = object;
        object["mapgensize"] = json!(size);
        json!({"type":"mapgen","method":"json","nested_mapgen_id":id,"object":object})
    };
    let call = |id: &str, x: u16, y: u16, turns: u16| {
        json!({"place_nested":[{"chunks":[id],"x":x,"y":y,"rotation":turns}]})
    };
    let mut content = vec![
        chunk("room", [5, 3], json!({"place_vehicles":[request("bar", 1, 0, 90)]})),
        chunk("yard", [3, 3], json!({"place_vehicles":[request("one", 0, 3, 0)]})),
        chunk("outer", [3, 3], call("yard", 0, 0, 0)),
        chunk("never", [3, 3], json!({"place_vehicles":[request("one", 0, 24, 0)]})),
        map("low", &[], call("yard", 20, 20, 0)),
        map("edge", &[], call("yard", 20, 21, 0)),
        map("deep", &[], call("outer", 20, 20, 0)),
        map("none", &[], call("never", 1, 1, 0)),
    ];
    for turns in 0..4 {
        content.push(map(&format!("turn{turns}"), &[], call("room", 3, 3, turns)));
    }
    let mut turned = call("room", 3, 3, 0);
    turned["rotation"] = json!(1);
    content.push(map("whole", &[], turned));
    let d = load(Value::Array(content));
    // A turn of the whole section turns the heading too.
    let w = populated(&d, "whole", 42);
    let [v] = all(&w)[..] else { panic!("one vehicle") };
    assert_eq!((v.origin, v.facing), (p(20, 4), Direction::West));
    for (turns, origin) in [p(4, 3), p(5, 4), p(6, 5), p(3, 6)].into_iter().enumerate() {
        let w = populated(&d, &format!("turn{turns}"), 42);
        let [v] = all(&w)[..] else { panic!("one vehicle") };
        assert_eq!((v.origin, v.facing), (origin, Direction::South), "{turns}");
    }
    for id in ["low", "deep"] {
        let w = populated(&d, id, 42);
        let [v] = all(&w)[..] else { panic!("{id}") };
        assert_eq!(v.origin, p(20, 23), "{id}");
    }
    assert_eq!(all(&populated(&d, "edge", 42)).len(), 0);
    assert_eq!(all(&populated(&d, "none", 42)).len(), 0);
}

/// A wall under a vehicle breaks: it becomes dirt, its debris lands around it, the vehicle is
/// smashed once and stays one vehicle. Without a `bash` rule nothing is placed.
#[test]
fn a_wall_under_a_vehicle_breaks() {
    let d = load(json!([
        map("m", &[(6, 5, '#')], json!({"place_vehicles":[request("bar", 5, 5, 0)]})),
        map("s", &[(6, 5, 'S')], json!({"place_vehicles":[request("bar", 5, 5, 0)]})),
    ]));
    for seed in 0..8 {
        let w = populated(&d, "m", seed);
        let [v] = all(&w)[..] else { panic!("one vehicle {:?}", (w.player(), all(&w).len())) };
        assert!(!v.is_wreck());
        assert_eq!(terrain(&w, p(6, 5)), "t_dirt");
        // A loss of 0.1 to 1.2 times 40. One part in a thousand is spared.
        assert!(v.parts.iter().all(|part| part.hp <= 36 || part.hp == 40));
        let debris: Vec<Point> = w
            .instances()
            .filter_map(|item| item.position)
            .collect();
        assert!(!debris.is_empty());
        assert!(debris
            .iter()
            .all(|at| *at != p(6, 5) && at.x.abs_diff(6) <= 2 && at.y.abs_diff(5) <= 2));
    }
    let w = populated(&d, "s", 1);
    assert!(all(&w).is_empty());
    assert_eq!(terrain(&w, p(6, 5)), "stone");
}

/// Two vehicles that cross become one "Wreckage" with the pose of the later one and the parts
/// of both, and the frame of the doubled square is gone.
#[test]
fn crossing_vehicles_become_one_wreck() {
    let d = load(json!([map(
        "m",
        &[],
        json!({"place_vehicles":[request("bar", 5, 5, 0), request("bar", 6, 4, 90)]})
    )]));
    let w = populated(&d, "m", 3);
    let [v] = all(&w)[..] else { panic!("one vehicle {:?}", (w.player(), all(&w).len())) };
    assert!(v.is_wreck());
    assert_eq!((v.id, v.prototype.as_str()), (1, "bar"));
    assert_eq!((v.origin, v.facing), (p(6, 4), Direction::South));
    assert_eq!(v.parts.len(), 5);
    assert_eq!(squares(v), [p(6, 4), p(5, 5), p(6, 5), p(7, 5), p(6, 6)]);
    let crossing: Vec<u16> = v
        .parts
        .iter()
        .filter(|part| v.position(part.offset) == Some(p(6, 5)))
        .map(|part| part.hp)
        .collect();
    assert_eq!(crossing, [0]);
}

/// A third vehicle joins two that do not touch. A wreck that cannot be placed takes the
/// absorbed vehicle with it, as in BN, but a wall before the join keeps the old one.
#[test]
fn a_wreck_takes_all_it_meets_or_loses_them() {
    let d = load(json!([
        map("three", &[], json!({"place_vehicles":[
            request("bar", 5, 3, 90), request("bar", 7, 3, 90), request("bar", 5, 4, 0)]})),
        map("lost", &[(7, 5, 'S')], json!({"place_vehicles":[
            request("bar", 5, 4, 90), request("bar", 5, 5, 0)]})),
        map("kept", &[(5, 5, 'S')], json!({"place_vehicles":[
            request("bar", 7, 4, 90), request("bar", 5, 5, 0)]})),
    ]));
    let w = populated(&d, "three", 5);
    let [v] = all(&w)[..] else { panic!("one wreck") };
    assert_eq!((v.id, v.parts.len()), (1, 7));
    assert!(all(&populated(&d, "lost", 5)).is_empty());
    let w = populated(&d, "kept", 5);
    let [v] = all(&w)[..] else { panic!("the first") };
    assert_eq!((v.origin, v.is_wreck()), (p(7, 4), false));
    assert!(v.parts.iter().all(|part| part.hp == 40));
}

/// A shopping cart is never put on anything. A car over a cart removes it and is not harmed.
#[test]
fn a_cart_gives_way() {
    let cart = |x, y| request("shopping_cart", x, y, 0);
    let d = load(json!([
        map("first", &[], json!({"place_vehicles":[cart(6, 5), request("bar", 5, 5, 0)]})),
        map("later", &[], json!({"place_vehicles":[request("bar", 5, 5, 0), cart(6, 5)]})),
        map("wall", &[(3, 3, '#')], json!({"place_vehicles":[cart(3, 3)]})),
        map("held", &[(7, 5, 'S')], json!({"place_vehicles":[cart(5, 5), request("bar", 5, 5, 0)]})),
    ]));
    for id in ["first", "later"] {
        let w = populated(&d, id, 1);
        let [v] = all(&w)[..] else { panic!("{id}") };
        assert_eq!((v.prototype.as_str(), v.is_wreck()), ("bar", false), "{id}");
        assert!(v.parts.iter().all(|part| part.hp == 40));
    }
    let w = populated(&d, "wall", 1);
    assert!(all(&w).is_empty());
    assert_eq!(terrain(&w, p(3, 3)), "wall");
    let w = populated(&d, "held", 1);
    assert_eq!(all(&w)[0].prototype, "shopping_cart");
}

/// The order of a tile is symbols, `place_vehicles`, then nested maps, and the later vehicle
/// gives the wreck its pose.
#[test]
fn a_tile_places_symbols_then_coordinates_then_nested_maps() {
    let d = load(json!([
        {"type":"mapgen","method":"json","nested_mapgen_id":"room",
            "object":{"mapgensize":[3,3],"place_vehicles":[request("bar", 0, 0, 90)]}},
        map("two", &[(5, 5, 'V')], json!({"vehicles":{"V":whole("bar", 0)},
            "place_vehicles":[request("bar", 6, 4, 90)]})),
        map("three", &[(5, 5, 'V')], json!({"vehicles":{"V":whole("bar", 0)},
            "place_vehicles":[request("bar", 6, 4, 90)],
            "place_nested":[{"chunks":["room"],"x":7,"y":4}]})),
    ]));
    let w = populated(&d, "two", 1);
    assert_eq!(all(&w)[0].origin, p(6, 4));
    let w = populated(&d, "three", 1);
    let [v] = all(&w)[..] else { panic!("one wreck") };
    assert_eq!((v.origin, v.facing), (p(7, 4), Direction::South));
}

/// A creature or a vehicle that only CRT refuses leaves the walls of the same request whole.
#[test]
fn a_refusal_for_a_creature_breaks_nothing() {
    let d = load(json!([map(
        "m",
        &[(7, 5, '#')],
        json!({"place_vehicles":[request("bar", 5, 5, 0)]})
    )]));
    let mut w = world(&d, "m", Some(Wave::CURRENT), 1);
    let here = w.player();
    assert!(here.x < 24 && here.y < 24);
    // Put a parked vehicle of the player in the way.
    w.spawn_vehicle("one", p(5, 5), Direction::East, 0).unwrap();
    w.populate_vehicle_sections(None, 1).unwrap();
    assert_eq!(all(&w).len(), 1);
    assert_eq!(terrain(&w, p(7, 5)), "wall");
}

fn mixed() -> Data {
    load(json!([
        {"type":"mapgen","method":"json","nested_mapgen_id":"room",
            "object":{"mapgensize":[3,3],"place_vehicles":[request("bar", 0, 0, 90)]}},
        map("plain", &[], json!({})),
        map("m", &[(2, 2, 'V'), (17, 9, '#')], json!({"vehicles":{"V":whole("bar", 0)},
            "place_vehicles":[request("bar", 5, 15, 0), request("bar", 6, 14, 90),
                request("bar", 16, 9, 0)],
            "place_nested":[{"chunks":["room"],"x":20,"y":2}]})),
    ]))
}

/// A new game saves a vehicle, a wreck and a broken wall in a zone visited later, loads them
/// to the same bytes and places nothing again. An older world refuses the wreck.
#[test]
fn new_vehicles_and_broken_walls_survive_a_reload() {
    let d = mixed();
    let fresh = || world(&d, "plain", Some(Wave::CURRENT), 7);
    let zone = || World::from_sector(d.maps.build_start(&d.data, "m", 7).unwrap(), 7);
    let mut w = fresh();
    w.enter_zone("away", Some(zone().unwrap())).unwrap();
    w.populate_vehicle_sections(None, 7).unwrap();
    let count = all(&w).len();
    assert_eq!(count, 4);
    assert!(all(&w).iter().any(|v| v.is_wreck()));
    assert_eq!(terrain(&w, p(17, 9)), "t_dirt");
    let saved = bytes(&w);
    let mut restored = fresh();
    restored
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| zone())
        .unwrap();
    assert_eq!(bytes(&restored), saved);
    assert_eq!(terrain(&restored, p(17, 9)), "t_dirt");
    assert!(restored.populate_vehicle_sections(None, 7).unwrap().is_empty());
    assert_eq!(all(&restored).len(), count);
    let mut old = world(&d, "plain", Wave::of_release("0.209.0"), 7);
    assert!(old
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |_| zone())
        .is_err());
}

/// In the start zone the broken wall is part of the map that is made anew, so the save of a
/// world which was populated the same way loads.
#[test]
fn a_broken_wall_of_the_start_zone_loads() {
    let d = mixed();
    let w = populated(&d, "m", 7);
    assert_eq!(terrain(&w, p(17, 9)), "t_dirt");
    let saved = bytes(&w);
    let mut restored = populated(&d, "m", 7);
    restored
        .restore_snapshot(&serde_json::from_slice(&saved).unwrap(), |id| {
            anyhow::bail!("no zone {id}")
        })
        .unwrap();
    assert_eq!(bytes(&restored), saved);
}

/// Games without the rule keep the vehicles of wave 2: no symbol or nested vehicle, no wreck
/// and no broken wall, and a blocked request is skipped.
#[test]
fn earlier_rules_place_only_the_vehicles_of_the_map() {
    let d = mixed();
    for wave in [
        None,
        Wave::of_release("0.207.0"),
        Wave::of_release("0.208.0"),
        Wave::of_release("0.209.0"),
    ] {
        let mut w = world(&d, "m", wave, 7);
        w.populate_vehicle_sections(None, 7).unwrap();
        let found: Vec<(Point, Direction, usize)> = all(&w)
            .iter()
            .map(|v| (v.origin, v.facing, v.parts.len()))
            .collect();
        assert_eq!(found, [(p(5, 15), Direction::East, 3)], "{wave:?}");
        assert!(all(&w).iter().all(|v| v.parts.iter().all(|x| x.hp == 40)));
        assert_eq!(terrain(&w, p(17, 9)), "wall");
        assert!(!String::from_utf8_lossy(&bytes(&w)).contains("\"wreck\""));
    }
}

/// The notes of a map say which repetition and which level of nesting made them.
#[test]
fn notes_tell_repetition_and_nesting() {
    let d = mixed();
    let w = world(&d, "m", Some(Wave::CURRENT), 7);
    let nested: Vec<(VehicleSource, bool, u32)> = w
        .annotated_map()
        .unwrap()
        .annotations()
        .filter_map(|a| match &a.note {
            Note::Vehicle(v) => Some((v.source, v.nested, v.round)),
            _ => None,
        })
        .collect();
    assert!(nested.contains(&(VehicleSource::Symbol, false, 0)));
    assert!(nested.contains(&(VehicleSource::Nested, true, 0)));
}
