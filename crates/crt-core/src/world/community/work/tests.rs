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
    finish_within(world, 3000)
}

fn finish_within(world: &mut World<'_>, limit: u32) -> u32 {
    for turn in 0..limit {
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
/// the work done. Why: BN's `ACT_MULTIPLE_FARM` begins with the plough. How:
/// one dirt square in a `FARM_PLOT`, saved halfway.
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
    let labor = world.npc(1).unwrap().features.labor.as_ref().unwrap();
    assert!(labor.job.as_ref().is_some_and(|job| job.worked > 0));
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

/// Companion setup with an optional class skill level, used for skill-speed,
/// farming, mining, butchery, dissection, building, plank and fishing tests.
fn skilled_field(
    special: &str,
    tools: &[&str],
    survival: u8,
    fabrication: u8,
    firstaid: u8,
) -> World<'static> {
    let data = checkout::data();
    let mut cells = vec![tile("t_dirt"); 12 * 7];
    cells[3 * 12 + 7] = tile(special);
    let mut world = World::new(Map::from_cells(data, 12, 7, cells), at(1, 3)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let noon = Calendar::new(20, 12, 14).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 42).unwrap();
    world.enable_injuries().unwrap();
    world.enable_lifecycle(3).unwrap();
    world.enable_corpse_decay().unwrap();
    world.enable_death_effects().unwrap();
    world.enable_death_spawns().unwrap();
    world.enable_death_blasts().unwrap();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"skill","id":"survival","name":"survival"},
            {"type":"skill","id":"fabrication","name":"fabrication"},
            {"type":"skill","id":"firstaid","name":"firstaid"},
            {"type":"skill","id":"electronics","name":"electronics"},
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard",
             "skills":[
                 {"skill":"survival","level":{"constant":survival}},
                 {"skill":"fabrication","level":{"constant":fabrication}},
                 {"skill":"firstaid","level":{"constant":firstaid}}
             ]},
            {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
    world.enable_vehicles(&cars, noon).unwrap();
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
    npc.strength = 8;
    npc.hp = npc.max_hp();
    if !carried.is_empty() {
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .extend(carried);
    }
    world
}

fn spawn_body_at(world: &mut World<'_>, square: Point, species: &str) {
    world.spawn_monster(square, species).unwrap();
    let mut hits = 0;
    while !world.monsters().is_empty() && hits < 200 {
        world.player = at(square.x.saturating_sub(1), square.y);
        world.apply(Action::Step(crate::Direction::East));
        hits += 1;
    }
    world.player = at(1, 3);
    assert!(world.corpses().any(|c| c.position == square), "no corpse");
}

