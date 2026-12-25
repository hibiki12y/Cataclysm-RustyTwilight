//! Tidying, fetching and moving items, with the private calls that the multi
//! activities will use. A yard of 20 by 3 squares, a survivor with a backpack.
use super::fetch::{Bring, Errand, Supply};
use super::SURVIVOR_MARK;
use crate::{
    catalog::checkout,
    community::CommunityCatalog,
    crafting::{Component, Quality, Requirements},
    work::{Order, Target, Work, WorkEnd, Worker},
    Action, Calendar, Map, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn initial() -> World<'static> {
    let row = ".".repeat(20);
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[row, row, row],"fill_ter":"t_floor"})).unwrap();
    let map: Map<'static> = spec.build(checkout::data()).unwrap();
    let mut world = World::new(map, at(1, 1)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 2).unwrap();
    world.set_survivor(Survivor::new(checkout::data())).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world
}

fn dress(mut world: World<'static>) -> World<'static> {
    world.place_item_by_id(at(0, 1), "backpack", 1).unwrap();
    let pack = world.instances().next().unwrap().id;
    world.apply(Action::Pickup(pack));
    world.apply(Action::ToggleInstance(pack));
    world.set_manual_pickup(true);
    assert_eq!(world.load().storage_ml, 15_000);
    world
}

fn zone(world: &mut World, kind: &str, x: u16, y: u16) {
    world.add_loot_zone(kind, at(x, y), at(x, y)).unwrap();
}

/// Put one item on a square and return its id.
fn put(world: &mut World, id: &str, x: u16, y: u16) -> u64 {
    world.place_item_by_id(at(x, y), id, 1).unwrap();
    world.instances().map(|it| it.id).max().unwrap()
}

fn order(worker: Worker) -> Order {
    Order {
        worker,
        target: Target::Here,
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    }
}

fn walk_to(world: &mut World, x: u16) {
    while world.player().x < x {
        world.apply(Action::Step(crate::Direction::East));
    }
}

fn needs(parts: &[(&str, i32)], qualities: &[(&str, i16)]) -> Requirements {
    Requirements {
        components: parts
            .iter()
            .map(|&(id, count)| {
                vec![Component {
                    id: id.into(),
                    count,
                    recoverable: true,
                }]
            })
            .collect(),
        tools: Vec::new(),
        qualities: qualities
            .iter()
            .map(|&(id, level)| {
                vec![Quality {
                    id: id.into(),
                    level,
                    amount: 1,
                }]
            })
            .collect(),
    }
}

/// Why: a fetched item goes back to the unsorted zone for the cost of BN and
/// loses its mark. How: the hammer lies 5 squares from the zone.
#[test]
fn a_marked_item_goes_back_and_loses_its_mark() {
    let mut world = dress(initial());
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    let hammer = put(&mut world, "hammer", 9, 1);
    world.set_mark(hammer, Some(SURVIVOR_MARK.into()));
    walk_to(&mut world, 8);
    let report = world
        .start_work("tidy_up", order(Worker::Survivor), u32::MAX)
        .unwrap();
    assert_eq!((report.moves, report.end), (211, WorkEnd::Finished));
    assert_eq!(world.instance(hammer).unwrap().position, Some(at(4, 1)));
    assert_eq!(world.mark_on(hammer), None);
}

/// Why: an item of another name stays. How: only a mark of a stranger.
#[test]
fn the_mark_of_another_worker_is_left_alone() {
    let mut world = dress(initial());
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    let hammer = put(&mut world, "hammer", 9, 1);
    world.set_mark(hammer, Some("Ann".into()));
    assert!(world
        .start_work("tidy_up", order(Worker::Survivor), u32::MAX)
        .is_err());
    assert_eq!(world.instance(hammer).unwrap().position, Some(at(9, 1)));
}

/// Why: BN drops carried items for free. How: the survivor already stands
/// beside the only unsorted square, so the job takes no time.
#[test]
fn carried_items_drop_at_once_beside_the_zone() {
    let mut world = dress(initial());
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    let hammer = put(&mut world, "hammer", 4, 1);
    walk_to(&mut world, 5);
    world.apply(Action::Pickup(hammer));
    assert_eq!(world.instance(hammer).unwrap().position, None);
    world.set_mark(hammer, Some("Ann".into()));
    let clock = world.elapsed_moves();
    let report = world
        .start_work("tidy_up", order(Worker::Survivor), u32::MAX)
        .unwrap();
    assert_eq!((report.moves, report.end), (0, WorkEnd::Finished));
    assert_eq!(world.elapsed_moves(), clock);
    assert_eq!(world.instance(hammer).unwrap().position, Some(at(4, 1)));
}

/// Why: a delivery takes what BN lists, square by square, at the cost of BN.
/// How: two boards in two places and a hammer; only the last board that
/// completes the sum is listed first.
#[test]
fn a_delivery_brings_one_thing_at_a_time() {
    let mut world = dress(initial());
    zone(&mut world, "LOOT_WOOD", 10, 1);
    zone(&mut world, "LOOT_WOOD", 12, 1);
    zone(&mut world, "LOOT_WORKSHOP_TOOLS", 14, 1);
    let first = put(&mut world, "2x4", 10, 1);
    let second = put(&mut world, "2x4", 12, 1);
    let hammer = put(&mut world, "hammer", 14, 1);
    walk_to(&mut world, 2);
    let needs = needs(&[("2x4", 2)], &[("HAMMER", 2)]);
    let mut moves = Vec::new();
    for expected in [second, first, hammer] {
        let errand = Errand {
            worker: Worker::Survivor,
            needs: &needs,
            stand: at(2, 1),
            bring: Bring::Beside(at(2, 1)),
        };
        let Supply::Fetch(haul) = world.supply(&errand) else {
            panic!("nothing to fetch for {expected}");
        };
        assert_eq!(haul.item, expected);
        moves.push(world.haul_moves(&haul));
        world.bring(Worker::Survivor, &haul).unwrap();
        assert_eq!(world.mark_on(expected), Some(SURVIVOR_MARK));
    }
    assert_eq!(moves, [493, 434, 228]);
    let errand = Errand {
        worker: Worker::Survivor,
        needs: &needs,
        stand: at(2, 1),
        bring: Bring::Beside(at(2, 1)),
    };
    assert!(matches!(world.supply(&errand), Supply::Ready));
}

/// Why: without enough for the whole requirement BN moves nothing. How: one
/// board of two.
#[test]
fn a_missing_part_moves_nothing() {
    let mut world = dress(initial());
    zone(&mut world, "LOOT_WOOD", 10, 1);
    put(&mut world, "2x4", 10, 1);
    let needs = needs(&[("2x4", 2)], &[]);
    let errand = Errand {
        worker: Worker::Survivor,
        needs: &needs,
        stand: at(2, 1),
        bring: Bring::Beside(at(2, 1)),
    };
    let Supply::Missing(words) = world.supply(&errand) else {
        panic!("not missing");
    };
    assert_eq!(words.en, "Missing: 2 x plank");
    assert_eq!(world.items_at(at(10, 1)).len(), 1);
}

/// A town where residents can carry things: their items are stored items,
/// which need the vehicle rules.
fn town() -> World<'static> {
    let mut world = initial();
    let cars = checkout::data().vehicle_catalog().unwrap();
    world.enable_vehicles(cars, Calendar::default()).unwrap();
    world.enable_community(&people()).unwrap();
    world
}

