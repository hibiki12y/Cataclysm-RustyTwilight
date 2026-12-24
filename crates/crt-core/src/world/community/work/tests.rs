//! Companions at work on a field of dirt with the real data.

use serde_json::json;

use super::super::{CommunityCatalog, NpcGear};
use super::*;
use crate::{
    catalog::checkout, community::NpcAction, Action, Calendar, Cell, Map, Survivor, Wave, World,
};

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

fn tile(id: &str) -> Cell<'static> {
    Cell {
        terrain: checkout::data().terrain(id).unwrap(),
        furniture: None,
    }
}

/// A 12 by 7 field, the survivor at (1, 3) and a companion beside them with
/// `tools`. `special` is the terrain of the square (7, 3).
fn field(wave: Option<Wave>, special: &str, tools: &[&str], strength: u16) -> World<'static> {
    let data = checkout::data();
    let mut cells = vec![tile("t_dirt"); 12 * 7];
    cells[3 * 12 + 7] = tile(special);
    let mut world = World::new(Map::from_cells(data, 12, 7, cells), at(1, 3)).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
    world.enable_vehicles(&cars, Calendar::default()).unwrap();
    let id = world.spawn_npc("hand", at(2, 3)).unwrap();
    let carried: Vec<u64> = tools
        .iter()
        .map(|tool| world.place_single_by_id(at(0, 2), tool).unwrap())
        .collect();
    for &item in &carried {
        world.store_cargo(item).unwrap();
    }
    let npc = world.npc_mut(id);
    npc.duty = Duty::Follow;
    npc.strength = strength;
    npc.hp = npc.max_hp();
    if !carried.is_empty() {
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .extend(carried);
    }
    world
}

fn zone(world: &mut World<'_>, kind: &str, square: Point) {
    world.add_loot_zone(kind, square, square).unwrap();
}

fn work(world: &mut World<'_>, kind: LaborKind) -> anyhow::Result<()> {
    world.interact_npc(1, NpcAction::Work(kind)).map(drop)
}

/// Wait until the companion has no work, and count the turns.
fn finish(world: &mut World<'_>) -> u32 {
    for turn in 0..3000 {
        if world.resident_labor(1).is_none() {
            return turn;
        }
        world.apply(Action::Wait);
    }
    panic!("the work never ends: {:?}", world.npc(1).unwrap());
}

fn wait(world: &mut World<'_>, turns: u32) {
    for _ in 0..turns {
        world.apply(Action::Wait);
    }
}

fn ground(world: &World<'_>, square: Point) -> Vec<String> {
    world
        .instances()
        .filter(|item| item.position == Some(square))
        .map(|item| world.item_id(item.kind).to_owned())
        .collect()
}

fn terrain(world: &World<'_>, square: Point) -> String {
    world.map().at(square).unwrap().terrain.id.clone()
}

fn bytes(world: &World<'_>) -> String {
    serde_json::to_string(&world.snapshot().unwrap()).unwrap()
}

