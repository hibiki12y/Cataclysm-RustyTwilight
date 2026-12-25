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
    let item =
        |id: &str| json!({"type":"GENERIC","id":id,"name":id,"volume":"1 L","weight":"1 kg"});
    let part = |id: &str, location: &str, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":"scrap","location":location,
            "durability":40,"flags":flags})
    };
    let frames = |id: &str, xs: &[i32]| {
        let parts: Vec<_> = xs
            .iter()
            .map(|x| json!({"x":x,"y":0,"part":"frame"}))
            .collect();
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
    let mut list: Vec<Point> = v
        .parts
        .iter()
        .map(|p| v.position(p.offset).unwrap())
        .collect();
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
    let found: usize = (0..4)
        .map(|seed| all(&populated(&d, "m", seed)).len())
        .sum();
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
    let call = |id: &str, x: u16, y: u16, turns: u16| json!({"place_nested":[{"chunks":[id],"x":x,"y":y,"rotation":turns}]});
    let mut content = vec![
        chunk(
            "room",
            [5, 3],
            json!({"place_vehicles":[request("bar", 1, 0, 90)]}),
        ),
        chunk(
            "yard",
            [3, 3],
            json!({"place_vehicles":[request("one", 0, 3, 0)]}),
        ),
        chunk("outer", [3, 3], call("yard", 0, 0, 0)),
        chunk(
            "never",
            [3, 3],
            json!({"place_vehicles":[request("one", 0, 24, 0)]}),
        ),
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
    let [v] = all(&w)[..] else {
        panic!("one vehicle")
    };
    assert_eq!((v.origin, v.facing), (p(20, 4), Direction::West));
    for (turns, origin) in [p(4, 3), p(5, 4), p(6, 5), p(3, 6)].into_iter().enumerate() {
        let w = populated(&d, &format!("turn{turns}"), 42);
        let [v] = all(&w)[..] else {
            panic!("one vehicle")
        };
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
        map(
            "m",
            &[(6, 5, '#')],
            json!({"place_vehicles":[request("bar", 5, 5, 0)]})
        ),
        map(
            "s",
            &[(6, 5, 'S')],
            json!({"place_vehicles":[request("bar", 5, 5, 0)]})
        ),
    ]));
    for seed in 0..8 {
        let w = populated(&d, "m", seed);
        let [v] = all(&w)[..] else {
            panic!("one vehicle {:?}", (w.player(), all(&w).len()))
        };
        assert!(!v.is_wreck());
        assert_eq!(terrain(&w, p(6, 5)), "t_dirt");
        // A loss of 0.1 to 1.2 times 40. One part in a thousand is spared.
        assert!(v.parts.iter().all(|part| part.hp <= 36 || part.hp == 40));
        assert!(v.parts.iter().any(|part| part.hp <= 36));
        let debris: Vec<Point> = w.instances().filter_map(|item| item.position).collect();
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
    let [v] = all(&w)[..] else {
        panic!("one vehicle {:?}", (w.player(), all(&w).len()))
    };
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
        map(
            "three",
            &[],
            json!({"place_vehicles":[
            request("bar", 5, 3, 90), request("bar", 7, 3, 90), request("bar", 5, 4, 0)]})
        ),
        map(
            "lost",
            &[(7, 5, 'S')],
            json!({"place_vehicles":[
            request("bar", 5, 4, 90), request("bar", 5, 5, 0)]})
        ),
        map(
            "kept",
            &[(5, 5, 'S')],
            json!({"place_vehicles":[
            request("bar", 7, 4, 90), request("bar", 5, 5, 0)]})
        ),
    ]));
    let w = populated(&d, "three", 5);
    let [v] = all(&w)[..] else {
        panic!("one wreck")
    };
    assert_eq!((v.id, v.parts.len()), (1, 7));
    assert!(all(&populated(&d, "lost", 5)).is_empty());
    let w = populated(&d, "kept", 5);
    let [v] = all(&w)[..] else {
        panic!("the first")
    };
    assert_eq!((v.origin, v.is_wreck()), (p(7, 4), false));
    assert!(v.parts.iter().all(|part| part.hp == 40));
}