fn people() -> CommunityCatalog {
    CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap()
}

/// Why: what a resident fetched must survive a save and go back again, with
/// no record of the job. How: a fetch by hand, a round trip, then tidy.
#[test]
fn what_a_resident_fetched_survives_a_save_and_goes_back() {
    let mut world = dress(town());
    zone(&mut world, "LOOT_WORKSHOP_TOOLS", 10, 1);
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    let hammer = put(&mut world, "hammer", 10, 1);
    let id = world.spawn_npc("guard", at(9, 1)).unwrap();
    // A resident without a bag has no room, so give the pockets of BN.
    world.place_item_by_id(at(8, 1), "backpack", 1).unwrap();
    let bag = world.instances().map(|it| it.id).max().unwrap();
    world.shelve(bag);
    let mut gear = world.npc_mut(id).gear.clone().unwrap_or_default();
    gear.worn.push(bag);
    world.npc_mut(id).gear = Some(gear);
    let needs = needs(&[], &[("HAMMER", 2)]);
    let worker = Worker::Resident(id);
    let errand = Errand {
        worker,
        needs: &needs,
        stand: at(9, 1),
        bring: Bring::Hand,
    };
    let Supply::Fetch(haul) = world.supply(&errand) else {
        panic!("nothing to fetch");
    };
    assert_eq!(world.haul_moves(&haul), 0);
    assert_eq!(world.bring(worker, &haul).unwrap(), Some(hammer));
    assert_eq!(world.fetched_by(id), [hammer]);
    assert!(matches!(world.supply(&errand), Supply::Ready));
    // The bag was only there for the room. Its place in no start gear would
    // not load.
    let gear = world.npc_mut(id).gear.as_mut().unwrap();
    gear.worn.retain(|&item| item != bag);
    world.items.cargo.remove(&bag);
    let saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    let mut fresh = town();
    fresh.set_manual_pickup(true);
    fresh
        .restore_snapshot(
            &serde_json::from_value(saved.clone()).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    let mut world = fresh;
    assert_eq!(
        serde_json::to_value(world.snapshot().unwrap()).unwrap(),
        saved
    );
    assert_eq!(world.fetched_by(id), [hammer]);
    let tidy = crate::work::Job::named("tidy_up").unwrap();
    let mut work = Work::new(&world, tidy, order(worker), &Default::default());
    let offer = world
        .work_offers(worker, &Target::Here)
        .into_iter()
        .find(|offer| offer.job.id == "tidy_up")
        .unwrap();
    work.total = offer.plan.unwrap().moves;
    (offer.job.start)(&mut world, &mut work).unwrap();
    while world.carry_on(&mut work, 100).unwrap().end != WorkEnd::Finished {}
    assert!(world.fetched_by(id).is_empty());
    assert_eq!(world.instance(hammer).unwrap().position, Some(at(4, 1)));
}

/// Why: materials go to the first free square at the stand, never to a work
/// square. How: the stand is busy, so the first neighbour is taken.
#[test]
fn materials_are_laid_beside_the_work_square() {
    let world = dress(initial());
    let worker = Worker::Survivor;
    assert_eq!(world.drop_spot(worker, at(2, 1), &[]), Some(at(2, 1)));
    let spot = world.drop_spot(worker, at(2, 1), &[at(2, 1)]).unwrap();
    assert_ne!(spot, at(2, 1));
    assert_eq!(spot.x.abs_diff(2).max(spot.y.abs_diff(1)), 1);
}

use super::fetch::Haul;
use crate::{Direction, FieldKind, WorldSnapshot};

/// A room of the given rows at noon with a backpack. '+' is a closed door and
/// '#' a wall.
fn bare(rows: &[&str]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows,
        "fill_ter": "t_floor",
        "terrain": {"+": "t_door_c", "#": "t_wall"},
    }))
    .unwrap();
    let mut world = World::new(spec.build(checkout::data()).unwrap(), at(0, 0)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 2).unwrap();
    world.set_survivor(Survivor::new(checkout::data())).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    // Vehicle cargo needs the rules of its compartments.
    world.enable_needs().unwrap();
    world.enable_food_temperature().unwrap();
    let cars = checkout::data().vehicle_catalog().unwrap();
    world.enable_vehicles(cars, Calendar::default()).unwrap();
    world.enable_vehicle_refrigeration().unwrap();
    world.set_manual_pickup(true);
    world
}

