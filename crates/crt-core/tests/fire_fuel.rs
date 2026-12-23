//! Fire burns items, furniture and terrain like BN `process_fields_in_submap`.
//! The expected numbers follow from BN's material `burn_data`. Every tile is
//! a roofed rock floor unless a test says otherwise, so no rain falls in.
use crt_core::{Calendar, Catalog, FieldKind::Fire, FieldKind::Smoke, MapSpec, Point, Wave, World};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const SECOND: u32 = 100;
const HERE: Point = Point { x: 4, y: 4 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// A 9 by 9 floor with the survivor in the first corner. `rows` are changes
/// around [`HERE`], written as a palette character for each square.
fn map(marks: &[(Point, char)]) -> World<'static> {
    let mut rows = vec![vec!['.'; 9]; 9];
    for &(p, mark) in marks {
        rows[usize::from(p.y)][usize::from(p.x)] = mark;
    }
    let rows: Vec<String> = rows.into_iter().map(String::from_iter).collect();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_rock_floor",
        "terrain": {".": "t_rock_floor", "W": "t_wall_wood", "F": "t_floor", "O": "t_open_air",
            "S": "t_wood_stairs_up", "C": "t_concrete", "D": "t_door_c", "T": "t_floor"},
        "furniture": {"b": "f_brazier", "t": "f_table", "c": "f_chair", "a": "f_ash",
            "k": "f_crate_c", "T": "f_table"},
    }))
    .unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn game(marks: &[(Point, char)], wave: Option<Wave>, seed: u64) -> World<'static> {
    let mut world = map(marks);
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    world.enable_settlement(Calendar::default()).unwrap();
    world.enable_environment(Calendar::default(), seed).unwrap();
    world
}

fn new(marks: &[(Point, char)]) -> World<'static> {
    game(marks, Some(Wave::CURRENT), 42)
}

/// A new game with a fire of `intensity` on [`HERE`] and `items` under it.
fn pyre(mark: char, intensity: u8, items: &[(&str, u32)]) -> World<'static> {
    let mut world = new(&[(HERE, mark)]);
    for &(id, count) in items {
        world.place_item_by_id(HERE, id, count).unwrap();
    }
    world.add_field(HERE, Fire, intensity).unwrap();
    world
}

fn pass(world: &mut World<'_>, seconds: u32) {
    world.advance_time(seconds * SECOND).unwrap();
}

fn held(world: &World<'_>, p: Point, id: &str) -> u32 {
    let ids = world
        .instances()
        .filter(|it| it.position == Some(p) && world.item_id(it.kind) == id);
    ids.map(|it| u32::from(world.pack_charges(it.id).unwrap_or(1)))
        .sum()
}

fn fire(world: &World<'_>, p: Point) -> (u8, i64) {
    let age = world.signed_field_age_at(p, Fire).unwrap_or(0);
    (world.field_at(p, Fire), age)
}

fn saved(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Reload `world` into a fresh game of the same map and seed.
fn reload(world: &World<'_>, mut fresh: World<'static>) -> World<'static> {
    fresh
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&fresh), saved(world));
    fresh
}

/// Paper is a stack that counts by charges: ten sheets give their fuel of 10
/// only once and are gone together. The fire then stores those seconds.
#[test]
fn paper_feeds_the_fire_once_as_one_stack() {
    for count in [1, 10] {
        let mut world = pyre('.', 1, &[("paper", count)]);
        pass(&mut world, 1);
        assert_eq!(held(&world, HERE, "paper"), count);
        assert_eq!(fire(&world, HERE), (1, 1));
        pass(&mut world, 1);
        assert_eq!(held(&world, HERE, "paper"), 0);
        assert_eq!(fire(&world, HERE), (1, -8), "{count} sheets");
    }
}