fn load(mut start: World<'static>, save: &str) -> World<'static> {
    start
        .restore_snapshot(&serde_json::from_str(save).unwrap(), |_| unreachable!())
        .unwrap();
    start
}

/// What: a companion set to sorting moves an item to the zone of its kind
/// and then follows again. Why: the first acceptance line. How: a plank on
/// an unsorted square and a wood zone elsewhere.
#[test]
fn a_companion_sorts_by_the_zone_rules() {
    let mut world = field(Some(Wave::CURRENT), "t_dirt", &[], 8);
    zone(&mut world, "LOOT_UNSORTED", at(4, 1));
    zone(&mut world, "LOOT_WOOD", at(9, 5));
    world.place_item_by_id(at(4, 1), "2x4", 1).unwrap();
    work(&mut world, LaborKind::Sort).unwrap();
    finish(&mut world);
    assert_eq!(ground(&world, at(9, 5)), ["2x4"]);
    assert!(ground(&world, at(4, 1)).is_empty());
    assert_eq!(world.npc(1).unwrap().duty, Duty::Follow);
}

/// What: felling needs an axe and goes faster for a stronger companion. Why:
/// the speed follows the tool and the body, as BN's `chop_moves`. How: count
/// the turns of the same tree for two strengths.
#[test]
fn the_tool_and_the_strength_set_the_pace() {
    let turns = |strength| {
        let mut world = field(Some(Wave::CURRENT), "t_tree", &["ax"], strength);
        zone(&mut world, "CHOP_TREES", at(7, 3));
        work(&mut world, LaborKind::ChopTrees).unwrap();
        let turns = finish(&mut world);
        assert_ne!(terrain(&world, at(7, 3)), "t_tree");
        turns
    };
    let (weak, strong) = (turns(8), turns(14));
    assert!(strong < weak, "{strong} {weak}");
    let mut bare = field(Some(Wave::CURRENT), "t_tree", &[], 8);
    zone(&mut bare, "CHOP_TREES", at(7, 3));
    assert!(work(&mut bare, LaborKind::ChopTrees).is_err());
}

/// What: stopping the work, or giving another order, brings back a duty. Why:
/// the third acceptance line, BN `revert_after_activity`. How: stop a
/// follower in the middle of felling, then end a second job with a guard
/// order.
#[test]
fn stopping_brings_back_the_duty_from_before() {
    let mut world = field(Some(Wave::CURRENT), "t_tree", &["ax"], 8);
    zone(&mut world, "CHOP_TREES", at(7, 3));
    world.interact_npc(1, NpcAction::Follow).unwrap();
    work(&mut world, LaborKind::ChopTrees).unwrap();
    assert_eq!(world.npc(1).unwrap().duty, Duty::Guard);
    wait(&mut world, 3);
    // Back within reach, so that the order can be given.
    world.npc_mut(1).position = at(2, 3);
    world.interact_npc(1, NpcAction::StopWork).unwrap();
    assert_eq!(world.resident_labor(1), None);
    assert_eq!(world.npc(1).unwrap().duty, Duty::Follow);
    assert!(world.interact_npc(1, NpcAction::StopWork).is_err());
    assert_eq!(terrain(&world, at(7, 3)), "t_tree");
}

/// What: a save in the middle of felling keeps the work done. Why: the fourth
/// acceptance line. How: save after the companion has cut for a while, load,
/// and let both games end the work.
#[test]
fn a_save_keeps_the_work_done() {
    let start = || {
        let mut world = field(Some(Wave::CURRENT), "t_tree", &["ax"], 8);
        zone(&mut world, "CHOP_TREES", at(7, 3));
        world
    };
    let mut world = start();
    work(&mut world, LaborKind::ChopTrees).unwrap();
    wait(&mut world, 30);
    let labor = world.npc(1).unwrap().features.labor.clone().unwrap();
    assert!(labor.job.as_ref().is_some_and(|job| job.worked > 0));
    let save = bytes(&world);
    let mut loaded = load(start(), &save);
    assert_eq!(bytes(&loaded), save);
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert_eq!(bytes(&loaded), bytes(&world));
}

/// What: a companion tills a farm plot with a digging tool, and a save keeps
/// the moves that are left. Why: BN's `ACT_MULTIPLE_FARM` begins with the
/// plough. How: one dirt square in a `FARM_PLOT`, saved halfway.
#[test]
fn a_companion_tills_a_plot() {
    let start = || {
        let mut world = field(Some(Wave::CURRENT), "t_dirt", &["shovel"], 8);
        zone(&mut world, "FARM_PLOT", at(7, 3));
        world
    };
    let mut world = start();
    work(&mut world, LaborKind::Till).unwrap();
    wait(&mut world, 100);
    let till = world.npc(1).unwrap().features.labor.as_ref().unwrap().till;
    assert!(till.unwrap().left < TILL_MOVES);
    let mut loaded = load(start(), &bytes(&world));
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert_eq!(terrain(&loaded, at(7, 3)), "t_dirtmound");
}

/// What: a game from before this package refuses the work and saves no new
/// state. Why: released saves must not change. How: the same orders in a game
/// of an older wave.
#[test]
fn an_older_campaign_has_no_companion_work() {
    let mut world = field(Wave::of_release("0.209.0"), "t_tree", &["ax"], 8);
    zone(&mut world, "CHOP_TREES", at(7, 3));
    let before = bytes(&world);
    assert!(!world.labor_ready(1, LaborKind::ChopTrees));
    assert!(work(&mut world, LaborKind::ChopTrees).is_err());
    assert_eq!(bytes(&world), before);
    assert!(!before.contains("\"labor\""));
}