/// [`bare`] after the survivor put on the backpack.
fn room(rows: &[&str]) -> World<'static> {
    let mut world = bare(rows);
    world.place_item_by_id(at(1, 0), "backpack", 1).unwrap();
    let pack = world.instances().next().unwrap().id;
    world.apply(Action::Pickup(pack));
    world.apply(Action::ToggleInstance(pack));
    world.set_manual_pickup(true);
    world
}

const HALL: [&str; 3] = ["...................."; 3];

fn hall() -> World<'static> {
    room(&HALL)
}

fn run(world: &mut World, job: &str, budget: u32) -> crate::work::WorkReport {
    world
        .start_work(job, order(Worker::Survivor), budget)
        .unwrap()
}

fn state(world: &World) -> serde_json::Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn load(save: serde_json::Value, rows: &[&str]) -> anyhow::Result<World<'static>> {
    let save: WorldSnapshot = serde_json::from_value(save)?;
    let mut world = bare(rows);
    world.restore_snapshot(&save, |_| Ok(bare(rows)))?;
    Ok(world)
}

/// A trunk on wheels, which is a vehicle square with cargo.
fn cart(world: &mut World, x: u16, y: u16) -> u32 {
    world
        .spawn_vehicle("shopping_cart", at(x, y), Direction::East, 0)
        .unwrap()
}

