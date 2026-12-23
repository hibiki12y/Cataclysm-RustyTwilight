//! Sorting loot into zones and bringing it back, as ACT_MOVE_LOOT and
//! ACT_TIDY_UP of BN do it. The numbers follow from the cost of one stack in
//! BN: 100 moves up, 100 down and the distance by the share of the free
//! pockets, at most 500.
use crt_core::{
    community::CommunityCatalog,
    work::{Order, Target, Work, WorkEnd, Worker},
    Action, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World, WorldSnapshot,
};
use serde_json::json;
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// The first state of a game on a floor of 20 by 3 squares at noon.
fn initial(wave: Option<Wave>) -> World<'static> {
    let row = ".".repeat(20);
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":[row, row, row],"fill_ter":"t_floor"})).unwrap();
    let map = spec.build(data()).unwrap();
    let mut world = World::new(map, at(1, 1)).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 2).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world
}

/// The same game with a survivor who wears a backpack.
fn floor(wave: Option<Wave>) -> World<'static> {
    dress(initial(wave))
}

fn dress(mut world: World<'static>) -> World<'static> {
    world.place_item_by_id(at(0, 1), "backpack", 1).unwrap();
    let pack = world.instances().next().unwrap().id;
    world.apply(Action::Pickup(pack));
    world.apply(Action::ToggleInstance(pack));
    world.set_manual_pickup(true);
    assert_eq!(world.load().storage_ml, 15_000);
    assert_eq!(world.load().volume_ml, 0);
    world
}

fn zone(world: &mut World, kind: &str, x: u16, y: u16) -> u64 {
    world.add_loot_zone(kind, at(x, y), at(x, y)).unwrap()
}

fn put(world: &mut World, id: &str, x: u16, y: u16) {
    world.place_item_by_id(at(x, y), id, 1).unwrap();
}

/// The unsorted squares (4,1) and the ignored (6,1), a wood and a tool zone.
fn yard() -> World<'static> {
    stock(floor(Some(Wave::CURRENT)))
}