/// A small cardboard box of 1 l takes 10 damage a second and breaks at 12.
/// It is saved half burnt, and leaves one charge of ash for its 151 g.
#[test]
fn a_box_burns_down_over_two_seconds_and_leaves_ash() {
    let mut world = pyre('.', 1, &[("box_small", 1)]);
    pass(&mut world, 2);
    let id = world.instances().next().unwrap().id;
    assert_eq!(world.burnt(id), 10);
    assert_eq!(fire(&world, HERE), (1, -8));
    let mut fresh = new(&[(HERE, '.')]);
    fresh.place_item_by_id(HERE, "box_small", 1).unwrap();
    let mut loaded = reload(&world, fresh);
    assert_eq!(loaded.burnt(id), 10);
    for world in [&mut world, &mut loaded] {
        pass(world, 1);
        assert_eq!(held(world, HERE, "box_small"), 0);
        assert_eq!(held(world, HERE, "ash"), 1);
        assert_eq!(fire(world, HERE), (1, -17));
    }
    assert_eq!(saved(&loaded), saved(&world));
}

/// At most twice the intensity of items are destroyed in one second, so ten
/// cigarette boxes under a small fire take five seconds after the first.
#[test]
fn a_small_fire_destroys_two_items_a_second() {
    let mut world = pyre('.', 1, &[("box_cigarette", 10)]);
    pass(&mut world, 2);
    assert_eq!(held(&world, HERE, "box_cigarette"), 8);
    assert_eq!(fire(&world, HERE), (1, -18));
    pass(&mut world, 4);
    assert_eq!(held(&world, HERE, "box_cigarette"), 0);
    assert_eq!(fire(&world, HERE), (1, -94));
}

/// A log in a brazier burns as intensity 3 without volume: 3 s of fuel each
/// second. Below -3000 s the fire grows and keeps 600 s per new level. Both
/// ages are far below what older rules accept, so the save check is asked.
#[test]
fn stored_fuel_makes_a_fire_grow() {
    let mut world = pyre('b', 1, &[("log", 1)]);
    pass(&mut world, 600);
    assert_eq!(fire(&world, HERE), (1, -1197));
    let mut fresh = new(&[(HERE, 'b')]);
    fresh.place_item_by_id(HERE, "log", 1).unwrap();
    let mut loaded = reload(&world, fresh);
    for world in [&mut world, &mut loaded] {
        pass(world, 901);
        assert_eq!(fire(world, HERE), (1, -2999));
        pass(world, 1);
        assert_eq!(fire(world, HERE), (2, -1801));
        assert_eq!(held(world, HERE, "log"), 1);
    }
    assert_eq!(saved(&loaded), saved(&world));
}

/// Petrol gives 300 s of fuel times the 200 charges of its stack. A pack of
/// 250 charges gives it once, and the fire grows at once.
#[test]
fn petrol_is_a_great_store_of_fuel() {
    let mut world = pyre('.', 1, &[("gasoline", 1)]);
    pass(&mut world, 2);
    assert_eq!(held(&world, HERE, "gasoline"), 0);
    assert_eq!(fire(&world, HERE), (2, -58_798));
}

/// A sealed tile keeps its items out of the fire, unless it also lets fields
/// reach them.
#[test]
fn a_sealed_tile_protects_its_items() {
    for (mark, left) in [('a', 1), ('k', 0)] {
        let mut world = pyre(mark, 1, &[("paper", 1)]);
        pass(&mut world, 2);
        assert_eq!(held(&world, HERE, "paper"), left, "{mark}");
    }
}

/// Fifty charges of charcoal in a brazier lose one charge each second.
#[test]
fn charcoal_burns_one_charge_a_second() {
    let mut world = pyre('b', 1, &[("charcoal", 1)]);
    pass(&mut world, 11);
    assert_eq!(held(&world, HERE, "charcoal"), 40);
    assert_eq!(fire(&world, HERE), (1, -289));
    let mut fresh = new(&[(HERE, 'b')]);
    fresh.place_item_by_id(HERE, "charcoal", 1).unwrap();
    let loaded = reload(&world, fresh);
    assert_eq!(held(&loaded, HERE, "charcoal"), 40);
}

/// Glass only breaks in a fire of intensity 3 and leaves two shards.
#[test]
fn a_hot_fire_breaks_a_bottle() {
    let mut world = pyre('.', 1, &[("bottle_glass", 1)]);
    pass(&mut world, 20);
    assert_eq!(held(&world, HERE, "bottle_glass"), 1);
    let mut world = pyre('.', 3, &[("bottle_glass", 1)]);
    pass(&mut world, 2);
    assert_eq!(held(&world, HERE, "bottle_glass"), 0);
    assert_eq!(held(&world, HERE, "glass_shard"), 2);
}