fn stow(world: &mut World, id: &str, x: u16, y: u16) -> u64 {
    let item = put(world, id, x, y.saturating_add(1));
    let spot = super::super::items::Spot::Ground(at(x, y + 1));
    world.relocate(item, spot, at(x, y)).unwrap().unwrap()
}

/// Why: the second acceptance line. A disturbed job goes on when the enemy is
/// gone and ends like a job that nothing disturbed. How: a zombie appears
/// after the first stack and is removed again.
#[test]
fn a_disturbed_job_goes_on_and_ends_like_a_calm_one() {
    let yard = || {
        let mut world = hall();
        zone(&mut world, "LOOT_UNSORTED", 4, 1);
        zone(&mut world, "LOOT_UNSORTED", 4, 2);
        zone(&mut world, "LOOT_WOOD", 14, 1);
        put(&mut world, "stick", 4, 1);
        put(&mut world, "stick", 4, 2);
        world
    };
    let mut calm = yard();
    let whole = run(&mut calm, "sort_loot", u32::MAX);
    let mut world = yard();
    let first = run(&mut world, "sort_loot", 450).moves;
    world.spawn_monster(at(7, 2), "mon_zombie").unwrap();
    let disturbed = world.continue_work(u32::MAX).unwrap();
    assert_eq!(disturbed.end, WorkEnd::Disturbed);
    world.zombies.clear();
    let rest = world.continue_work(u32::MAX).unwrap();
    assert_eq!(rest.end, WorkEnd::Finished);
    assert_eq!(first + disturbed.moves + rest.moves, whole.moves);
    assert_eq!(world.items_at(at(14, 1)), calm.items_at(at(14, 1)));
    assert_eq!(world.player(), calm.player());
}

/// Why: a paused job belongs to its own floor, so its squares must not be
/// held against the map that the survivor stands on when saving. How: pause
/// on a wide map, cross to a small one, save and load.
#[test]
fn a_paused_job_loads_from_a_smaller_map() {
    for job in ["sort_loot", "tidy_up"] {
        let mut world = hall();
        zone(&mut world, "LOOT_UNSORTED", 9, 1);
        zone(&mut world, "LOOT_WOOD", 18, 1);
        let stick = put(&mut world, "stick", 9, 1);
        put(&mut world, "stick", 9, 1);
        if job == "tidy_up" {
            world.set_mark(stick, Some(SURVIVOR_MARK.into()));
        }
        run(&mut world, job, 150);
        let small = || plain(&["....."; 3]);
        world
            .enter_zone_at("small", Some(small()), at(1, 1))
            .unwrap();
        let save: WorldSnapshot = serde_json::from_value(state(&world)).unwrap();
        let mut fresh = bare(&HALL);
        fresh
            .restore_snapshot(&save, |id| {
                Ok(if id == "small" { small() } else { bare(&HALL) })
            })
            .unwrap_or_else(|e| panic!("{job}: {e:#}"));
    }
}

