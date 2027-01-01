//! Generated vehicles carry the loot of their BN model, V14.
use crt_core::{
    vehicles::{VehicleAction, VehicleCatalog},
    Calendar, Catalog, Direction, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A lot with one certain car, whose two compartments are one row each.
fn cars(rows: Value, size: &str) -> VehicleCatalog {
    VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"trunk","item":"frame","durability":40,
             "flags":["CARGO","BOARDABLE"],"size":size},
            {"type":"vehicle","id":"car","parts":[
                {"x":0,"y":0,"part":"trunk"},{"x":0,"y":1,"part":"trunk"}],"items":rows},
            {"type":"mapgen","om_terrain":"lot","object":{"place_vehicles":[
                {"vehicle":"car","x":5,"y":5,"chance":100,"status":0,"fuel":0}]}}
        ])
        .to_string(),
    )
    .unwrap()
}

fn row(x: i16, y: i16, chance: i32, items: &[&str]) -> Value {
    json!({"x":x,"y":y,"chance":chance,"items":items})
}

fn map() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(20);20],"fill_ter":"t_pavement"}))
            .unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 4, y: 5 }).unwrap()
}

/// A campaign before any vehicle is placed.
fn game(cars: &VehicleCatalog, wave: Option<Wave>, cold: bool) -> World<'static> {
    let mut w = map();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    let calendar = Calendar::new(45, 12, 30).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    if cold {
        w.enable_needs().unwrap();
        w.enable_environment(calendar, 42).unwrap();
        w.enable_food_temperature().unwrap();
    }
    w.enable_vehicles(cars, calendar).unwrap();
    if cold {
        w.enable_vehicle_refrigeration().unwrap();
    }
    w
}

/// The lot, populated with `seed`.
fn lot(cars: &VehicleCatalog, seed: u64) -> World<'static> {
    let mut w = game(cars, Some(Wave::CURRENT), false);
    assert_eq!(w.populate_vehicles("lot", seed).unwrap(), [1]);
    w
}

fn names(w: &World<'_>) -> Vec<String> {
    let cargo = &w.vehicle(1).unwrap().cargo;
    cargo
        .iter()
        .map(|&id| w.item_id(w.cargo_item(id).unwrap().kind).to_owned())
        .collect()
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn resume(mut fresh: World<'static>, w: &World<'_>) -> World<'static> {
    fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(w)).unwrap(), |_| Ok(map()))
        .unwrap();
    assert_eq!(bytes(w), bytes(&fresh));
    fresh
}

/// Check every loot row against a compartment on its own deck. The cargo
/// ship has holds at the same coordinates on different decks, so checking
/// the lowest deck alone could silently lose the upper cargo.
#[test]
fn every_row_of_the_checkout_is_read() {
    let cars = data().vehicle_catalog().unwrap();
    let (mut models, mut rows, mut items, mut groups, mut neither) = (0, 0, 0, 0, 0);
    let (mut both, mut ammo, mut magazine) = (0, 0, 0);
    let mut ship_rows = [0; 3];
    for (id, prototype) in cars.prototypes() {
        let loot = prototype.loot().unwrap();
        models += usize::from(!loot.is_empty());
        for entry in loot {
            rows += 1;
            items += usize::from(!entry.items.is_empty());
            groups += usize::from(!entry.groups.is_empty());
            both += usize::from(!entry.items.is_empty() && !entry.groups.is_empty());
            ammo += usize::from(entry.ammo > 0);
            magazine += usize::from(entry.magazine > 0);
            if entry.items.is_empty() && entry.groups.is_empty() {
                neither += 1;
                assert_eq!(id, "animalctrl");
            }
            assert!(entry.items.iter().all(|i| data().has_item(i)), "{id}");
            // All checkout prototypes start at z = 0.
            let level = u8::try_from(entry.z).unwrap();
            if id == "cargo_ship" {
                ship_rows[usize::from(level)] += 1;
            }
            assert!(
                prototype
                    .deck(level)
                    .iter()
                    .any(|m| m.offset == entry.offset
                        && cars.parts()[&m.part].flags.contains("CARGO")),
                "{id} deck {level} {:?}",
                entry.offset
            );
        }
    }
    assert_eq!(ship_rows, [13, 12, 4]);
    assert_eq!((cars.prototypes().len(), models, rows), (268, 161, 1783));
    assert_eq!((items, groups, neither, both), (968, 812, 4, 1));
    assert_eq!((ammo, magazine), (49, 25));
}