fn stock(mut world: World<'static>) -> World<'static> {
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    zone(&mut world, "LOOT_UNSORTED", 6, 1);
    zone(&mut world, "LOOT_IGNORE", 6, 1);
    zone(&mut world, "LOOT_WOOD", 14, 1);
    zone(&mut world, "LOOT_WORKSHOP_TOOLS", 9, 1);
    for id in ["stick", "hammer", "rock"] {
        put(&mut world, id, 4, 1);
    }
    put(&mut world, "stick", 6, 1);
    world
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

fn ids(world: &World, x: u16, y: u16) -> Vec<String> {
    let mut ids: Vec<String> = world
        .items_at(at(x, y))
        .iter()
        .flat_map(|&(kind, n)| vec![world.item_id(kind).to_owned(); n as usize])
        .collect();
    ids.sort();
    ids
}

fn saved(world: &World) -> String {
    serde_json::to_string(&world.snapshot().unwrap()).unwrap()
}

fn restored(world: &World) -> World<'static> {
    let save: WorldSnapshot = serde_json::from_str(&saved(world)).unwrap();
    let mut fresh = initial(Some(Wave::CURRENT));
    fresh.set_manual_pickup(true);
    fresh.restore_snapshot(&save, |_| unreachable!()).unwrap();
    fresh
}

/// Checks the first acceptance line: each item goes to the zone that fits it,
/// an ignored source and an item without a zone stay. The survivor walks two
/// squares (200), carries the stick over 10 squares (283) and the hammer over
/// 5 (211).
#[test]
fn items_go_to_their_zones_and_ignored_squares_stay() {
    let mut world = yard();
    let report = world
        .start_work("sort_loot", order(Worker::Survivor), u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{:?}", report.said);
    assert_eq!(report.moves, 694);
    assert_eq!(ids(&world, 14, 1), ["stick"]);
    assert_eq!(ids(&world, 9, 1), ["hammer"]);
    assert_eq!(ids(&world, 4, 1), ["rock"]);
    assert_eq!(ids(&world, 6, 1), ["stick"]);
    assert_eq!(world.player(), at(3, 1));
    let said: Vec<&str> = report.said.iter().map(|w| w.en.as_str()).collect();
    assert_eq!(
        said,
        ["Items moved: 2.", "You sorted out every item possible."]
    );
}

/// Checks the second acceptance line: a hostile stops the work and keeps the
/// record. A zombie comes into view after the first stack. The unit tests of
/// the chores remove it and finish the record.
#[test]
fn an_enemy_stops_sorting_and_the_rest_goes_on() {
    let mut world = yard();
    zone(&mut world, "LOOT_UNSORTED", 4, 2);
    put(&mut world, "stick", 4, 2);
    let report = world
        .start_work("sort_loot", order(Worker::Survivor), 483)
        .unwrap();
    assert_eq!((report.moves, report.end), (483, WorkEnd::Spent));
    let started = world.current_work().unwrap().started;
    let mut calm = restored(&world);
    calm.continue_work(u32::MAX).unwrap();
    world.spawn_monster(at(7, 2), "mon_zombie").unwrap();
    let report = world.continue_work(u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Disturbed);
    assert_eq!(world.current_work().unwrap().started, started);
    assert_eq!(ids(&calm, 14, 1), ["stick", "stick"]);
}

/// Checks the fourth acceptance line: a save in the middle of a step or of a
/// carry and the game that was not cut end in the same state.
#[test]
fn a_saved_job_ends_like_an_uncut_one() {
    let mut whole = yard();
    whole
        .start_work("sort_loot", order(Worker::Survivor), u32::MAX)
        .unwrap();
    for cut in [50, 150, 250, 450, 483, 600, 693] {
        let mut world = yard();
        world
            .start_work("sort_loot", order(Worker::Survivor), cut)
            .unwrap();
        let mut world = restored(&world);
        world.continue_work(u32::MAX).unwrap();
        assert_eq!(saved(&world), saved(&whole), "cut at {cut}");
    }
}

/// Checks that a zone that goes while its stack is carried gets nothing: the
/// end of the carry decides again, so the item waits for another zone.
#[test]
fn a_zone_that_goes_during_a_carry_gets_nothing() {
    let mut world = yard();
    world
        .start_work("sort_loot", order(Worker::Survivor), 300)
        .unwrap();
    let wood = world
        .loot_zones()
        .find(|z| z.kind() == "LOOT_WOOD")
        .unwrap()
        .id();
    world.remove_loot_zone(wood).unwrap();
    world.continue_work(u32::MAX).unwrap();
    assert_eq!(ids(&world, 4, 1), ["rock", "stick"]);
    assert_eq!(ids(&world, 9, 1), ["hammer"]);
}

/// Checks the third acceptance line: a resident does the same work through
/// `carry_on`, with the free volume of the survivor as in BN, while the clock
/// and the survivor stand still.
#[test]
fn a_resident_sorts_without_the_clock() {
    let mut world = initial(Some(Wave::CURRENT));
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    let mut world = stock(dress(world));
    let id = world.spawn_npc("guard", at(2, 1)).unwrap();
    let before = (world.elapsed_moves(), world.player());
    let mut work = Work::new(
        &world,
        crt_core::work::Job::named("sort_loot").unwrap(),
        order(Worker::Resident(id)),
        &Default::default(),
    );
    let mut notes = world.clone();
    let offer = notes
        .work_offers(Worker::Resident(id), &Target::Here)
        .into_iter()
        .find(|offer| offer.job.id == "sort_loot")
        .unwrap();
    work.total = offer.plan.unwrap().moves;
    (offer.job.start)(&mut notes, &mut work).unwrap();
    let mut moves = 0;
    loop {
        let report = world.carry_on(&mut work, 100).unwrap();
        moves += report.moves;
        if report.end == WorkEnd::Finished {
            break;
        }
    }
    assert_eq!(ids(&world, 14, 1), ["stick"]);
    assert_eq!(ids(&world, 9, 1), ["hammer"]);
    assert_eq!((world.elapsed_moves(), world.player()), before);
    assert!(moves > 0);
}

/// Checks that a game of the released rules has no sorting: no line in the
/// menu and a refused start that changes nothing.
#[test]
fn an_earlier_campaign_has_no_sorting() {
    let mut world = floor(Wave::of_release("0.209.0"));
    zone(&mut world, "LOOT_UNSORTED", 4, 1);
    // With a destination, only the gate keeps the job away.
    zone(&mut world, "LOOT_WOOD", 14, 1);
    put(&mut world, "stick", 4, 1);
    let before = saved(&world);
    assert!(world
        .work_offers(Worker::Survivor, &Target::Here)
        .is_empty());
    assert!(world
        .start_work("sort_loot", order(Worker::Survivor), u32::MAX)
        .is_err());
    assert_eq!(saved(&world), before);
}