/// Why: a door is two actions on one square, which must not move the rest of
/// the route. How: two doors on the way to a source behind them, and a save
/// during the walk.
#[test]
fn a_route_through_doors_reaches_the_source() {
    let house = ["..+.+..#", "########", "........"];
    let mut world = room(&house);
    zone(&mut world, "LOOT_UNSORTED", 6, 0);
    zone(&mut world, "LOOT_WOOD", 5, 0);
    put(&mut world, "stick", 6, 0);
    assert_eq!(world.stand_for(Worker::Survivor, at(6, 0)), Some(at(5, 0)));
    run(&mut world, "sort_loot", 150);
    let mut world = load(state(&world), &house).unwrap();
    let report = world.continue_work(u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(world.items_at(at(5, 0)).len(), 1, "{:?}", report.said);
}

/// Why: an imported zone can reach beyond the loaded map. Its squares there
/// are neither sources nor destinations. How: make the map narrower than the
/// zones, so that a source and the wood zone lie just outside.
#[test]
fn squares_outside_the_map_are_no_part_of_sorting() {
    let mut world = hall();
    zone(&mut world, "LOOT_DUMP", 2, 2);
    world
        .add_loot_zone("LOOT_UNSORTED", at(8, 1), at(12, 1))
        .unwrap();
    zone(&mut world, "LOOT_WOOD", 10, 2);
    put(&mut world, "stick", 8, 1);
    world.map = plain(&["..........", "..........", ".........."]).map;
    run(&mut world, "sort_loot", 50);
    let notes = &world.current_work().unwrap().notes;
    let rest = notes["rest"].as_array().unwrap();
    assert!(rest.iter().all(|p| p["x"].as_u64() < Some(10)), "{rest:?}");
    let report = world.continue_work(u32::MAX).unwrap();
    assert_eq!(world.items_at(at(2, 2)).len(), 1, "{:?}", report.said);
}

/// A map of another zone, as a crossing brings it.
fn plain(rows: &[&str]) -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows": rows, "fill_ter": "t_floor"})).unwrap();
    World::new(spec.build(checkout::data()).unwrap(), at(0, 0)).unwrap()
}

/// Why: a vehicle square is closed to a walk, but its cargo is loot. How: a
/// cart five squares away.
#[test]
fn cargo_of_a_vehicle_is_sorted_from_beside() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 6, 1);
    zone(&mut world, "LOOT_WOOD", 12, 1);
    cart(&mut world, 6, 1);
    let stick = stow(&mut world, "stick", 6, 1);
    let report = run(&mut world, "sort_loot", u32::MAX);
    assert_eq!(
        world.instance(stick).and_then(|i| i.position),
        Some(at(12, 1)),
        "{:?}",
        report.said
    );
}

fn any(world: &World, id: u64) -> crate::ItemInstance {
    world.instance(id).or_else(|| world.cargo_item(id)).unwrap()
}

/// A pack of so many nails, split off a full one that lies out of the way.
fn nails(world: &mut World, count: u16, x: u16, y: u16) -> u64 {
    let full = put(world, "nail", 19, 0);
    let pack = world.divide_ground_pack(full, count).unwrap();
    let spot = super::super::items::Spot::Ground(at(19, 0));
    world.relocate(pack, spot, at(x, y)).unwrap().unwrap()
}