fn terrain<'w>(world: &'w World<'_>, p: Point) -> &'w str {
    &world.map().at(p).unwrap().terrain.id
}

fn furniture<'w>(world: &'w World<'_>, p: Point) -> Option<&'w str> {
    world.map().at(p).unwrap().furniture.map(|f| f.id.as_str())
}

/// A wooden wall under a fire of intensity 2 goes in one second of a hundred
/// and leaves dirt. A fire of intensity 1 never takes a tile.
#[test]
fn a_wooden_wall_burns_to_dirt() {
    let mut times = Vec::new();
    for seed in 1..=40 {
        let mut world = game(&[(HERE, 'W')], Some(Wave::CURRENT), seed);
        world.add_field(HERE, Fire, 2).unwrap();
        let mut seconds = 0;
        while terrain(&world, HERE) == "t_wall_wood" {
            pass(&mut world, 5);
            seconds += 5;
            assert!(seconds < 1000, "{seed}");
        }
        assert_eq!(terrain(&world, HERE), "t_dirt");
        times.push(seconds);
    }
    times.sort_unstable();
    assert!((40..=110).contains(&times[20]), "{times:?}");
    let mut world = pyre('W', 1, &[]);
    pass(&mut world, 500);
    assert_eq!(terrain(&world, HERE), "t_wall_wood");
}

/// Furniture burns first and the floor below it stays. An ash chair turns to
/// a heap of ash. The burnt tiles are the same after a reload.
#[test]
fn furniture_burns_before_the_floor() {
    for (mark, left) in [('t', None), ('c', Some("f_ash"))] {
        let mut world = game(&[(HERE, mark)], Some(Wave::CURRENT), 7);
        world.add_field(HERE, Fire, 3).unwrap();
        let before = furniture(&world, HERE).map(str::to_owned);
        while furniture(&world, HERE).map(str::to_owned) == before {
            pass(&mut world, 1);
        }
        assert_eq!(furniture(&world, HERE), left);
        assert_eq!(terrain(&world, HERE), "t_rock_floor");
        reload(&world, game(&[(HERE, mark)], Some(Wave::CURRENT), 7));
    }
}

/// BN's fire makes no smoke, in the open and in a brazier. Older games keep
/// their one plume a minute.
#[test]
fn a_new_fire_makes_no_smoke() {
    for mark in ['.', 'b'] {
        for wave in [Wave::CURRENT, Wave::of_release("0.209.0").unwrap()] {
            let mut world = game(&[(HERE, mark)], Some(wave), 3);
            world.add_field(HERE, Fire, 1).unwrap();
            pass(&mut world, 61);
            let smoke = world.field_at(HERE, Smoke);
            assert_eq!(smoke > 0, wave != Wave::CURRENT, "{mark}");
        }
    }
}

/// A bare fire loses a level only when two dice of its age pass 1800, so never
/// before second 901 and surely before second 1300.
#[test]
fn a_bare_fire_dies_by_the_half_life_roll() {
    for seed in 1..=20 {
        let mut world = game(&[], Some(Wave::CURRENT), seed);
        world.add_field(HERE, Fire, 1).unwrap();
        pass(&mut world, 900);
        assert_eq!(fire(&world, HERE), (1, 900), "{seed}");
        pass(&mut world, 400);
        assert_eq!(world.field_at(HERE, Fire), 0, "{seed}");
    }
}

/// Adding fire to a burning tile does not raise it: BN stacks fire by time.
#[test]
fn more_fire_is_more_fuel() {
    let mut world = pyre('.', 2, &[]);
    pass(&mut world, 100);
    world.add_field(HERE, Fire, 1).unwrap();
    assert_eq!(fire(&world, HERE), (2, -1700));
}