/// A misspelled member is an error, a comment is not.
#[test]
fn an_unknown_loot_field_is_refused() {
    let mut bad = row(0, 0, 100, &["rag"]);
    bad["chanse"] = json!(5);
    let cars_bad = cars(json!([bad]), "10 L");
    assert!(cars_bad.prototypes()["car"].loot().is_err());
    let mut note = row(0, 0, 100, &["rag"]);
    note["//repeat"] = json!("x");
    assert!(cars(json!([note]), "10 L").prototypes()["car"]
        .loot()
        .is_ok());
}

/// A row passes when rng(1, 100) is not above its chance: of 2,000 rows of
/// 14 percent, 280 with a deviation of four times 15.5.
#[test]
fn the_chance_of_a_row() {
    let rows: Vec<_> = (0..2000).map(|_| row(0, 0, 14, &["rag"])).collect();
    let n = lot(&cars(json!(rows), "1000 L"), 3)
        .vehicle(1)
        .unwrap()
        .cargo
        .len();
    assert!((218..=342).contains(&n), "{n}");
    for (chance, count) in [(0, 0), (100, 20)] {
        let rows: Vec<_> = (0..20).map(|_| row(0, 0, chance, &["rag"])).collect();
        let w = lot(&cars(json!(rows), "100 L"), 3);
        assert_eq!(w.vehicle(1).unwrap().cargo.len(), count);
    }
}

/// All items of a row share one roll and keep their order.
#[test]
fn a_row_comes_together_or_not_at_all() {
    let rows: Vec<_> = (0..200)
        .map(|_| row(0, 0, 50, &["jack_small", "wheel"]))
        .collect();
    let got = names(&lot(&cars(json!(rows), "10000 L"), 5));
    assert!(got.len() > 100 && got.len() < 300);
    assert!(got.chunks(2).all(|c| c == ["jack_small", "wheel"]));
}

/// The explicit ids come before what the groups make, as in scuba_boat.
#[test]
fn ids_come_before_groups() {
    let mixed = json!({"x":0,"y":0,"chance":100,"items":["flotation_vest","waterwaymap"],
        "item_groups":["SUS_scuba_gear"]});
    let got = names(&lot(&cars(json!([mixed]), "1000 L"), 1));
    assert_eq!(got[..2], ["flotation_vest", "waterwaymap"]);
    assert!(got.len() > 2);
}

/// Each compartment of a refrigerating car remembers its own items. Without
/// refrigeration the list stays empty, as a save demands.
#[test]
fn items_lie_in_the_compartment_of_their_mount() {
    let rows = json!([row(0, 1, 100, &["rag"]), row(0, 0, 100, &["jack_small"])]);
    let cars = cars(rows, "100 L");
    for cold in [true, false] {
        let mut w = game(&cars, Some(Wave::CURRENT), cold);
        w.populate_vehicles("lot", 1).unwrap();
        let v = w.vehicle(1).unwrap();
        assert_eq!(v.cargo.len(), 2);
        let expected: &[usize] = if cold { &[1, 0] } else { &[] };
        assert_eq!(v.cargo_parts, expected);
        resume(game(&cars, Some(Wave::CURRENT), cold), &w);
    }
}

/// The same seed gives the same loot and the same save. Another seed does
/// not.
#[test]
fn the_seed_decides_the_loot() {
    let rows: Vec<_> = (0..30).map(|_| row(0, 0, 50, &["rag"])).collect();
    let cars = cars(json!(rows), "100 L");
    assert_eq!(bytes(&lot(&cars, 9)), bytes(&lot(&cars, 9)));
    assert_ne!(bytes(&lot(&cars, 9)), bytes(&lot(&cars, 10)));
}

/// Loot is made with its vehicle only: a visited lot gets nothing more, also
/// after the trunk was emptied and the game saved and loaded.
#[test]
fn a_visited_zone_gets_no_new_loot() {
    let rows = json!([row(0, 0, 100, &["rag"])]);
    let cars = cars(rows, "100 L");
    let mut w = lot(&cars, 1);
    let item = w.vehicle(1).unwrap().cargo[0];
    w.vehicle_action(1, VehicleAction::Retrieve(item)).unwrap();
    assert!(w.vehicle(1).unwrap().cargo.is_empty());
    let before = bytes(&w);
    assert!(w.populate_vehicles("lot", 1).unwrap().is_empty());
    assert_eq!(bytes(&w), before);
    let mut copy = resume(game(&cars, Some(Wave::CURRENT), false), &w);
    assert!(copy.populate_vehicles("lot", 1).unwrap().is_empty());
    assert_eq!(bytes(&copy), before);
}