/// Why: BN brings only what the near squares lack, also out of cargo. How:
/// seven nails needed, three near, ten in the zone, on the ground and in a
/// cart.
#[test]
fn a_delivery_splits_off_what_is_missing() {
    for cargo in [false, true] {
        let mut world = hall();
        zone(&mut world, "LOOT_WOOD", 10, 1);
        let near = nails(&mut world, 3, 1, 1);
        let far = if cargo {
            cart(&mut world, 10, 1);
            // Also a pack on the ground, which BN lists the square by.
            put(&mut world, "nail", 10, 1);
            let pack = nails(&mut world, 10, 10, 2);
            let spot = super::super::items::Spot::Ground(at(10, 2));
            world.relocate(pack, spot, at(10, 1)).unwrap().unwrap()
        } else {
            nails(&mut world, 10, 10, 1)
        };
        assert_eq!(world.pack_charges_for(any(&world, near)), Some(3));
        let needs = needs(&[("nail", 7)], &[]);
        let errand = Errand {
            worker: Worker::Survivor,
            needs: &needs,
            stand: at(1, 1),
            bring: Bring::Beside(at(1, 1)),
        };
        let Supply::Fetch(haul) = world.supply(&errand) else {
            panic!("nothing to fetch");
        };
        assert_eq!((haul.item, haul.count), (far, 4), "cargo {cargo}");
        world.bring(Worker::Survivor, &haul).unwrap().unwrap();
        assert_eq!(world.pack_charges_for(any(&world, far)), Some(6));
        assert!(matches!(world.supply(&errand), Supply::Ready));
        load(state(&world), &HALL).unwrap();
    }
}

/// Why: a saved record with values that play cannot write is refused or
/// harmless. How: edit the save of a paused carry.
#[test]
fn a_record_that_play_cannot_write_is_refused() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 2, 1);
    zone(&mut world, "LOOT_WOOD", 12, 1);
    put(&mut world, "stick", 2, 1);
    run(&mut world, "sort_loot", 50);
    let good = state(&world).to_string();
    let record = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut save: serde_json::Value = serde_json::from_str(&good).unwrap();
        let work = find(&mut save, "notes").expect("a record");
        edit(work);
        load(save, &HALL)
    };
    assert!(record(&|_| ()).is_ok());
    assert!(record(&|work| {
        work["notes"]["source"]["passed"] = json!(["ground", u64::MAX]);
    })
    .is_err());
    assert!(record(&|work| {
        work["total"] = json!(0);
        work["worked"] = json!(0);
        work.as_object_mut().unwrap().remove("beat");
    })
    .is_err());
    assert!(record(&|work| {
        work["notes"].as_object_mut().unwrap().remove("source");
    })
    .is_err());
    let mut full = record(&|work| work["notes"]["moved"] = json!(u32::MAX)).unwrap();
    assert_eq!(full.continue_work(u32::MAX).unwrap().end, WorkEnd::Finished);
}

/// The object that has this key.
fn find<'v>(value: &'v mut serde_json::Value, key: &str) -> Option<&'v mut serde_json::Value> {
    if value.get(key).is_some() {
        return Some(value);
    }
    match value {
        serde_json::Value::Object(map) => map.values_mut().find_map(|v| find(v, key)),
        serde_json::Value::Array(list) => list.iter_mut().find_map(|v| find(v, key)),
        _ => None,
    }
}

/// Why: the engine stops the running after each command, so the pace is
/// chosen once, or a cut job would walk on. How: run, cut in the walk.
#[test]
fn a_running_job_runs_to_its_end_also_when_cut() {
    let yard = || {
        let mut world = hall();
        zone(&mut world, "LOOT_UNSORTED", 9, 1);
        zone(&mut world, "LOOT_WOOD", 12, 1);
        put(&mut world, "stick", 9, 1);
        world.apply(Action::ToggleRun);
        assert!(world.running);
        world
    };
    let mut whole = yard();
    run(&mut whole, "sort_loot", u32::MAX);
    let mut world = yard();
    run(&mut world, "sort_loot", 120);
    let mut world = load(state(&world), &HALL).unwrap();
    world.continue_work(u32::MAX).unwrap();
    assert_eq!(state(&world), state(&whole));
}