/// A room with a wall, a chair and supplies ends the same after one long wait
/// and after many short ones, also with a reload in the middle.
#[test]
fn the_length_of_a_wait_changes_nothing() {
    let marks = [
        (HERE, 'c'),
        (Point { x: 5, y: 4 }, 'W'),
        (Point { x: 3, y: 4 }, 'F'),
    ];
    let new = || {
        let mut world = game(&marks, Some(Wave::CURRENT), 11);
        for (id, count) in [("box_small", 3), ("2x4", 4), ("gasoline", 1)] {
            world.place_item_by_id(HERE, id, count).unwrap();
        }
        world.add_field(HERE, Fire, 2).unwrap();
        world
    };
    let mut long = new();
    pass(&mut long, 400);
    let mut short = new();
    for _ in 0..200 {
        pass(&mut short, 1);
    }
    let mut short = reload(&short, new());
    for _ in 0..200 {
        pass(&mut short, 1);
    }
    assert_eq!(saved(&long), saved(&short));
}

/// Games of earlier releases keep their fire: items stay, tiles stay, the age
/// follows the exact half-life, and a record of burning is refused.
#[test]
fn an_earlier_campaign_is_unchanged() {
    let waves = [
        None,
        Wave::of_release("0.207.0"),
        Wave::of_release("0.208.0"),
        Wave::of_release("0.209.0"),
    ];
    for wave in waves {
        let new = || {
            let mut world = game(&[(HERE, 'W')], wave, 5);
            world
                .place_item_by_id(Point { x: 2, y: 2 }, "paper", 1)
                .unwrap();
            world
        };
        let mut world = new();
        world.add_field(Point { x: 2, y: 2 }, Fire, 1).unwrap();
        world.add_field(HERE, Fire, 1).unwrap();
        pass(&mut world, 600);
        let mut world = reload(&world, new());
        assert_eq!(held(&world, Point { x: 2, y: 2 }, "paper"), 1, "{wave:?}");
        assert_eq!(terrain(&world, HERE), "t_wall_wood");
        assert_eq!(fire(&world, HERE), (1, 600));
        if wave.is_some() {
            let id = world.instances().next().unwrap().id;
            let burn = |state: &mut crt_core::character::NativeItemState| state.burnt = 1;
            assert!(world.update_item_state(id, burn).is_err());
        }
    }
}

/// A layered game with a second floor `id` that the survivor has visited.
fn floors(here: char, id: &str, there: char) -> World<'static> {
    let mut world = map(&[(HERE, here)]);
    world.enable_wave(Wave::CURRENT).unwrap();
    world.enable_senses(Calendar::default()).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world.enable_environment(Calendar::default(), 42).unwrap();
    world.enable_layered_floors(None).unwrap();
    let start = Point { x: 0, y: 0 };
    world
        .enter_zone_at(id, Some(map(&[(HERE, there)])), start)
        .unwrap();
    world.enter_zone_at("valley", None, start).unwrap();
    world
}

const UPPER: &str = "level/0/0/1";
const LOWER: &str = "level/0/0/-1";

/// The fire that a floor without the survivor holds on [`HERE`].
fn parked(world: &World<'_>, id: &str) -> Value {
    saved(world)["environment"]["parked"][id]["40"]["fd_fire"].clone()
}

/// A fire of intensity 3 lights the tile above when that is open or burns.
/// Under a roof the new fire is a newborn and then loses two seconds and gains
/// one in each second. Open air is in the rain, which adds to its age.
#[test]
fn a_great_fire_rises() {
    for (there, rises) in [('O', true), ('W', true), ('.', false)] {
        let mut world = floors('.', UPPER, there);
        world.add_field(HERE, Fire, 3).unwrap();
        pass(&mut world, 10);
        let above = parked(&world, UPPER);
        assert_eq!(above["intensity"] == 1, rises, "{there} {above}");
        if there == 'W' {
            assert_eq!(above["age"], -8);
        }
    }
}

/// A fire on open air falls to the visited floor below and loses a level.
/// Without such a floor nothing changes.
#[test]
fn a_fire_on_open_air_falls() {
    let mut world = floors('O', LOWER, '.');
    world.add_field(HERE, Fire, 2).unwrap();
    // A newborn fire in dry weather waits one second before it acts.
    while world.field_at(HERE, Fire) == 2 {
        pass(&mut world, 1);
    }
    assert_eq!(world.field_at(HERE, Fire), 1);
    assert_eq!(parked(&world, LOWER)["intensity"], 1);
    let mut world = floors('O', UPPER, '.');
    world.add_field(HERE, Fire, 2).unwrap();
    pass(&mut world, 20);
    assert_eq!(world.field_at(HERE, Fire), 2);
}