/// A shopping cart is never put on anything. A car over a cart removes it and is not harmed.
#[test]
fn a_cart_gives_way() {
    let cart = |x, y| request("shopping_cart", x, y, 0);
    let d = load(json!([
        map(
            "first",
            &[],
            json!({"place_vehicles":[cart(6, 5), request("bar", 5, 5, 0)]})
        ),
        map(
            "later",
            &[],
            json!({"place_vehicles":[request("bar", 5, 5, 0), cart(6, 5)]})
        ),
        map(
            "wall",
            &[(3, 3, '#')],
            json!({"place_vehicles":[cart(3, 3)]})
        ),
        map(
            "held",
            &[(7, 5, 'S')],
            json!({"place_vehicles":[cart(5, 5), request("bar", 5, 5, 0)]})
        ),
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
    let [v] = all(&w)[..] else {
        panic!("one wreck")
    };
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

/// The survivor on a square of the request stops it, and the wall of the same request stays
/// whole: CRT refuses this before anything breaks. A monster steps aside, because BN spawns the
/// monsters of a tile after its vehicles.
#[test]
fn the_survivor_stops_the_vehicle_and_a_monster_steps_aside() {
    let monster = json!({"type":"MONSTER","id":"mon_test","name":"test","symbol":"z",
        "hp":10,"speed":100,"volume":"1 L","weight":"1 kg"});
    let d = load(json!([
        monster,
        map(
            "m",
            &[(7, 5, '#')],
            json!({"place_vehicles":[request("bar", 5, 5, 0)]})
        )
    ]));
    for (player, monster) in [(p(6, 5), None), (p(0, 0), Some(p(6, 5))), (p(0, 0), None)] {
        let map = d.maps.build_start(&d.data, "m", 1).unwrap().map;
        let mut w = World::new(map, player).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        if let Some(at) = monster {
            w.spawn_monster(at, "mon_test").unwrap();
        }
        w.enable_vehicles(d.vehicles(), Calendar::default())
            .unwrap();
        w.populate_vehicle_sections(None, 1).unwrap();
        let free = player == p(0, 0);
        assert_eq!(all(&w).len(), usize::from(free), "{player:?} {monster:?}");
        assert_eq!(terrain(&w, p(7, 5)), if free { "t_dirt" } else { "wall" });
        if let Some(from) = monster {
            let at = w.monsters()[0].position;
            assert!(!all(&w)[0].occupies(at), "{at:?}");
            assert!(
                at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) <= 3,
                "{at:?}"
            );
        }
    }
}

/// Without a FLOATS part nothing is put on deep water, and as in BN a vehicle that had
/// joined an older one before it met the water takes that one with it. CRT has no water under
/// any vehicle, so a boat is refused there too.
#[test]
fn deep_water_refuses_a_vehicle() {
    let place = |id: &str, list: Value| {
        map(
            id,
            &[(8, 5, 'D')],
            json!({"terrain":{"D":"deep"},"place_vehicles":list}),
        )
    };
    let d = load(json!([
        {"type":"terrain","id":"deep","name":"deep","symbol":"~","move_cost":8,
            "flags":["DEEP_WATER","SWIMMABLE"],"max_volume":"1000 L"},
        {"type":"vehicle_part","id":"hull","item":"scrap","location":"under",
            "durability":40,"flags":["FLOATS"]},
        {"type":"vehicle","id":"boat","name":"boat","parts":[
            {"x":0,"y":0,"part":"frame"},{"x":0,"y":0,"part":"hull"}]},
        place("car", json!([request("one", 8, 5, 0)])),
        place("boat", json!([request("boat", 8, 5, 0)])),
        place("joined", json!([request("bar", 4, 5, 0), request("bar", 6, 5, 0)])),
    ]));
    for id in ["car", "joined"] {
        assert!(all(&populated(&d, id, 1)).is_empty(), "{id}");
    }
    assert_eq!(all(&populated(&d, "boat", 1)).len(), 1, "boat");
}

/// BN joins two vehicles only if they have at most 250 frames together. Two crossing blocks
/// of 125 frames become a wreck, with one frame more the later one is refused.
#[test]
fn more_than_250_frames_do_not_join() {
    let block = |id: &str, count: i32| {
        let parts: Vec<_> = (0..count)
            .map(|i| json!({"x":i % 18,"y":i / 18,"part":"frame"}))
            .collect();
        json!({"type":"vehicle","id":id,"name":id,"parts":parts})
    };
    let two = |id: &str, second: &str| {
        map(
            id,
            &[],
            json!({"place_vehicles":[request("big", 3, 3, 0), request(second, 4, 4, 0)]}),
        )
    };
    let d = load(json!([
        block("big", 125),
        block("same", 125),
        block("over", 126),
        two("joins", "same"),
        two("refused", "over"),
    ]));
    assert!(all(&populated(&d, "joins", 1))[0].is_wreck());
    let w = populated(&d, "refused", 1);
    let [v] = all(&w)[..] else {
        panic!("the first")
    };
    assert_eq!((v.prototype.as_str(), v.is_wreck()), ("big", false));
}

/// A plaster wall drops nails with BN's `charges` of its drop group, not the 100 of a full
/// stack. A count from a mod cannot hang the game.
#[test]
fn debris_has_the_charges_of_the_drop_group() {
    let plaster = |id: &str, items: Value| {
        json!({"type":"terrain","id":id,"name":id,"symbol":"#","move_cost":0,
            "flags":["NOITEM"],"max_volume":"1000 L",
            "bash":{"str_min":1,"str_max":2,"ter_set":"t_null","items":items}})
    };
    let wall = |id: &str| {
        map(
            id,
            &[(6, 5, 'P')],
            json!({"terrain":{"P":id},"place_vehicles":[request("bar", 5, 5, 0)]}),
        )
    };
    let d = load(json!([
        {"type":"ammunition_type","id":"nail","name":"nail","default":"nail"},
        {"type":"AMMO","id":"nail","name":"nail","ammo_type":"nail","count":100,"volume":"250 ml","weight":"1 g"},
        plaster("nails", json!([{"item":"nail","charges":[4,16]}])),
        plaster("heap", json!([{"item":"splinter","count":2000000000}])),
        wall("nails"),
        wall("heap"),
    ]));
    let nails = |w: &World<'_>| -> u32 {
        w.instances()
            .filter(|it| w.item_id(it.kind) == "nail")
            .map(|it| u32::from(w.loose_rounds(it.id).unwrap()))
            .sum()
    };
    for seed in 0..8 {
        let w = populated(&d, "nails", seed);
        assert!((4..=16).contains(&nails(&w)), "{}", nails(&w));
        let mut restored = populated(&d, "nails", seed);
        restored
            .restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |id| {
                anyhow::bail!("no zone {id}")
            })
            .unwrap();
        assert_eq!(nails(&restored), nails(&w));
    }
    assert!(populated(&d, "heap", 1).instances().next().is_some());
}

/// A tank that takes only diesel stays empty when its model names another fuel. With liquid
/// tanks a save with such a filling would not load.
#[test]
fn a_tank_keeps_no_fuel_that_it_does_not_take() {
    let liquid = |id: &str| {
        json!({"type":"AMMO","id":id,"name":id,"phase":"liquid","count":100,
            "volume":"25 L","weight":"1 kg","stack_size":100})
    };
    let d = load(json!([
        liquid("gas"),
        liquid("diesel"),
        {"type":"GENERIC","id":"can","name":"can","volume":"10 L","weight":"1 kg",
            "container_data":{"contains":"10 L","watertight":true}},
        {"type":"vehicle_part","id":"tank","item":"can","location":"fuel_source",
            "durability":40,"flags":["FLUIDTANK"],"fuel_options":["diesel"]},
        {"type":"vehicle","id":"wrong","name":"wrong","parts":[
            {"x":0,"y":0,"part":"frame"},{"x":0,"y":0,"part":"tank","fuel":"gas"}]},
        map("m", &[(5, 5, 'V')], json!({"vehicles":{"V":
            {"vehicle":"wrong","chance":100,"status":0,"fuel":100}},
            "place_vehicles":[{"vehicle":"wrong","x":9,"y":9,"chance":100,"status":0,
                "fuel":100}]})),
    ]));
    let fresh = || {
        let map = d.maps.build_start(&d.data, "m", 1).unwrap().map;
        let mut w = World::new(map, p(0, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.enable_vehicles(d.vehicles(), Calendar::default())
            .unwrap();
        w.enable_tank_liquids().unwrap();
        w.populate_vehicle_sections(None, 1).unwrap();
        w
    };
    let w = fresh();
    assert_eq!(all(&w).len(), 2);
    assert!(all(&w)
        .iter()
        .all(|v| v.parts.iter().all(|x| x.charges == 0)));
    let mut restored = fresh();
    restored
        .restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |id| {
            anyhow::bail!("no zone {id}")
        })
        .unwrap();
}

/// The world options of BN: a spawn rate of 0 leaves only sure vehicles, and a damage factor
/// of 0 leaves a lightly damaged vehicle whole.
#[test]
fn the_vehicle_options_of_the_world_apply() {
    let option =
        |name: &str| json!({"type":"EXTERNAL_OPTION","name":name,"stype":"float","value":0.0});
    let content = json!([map(
        "m",
        &[(5, 5, 'V'), (5, 9, 'S')],
        json!({"terrain":{"S":"floor"},"vehicles":{
            "V":{"vehicle":"bar","chance":100,"status":1},
            "S":{"vehicle":"bar","chance":99,"status":0}}})
    )]);
    let mut changed = content.as_array().unwrap().clone();
    changed.extend([option("VEHICLE_SPAWNRATE"), option("VEHICLE_DAMAGE")]);
    let d = load(Value::Array(changed));
    let plain = load(content);
    let mut damaged = false;
    for seed in 0..8 {
        let w = populated(&d, "m", seed);
        let [v] = all(&w)[..] else {
            panic!("the sure one")
        };
        assert!(v.parts.iter().all(|part| part.hp == 40));
        let w = populated(&plain, "m", seed);
        damaged |= all(&w).iter().any(|v| v.parts.iter().any(|x| x.hp < 40));
    }
    assert!(damaged);
}

/// BN repeats no symbol, so a large `repeat` of one does not use up the notes and the next
/// symbol still places its vehicle.
#[test]
fn a_repeated_symbol_does_not_crowd_out_later_vehicles() {
    let d = symbols(
        &[(3, 3, 'A'), (9, 9, 'B')],
        json!({"A":{"vehicle":"one","chance":100,"status":0,"repeat":9000},
            "B":whole("bar", 0)}),
    );
    let w = populated(&d, "m", 1);
    assert_eq!(all(&w).len(), 2);
    assert!(all(&w).iter().all(|v| !v.is_wreck()));
}

/// Only a world with the rule accepts a saved wreck, and no assembled vehicle is one.
#[test]
fn a_saved_wreck_needs_the_rule_and_a_model() {
    let d = load(json!([map("plain", &[], json!({}))]));
    for wave in [Wave::of_release("0.209.0"), Some(Wave::CURRENT)] {
        let fresh = || {
            let mut w = world(&d, "plain", wave, 7);
            w.enable_vehicle_assembly().unwrap();
            w
        };
        let mut w = fresh();
        w.spawn_vehicle("one", p(5, 5), Direction::East, 0).unwrap();
        let saved: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        let load = |edit: &dyn Fn(&mut Value)| {
            let mut row = saved.clone();
            assert!(edit_vehicle(&mut row, edit));
            let snapshot = serde_json::from_value(row).unwrap();
            fresh().restore_snapshot(&snapshot, |id| anyhow::bail!("no zone {id}"))
        };
        load(&|_| {}).unwrap();
        let wrecked = |v: &mut Value| v["systems"] = json!({"wreck":true});
        let result = load(&wrecked);
        assert_eq!(result.is_ok(), wave == Some(Wave::CURRENT), "{result:?}");
        let assembled = |v: &mut Value| {
            v["prototype"] = json!("none");
            v["systems"] = json!({"wreck":true});
        };
        let error = format!("{:?}", load(&assembled).unwrap_err());
        if wave == Some(Wave::CURRENT) {
            assert!(
                error.contains("an assembled vehicle is no wreck"),
                "{error}"
            );
        }
    }
}

/// Edit the first saved vehicle.
fn edit_vehicle(value: &mut Value, edit: &dyn Fn(&mut Value)) -> bool {
    if value.get("prototype").is_some() && value.get("parts").is_some() {
        edit(value);
        return true;
    }
    match value {
        Value::Object(map) => map.values_mut().any(|v| edit_vehicle(v, edit)),
        Value::Array(list) => list.iter_mut().any(|v| edit_vehicle(v, edit)),
        _ => false,
    }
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
/// to the same bytes and places nothing again. A world of an older release refuses the save.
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
    assert!(restored
        .populate_vehicle_sections(None, 7)
        .unwrap()
        .is_empty());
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

fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Make every request of an object certain and undamaged. Says whether it has any.
fn certain(object: &mut Value) -> bool {
    let mut found = false;
    let mut force = |entry: &mut Value| {
        entry["chance"] = json!(100);
        entry["status"] = json!(0);
        found = true;
    };
    if let Some(list) = object
        .get_mut("place_vehicles")
        .and_then(Value::as_array_mut)
    {
        list.iter_mut().for_each(&mut force);
    }
    if let Some(map) = object.get_mut("vehicles").and_then(Value::as_object_mut) {
        for value in map.values_mut() {
            match value.as_array_mut() {
                Some(list) => list.iter_mut().for_each(&mut force),
                None => force(value),
            }
        }
    }
    found
}

/// One bundled record, rebuilt under ids of its own.
struct Record {
    label: String,
    ids: Vec<String>,
    /// The requests of each id, read from the JSON and not from the notes of CRT. None for a
    /// palette, whose map is made by this test.
    wanted: Option<Vec<Vec<Wanted>>>,
    /// The record is a nested chunk.
    nested: bool,
    /// The range of the object's `rotation`.
    turns: [u64; 2],
}

/// Whether the notes are the requests, turned clockwise this often, and nothing else.
fn answers(
    asked: &[Wanted],
    notes: &[&(Point, crt_core::annotations::VehicleNote)],
    turns: u64,
) -> bool {
    let mut left = notes.to_vec();
    asked.iter().all(|want| {
        let mut found = 0;
        while found < want.repeat[1] {
            let fits = |(at, n): &&(Point, crt_core::annotations::VehicleNote)| {
                // Back to the squares of the JSON.
                let (mut x, mut y) = (at.x, at.y);
                for _ in 0..turns % 4 {
                    (x, y) = (y, 23 - x);
                }
                let rotation = (i64::from(n.rotation) - 90 * (turns as i64)).rem_euclid(360);
                n.vehicle == want.vehicle
                    && (want.x[0]..=want.x[1]).contains(&x)
                    && (want.y[0]..=want.y[1]).contains(&y)
                    && want.rotations.contains(&rotation)
            };
            let Some(i) = left.iter().position(fits) else {
                break;
            };
            left.remove(i);
            found += 1;
        }
        found >= want.repeat[0]
    }) && left.is_empty()
}

/// One request of a bundled record on a map of this test.
#[derive(Debug)]
struct Wanted {
    vehicle: String,
    x: [u16; 2],
    y: [u16; 2],
    rotations: Vec<i64>,
    repeat: [u64; 2],
}

fn pair(value: &Value, default: u64) -> [u64; 2] {
    match value.as_array() {
        Some(list) => [
            list[0].as_u64().unwrap(),
            list.last().unwrap().as_u64().unwrap(),
        ],
        None => [value.as_u64().unwrap_or(default); 2],
    }
}

fn entries(value: &Value) -> Vec<&Value> {
    value
        .as_array()
        .map_or_else(|| vec![value], |l| l.iter().collect())
}

fn wanted(entry: &Value, x: [u64; 2], y: [u64; 2], repeat: [u64; 2]) -> Wanted {
    Wanted {
        vehicle: entry["vehicle"].as_str().unwrap().to_owned(),
        x: x.map(|n| n as u16),
        y: y.map(|n| n as u16),
        rotations: entries(&entry["rotation"])
            .iter()
            .map(|r| r.as_i64().unwrap_or(0).rem_euclid(360))
            .collect(),
        repeat,
    }
}

/// The requests of the 24x24 part at `section` of a mapgen object, moved by `at`. Symbols come
/// from the object and its palettes. `place_vehicles` counts only for a nested map.
fn expected(
    object: &Value,
    palettes: &std::collections::BTreeMap<String, Value>,
    section: [usize; 2],
    at: [u64; 2],
    nested: bool,
) -> Vec<Wanted> {
    let mut symbols: Vec<&Value> = vec![&object["vehicles"]];
    symbols.extend(
        object["palettes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| palettes.get(name.as_str()?)),
    );
    let mut list = vec![];
    let rows = object["rows"].as_array().map_or(&[][..], Vec::as_slice);
    let size = if nested { usize::MAX } else { 24 };
    for (y, row) in rows.iter().skip(section[1] * 24).take(size).enumerate() {
        let row = row.as_str().unwrap();
        for (x, c) in row.chars().skip(section[0] * 24).take(size).enumerate() {
            for table in &symbols {
                let Some(value) = table.get(c.to_string()) else {
                    continue;
                };
                for entry in entries(value) {
                    let square = [at[0] + x as u64, at[1] + y as u64];
                    list.push(wanted(entry, [square[0]; 2], [square[1]; 2], [1; 2]));
                }
            }
        }
    }
    if nested {
        for entry in object["place_vehicles"].as_array().into_iter().flatten() {
            let [x, y] =
                [("x", at[0]), ("y", at[1])].map(|(key, at)| pair(&entry[key], 0).map(|n| n + at));
            list.push(wanted(entry, x, y, pair(&entry["repeat"], 1)));
        }
    }
    list
}

/// A copy of the checkout whose vehicle records are certain, with one map for each record that
/// uses symbols or a nested map.
fn bundled() -> (Data, Vec<Record>, [usize; 4]) {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let root = std::env::temp_dir().join(format!("crt-vehicle-bundled-{}", std::process::id()));
    let mut paths = vec![];
    files(&source, &mut paths);
    paths.sort();
    let (mut extra, mut records, mut counts) = (vec![], vec![], [0; 4]);
    let mut palettes = std::collections::BTreeMap::new();
    for path in &paths {
        let rows: Value = match serde_json::from_slice(&std::fs::read(path).unwrap()) {
            Ok(rows) => rows,
            Err(_) => continue,
        };
        for row in rows.as_array().into_iter().flatten() {
            if row["type"] == "palette" && row.get("vehicles").is_some() {
                let id = row["id"].as_str().unwrap().to_owned();
                palettes.insert(id, row["vehicles"].clone());
            }
        }
    }
    for path in paths {
        let target = root.join(path.strip_prefix(&source).unwrap());
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        let text = std::fs::read(&path).unwrap();
        let mut rows: Value = match serde_json::from_slice(&text) {
            Ok(rows) if text.windows(8).any(|w| w == b"vehicles") => rows,
            _ => {
                std::fs::write(target, text).unwrap();
                continue;
            }
        };
        for row in rows.as_array_mut().into_iter().flatten() {
            let n = records.len();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            if row["type"] == "palette" {
                if !certain(row) {
                    continue;
                }
                counts[0] += 1;
                let marks: Vec<_> = row["vehicles"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .enumerate()
                    .map(|(i, key)| (3 + 6 * (i as u16 % 3), 4 + 8 * (i as u16 / 3), key.clone()))
                    .collect();
                // The other squares get a character of no meaning, not a blank, which a
                // palette may fill with deep water.
                let mut lines = vec![vec!["`".to_owned(); 24]; 24];
                for (x, y, key) in marks {
                    lines[usize::from(y)][usize::from(x)] = key;
                }
                let lines: Vec<String> = lines.into_iter().map(|l| l.concat()).collect();
                let id = format!("vt{n}");
                extra.push(json!({"type":"mapgen","method":"json","om_terrain":id,
                    "object":{"fill_ter":"t_floor","rows":lines,"palettes":[row["id"]]}}));
                records.push(Record {
                    label: format!("palette {}", row["id"].as_str().unwrap()),
                    ids: vec![id],
                    wanted: None,
                    nested: false,
                    turns: [0, 0],
                });
                continue;
            }
            if row["type"] != "mapgen" {
                continue;
            }
            let nested = row["nested_mapgen_id"].as_str().map(str::to_owned);
            let symbols = row["object"].get("vehicles").is_some();
            if !certain(&mut row["object"]) || !symbols && nested.is_none() {
                continue;
            }
            let mut copy = row.clone();
            let id = format!("vt{n}");
            let (label, ids, asked) = match nested {
                Some(chunk) => {
                    counts[if symbols { 1 } else { 2 }] += 1;
                    if !symbols {
                        counts[3] += row["object"]["place_vehicles"].as_array().unwrap().len();
                    }
                    copy["nested_mapgen_id"] = json!(format!("vn{n}"));
                    let at =
                        |i: usize| 6.min(24 - row["object"]["mapgensize"][i].as_u64().unwrap());
                    extra.push(copy);
                    let asked = expected(&row["object"], &palettes, [0, 0], [at(0), at(1)], true);
                    extra.push(json!({"type":"mapgen","method":"json","om_terrain":id,
                        "object":{"fill_ter":"t_floor",
                            "place_nested":[{"chunks":[format!("vn{n}")],"x":at(0),"y":at(1)}]}}));
                    (format!("{name} {chunk}"), vec![id], vec![asked])
                }
                None => {
                    counts[1] += 1;
                    let grid = row["om_terrain"]
                        .as_array()
                        .is_some_and(|l| l.iter().any(Value::is_array));
                    let sections: Vec<[usize; 2]> = match row["om_terrain"].as_array() {
                        Some(list) if grid => list
                            .iter()
                            .enumerate()
                            .flat_map(|(y, l)| {
                                (0..l.as_array().unwrap().len()).map(move |x| [x, y])
                            })
                            .collect(),
                        Some(list) => vec![[0, 0]; list.len()],
                        None => vec![[0, 0]],
                    };
                    let asked = sections
                        .into_iter()
                        .map(|s| expected(&row["object"], &palettes, s, [0, 0], false))
                        .collect();
                    let mut ids = vec![];
                    let mut rename = |v: &mut Value| {
                        let new = format!("{id}_{}", ids.len());
                        ids.push(new.clone());
                        *v = json!(new);
                    };
                    match copy["om_terrain"].as_array_mut() {
                        Some(list) if list.iter().any(Value::is_array) => list
                            .iter_mut()
                            .flat_map(|l| l.as_array_mut().unwrap())
                            .for_each(&mut rename),
                        _ => rename(&mut copy["om_terrain"]),
                    }
                    // The first id of a list or of a grid.
                    let mut first = &row["om_terrain"];
                    while let Some(list) = first.as_array() {
                        first = &list[0];
                    }
                    let label = format!("{name} {}", first.as_str().unwrap());
                    extra.push(copy);
                    (label, ids, asked)
                }
            };
            records.push(Record {
                label,
                ids,
                wanted: Some(asked),
                nested: row.get("nested_mapgen_id").is_some(),
                turns: pair(&row["object"]["rotation"], 0),
            });
        }
        std::fs::write(target, rows.to_string()).unwrap();
    }
    std::fs::write(
        root.join("vehicle_copies.json"),
        Value::Array(extra).to_string(),
    )
    .unwrap();
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    data.vehicle_catalog().unwrap();
    std::fs::remove_dir_all(root).unwrap();
    (Data { data, maps }, records, counts)
}

/// Every bundled record with a symbol or a nested map notes exactly the requests of its JSON
/// and puts each vehicle on its square, with its heading and a model of the named group, or
/// into a wreck there. Each record is built by itself, with a sure chance. A request that
/// cannot be placed must be in the list below, with its reason.
#[test]
fn every_bundled_record_places_its_vehicles() {
    let (d, records, counts) = bundled();
    // Palettes, maps with symbols, nested maps with coordinates and their entries.
    assert_eq!(counts, [8, 73, 55, 65]);
    let groups = d.vehicles().groups();
    let mut missing = vec![];
    for record in &records {
        let mut requests = 0;
        for (part, id) in record.ids.iter().enumerate() {
            // The survivor's square refuses a vehicle, so try from two corners and keep the
            // attempt that places the most.
            let mut best: Option<(usize, Vec<String>)> = None;
            let mut unbuilt = None;
            for corner in [[0_u16, 0], [23, 23]] {
                let map = match d.maps.build_start(&d.data, id, 11) {
                    Ok(generated) => generated.map,
                    Err(error) => {
                        unbuilt = Some(format!("{:#}", error).replace(&id[..], "ID"));
                        break;
                    }
                };
                let open = (0..24)
                    .flat_map(|y| (0..24).map(move |x| [x, y]))
                    .map(|[x, y]| p(corner[0].abs_diff(x), corner[1].abs_diff(y)))
                    .find(|&at| map.at(at).is_some_and(|c| c.move_cost().is_some()));
                let Some(Ok(mut w)) = open.map(|at| World::new(map, at)) else {
                    continue;
                };
                let mut found = vec![];
                let mut count = 0;
                w.enable_wave(Wave::CURRENT).unwrap();
                w.enable_settlement(Calendar::default()).unwrap();
                w.enable_vehicles(d.vehicles(), Calendar::default())
                    .unwrap();
                let notes: Vec<_> = w
                    .annotated_map()
                    .unwrap()
                    .annotations()
                    .filter_map(|a| match &a.note {
                        Note::Vehicle(v) if v.source != VehicleSource::Section => {
                            Some((a.position, v.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                if let Some(asked) = &record.wanted {
                    let listed: Vec<_> = notes
                        .iter()
                        .filter(|(_, n)| n.source == VehicleSource::Nested || n.round == 0)
                        // The chunks that a map calls have records of their own.
                        .filter(|(_, n)| record.nested || !n.nested)
                        .collect();
                    // The mapgen object can turn its whole map.
                    let turned = record.turns[0]..=record.turns[1];
                    assert!(
                        turned
                            .clone()
                            .any(|turns| answers(&asked[part], &listed, turns)),
                        "{}: {turned:?} {:?} {:?}",
                        record.label,
                        asked[part],
                        listed
                            .iter()
                            .map(|(at, n)| (at.x, at.y, &n.vehicle, n.source, n.rotation))
                            .collect::<Vec<_>>()
                    );
                }
                w.populate_vehicle_sections(None, 11).unwrap();
                for (at, note) in notes {
                    if note.source == VehicleSource::Symbol && note.round != 0 {
                        continue;
                    }
                    count += 1;
                    let placed = w.vehicle_at(at).is_some_and(|v| {
                        let known = v.prototype == note.vehicle
                            || groups
                                .get(&note.vehicle)
                                .is_some_and(|g| g.iter().any(|(name, _)| *name == v.prototype));
                        let heading = HEADINGS[(note.rotation as usize + 22) / 45 % 8];
                        v.is_wreck() || v.origin == at && known && v.facing == heading
                    });
                    if !placed {
                        let reason = why(&d, &w, &note, at);
                        found.push(format!("{}: {} | {reason}", record.label, note.vehicle));
                    }
                }
                if best
                    .as_ref()
                    .map_or(true, |(_, lost)| found.len() < lost.len())
                {
                    best = Some((count, found));
                }
            }
            if let Some(error) = unbuilt {
                missing.push(format!("{}: not built: {error}", record.label));
                requests += 1;
            }
            if let Some((count, lost)) = best {
                requests += count;
                missing.extend(lost);
            }
        }
        if requests == 0 {
            missing.push(format!("{}: no request on the map", record.label));
        }
    }
    let mut counts = std::collections::BTreeMap::new();
    for line in &missing {
        *counts.entry(line.as_str()).or_insert(0) += 1;
    }
    assert_eq!(counts.into_iter().collect::<Vec<_>>(), UNPLACED);
}

const HEADINGS: [Direction; 8] = [
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
    Direction::North,
    Direction::NorthEast,
];

/// Why CRT puts no vehicle of the group on the square, as far as the models tell.
fn why(d: &Data, w: &World<'_>, note: &crt_core::annotations::VehicleNote, at: Point) -> String {
    let groups = d.vehicles().groups();
    let names: Vec<&String> = groups.get(&note.vehicle).map_or_else(
        || vec![&note.vehicle],
        |g| g.iter().map(|(n, _)| n).collect(),
    );
    let turns = note.rotation / 90;
    let squares = |name: &String| {
        d.vehicles().prototypes()[name]
            .parts
            .iter()
            .map(move |part| {
                let [x, y] = part.offset.map(i32::from);
                let (x, y) = [(x, y), (-y, x), (-x, -y), (y, -x)][turns as usize];
                (x + i32::from(at.x), y + i32::from(at.y))
            })
    };
    let outside = names
        .iter()
        .filter(|name| squares(name).any(|(x, y)| !(0..24).contains(&x) || !(0..24).contains(&y)))
        .count();
    let player = (i32::from(w.player().x), i32::from(w.player().y));
    if outside > 0 {
        format!("{outside} of {} models reach past the map", names.len())
    } else if names.iter().any(|name| squares(name).any(|s| s == player)) {
        "a model covers the survivor".into()
    } else {
        format!(
            "no reason known: player {player:?}, on {:?}",
            w.vehicle_at(at).map(|v| (&v.prototype, v.origin))
        )
    }
}

/// The requests of the bundled records that place nothing, each with its reason and how often.
/// CRT builds no start map of some records, so their requests are not checked at all. The
/// cause is older than the vehicles:
///
/// - bridge: `predecessor_mapgen` of the record.
/// - dam: `predecessor_mapgen` of the record.
/// - bungalow30: `place_nested` calls `NC_res_backyard_3X3`, which holds `res_backyard_kayaks`.
/// - farm_dairy_twd_1: the `monster` symbols of the record.
/// - mapgen-test: several layers of this test record.
/// - res_backyard_kayaks: `place_loot` at y=3 of a 3x3 chunk, which BN allows.
///
/// CRT refuses a part past the edge of its map. BN looks at the wrapped square and places.
const UNPLACED: [(&str, i32); 18] = [
    (
        r#"bridges bridge: not built: unknown or unsupported start map "ID""#,
        1,
    ),
    (
        r#"bridges bridge_road: highway | 38 of 76 models reach past the map"#,
        1,
    ),
    (
        r#"bridges bridge_road: highway | 48 of 76 models reach past the map"#,
        1,
    ),
    (
        r#"bungalow30 bungalow30: not built: unknown or unsupported start map "ID""#,
        1,
    ),
    (
        r#"dams dam: not built: unknown or unsupported start map "ID""#,
        1,
    ),
    (
        r#"dams dam_road: highway | 38 of 76 models reach past the map"#,
        1,
    ),
    (
        r#"dams dam_road: highway | 48 of 76 models reach past the map"#,
        1,
    ),
    (
        r#"farm_dairy_2 farm_dairy_twd_1: not built: unknown or unsupported start map "ID""#,
        12,
    ),
    (
        r#"lab_nested_medical lab_medical_9x9_N: no request on the map"#,
        1,
    ),
    (
        r#"mapgen-test mapgen-test: not built: unknown or unsupported start map "ID""#,
        1,
    ),
    (
        r#"megastore megastore_parking: city_vehicles | 14 of 81 models reach past the map"#,
        1,
    ),
    (
        r#"megastore megastore_parking: city_vehicles | 20 of 81 models reach past the map"#,
        1,
    ),
    (
        r#"megastore megastore_parking: city_vehicles | 67 of 81 models reach past the map"#,
        1,
    ),
    (
        r#"park park: park_playground_vehicles | 2 of 5 models reach past the map"#,
        43,
    ),
    (
        r#"park park: park_playground_vehicles | 3 of 5 models reach past the map"#,
        66,
    ),
    (
        r#"park park: park_playground_vehicles | a model covers the survivor"#,
        2,
    ),
    (
        r#"residential_lawn_nested res_backyard_kayaks: not built: unknown or unsupported start map "ID""#,
        1,
    ),
    (
        r#"retirement_community s_lot_no_sidewalk: parkinglot | 25 of 79 models reach past the map"#,
        1,
    ),
];

/// Earlier rules had no note for a vehicle below its chunk, so such notes must not use up the
/// limit that the writing of the same map shares with them.
#[test]
fn vehicles_below_a_chunk_do_not_crowd_out_writing() {
    let chunk = |id: &str, object: Value| {
        let mut object = object;
        object["mapgensize"] = json!([3, 3]);
        json!({"type":"mapgen","method":"json","nested_mapgen_id":id,"object":object})
    };
    let mut many = request("one", 0, 3, 0);
    many["repeat"] = json!(9000);
    let d = load(json!([
        chunk("yard", json!({"place_vehicles":[many]})),
        chunk(
            "wall",
            json!({"place_graffiti":[{"text":"here","x":1,"y":1}]})
        ),
        map(
            "m",
            &[],
            json!({"place_nested":[
            {"chunks":["yard"],"x":3,"y":3},{"chunks":["wall"],"x":12,"y":12}]})
        ),
    ]));
    let w = world(&d, "m", Wave::of_release("0.209.0"), 1);
    assert!(w.map().graffiti_at(p(13, 13)).is_some());
}

/// Multi-section specials like `Rest_Area` salt per-note vehicle RNG across
/// `(seed, zone, section, note_index, at)` so duplicate prototypes in sibling
/// sections never clone identical damage and battery (`LPB-05`).
#[test]
fn rest_area_multi_section_vehicles_roll_distinct_damage_and_battery() {
    use crt_core::overmap::SiteCatalog;
    use std::path::Path;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (data, maps) = Catalog::load_with_start_maps(&root).unwrap();
    let sites = SiteCatalog::load(&root).unwrap();
    let vehicles = data.vehicle_catalog().unwrap();

    let mut checked = 0usize;
    let mut distinct_pairs = 0usize;
    for seed in [2026_u64, 42, 7, 99, 314] {
        let floor = sites
            .build_floor(&data, &maps, "Rest_Area", 0, seed)
            .unwrap();
        let make = || {
            let mut w = World::from_sector(
                crt_core::GeneratedMap {
                    map: floor.generated.map.clone(),
                    spawns: floor.generated.spawns.clone(),
                },
                seed,
            )
            .unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.enable_settlement(Calendar::default()).unwrap();
            w.enable_vehicles(vehicles, Calendar::default()).unwrap();
            w
        };
        let mut w = make();
        w.populate_vehicle_sections(Some(&floor.sections), seed)
            .unwrap();
        let list: Vec<&Vehicle> = all(&w);
        if list.len() < 2 {
            continue;
        }
        checked += 1;
        // No two distinct vehicles in the same Rest_Area may have identical
        // (prototype, battery_j, part HPs) clones.
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let a = list[i];
                let b = list[j];
                let hps = |v: &Vehicle| v.parts.iter().map(|pt| pt.hp).collect::<Vec<_>>();
                if a.prototype == b.prototype {
                    assert!(
                        a.battery_j != b.battery_j || hps(a) != hps(b),
                        "seed {seed}: duplicate {} cloned identical battery ({}) and part HPs",
                        a.prototype,
                        a.battery_j
                    );
                    distinct_pairs += 1;
                }
            }
        }
        // Snapshot round-trip must preserve the exact populated fleet.
        let snap = bytes(&w);
        let mut restored = make();
        restored
            .restore_snapshot(&serde_json::from_slice(&snap).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&restored), snap);
    }
    assert!(
        checked > 0,
        "expected Rest_Area to spawn vehicles across sampled seeds"
    );
    let _ = distinct_pairs;
}