/// The loot of a released save and of an earlier rule set is none: the same
/// ids, the same fingerprint and the same later save whether the model has
/// `items` or not.
#[test]
fn earlier_campaigns_stay_without_loot() {
    let filled = cars(json!([row(0, 0, 100, &["rag"])]), "100 L");
    let bare = cars(json!([]), "100 L");
    for release in [None, Some("0.207.0"), Some("0.208.0"), Some("0.209.0")] {
        let wave = release.and_then(Wave::of_release);
        assert_eq!(release.is_none(), wave.is_none());
        let visit = |cars: &VehicleCatalog| {
            let w = game(cars, wave, false);
            let mut w = resume(game(cars, wave, false), &w);
            w.populate_vehicles("lot", 1).unwrap();
            assert!(w.vehicle(1).unwrap().cargo.is_empty(), "{release:?}");
            bytes(&w)
        };
        assert_eq!(visit(&filled), visit(&bare), "{release:?}");
    }
}

/// The catalog fingerprint of a game with loot covers `items`, so changed
/// data refuses the save.
#[test]
fn changed_loot_data_refuses_the_save() {
    let w = lot(&cars(json!([row(0, 0, 100, &["rag"])]), "100 L"), 1);
    let changed = cars(json!([row(0, 0, 99, &["rag"])]), "100 L");
    let mut fresh = game(&changed, Some(Wave::CURRENT), false);
    assert!(fresh
        .restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |_| Ok(map()))
        .is_err());
}

/// The client's roadside car takes this path: a blocked place gives nothing,
/// a free one a filled car, an unknown model is an error.
#[test]
fn a_stocked_spawn() {
    let cars = cars(json!([row(0, 0, 100, &["rag"])]), "100 L");
    let mut w = game(&cars, Some(Wave::CURRENT), false);
    let at = Point { x: 8, y: 8 };
    let id = w
        .spawn_stocked_vehicle("car", at, Direction::East, 0, 1)
        .unwrap()
        .unwrap();
    assert_eq!(w.vehicle(id).unwrap().cargo.len(), 1);
    assert_eq!(
        w.spawn_stocked_vehicle("car", at, Direction::East, 0, 1)
            .unwrap(),
        None
    );
    assert!(w
        .spawn_stocked_vehicle("missing", at, Direction::East, 0, 1)
        .is_err());
}

/// A campaign with the rules that change what a save accepts for guns,
/// clothes and food.
fn armed(cars: &VehicleCatalog) -> World<'static> {
    let mut w = map();
    w.enable_wave(Wave::CURRENT).unwrap();
    w.prepare_gun_mods().unwrap();
    w.prepare_advanced_gun_mods().unwrap();
    w.prepare_burst_fire().unwrap();
    w.prepare_gun_reliability().unwrap();
    w.enable_repair_outcomes(7).unwrap();
    w.enable_tailoring_adjustments().unwrap();
    w.prepare_gun_maintenance().unwrap();
    w.prepare_gun_wear().unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_needs().unwrap();
    w.enable_vehicles(cars, Calendar::default()).unwrap();
    w
}

/// Every kind of loot state is ordinary cargo: loaded guns, belts and tanks,
/// charged tools, sealed cans, bottles, worn and fitted group items. A save
/// in the middle keeps them byte for byte, and they come out as they were.
#[test]
fn every_loaded_state_survives_a_save() {
    let items = json!([
        {"x":0,"y":0,"chance":100,"ammo":100,"magazine":100,
         "items":["m4a1","m9","m1014","belt308","belt50","lighter","gas_insecticidal",
                  "cola","vodka","9mm","bandages","jack_small"]},
        {"x":0,"y":1,"chance":100,"item_groups":["SUS_scuba_gear","nested_m9","guns_cop",
                  "farming_tools","car_misc","trash","trash"]}
    ]);
    let cars = cars(items, "1000 L");
    for seed in 0..4 {
        let mut w = armed(&cars);
        w.populate_vehicles("lot", seed).unwrap();
        let cargo = w.vehicle(1).unwrap().cargo.clone();
        assert!(cargo.len() > 12, "{}", cargo.len());
        let mut copy = resume(armed(&cars), &w);
        for id in cargo {
            let before = (w.cargo_item(id), w.cargo_contents(id));
            assert_eq!((copy.cargo_item(id), copy.cargo_contents(id)), before);
            copy.vehicle_action(1, VehicleAction::Retrieve(id)).unwrap();
            assert_eq!(copy.instance(id).map(|i| i.kind), before.0.map(|i| i.kind));
        }
    }
}