/// A burnt wall that carried a roof brings nothing down: the floor above,
/// what lies on it and the ground stay as BN leaves them.
#[test]
fn a_burnt_wall_brings_nothing_down() {
    let mut world = floors('W', UPPER, '.');
    world
        .enter_zone_at(UPPER, None, Point { x: 0, y: 0 })
        .unwrap();
    world.place_item_by_id(HERE, "rock", 1).unwrap();
    world
        .enter_zone_at("valley", None, Point { x: 0, y: 0 })
        .unwrap();
    world.add_field(HERE, Fire, 2).unwrap();
    let hp = world.hp();
    while terrain(&world, HERE) == "t_wall_wood" {
        pass(&mut world, 10);
    }
    assert_eq!(terrain(&world, HERE), "t_dirt");
    assert!(world.items_at(HERE).is_empty());
    assert_eq!(world.hp(), hp);
    world
        .enter_zone_at(UPPER, None, Point { x: 0, y: 0 })
        .unwrap();
    assert_eq!(terrain(&world, HERE), "t_rock_floor");
    assert_eq!(held(&world, HERE, "rock"), 1);
}

/// Wooden stairs feed a fire but stay, so that the floors keep their link.
/// BN would burn them to dirt.
#[test]
fn stairs_burn_but_stay() {
    // Stairs have no roof, so bare concrete in the same rain is the control.
    let mut world = pyre('S', 1, &[]);
    let mut bare = pyre('C', 1, &[]);
    pass(&mut world, 5);
    pass(&mut bare, 5);
    assert!(fire(&world, HERE).1 + 10 < fire(&bare, HERE).1);
    pass(&mut world, 3000);
    assert_eq!(terrain(&world, HERE), "t_wood_stairs_up");
}

/// A puddle of oil beside a small fire catches at once. The old fire gets a
/// minute older, and the new fire on a later tile still ages in this second.
/// Wood beside a fire of intensity 1 never catches.
#[test]
fn a_small_fire_spreads_only_into_fuel() {
    let east = Point { x: 5, y: 4 };
    let mut world = pyre('.', 1, &[]);
    world.place_field(east, "fd_oil", 1).unwrap();
    pass(&mut world, 2);
    assert_eq!(fire(&world, HERE), (1, 62));
    assert_eq!(fire(&world, east), (2, 1));
    let mut world = game(&[(east, 'W')], Some(Wave::CURRENT), 1);
    world.add_field(HERE, Fire, 1).unwrap();
    pass(&mut world, 900);
    assert_eq!(world.field_at(east, Fire), 0);
}

/// A fire of intensity 2 lights a wooden wall beside it: 9 in a hundred
/// each second.
#[test]
fn a_fire_lights_wood_beside_it() {
    let east = Point { x: 5, y: 4 };
    let mut times: Vec<u32> = (1..=40)
        .map(|seed| {
            let mut world = game(&[(east, 'W')], Some(Wave::CURRENT), seed);
            world.add_field(HERE, Fire, 2).unwrap();
            let mut seconds = 0;
            while world.field_at(east, Fire) == 0 {
                pass(&mut world, 1);
                seconds += 1;
                assert!(seconds < 500, "{seed}");
            }
            seconds
        })
        .collect();
    times.sort_unstable();
    assert!((4..=13).contains(&times[20]), "{times:?}");
}

/// A checkpoint keeps the age of stored fuel as far as BN's integers reach.
#[test]
fn a_fire_age_outside_the_range_is_refused() {
    let world = pyre('.', 1, &[]);
    let mut snapshot = saved(&world);
    snapshot["environment"]["here"]["40"]["fd_fire"]["age"] = json!(-2_147_483_649_i64);
    let snapshot = serde_json::from_value(snapshot).unwrap();
    let mut fresh = new(&[(HERE, '.')]);
    assert!(fresh
        .restore_snapshot(&snapshot, |_| unreachable!())
        .is_err());
}

