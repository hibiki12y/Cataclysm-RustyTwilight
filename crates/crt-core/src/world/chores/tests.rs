//! Tidying, fetching and moving items, with the private calls that the multi
//! activities will use. A yard of 20 by 3 squares, a survivor with a backpack.
use super::fetch::{Bring, Errand, Supply};
use super::SURVIVOR_MARK;
use crate::{
    catalog::checkout,
    community::CommunityCatalog,
    crafting::{Component, Quality, Requirements},
    work::{Order, Target, WorkEnd, Worker},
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
    assert!(world.take_fetched(id, hammer));
    assert!(world.fetched_by(id).is_empty());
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