/// Two-square and three-square cars whose compartments can be told apart,
/// with the vehicles that the lot asks for.
fn colliding(requests: Value) -> VehicleCatalog {
    let parts = |xs: &[i16]| {
        let list: Vec<_> = xs
            .iter()
            .flat_map(|&x| ["frame", "trunk"].map(|part| json!({"x":x,"y":0,"part":part})))
            .collect();
        json!(list)
    };
    VehicleCatalog::from_json(
        &json!([
            {"type":"vehicle_part","id":"frame","item":"frame","location":"structure",
             "durability":40},
            {"type":"vehicle_part","id":"trunk","item":"frame","location":"center",
             "durability":40,"flags":["CARGO"],"size":"100 L"},
            {"type":"vehicle","id":"a","parts":parts(&[0, 1, 2]),
             "items":[row(0, 0, 100, &["rag"]), row(1, 0, 100, &["jack_small"])]},
            {"type":"vehicle","id":"b","parts":parts(&[0, 1, 2]),
             "items":[row(0, 0, 100, &["wrench"]), row(1, 0, 100, &["wheel"])]},
            {"type":"vehicle","id":"c","parts":parts(&[0, 1]),
             "items":[row(0, 0, 100, &["rag"])]},
            {"type":"mapgen","om_terrain":"lot","object":{"place_vehicles":requests}}
        ])
        .to_string(),
    )
    .unwrap()
}

fn request(vehicle: &str, x: u16, y: u16, rotation: i32) -> Value {
    json!({"vehicle":vehicle,"x":x,"y":y,"rotation":rotation,"chance":100,"status":0,"fuel":0})
}

/// The lot of `map()` with one square of another terrain.
fn blocked(terrain: &str, x: usize, y: usize) -> World<'static> {
    let mut rows = vec![vec!['.'; 20]; 20];
    rows[y][x] = '#';
    let rows: Vec<String> = rows.into_iter().map(|r| r.into_iter().collect()).collect();
    let spec: MapSpec = serde_json::from_value(
        json!({"rows":rows,"fill_ter":"t_pavement","terrain":{"#":terrain}}),
    )
    .unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap()
}

/// Populate `ground` with the cars, then save and load it.
fn collide(
    ground: impl Fn() -> World<'static>,
    cars: &VehicleCatalog,
    seed: u64,
    cold: bool,
) -> World<'static> {
    let game = || {
        let calendar = Calendar::new(45, 12, 30).unwrap();
        let mut w = ground();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        if cold {
            w.enable_needs().unwrap();
            w.enable_environment(calendar, 42).unwrap();
            w.enable_food_temperature().unwrap();
        }
        w.enable_settlement(calendar).unwrap();
        w.enable_vehicles(cars, calendar).unwrap();
        if cold {
            w.enable_vehicle_refrigeration().unwrap();
        }
        w
    };
    let visit = |seed| {
        let mut w = game();
        w.populate_vehicles("lot", seed).unwrap();
        w
    };
    // A broken wall of the start zone is part of the map that is made anew.
    let w = visit(seed);
    let mut copy = visit(seed);
    copy.restore_snapshot(&serde_json::from_slice(&bytes(&w)).unwrap(), |id| {
        panic!("no zone {id}")
    })
    .unwrap();
    assert_eq!(bytes(&w), bytes(&copy));
    copy
}

/// BN fills a car before it collides, so a wreck of two cars has the loot of
/// both. The duplicate compartment of the earlier car is removed where they
/// cross, and what it held falls within three squares.
#[test]
fn a_wreck_keeps_the_loot_of_both_cars() {
    let cars = colliding(json!([request("a", 5, 5, 0), request("b", 6, 4, 90)]));
    for cold in [false, true] {
        for seed in 0..4 {
            let w = collide(map, &cars, seed, cold);
            assert_eq!(w.vehicles().count(), 1);
            let mut held = names(&w);
            held.sort();
            assert_eq!(held, ["jack_small", "rag", "wrench"]);
            let ground: Vec<_> = w.instances().collect();
            assert_eq!(ground.len(), 1);
            assert_eq!(w.item_id(ground[0].kind), "wheel");
            let at = ground[0].position.unwrap();
            assert!(at.x.abs_diff(6) <= 3 && at.y.abs_diff(5) <= 3, "{at:?}");
            let v = w.vehicle(1).unwrap();
            assert_eq!(v.cargo_parts.len(), if cold { 3 } else { 0 });
        }
    }
}