/// A bottle that burns lets its water out. The water stays on the tile and
/// keeps its amount.
#[test]
fn a_burnt_bottle_spills_its_liquid() {
    let filled = || {
        let mut world = new(&[(HERE, 'b')]);
        world.place_item_by_id(HERE, "bottle_plastic", 1).unwrap();
        let bottle = world.instances().next().unwrap().id;
        let water = data().item_kind("water_clean").unwrap();
        world.place_liquid(bottle, water, 2).unwrap();
        (world, bottle)
    };
    let (mut world, bottle) = filled();
    world.add_field(HERE, Fire, 2).unwrap();
    let mut seconds = 0;
    while world.instance(bottle).is_some() {
        pass(&mut world, 1);
        seconds += 1;
        assert!(seconds < 100);
    }
    assert_eq!(held(&world, HERE, "water_clean"), 2);
    reload(&world, filled().0);
}

/// A game with vehicles, a folding frame beside the survivor and no fire yet.
fn garage() -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(20); 20], "fill_ter": "t_rock_floor",
        "terrain": {".": "t_rock_floor"},
    }))
    .unwrap();
    let start = Point { x: 9, y: 10 };
    let mut world = World::new(spec.build(data()).unwrap(), start).unwrap();
    world.set_manual_pickup(true);
    world
        .set_survivor(crt_core::Survivor::new(data()))
        .unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
        .enable_vehicles(data().vehicle_catalog().unwrap(), Calendar::default())
        .unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world.enable_vehicle_assembly().unwrap();
    world.enable_environment(Calendar::default(), 4).unwrap();
    world
        .place_single_by_id(Point { x: 8, y: 9 }, "foldframe")
        .unwrap();
    world
}

/// A folded vehicle is all in its package, as in BN, so it burns with it. The
/// vehicle record then belongs to no item, and the game still saves and loads.
#[test]
fn a_burnt_package_takes_its_vehicle() {
    let mut world = garage();
    let recipes = data().recipe_catalog().unwrap();
    let (id, _) = world
        .build_vehicle(
            Point { x: 10, y: 9 },
            "folding_frame",
            recipes,
            &Default::default(),
        )
        .unwrap();
    let item = world.fold_vehicle(id).unwrap().produced[0];
    let at = world.instance(item).unwrap().position.unwrap();
    world.add_field(at, Fire, 1).unwrap();
    pass(&mut world, 2);
    assert!(world.instance(item).is_none());
    let loaded = reload(&world, garage());
    assert!(loaded.folded_vehicles().next().is_none());
    assert!(loaded.vehicles().next().is_none());
}

/// Petrol is no food and keeps no age. After some time with needs, a burnt
/// bottle spills it, and the game still saves and loads.
#[test]
fn a_burnt_bottle_spills_petrol_that_loads() {
    let filled = || {
        let mut world = map(&[(HERE, 'b')]);
        world
            .set_survivor(crt_core::Survivor::new(data()))
            .unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_needs().unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world
            .enable_environment(Calendar::default(), 42)
            .unwrap();
        world.place_item_by_id(HERE, "bottle_plastic", 1).unwrap();
        world
    };
    let mut world = filled();
    pass(&mut world, 3);
    let bottle = world.instances().next().unwrap().id;
    let petrol = data().item_kind("gasoline").unwrap();
    world.place_liquid(bottle, petrol, 2).unwrap();
    world.add_field(HERE, Fire, 2).unwrap();
    while world.instance(bottle).is_some() {
        pass(&mut world, 1);
    }
    assert!(world.instances().any(|it| it.kind == petrol));
    reload(&world, filled());
}

/// BN `weight(false)` leaves the rounds out of a magazine that is in no gun,
/// so its 181 g of plastic and steel make one charge of scrap, loaded or not.
/// The rounds fall out whole.
#[test]
fn a_burnt_magazine_leaves_scrap_for_its_own_mass() {
    for rounds in [false, true] {
        let mut world = map(&[]);
        world
            .set_survivor(crt_core::Survivor::new(data()))
            .unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_environment(Calendar::default(), 42).unwrap();
        let item = |id| data().item_kind(id).unwrap();
        // The rounds go into the magazine through a rifle.
        let rifle = world.give_starting_item(item("m4a1")).unwrap();
        let magazine = world.give_starting_item(item("stanag40")).unwrap();
        if rounds {
            world.give_starting_item(item("223")).unwrap();
            world.wield_starting_item(rifle).unwrap();
            for action in [crt_core::Action::Reload, crt_core::Action::Unload] {
                world.apply(action);
            }
        }
        let loaded = world.magazine_load(magazine).map_or(0, |(_, n)| n);
        assert_eq!(loaded > 0, rounds);
        world.apply(crt_core::Action::Drop {
            id: magazine,
            count: 1,
            position: Point { x: 1, y: 1 },
        });
        let at = world.instance(magazine).unwrap().position.unwrap();
        world.add_field(at, Fire, 3).unwrap();
        for _ in 0..100 {
            if world.instance(magazine).is_none() {
                break;
            }
            pass(&mut world, 1);
        }
        assert!(world.instance(magazine).is_none());
        assert_eq!(held(&world, at, "scrap"), 1, "{loaded}");
        if rounds {
            assert_eq!(held(&world, at, "223"), u32::from(loaded));
        }
    }
}