/// What: a companion tills, sows a carried seed, and later harvests the
/// mature crop, surviving a save mid-chore. Why: `npc-work` sowing and
/// harvesting. How: run `LaborKind::Till` with `shovel` and `seed_tomato`
/// (without `enable_environment`/`enable_injuries` so the survivor waits 10
/// days safely), then run `LaborKind::Till` again to harvest.
#[test]
fn a_companion_sows_and_harvests() {
    let start = || {
        let data = checkout::data();
        let cells = vec![tile("t_dirt"); 12 * 7];
        let mut world = World::new(Map::from_cells(data, 12, 7, cells), at(1, 3)).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        let noon = Calendar::new(20, 12, 14).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_senses(noon).unwrap();
        world.enable_settlement(noon).unwrap();
        let people = CommunityCatalog::from_json(
            &json!([
                {"type":"skill","id":"survival","name":"survival"},
                {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"guard",
                 "skills":[{"skill":"survival","level":{"constant":4}}]},
                {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp"}
            ])
            .to_string(),
        )
        .unwrap();
        world.enable_community(&people).unwrap();
        let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
        world.enable_vehicles(&cars, noon).unwrap();
        let id = world.spawn_npc("hand", at(2, 3)).unwrap();
        let carried: Vec<u64> = ["shovel", "seed_tomato"]
            .iter()
            .map(|tool| world.place_single_by_id(at(0, 2), tool).unwrap())
            .collect();
        for &item in &carried {
            world.store_cargo(item).unwrap();
        }
        let npc = world.npc_mut(id);
        npc.duty = Duty::Follow;
        npc.strength = 8;
        npc.hp = npc.max_hp();
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .extend(carried);
        zone(&mut world, "FARM_PLOT", at(7, 3));
        world
    };
    let mut world = start();
    work(&mut world, LaborKind::Till).unwrap();
    wait(&mut world, 100);
    let mut loaded = load(start(), &bytes(&world));
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert!(loaded.crop_at(at(7, 3)).is_some());
    assert_eq!(loaded.npc(1).unwrap().duty, Duty::Follow);

    let mut grown = loaded;
    for _ in 0..30 {
        if grown
            .crop_at(at(7, 3))
            .is_some_and(|c| c.stage == crate::CropStage::Harvest)
        {
            break;
        }
        grown.advance_time(24 * 3_600 * 100).unwrap();
    }
    assert_eq!(
        grown.crop_at(at(7, 3)).map(|c| c.stage),
        Some(crate::CropStage::Harvest)
    );
    let npc_pos = grown.npc(1).unwrap().position;
    grown.player = crate::Direction::ALL
        .into_iter()
        .filter_map(|d| npc_pos.neighbor(d))
        .find(|&p| grown.map().standing_cost(p).is_some())
        .unwrap();
    grown.interact_npc(1, NpcAction::Follow).unwrap();
    work(&mut grown, LaborKind::Till).unwrap();
    finish(&mut grown);
    assert!(grown.crop_at(at(7, 3)).is_none());
    assert!(ground(&grown, at(7, 3)).iter().any(|id| id == "tomato"));
}

/// What: a companion with a pickaxe mines rock in a `MINING` zone and keeps
/// progress across a save. Why: `npc-work` mining. How: run `LaborKind::Mine`
/// against `t_rock`, save mid-work, and verify `t_rock_floor`.
#[test]
fn a_companion_mines_rock() {
    let start = || {
        let mut world = skilled_field("t_rock", &["pickaxe"], 0, 0, 0);
        zone(&mut world, "MINING", at(7, 3));
        world
    };
    let mut world = start();
    work(&mut world, LaborKind::Mine).unwrap();
    wait(&mut world, 200);
    let mut loaded = load(start(), &bytes(&world));
    assert_eq!(
        finish_within(&mut loaded, 7000),
        finish_within(&mut world, 7000)
    );
    assert_eq!(terrain(&loaded, at(7, 3)), "t_rock_floor");
    assert_eq!(loaded.npc(1).unwrap().duty, Duty::Follow);
}

/// What: a companion butchers a corpse in `LOOT_CORPSE`, drops products at
/// the corpse rather than the survivor, and survives a save mid-cut. Why:
/// `npc-work` butchery. How: spawn a `mon_dog` corpse at `(7, 3)`, butcher
/// with `knife_butcher`, verify survivor tile stays empty.
#[test]
fn a_companion_butchers_a_corpse() {
    let blank = || skilled_field("t_dirt", &["knife_butcher"], 4, 0, 0);
    let mut world = blank();
    spawn_body_at(&mut world, at(7, 3), "mon_dog");
    zone(&mut world, "LOOT_CORPSE", at(7, 3));
    work(&mut world, LaborKind::Butcher).unwrap();
    wait(&mut world, 100);
    let cut = world.npc(1).unwrap().features.labor.as_ref().unwrap().cut;
    assert!(cut.is_some());
    let mut fresh = blank();
    fresh.spawn_monster(at(7, 3), "mon_dog").unwrap();
    let mut loaded = load(fresh, &bytes(&world));
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert!(loaded.corpses().next().is_none());
    assert!(ground(&loaded, at(1, 3)).is_empty());
    assert!(!ground(&loaded, at(7, 3)).is_empty());
}

/// What: a companion dissects a corpse in `LOOT_CORPSE` with a `scalpel` and
/// survives a save mid-cut. Why: resident command for `ACT_MULTIPLE_DISSECT`.
/// How: spawn a `mon_dog` corpse at `(7, 3)` and run `LaborKind::Dissect`.
#[test]
fn a_companion_dissects_a_corpse() {
    let blank = || skilled_field("t_dirt", &["scalpel"], 0, 0, 4);
    let mut world = blank();
    spawn_body_at(&mut world, at(7, 3), "mon_dog");
    zone(&mut world, "LOOT_CORPSE", at(7, 3));
    work(&mut world, LaborKind::Dissect).unwrap();
    wait(&mut world, 50);
    assert!(world
        .npc(1)
        .unwrap()
        .features
        .labor
        .as_ref()
        .unwrap()
        .cut
        .is_some_and(|c| c.dissect));
    let mut fresh = blank();
    fresh.spawn_monster(at(7, 3), "mon_dog").unwrap();
    let mut loaded = load(fresh, &bytes(&world));
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert!(loaded.corpses().next().is_none());
}

/// What: a companion saws a log into planks in `LOOT_WOOD`. Why: resident
/// command for `ACT_MULTIPLE_CHOP_PLANKS`. How: place a `log` on `(7, 3)` and
/// run `LaborKind::ChopPlanks` with an axe.
#[test]
fn a_companion_chops_planks() {
    let mut world = skilled_field("t_dirt", &["ax"], 0, 2, 0);
    world.place_item_by_id(at(7, 3), "log", 1).unwrap();
    zone(&mut world, "LOOT_WOOD", at(7, 3));
    work(&mut world, LaborKind::ChopPlanks).unwrap();
    finish(&mut world);
    assert!(!ground(&world, at(7, 3)).iter().any(|id| id == "log"));
    assert!(ground(&world, at(7, 3)).iter().any(|id| id == "2x4"));
}

/// What: a companion builds a `build_bench` blueprint from `LOOT_UNSORTED`
/// materials without touching a `2x4` carried by the survivor, surviving a
/// save mid-build. Why: `npc-work` construction. How: give the survivor a
/// `2x4`, put bench stock in `LOOT_UNSORTED`, and run `LaborKind::Build`.
#[test]
fn a_companion_builds_a_blueprint() {
    let blank = || {
        let mut world = skilled_field("t_dirt", &[], 0, 2, 0);
        world.set_manual_pickup(true);
        world
    };
    let mut world = blank();
    let kept = world.place_single_by_id(at(1, 2), "2x4").unwrap();
    world.player = at(1, 3);
    world.apply(Action::Pickup(kept));
    let zone_id = world
        .add_loot_zone("CONSTRUCTION_BLUEPRINT", at(7, 3), at(7, 3))
        .unwrap();
    let options = checkout::data()
        .loot_catalog()
        .unwrap()
        .blueprint("build_bench")
        .unwrap()
        .options(Default::default());
    world.set_loot_zone_options(zone_id, options).unwrap();
    zone(&mut world, "LOOT_UNSORTED", at(4, 1));
    world.place_item_by_id(at(4, 1), "2x4", 4).unwrap();
    world.place_item_by_id(at(4, 1), "nail", 10).unwrap();
    world.place_item_by_id(at(4, 1), "hammer", 1).unwrap();
    work(&mut world, LaborKind::Build).unwrap();
    wait(&mut world, 200);
    let mut loaded = load(blank(), &bytes(&world));
    assert_eq!(finish(&mut loaded), finish(&mut world));
    assert_eq!(
        loaded
            .map()
            .at(at(7, 3))
            .unwrap()
            .furniture
            .map(|f| f.id.as_str()),
        Some("f_bench")
    );
    assert!(loaded
        .instances()
        .any(|it| loaded.item_id(it.kind) == "2x4" && it.position.is_none()));
}

fn pond_field(tools: &[&str], survival: u8) -> World<'static> {
    let data = checkout::data();
    let mut cells = vec![tile("t_water_dp"); 14 * 12];
    for y in 0..4 {
        for x in 0..14 {
            cells[y * 14 + x] = tile("t_dirt");
        }
    }
    let mut world = World::new(Map::from_cells(data, 14, 12, cells), at(1, 2)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let noon = Calendar::new(20, 12, 14).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 42).unwrap();
    world.enable_injuries().unwrap();
    world.enable_lifecycle(3).unwrap();
    world.enable_corpse_decay().unwrap();
    world.enable_death_effects().unwrap();
    world.enable_death_spawns().unwrap();
    world.enable_death_blasts().unwrap();
    let people = CommunityCatalog::from_json(
        &json!([
            {"type":"skill","id":"survival","name":"survival"},
            {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard",
             "skills":[{"skill":"survival","level":{"constant":survival}}]},
            {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    world.enable_community(&people).unwrap();
    let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
    world.enable_vehicles(&cars, noon).unwrap();
    let id = world.spawn_npc("hand", at(2, 2)).unwrap();
    let carried: Vec<u64> = tools
        .iter()
        .map(|tool| world.place_single_by_id(at(0, 2), tool).unwrap())
        .collect();
    for &item in &carried {
        world.store_cargo(item).unwrap();
    }
    let npc = world.npc_mut(id);
    npc.duty = Duty::Follow;
    npc.strength = 8;
    npc.hp = npc.max_hp();
    if !carried.is_empty() {
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .extend(carried);
    }
    world
}

/// What: a companion with a rod fishes in a `FISHING_SPOT` zone, survives a
/// save mid-work, and refuses without a rod. Why: `npc-work` fishing tests.
/// How: place a 14x8 deep-water pond (`y >= 4`, grade >= 1) with
/// `FISHING_SPOT` at `(0, 4)` (first square in `casting_squares`), test bare
/// refusal and a mid-work reload.
#[test]
fn a_companion_fishes_in_a_zone() {
    let mut bare = pond_field(&[], 0);
    zone(&mut bare, "FISHING_SPOT", at(0, 4));
    assert!(!bare.labor_ready(1, LaborKind::Fish));
    assert!(work(&mut bare, LaborKind::Fish).is_err());

    let start = || {
        let mut world = pond_field(&["fishing_rod_professional"], 6);
        zone(&mut world, "FISHING_SPOT", at(0, 4));
        world
    };
    let mut world = start();
    work(&mut world, LaborKind::Fish).unwrap();
    wait(&mut world, 200);
    assert!(world
        .npc(1)
        .unwrap()
        .features
        .labor
        .as_ref()
        .unwrap()
        .job
        .as_ref()
        .is_some_and(|job| job.worked > 0));
    let mut loaded = load(start(), &bytes(&world));
    let loaded_turns = finish_within(&mut loaded, 25_000);
    let orig_turns = finish_within(&mut world, 25_000);
    assert_eq!(loaded_turns, orig_turns);
    assert_eq!(loaded.npc(1).unwrap().duty, Duty::Follow);
}

/// What: sowing from a multi-charge seed packet spends one charge per plot,
/// and consuming the final charge of a fetched seed clears `fetched` without
/// polluting `survival.spent`. Why: `#175` items 1 & 2. How: sow two plots
/// from one carried `seed_tomato` packet, then sow a fetched 1-charge packet
/// and restore snapshots after each.
#[test]
fn a_companion_sows_multi_charge_and_fetched_seeds_cleanly() {
    let start = || {
        let data = checkout::data();
        let cells = vec![tile("t_dirt"); 12 * 7];
        let mut world = World::new(Map::from_cells(data, 12, 7, cells), at(1, 3)).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        let noon = Calendar::new(20, 12, 14).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_senses(noon).unwrap();
        world.enable_settlement(noon).unwrap();
        let people = CommunityCatalog::from_json(
            &json!([
                {"type":"skill","id":"survival","name":"survival"},
                {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"guard",
                 "skills":[{"skill":"survival","level":{"constant":4}}]},
                {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp"}
            ])
            .to_string(),
        )
        .unwrap();
        world.enable_community(&people).unwrap();
        let cars = crate::vehicles::VehicleCatalog::from_json("[]").unwrap();
        world.enable_vehicles(&cars, noon).unwrap();
        let id = world.spawn_npc("hand", at(2, 3)).unwrap();
        let shovel = world.place_single_by_id(at(0, 2), "shovel").unwrap();
        world.store_cargo(shovel).unwrap();
        let npc = world.npc_mut(id);
        npc.duty = Duty::Follow;
        npc.strength = 8;
        npc.hp = npc.max_hp();
        npc.gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .push(shovel);
        zone(&mut world, "FARM_PLOT", at(7, 3));
        zone(&mut world, "FARM_PLOT", at(8, 3));
        world
    };
    let with_seed = || {
        let mut world = start();
        let seed = world.place_single_by_id(at(0, 2), "seed_tomato").unwrap();
        world.store_cargo(seed).unwrap();
        world
            .npc_mut(1)
            .gear
            .get_or_insert_with(NpcGear::default)
            .carried
            .push(seed);
        (world, seed)
    };
    let (mut world, seed) = with_seed();
    let initial = world
        .pack_charges_for(world.cargo_item(seed).unwrap())
        .unwrap();
    assert!(initial >= 2, "expected multi-charge seed packet");
    work(&mut world, LaborKind::Till).unwrap();
    finish(&mut world);
    assert!(world.crop_at(at(7, 3)).is_some());
    assert!(world.crop_at(at(8, 3)).is_some());
    let left = world
        .pack_charges_for(world.cargo_item(seed).unwrap())
        .unwrap();
    assert_eq!(left, initial - 2);
    let restored = load(with_seed().0, &bytes(&world));
    assert!(restored.crop_at(at(7, 3)).is_some());
    assert!(restored.crop_at(at(8, 3)).is_some());

    // Consuming a fetched 1-charge seed clears `fetched` and leaves `survival` empty.
    let mut fetched_world = start();
    let fetched_seed = fetched_world
        .place_single_by_id(at(0, 2), "seed_tomato")
        .unwrap();
    fetched_world.shelve(fetched_seed);
    fetched_world.keep_fetched(1, fetched_seed);
    fetched_world.set_cargo_charges(fetched_seed, 1);
    assert!(fetched_world
        .sow_from_gear(1, at(7, 3), fetched_seed)
        .is_err());
    assert!(fetched_world.lay_terrain(at(7, 3), "t_dirtmound").is_ok());
    assert!(fetched_world
        .sow_from_gear(1, at(7, 3), fetched_seed)
        .unwrap());
    assert!(fetched_world.cargo_item(fetched_seed).is_none());
    assert!(fetched_world.fetched_by(1).is_empty());
    assert!(fetched_world.npc(1).unwrap().features.survival.is_none());
    let reloaded = load(start(), &bytes(&fetched_world));
    assert!(reloaded.crop_at(at(7, 3)).is_some());
    assert!(reloaded.fetched_by(1).is_empty());
}

/// What: a companion builds `build_bench` using carried cargo materials
/// (both starting stock and a `keep_fetched` `2x4`) and reloads cleanly.
/// Why: `#175` item 1 (`planner.rs:636-662` + `drop_spent_gear`). How: put
/// `2x4` x 3, `nail` (100-pack), and `hammer` in starting gear plus 1 fetched
/// `2x4`, build `build_bench`, and assert reload succeeds cleanly.
#[test]
fn a_companion_builds_from_carried_cargo_and_fetched_stock() {
    let blank = || {
        let mut world = skilled_field("t_dirt", &["2x4", "2x4", "2x4", "nail", "hammer"], 0, 2, 0);
        world.set_manual_pickup(true);
        world
    };
    let mut world = blank();
    let extra = world.place_single_by_id(at(4, 1), "2x4").unwrap();
    world.shelve(extra);
    world.keep_fetched(1, extra);
    let zone_id = world
        .add_loot_zone("CONSTRUCTION_BLUEPRINT", at(7, 3), at(7, 3))
        .unwrap();
    let options = checkout::data()
        .loot_catalog()
        .unwrap()
        .blueprint("build_bench")
        .unwrap()
        .options(Default::default());
    world.set_loot_zone_options(zone_id, options).unwrap();
    work(&mut world, LaborKind::Build).unwrap();
    finish(&mut world);
    assert_eq!(
        world
            .map()
            .at(at(7, 3))
            .unwrap()
            .furniture
            .map(|f| f.id.as_str()),
        Some("f_bench")
    );
    assert!(world.cargo_item(extra).is_none());
    assert!(world.fetched_by(1).is_empty());
    let loaded = load(blank(), &bytes(&world));
    assert_eq!(
        loaded
            .map()
            .at(at(7, 3))
            .unwrap()
            .furniture
            .map(|f| f.id.as_str()),
        Some("f_bench")
    );
    assert!(loaded.fetched_by(1).is_empty());
    let nail = loaded
        .npc(1)
        .unwrap()
        .gear
        .as_ref()
        .unwrap()
        .carried
        .iter()
        .find_map(|&id| {
            let it = loaded.cargo_item(id)?;
            (loaded.item_id(it.kind) == "nail").then_some(it)
        })
        .expect("remaining nails");
    assert_eq!(loaded.pack_charges_for(nail), Some(90));
}

/// What: restore rejects conflicting `job`+`cut`, future `cut.died`, and
/// `Butcher`/`Dissect` without butchery rules. Why: `#175` item 3. How:
/// tamper a live `LaborKind::Butcher` snapshot and assert `restore_snapshot`
/// refuses each case.
#[test]
fn invalid_resident_labor_snapshots_are_refused() {
    let blank = || skilled_field("t_dirt", &["knife_butcher"], 4, 0, 0);
    let mut world = blank();
    spawn_body_at(&mut world, at(7, 3), "mon_dog");
    zone(&mut world, "LOOT_CORPSE", at(7, 3));
    work(&mut world, LaborKind::Butcher).unwrap();
    wait(&mut world, 100);
    let raw: serde_json::Value = serde_json::from_str(&bytes(&world)).unwrap();
    let check_bad = |mutate: &dyn Fn(&mut serde_json::Value)| {
        let mut bad = raw.clone();
        mutate(&mut bad);
        let mut fresh = blank();
        fresh.spawn_monster(at(7, 3), "mon_dog").unwrap();
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
            .is_err());
    };
    check_bad(&|bad| {
        bad["community"]["npcs"][0]["features"]["labor"]["cut"]["died"] =
            json!(world.elapsed_moves() + 1);
    });
    check_bad(&|bad| {
        let mut fake = Work::new(
            &world,
            crate::world::work::Job::named("sort_loot").unwrap(),
            Order {
                worker: Worker::Resident(1),
                target: Target::Here,
                pick: String::new(),
                tool: None,
                answer: Default::default(),
            },
            &Default::default(),
        );
        fake.zone = "valley".into();
        fake.total = 100;
        bad["community"]["npcs"][0]["features"]["labor"]["job"] =
            serde_json::to_value(fake).unwrap();
    });
    check_bad(&|bad| {
        bad["community"]["npcs"][0]["features"]["labor"]["cut"]["dissect"] = json!(true);
    });
    // Without lifecycle/butchery rules, `Butcher` and `Dissect` labor must be rejected.
    let no_butchery = || field(Some(Wave::CURRENT), "t_dirt", &["knife_butcher"], 8);
    let mut stripped = raw;
    stripped["community"]["npcs"][0]["features"]["labor"]["cut"] = serde_json::Value::Null;
    let mut nb = no_butchery();
    assert!(nb
        .restore_snapshot(&serde_json::from_value(stripped.clone()).unwrap(), |_| {
            unreachable!()
        })
        .is_err());
    stripped["community"]["npcs"][0]["features"]["labor"]["kind"] = json!("dissect");
    let mut nb_dissect = no_butchery();
    assert!(nb_dissect
        .restore_snapshot(&serde_json::from_value(stripped).unwrap(), |_| {
            unreachable!()
        })
        .is_err());
}

/// What: a companion with higher `survival` finishes butchery faster than an
/// untrained companion. Why: `npc-work` companion skill speed. How: compare
/// `resident_cut_moves` and total turns for `survival` 0 vs 6.
#[test]
fn a_companions_skills_change_the_pace() {
    let turns = |survival| {
        let mut world = skilled_field("t_dirt", &["knife_butcher"], survival, 0, 0);
        spawn_body_at(&mut world, at(7, 3), "mon_dog");
        zone(&mut world, "LOOT_CORPSE", at(7, 3));
        work(&mut world, LaborKind::Butcher).unwrap();
        let took = finish(&mut world);
        assert!(world.corpses().next().is_none());
        took
    };
    let (slow, fast) = (turns(0), turns(6));
    assert!(
        fast < slow,
        "expected skilled ({fast}) < unskilled ({slow})"
    );
}

/// What: TALK_ACTIVITIES dialogue orders assign and stop implemented
/// `LaborKind` work under `NPC_TALK_LABOR`, lock with `WorkUnavailable` when
/// no work/zone exists, and stay `Unsupported` on pre-`NPC_TALK_LABOR` waves.
/// Why: `#258`. How: spawn an ally with a `TALK_ACTIVITIES`-shaped topic.
#[test]
fn dialogue_orders_start_and_stop_companion_labor() {
    use super::super::TalkLock;

    let setup = |wave: Wave| {
        let data = checkout::data();
        let mut world = World::new(
            Map::from_cells(data, 12, 7, vec![tile("t_dirt"); 12 * 7]),
            at(1, 3),
        )
        .unwrap();
        world.enable_wave(wave).unwrap();
        let noon = Calendar::new(0, 12, 14).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.enable_senses(noon).unwrap();
        world.enable_settlement(noon).unwrap();
        let people = CommunityCatalog::from_json(
            &json!([
                {"type":"faction","id":"camp","name":"camp","likes_u":9,"respects_u":5},
                {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
                {"type":"talk_topic","id":"TALK_WORK_TEST","dynamic_line":"Work?",
                 "responses":[
                   {"text":"Sort","topic":"TALK_DONE","condition":{"not":"npc_has_activity"},"effect":"sort_loot"},
                   {"text":"Stop","topic":"TALK_DONE","condition":"npc_has_activity","effect":"revert_activity"}
                 ]},
                {"type":"npc","id":"hand","name_suffix":"hand","class":"helper","faction":"camp","chat":"TALK_WORK_TEST"}
            ])
            .to_string(),
        )
        .unwrap();
        world.enable_community(&people).unwrap();
        let id = world.spawn_npc("hand", at(2, 3)).unwrap();
        let npc = world.npc_mut(id);
        npc.duty = Duty::Follow;
        npc.hp = npc.max_hp();
        (world, id)
    };

    // Pre-NPC_TALK_LABOR keeps the old Unsupported lock (plus automatic exit reply).
    let (mut old, old_id) = setup(Wave::of_release("0.232.0").unwrap());
    old.interact_npc(old_id, NpcAction::Open).unwrap();
    let old_view = old.conversation(old_id).unwrap();
    assert!(old_view.replies.iter().all(|r| r.text != "Stop"));
    assert_eq!(
        old_view
            .replies
            .iter()
            .find(|r| r.text == "Sort")
            .unwrap()
            .locked,
        Some(TalkLock::Unsupported("sort_loot".into()))
    );

    // Current wave reports WorkUnavailable until a zone + item exist, then starts and stops.
    let (mut world, id) = setup(Wave::CURRENT);
    world.interact_npc(id, NpcAction::Open).unwrap();
    assert_eq!(
        world.conversation(id).unwrap().replies[0].locked,
        Some(TalkLock::WorkUnavailable)
    );
    zone(&mut world, "LOOT_UNSORTED", at(2, 3));
    zone(&mut world, "LOOT_WOOD", at(2, 2));
    world.place_item_by_id(at(2, 3), "2x4", 1).unwrap();
    world.interact_npc(id, NpcAction::Open).unwrap();
    assert_eq!(world.conversation(id).unwrap().replies[0].locked, None);
    world.interact_npc(id, NpcAction::Reply(0)).unwrap();
    assert_eq!(world.resident_labor(id), Some(LaborKind::Sort));

    world.interact_npc(id, NpcAction::Open).unwrap();
    let busy = world.conversation(id).unwrap();
    assert_eq!(busy.replies.len(), 1);
    assert_eq!(busy.replies[0].text, "Stop");
    world.interact_npc(id, NpcAction::Reply(0)).unwrap();
    assert_eq!(world.resident_labor(id), None);
}