/// A wall damages the car after it is filled: the item stays in a compartment
/// that breaks, through a save.
#[test]
fn a_broken_compartment_keeps_what_it_held() {
    let cars = colliding(json!([request("c", 5, 5, 0)]));
    for cold in [false, true] {
        let mut broken = 0;
        for seed in 0..40 {
            let w = collide(|| blocked("t_wall_wood", 6, 5), &cars, seed, cold);
            assert_eq!(names(&w), ["rag"], "{seed}");
            let v = w.vehicle(1).unwrap();
            let trunk = v
                .parts
                .iter()
                .find(|p| p.part == "trunk" && p.offset == [0, 0]);
            broken += usize::from(trunk.unwrap().hp == 0);
        }
        assert!(broken > 0);
    }
}

/// A wreck that cannot be placed takes both cars and their loot with it, and
/// leaves no item without a place.
#[test]
fn a_lost_wreck_takes_its_loot() {
    let cars = colliding(json!([request("a", 5, 4, 90), request("b", 5, 5, 0)]));
    let w = collide(|| blocked("t_water_dp", 7, 5), &cars, 1, false);
    assert_eq!(w.vehicles().count(), 0);
    assert_eq!(w.instances().count(), 0);
}

/// BN's replace_vehicle removes the car with its cargo and fills the new one.
#[cfg(feature = "lua")]
mod lua {
    use super::*;
    use crt_core::mods::ModIndex;