/// The first seed whose first minute rains on an open tile.
fn rainy_seed(make: impl Fn(u64) -> World<'static>) -> u64 {
    (1..500)
        .find(|&seed| {
            let weather = make(seed);
            let weather = weather.weather().unwrap();
            weather.rain && weather.precipitation > 0
        })
        .expect("a rainy start")
}

/// BN applies the rain to the fires that are there when the second begins. A
/// fire that a puddle catches from in this second stays a newborn until the
/// next, also on a tile that comes later.
#[test]
fn rain_leaves_a_fire_of_this_second_alone() {
    let east = Point { x: 5, y: 4 };
    let make = |seed| game(&[(HERE, 'C'), (east, 'C')], Some(Wave::CURRENT), seed);
    let mut world = make(rainy_seed(make));
    world.add_field(HERE, Fire, 1).unwrap();
    pass(&mut world, 1);
    world.place_field(east, "fd_oil", 1).unwrap();
    pass(&mut world, 1);
    assert_eq!(fire(&world, east), (2, 1));
}

/// BN has no weather effects while the survivor is under water or below the
/// ground, so fires then age one second in each second, also in the rain.
#[test]
fn no_rain_falls_on_a_fire_under_water_or_below_ground() {
    let east = Point { x: 1, y: 0 };
    let dive = |seed| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".~.C"], "fill_ter": "t_dirt",
            "terrain": {".": "t_dirt", "~": "t_water_cube", "C": "t_concrete"},
        }))
        .unwrap();
        let mut world = World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
        world
            .set_survivor(crt_core::Survivor::new(data()))
            .unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_senses(Calendar::default()).unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_mobility(0).unwrap();
        world.enable_environment(Calendar::default(), seed).unwrap();
        world
    };
    let pyre = Point { x: 3, y: 0 };
    let mut world = dive(rainy_seed(dive));
    world.apply(crt_core::Action::Step(crt_core::Direction::East));
    assert_eq!(world.player(), east);
    assert!(world.oxygen().is_some());
    world.add_field(pyre, Fire, 1).unwrap();
    pass(&mut world, 10);
    assert_eq!(fire(&world, pyre), (1, 10));

    let make = |seed| {
        let mut world = map(&[(HERE, 'C')]);
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_senses(Calendar::default()).unwrap();
        world.enable_settlement(Calendar::default()).unwrap();
        world.enable_environment(Calendar::default(), seed).unwrap();
        world.enable_layered_floors(None).unwrap();
        world
    };
    let mut world = make(rainy_seed(make));
    world.add_field(HERE, Fire, 1).unwrap();
    let start = Point { x: 0, y: 0 };
    world
        .enter_zone_at(LOWER, Some(map(&[])), start)
        .unwrap();
    pass(&mut world, 10);
    assert_eq!(parked(&world, "valley")["age"], 10);
}

/// A table burns before the hard floor under it, and that floor stays. A hard
/// floor and an ash door without furniture burn to dirt.
#[test]
fn every_kind_of_fuel_burns_away() {
    let mut table = game(&[(HERE, 'T')], Some(Wave::CURRENT), 7);
    table.add_field(HERE, Fire, 3).unwrap();
    while furniture(&table, HERE).is_some() {
        pass(&mut table, 1);
    }
    assert_eq!(terrain(&table, HERE), "t_floor");
    let mut world = pyre('F', 3, &[]);
    assert_eq!(terrain(&world, HERE), "t_floor");
    let mut door = pyre('D', 3, &[]);
    for world in [&mut world, &mut door] {
        for _ in 0..3000 {
            pass(world, 1);
            if terrain(world, HERE) == "t_dirt" {
                break;
            }
            world.add_field(HERE, Fire, 3).unwrap();
        }
        assert_eq!(terrain(world, HERE), "t_dirt");
    }
}