/// Why: carried items go into cargo first, as BN's put_into_vehicle_or_drop.
/// How: the unsorted square is a cart.
#[test]
fn carried_items_go_into_cargo() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 3, 1);
    cart(&mut world, 3, 1);
    assert!(world.hold_at(at(3, 1)).is_some(), "no cargo");
    let hammer = put(&mut world, "hammer", 1, 1);
    world.apply(Action::Step(Direction::SouthEast));
    world.apply(Action::Pickup(hammer));
    world.set_mark(hammer, Some(SURVIVOR_MARK.into()));
    walk_to(&mut world, 2);
    run(&mut world, "tidy_up", u32::MAX);
    assert_eq!(world.hold_at(at(3, 1)).unwrap().items, [hammer]);
    assert_eq!(world.mark_on(hammer), None);
}

/// Why: a refused fetch by hand leaves the pack whole and unmarked. How: the
/// pack is out of reach of the hand.
#[test]
fn a_refused_fetch_changes_nothing() {
    let mut world = hall();
    let nails = put(&mut world, "nail", 8, 1);
    let before = state(&world);
    let haul = Haul {
        item: nails,
        count: 1,
        from: at(8, 1),
        to: None,
    };
    assert_eq!(world.bring(Worker::Survivor, &haul).unwrap(), None);
    assert_eq!(state(&world), before);
}

/// Why: BN counts no fire by the survivor for a requirement and names what is
/// missing, not what is there. How: a fire at the feet; boards present and a
/// hammer lacking.
#[test]
fn the_message_names_the_missing_group() {
    let mut world = hall();
    zone(&mut world, "LOOT_WOOD", 10, 1);
    put(&mut world, "2x4", 10, 1);
    world.add_field(at(1, 0), FieldKind::Fire, 1).unwrap();
    for (needs, missing) in [
        (
            needs(&[("2x4", 1)], &[("HAMMER", 2)]),
            "Missing: 1 x HAMMER",
        ),
        (needs(&[("fire", 1)], &[]), "Missing: 1 x nearby fire"),
    ] {
        let errand = Errand {
            worker: Worker::Survivor,
            needs: &needs,
            stand: at(2, 1),
            bring: Bring::Hand,
        };
        let Supply::Missing(words) = world.supply(&errand) else {
            panic!("not missing: {missing}");
        };
        assert_eq!(words.en, missing);
    }
}

/// Why: land of a faction is no source, destination or supply, and does not
/// hide another zone. How: claim the east half.
#[test]
fn faction_land_is_left_out_everywhere() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    zone(&mut world, "LOOT_WOOD", 14, 1);
    zone(&mut world, "LOOT_DUMP", 2, 2);
    put(&mut world, "stick", 4, 1);
    let marked = put(&mut world, "hammer", 12, 1);
    world.set_mark(marked, Some(SURVIVOR_MARK.into()));
    world.map.claims.push(("camp".into(), at(11, 0), at(19, 2)));
    assert!(world
        .start_work("tidy_up", order(Worker::Survivor), u32::MAX)
        .is_err());
    run(&mut world, "sort_loot", u32::MAX);
    assert_eq!(world.items_at(at(2, 2)).len(), 1);
    let spot = world.drop_spot(Worker::Survivor, at(11, 1), &[]);
    assert_eq!(spot.map(|p| p.x), Some(10));
    let needs = needs(&[], &[("HAMMER", 2)]);
    let errand = Errand {
        worker: Worker::Survivor,
        needs: &needs,
        stand: at(11, 1),
        bring: Bring::Beside(at(10, 1)),
    };
    assert!(matches!(world.supply(&errand), Supply::Missing(_)));
}

/// Why: an item that breaks on the ground is not sent to a broken cargo part,
/// from which it would fall. How: a ruined cart in the only zone.
#[test]
fn a_ruined_cart_takes_nothing_that_breaks_on_the_ground() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 3, 1);
    zone(&mut world, "LOOT_DUMP", 8, 1);
    let car = cart(&mut world, 8, 1);
    for part in &mut world.vehicle_mut(car).parts {
        part.hp = 0;
    }
    let item = put(&mut world, "spray_paint", 3, 1);
    let _ = world.start_work("sort_loot", order(Worker::Survivor), u32::MAX);
    assert_eq!(
        world.instance(item).and_then(|i| i.position),
        Some(at(3, 1))
    );
}