    fn modded() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
            ModIndex::discover(&root)
                .unwrap()
                .resolve_existing(&["gunchair"])
                .unwrap()
                .load_with_maps()
                .unwrap()
                .0
        })
    }

    fn room(data: &Catalog) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"}))
                .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// A start car with loot, as the client's roadside car has, is replaced
    /// by a gunchair. The game starts, the old loot is gone for good and the
    /// chair of a certain row has its own. A car placed later does too.
    #[test]
    fn a_replaced_vehicle_gets_the_loot_of_its_new_model() {
        let data = modded();
        let runtime = data.start_lua(&["gunchair"]).unwrap();
        let chairs = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"trunk","item":"frame","durability":40,
                 "flags":["CARGO"],"size":"100 L"},
                {"type":"vehicle","id":"car","parts":[{"x":0,"y":0,"part":"trunk"}],
                 "items":[{"x":0,"y":0,"chance":100,"items":["rag","rag"]}]},
                {"type":"vehicle","id":"swivel_chair","parts":[{"x":0,"y":0,"part":"trunk"}],
                 "items":[{"x":0,"y":0,"chance":100,"items":["jack_small"]}]},
                {"type":"mapgen","om_terrain":"lot","object":{"place_vehicles":[
                    {"vehicle":"car","x":20,"y":20,"chance":100,"status":0,"fuel":0}]}}
            ])
            .to_string(),
        )
        .unwrap();
        let mut w = room(data);
        w.enable_vehicles(&chairs, Calendar::default()).unwrap();
        w.spawn_stocked_vehicle("car", Point { x: 10, y: 10 }, Direction::East, 0, 1)
            .unwrap();
        assert_eq!(w.vehicle(1).unwrap().cargo.len(), 2);
        let old = w.vehicle(1).unwrap().cargo.clone();
        w.enable_lua(&runtime).unwrap();
        let only_jack = |w: &World<'_>, id: u32| {
            let v = w.vehicle(id).unwrap();
            assert_eq!((v.prototype.as_str(), v.cargo.len()), ("swivel_chair", 1));
            let kind = w.cargo_item(v.cargo[0]).unwrap().kind;
            assert_eq!(w.item_id(kind), "jack_small");
        };
        only_jack(&w, 1);
        assert!(old.iter().all(|&id| w.cargo_item(id).is_none()));
        assert!(w.instances().next().is_none());
        let later = w.populate_vehicles("lot", 1).unwrap();
        only_jack(&w, later[0]);
    }

    /// Let the real map hook expand two one-tile cars. Each replacement may
    /// reuse the old tiles, but a collision between new mounts must roll back
    /// the entire batch and leave both original cars in the tile index.
    #[test]
    fn replacement_batch_reuses_old_tiles_and_rejects_new_overlaps() {
        let data = modded();
        let runtime = data.start_lua(&["gunchair"]).unwrap();
        let cars = VehicleCatalog::from_json(
            &json!([
                {"type":"vehicle_part","id":"frame","item":"frame","durability":40},
                {"type":"vehicle","id":"car","parts":[{"x":0,"y":0,"part":"frame"}]},
                {"type":"vehicle","id":"swivel_chair","parts":[
                    {"x":0,"y":0,"part":"frame"},{"x":1,"y":0,"part":"frame"}]}
            ])
            .to_string(),
        )
        .unwrap();
        let at = |x| Point { x, y: 10 };
        let pair = |second| {
            let mut w = room(data);
            w.enable_vehicles(&cars, Calendar::default()).unwrap();
            for x in [10, second] {
                w.spawn_vehicle("car", at(x), Direction::East, 0).unwrap();
            }
            w
        };

        let mut spaced = pair(12);
        spaced.enable_lua(&runtime).unwrap();
        for (x, id) in [(10, 1), (11, 1), (12, 2), (13, 2)] {
            let vehicle = spaced.vehicle_at(at(x)).unwrap();
            assert_eq!(
                (vehicle.id, vehicle.prototype.as_str()),
                (id, "swivel_chair")
            );
        }

        let mut adjacent = pair(11);
        let before = serde_json::to_vec(&adjacent.snapshot().unwrap()).unwrap();
        assert!(adjacent.enable_lua(&runtime).is_err());
        assert_eq!(
            before,
            serde_json::to_vec(&adjacent.snapshot().unwrap()).unwrap()
        );
        for (x, id) in [(10, 1), (11, 2)] {
            let vehicle = adjacent.vehicle_at(at(x)).unwrap();
            assert_eq!((vehicle.id, vehicle.prototype.as_str()), (id, "car"));
        }
        assert!(adjacent.vehicle_at(at(12)).is_none());
    }

    /// The checkout car of the client with its real loot also starts.
    #[test]
    fn gunchair_starts_with_a_stocked_checkout_car() {
        let data = modded();
        let runtime = data.start_lua(&["gunchair"]).unwrap();
        let cars = data.vehicle_catalog().unwrap();
        let filled = (0..20).find_map(|seed| {
            let mut w = room(data);
            w.enable_vehicles(cars, Calendar::default()).unwrap();
            w.spawn_stocked_vehicle("car", Point { x: 12, y: 12 }, Direction::East, 0, seed)
                .unwrap();
            (!w.vehicle(1).unwrap().cargo.is_empty()).then_some(w)
        });
        let mut w = filled.expect("a car with loot");
        w.enable_lua(&runtime).unwrap();
        let v = w.vehicle(1).unwrap();
        assert_eq!((v.prototype.as_str(), v.cargo.len()), ("swivel_chair", 0));
    }

    /// BN runs the map hook for every new map, also for one without vehicles,
    /// with the loot rules on or off.
    #[test]
    fn the_map_hook_runs_on_a_map_without_vehicles() {
        let dir = std::env::temp_dir().join(format!("crt-vehicle_loot-{}", std::process::id()));
        for name in ["base", "hook"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::write(
            dir.join("base/modinfo.json"),
            r#"[{"type":"MOD_INFO","id":"base","name":"base","core":true},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("hook/modinfo.json"),
            r#"[{"type":"MOD_INFO","id":"hook","name":"hook","dependencies":["base"],
                 "lua_api_version":2}]"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("hook/preload.lua"),
            r#"game.add_hook("on_mapgen_postprocess", function() gdebug.log_info("map") end)"#,
        )
        .unwrap();
        let (data, _) = ModIndex::discover(&dir)
            .unwrap()
            .resolve(&["hook"])
            .unwrap()
            .load_with_maps()
            .unwrap();
        let runtime = data.start_lua(&["hook"]).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let none = VehicleCatalog::from_json(
            &json!([{"type":"mapgen","om_terrain":"lot","object":{}}]).to_string(),
        )
        .unwrap();
        for wave in [None, Some(Wave::CURRENT)] {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            if let Some(wave) = wave {
                w.enable_wave(wave).unwrap();
            }
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_vehicles(&none, Calendar::default()).unwrap();
            w.enable_lua(&runtime).unwrap();
            assert!(w.populate_vehicles("lot", 1).unwrap().is_empty());
            assert_eq!(w.lua_messages().collect::<Vec<_>>(), ["hook: map"]);
        }
    }
}