/// Games of earlier releases keep the whole fire of their release: two great
/// fires, a brazier, smoke and gas, past the lifetime of 1800 s. The expected
/// rows were written by the build before this rule: the digest of the saved
/// fields and the random stream, then the three fires and the burning tiles.
/// The game is saved and loaded between the rows.
#[test]
fn an_earlier_release_keeps_its_fire_and_its_random_stream() {
    const SECONDS: [u32; 5] = [60, 540, 1199, 1, 700];
    const ROLLS: [u64; 5] = [
        16_018_280_527_254_738_365,
        14_840_295_269_943_729_896,
        11_456_322_941_359_542_758,
        13_119_664_816_846_880_335,
        2_596_968_368_137_013_781,
    ];
    const FIRES: [([u8; 3], usize); 5] = [
        ([3, 2, 2], 3),
        ([2, 2, 2], 4),
        ([1, 2, 2], 5),
        ([0, 1, 1], 4),
        ([0, 1, 1], 3),
    ];
    const OLDEST: [u64; 5] = [
        0x5a53_2bf1_4c62_2675,
        0x00d8_65a8_aeaa_ab79,
        0x4a9d_64bf_bd80_ea7f,
        0x7458_abfb_a0a1_e65d,
        0x1d1d_6f32_c219_a9bd,
    ];
    const LATER: [u64; 5] = [
        0x0c60_1a25_62c3_d747,
        0x98c2_ebde_574f_0ab3,
        0xb7ce_3cac_4d05_ca05,
        0x20a9_e7bc_7e24_c05f,
        0x4304_4860_8594_11bf,
    ];
    let releases = [
        (None, OLDEST),
        (Some("0.207.0"), OLDEST),
        (Some("0.208.0"), LATER),
        (Some("0.209.0"), LATER),
    ];
    let p = |x, y| Point { x, y };
    let blazes = [p(2, 2), p(1, 6), p(5, 4)];
    for (release, digests) in releases {
        let new = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": [".........", ".FFF.....", ".FWF.....", ".FFF.....", ".....b...",
                         ".........", ".CCC.....", ".........", "........."],
                "fill_ter": "t_rock_floor",
                "terrain": {".": "t_rock_floor", "F": "t_floor", "W": "t_wall_wood",
                            "C": "t_concrete", "b": "t_rock_floor"},
                "furniture": {"b": "f_brazier"},
            }))
            .unwrap();
            let mut world = World::new(spec.build(data()).unwrap(), p(0, 0)).unwrap();
            if let Some(release) = release {
                world
                    .enable_wave(Wave::of_release(release).unwrap())
                    .unwrap();
            }
            world.enable_settlement(Calendar::default()).unwrap();
            world.enable_environment(Calendar::default(), 5).unwrap();
            world
        };
        let mut world = new();
        for (at, kind, intensity) in [
            (blazes[0], Fire, 3),
            (blazes[1], Fire, 2),
            (blazes[2], Fire, 2),
            (p(7, 7), Smoke, 3),
            (p(7, 1), crt_core::FieldKind::ToxicGas, 3),
        ] {
            world.add_field(at, kind, intensity).unwrap();
        }
        for (row, seconds) in SECONDS.into_iter().enumerate() {
            pass(&mut world, seconds);
            let environment = &saved(&world)["environment"];
            let digest = environment
                .to_string()
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
                });
            let burning = (0..81)
                .filter(|i| world.field_at(p(i % 9, i / 9), Fire) > 0)
                .count();
            let fires = blazes.map(|at| world.field_at(at, Fire));
            assert_eq!(environment["rolls"], ROLLS[row], "{release:?} {row}");
            assert_eq!((fires, burning), FIRES[row], "{release:?} {row}");
            assert_eq!(digest, digests[row], "{release:?} {row}");
            world = reload(&world, new());
        }
    }
}