/// Why: a resident sees from where he stands. How: a wall between him and the
/// stand, which the survivor's sight does not matter for.
#[test]
fn a_resident_lays_materials_where_he_can_see() {
    let mut world = bare(&["..#...", "..#...", "..#..."]);
    world.enable_community(&people()).unwrap();
    let id = world.spawn_npc("guard", at(1, 1)).unwrap();
    assert_eq!(world.drop_spot(Worker::Resident(id), at(4, 1), &[]), None);
}

/// Why: an item that cannot be put down stays carried and marked. How: the
/// unsorted square is out of reach of the hand.
#[test]
fn a_refused_drop_keeps_the_mark() {
    let mut world = hall();
    zone(&mut world, "LOOT_UNSORTED", 8, 1);
    let hammer = put(&mut world, "hammer", 1, 1);
    world.apply(Action::Step(Direction::SouthEast));
    world.apply(Action::Pickup(hammer));
    world.set_mark(hammer, Some(SURVIVOR_MARK.into()));
    assert!(!world.drop_carried(Worker::Survivor, at(8, 1)));
    assert_eq!(world.mark_on(hammer), Some(SURVIVOR_MARK));
}

/// What: `supply_squares` matches the full-map scan even when a disabled
/// `LOOT*` zone covers the top of a tile. Why: `loot_zone_at` counts disabled
/// zones, and `LootZone::contains` uses unclipped border checks (`clipped = false`).
#[test]
fn supply_squares_includes_disabled_loot_zones_and_matches_full_scan() {
    let mut world = hall();
    let food = world
        .add_loot_zone("LOOT_FOOD", at(3, 1), at(5, 1))
        .unwrap();
    let off = world
        .add_loot_zone("LOOT_DUMP", at(4, 1), at(6, 1))
        .unwrap();
    world.enable_loot_zone(off, false).unwrap();
    assert!(world.loot_zone(food).unwrap().enabled());
    assert!(!world.loot_zone(off).unwrap().enabled());

    let got = world.supply_squares(Worker::Survivor);
    let mut want: Vec<Point> = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&p| {
            u32::from(super::chebyshev(at(1, 1), p)) <= super::rules::RANGE
                && world.map().faction_owner(p).is_none()
        })
        .filter(|&p| {
            world.zone_square(p).is_some_and(|sq| {
                world
                    .loot_zone_at(&sq)
                    .is_some_and(|z| z.kind().starts_with("LOOT"))
            })
        })
        .collect();
    want.sort_by_key(|&p| (world.distance_to(at(1, 1), p), p.y, p.x));
    assert_eq!(got, want);
    assert!(
        got.contains(&at(6, 1)),
        "disabled LOOT_DUMP tile must be included"
    );
}

/// What: `multiple::plot_seed` ignores a `FARM_PLOT` zone defined on a
/// different map/area even when its `[x, y, z]` coordinates overlap. Why:
/// `zone.covers` only checks coordinates, unlike `loot_zone_squares`.
#[test]
fn plot_seed_ignores_overlapping_farm_plot_on_other_map() {
    let mut world = hall();
    let id = world
        .add_loot_zone("FARM_PLOT", at(3, 1), at(3, 1))
        .unwrap();
    let opts = world.plot_options("seed_lettuce").unwrap();
    world.set_loot_zone_options(id, opts).unwrap();
    assert_eq!(
        super::multiple::plot_seed(&world, at(3, 1)).as_deref(),
        Some("seed_lettuce")
    );
    world.set_zone_map_for_test(id, Some("other_map".to_owned()));
    assert_eq!(super::multiple::plot_seed(&world, at(3, 1)), None);
}
