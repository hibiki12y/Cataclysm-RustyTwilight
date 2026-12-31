//! Wood work on a yard of dirt with the real data. The numbers are BN's.

use std::{collections::BTreeMap, sync::Arc};

use serde_json::{json, Value};

use super::numbers::{self, Effort, Planks};
use super::*;
use crate::{
    map::NativeFloor,
    random::Random,
    world::work::{Offer, WorkEnd, WorkReport},
    Calendar, Cell, Direction, FieldKind, Map, Survivor, Wave, WorldSnapshot,
};

const HOME: Point = Point { x: 5, y: 5 };
const EAST: Point = Point { x: 6, y: 5 };
const WEST: Point = Point { x: 4, y: 5 };
const LONG: u32 = 10_000_000;

fn data() -> &'static crate::Catalog {
    crate::catalog::checkout::data()
}

fn tile(id: &str) -> Cell<'static> {
    Cell {
        terrain: data().terrain(id).unwrap(),
        furniture: None,
    }
}

/// A 12 by 12 field of dirt, a survivor of STR 8 and DEX 8 in the middle.
fn yard_with(wave: Option<Wave>, dexterity: u8) -> World<'static> {
    yard_of(wave, dexterity, "t_dirt")
}

/// `east` is the terrain east of the survivor from the start.
fn yard_of(wave: Option<Wave>, dexterity: u8, east: &str) -> World<'static> {
    let mut cells = vec![tile("t_dirt"); 144];
    cells[5 * 12 + 6] = tile(east);
    let map = Map::from_cells(data(), 12, 12, cells);
    let mut world = World::new(map, HOME).unwrap();
    if let Some(wave) = wave {
        world.enable_wave(wave).unwrap();
    }
    let mut survivor = Survivor::new(data());
    (survivor.strength, survivor.dexterity) = (8, dexterity);
    world.set_survivor(survivor).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_needs().unwrap();
    assert_eq!(world.speed(), 100);
    world
}

fn yard() -> World<'static> {
    yard_with(Some(Wave::CURRENT), 8)
}

fn set(world: &mut World<'static>, at: Point, id: &str) {
    world.lay_terrain(at, id).unwrap();
}

fn give(world: &mut World<'static>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    world.give_starting_item(kind).unwrap()
}

fn drop_at(world: &mut World<'static>, at: Point, id: &str) {
    put(world, at, &[(id, 1)], false).unwrap();
}

fn at(world: &World<'_>, p: Point) -> String {
    world.map.at(p).unwrap().terrain.id.clone()
}

fn pile(world: &World<'_>, p: Point) -> BTreeMap<String, u32> {
    let mut pile = BTreeMap::new();
    for item in world.instances().filter(|i| i.position == Some(p)) {
        *pile.entry(world.item_id(item.kind).to_owned()).or_default() += 1;
    }
    pile
}

fn offers(world: &World<'_>, job: &Job) -> Vec<Offer> {
    let mut offers = world.nearby_offers();
    offers.retain(|offer| offer.job.id == job.id);
    offers
}

fn order(world: &World<'_>, job: &Job, pick: &str) -> Order {
    offers(world, job)
        .into_iter()
        .find(|o| o.order.pick == pick)
        .unwrap()
        .order
}

fn start(world: &mut World<'static>, job: &Job, pick: &str, budget: u32) -> WorkReport {
    let order = order(world, job, pick);
    world.start_work(job.id, order, budget).unwrap()
}

/// The ways of a fall as the survivor answers them.
const NORTH: u64 = 1;
const EAST_WAY: u64 = 3;
const WEST_WAY: u64 = 7;

/// Says which way the tree that is cut through falls.
fn say(world: &mut World<'static>, way: u64) -> WorkReport {
    let mut order = world.current_work().unwrap().order.clone();
    order.answer = Answer::Amount(way);
    world.start_work(CHOP_TREE.id, order, LONG).unwrap()
}

/// Cuts the tree through, is asked, and answers. The report has both times.
fn fell_to(world: &mut World<'static>, way: u64) -> WorkReport {
    let cut = start(world, &CHOP_TREE, "", LONG);
    assert_eq!(cut.end, WorkEnd::Stopped(which_way()));
    let mut done = say(world, way);
    done.moves += cut.moves;
    done
}

fn save(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: &Value) -> Result<World<'static>> {
    let saved: WorldSnapshot = serde_json::from_value(saved.clone())?;
    fresh.restore_snapshot(&saved, |_| unreachable!())?;
    Ok(fresh)
}

/// Every sound of this volume that a save still holds, as its time.
fn sounds(value: &Value, volume: u64, found: &mut Vec<u64>) {
    match value {
        Value::Object(map) => {
            if map.get("volume").and_then(Value::as_u64) == Some(volume) {
                if let Some(at) = map.get("at").and_then(Value::as_u64) {
                    found.push(at);
                }
            }
            map.values().for_each(|v| sounds(v, volume, found));
        }
        Value::Array(list) => list.iter().for_each(|v| sounds(v, volume, found)),
        _ => {}
    }
}

/// Checks `iuse::chop_moves`: whole seconds, never below ten minutes. Each
/// number is `max(600, (60 - attribute) * 60 / AXE) * 100` by hand.
#[test]
fn chop_moves_are_bn_seconds() {
    for (attribute, axe, moves) in [
        (8, 1, 312_000),
        (8, 2, 156_000),
        (8, 3, 104_000),
        (8, 5, 62_400),
        (9, 2, 153_000),
        (10, 3, 100_000),
        (12, 5, 60_000),
        (20, 4, 60_000),
        (1, 1, 354_000),
        (70, 1, 60_000),
    ] {
        assert_eq!(
            numbers::chop_moves(attribute, axe),
            moves,
            "{attribute} {axe}"
        );
    }
}

/// Checks BN `line_to` with a slope, which may miss its end. The expected
/// squares are traced by hand through `bresenham`.
#[test]
fn the_fall_line_is_bns() {
    let line = |to, t| numbers::fall_line([0, 0], to, t);
    assert_eq!(line([3, 0], 5), [[1, 0], [2, 0], [3, 0]]);
    assert_eq!(line([3, 1], 1), [[1, 1], [2, 1], [3, 1]]);
    assert_eq!(line([3, 1], 8), [[1, 1], [2, 2], [3, 2]]);
    assert_eq!(line([4, 1], 8), [[1, 1], [2, 2], [3, 2], [4, 2]]);
    assert_eq!(line([2, -1], 3), [[1, -1], [2, -2]]);
    assert_eq!(line([2, 4], 8), [[1, 1], [2, 2], [2, 3], [3, 4]]);
    assert_eq!(line([-3, -3], 8), [[-1, -1], [-2, -2], [-3, -3]]);
    assert_eq!(line([0, 0], 3), [[0, 0]]);
}

/// Checks BN's integer divisions of the effort and the athletics discount of
/// `mod_stamina` (f32, cut toward zero, at least 0.667).
#[test]
fn effort_follows_bn() {
    for (moves, kcal, thirst, fatigue, stamina) in [
        (104_000, 13, 1, 2, 104),
        (156_000, 19, 2, 4, 156),
        (312_000, 39, 4, 8, 312),
        (60_000, 7, 1, 1, 60),
    ] {
        let want = Effort {
            kcal,
            thirst,
            fatigue,
            stamina,
        };
        assert_eq!(numbers::effort(moves), want);
    }
    for (level, lost) in [(0, 104), (3, 93), (5, 86), (10, 69)] {
        assert_eq!(numbers::eased(104, level), lost, "{level}");
    }
    assert_eq!(numbers::eased(312, 10), 208);
}

/// Checks BN `chop_planks_finish`: the sample is cut toward zero, the scraps
/// come from `10 - planks` before the limit, and BN `rng` swaps bounds. Each
/// case draws 2000 times and sees both ends of its range.
#[test]
fn planks_and_scraps_follow_bn() {
    for (cut, planks, low, high) in [
        (4.99, 4, 6, 18),
        (5.0, 5, 5, 15),
        (-0.9, 0, 10, 30),
        (-1.2, 0, 11, 33),
        (10.4, 10, 0, 0),
        (12.3, 10, 0, 0),
    ] {
        let (mut least, mut most) = (u32::MAX, 0);
        for seed in 0..2000 {
            let got = numbers::planks(cut, &mut Random(seed));
            assert_eq!(got.planks, planks, "{cut}");
            (least, most) = (least.min(got.scraps), most.max(got.scraps));
        }
        assert_eq!((least, most), (low, high), "{cut}");
    }
}

/// Acceptance 1 and 3. Checks the time of felling with each axe: BN moves
/// from STR (DEX for a POWERED tool) and AXE, and world moves at BN's pace of
/// the best axe in reach. The offers carry both numbers.
#[test]
fn felling_takes_bn_time() {
    for (tool, dexterity, moves, world_moves) in [
        ("ax", 8, 104_000, 98_114),
        ("hatchet", 8, 156_000, 148_572),
        ("saw", 8, 156_000, 148_572),
        ("primitive_axe", 8, 312_000, 300_000),
        ("chainsaw_on", 12, 60_000, 0),
    ] {
        let mut world = yard_with(Some(Wave::CURRENT), dexterity);
        set(&mut world, EAST, "t_tree");
        drop_at(&mut world, WEST, tool);
        let lines = offers(&world, &CHOP_TREE);
        assert_eq!((lines.len(), &lines[0].ask), (1, &Ask::Nothing), "{tool}");
        let plan = lines[0].plan.clone().unwrap();
        assert_eq!(plan.moves, moves, "{tool}");
        let work = Work::new(&world, &CHOP_TREE, lines[0].order.clone(), &plan);
        if world_moves > 0 {
            assert_eq!(world.work_time(&work), Some(world_moves), "{tool}");
        }
    }
}

/// The squares of the fall that the dice of a started work give.
fn line_of(work: &Work, tree: Point, way: [i32; 2]) -> Vec<Point> {
    let mut rolls = work.rolls;
    let jitter = [(); 2].map(|()| numbers::between(-1, 1, &mut rolls));
    let slope = numbers::between(1, 8, &mut rolls);
    let from = [i32::from(tree.x), i32::from(tree.y)];
    let to = [0, 1].map(|i| from[i] + 3 * way[i] + jitter[i]);
    numbers::fall_line(from, to, slope)
        .into_iter()
        .map(|[x, y]| Point {
            x: x as u16,
            y: y as u16,
        })
        .collect()
}

/// Acceptance 1. Checks a whole felling to the east: the time, the trunk on
/// exactly the line that the dice give, the stump, the noises and BN's effort
/// (13 kcal, 1 thirst, 2 fatigue, 104 stamina). A run that only waits as long
/// shows what the clock alone takes.
#[test]
fn a_felled_tree_lies_on_its_line() {
    let mut world = yard();
    set(&mut world, EAST, "t_tree");
    give(&mut world, "ax");
    let mut idle = world.clone();
    let mut probe = world.clone();
    start(&mut probe, &CHOP_TREE, "", 1);
    let line = line_of(probe.current_work().unwrap(), EAST, [1, 0]);
    assert!((2..=4).contains(&line.len()));

    let report = fell_to(&mut world, EAST_WAY);
    assert_eq!((report.moves, report.end), (98_114, WorkEnd::Finished));
    // BN says it twice.
    assert_eq!(report.said.len(), 2);
    assert_eq!(report.said[0].en, "You finish chopping down a tree.");
    assert_eq!(report.said[0].ko, "벌목을 마쳤다.");
    assert_eq!(at(&world, EAST), "t_stump");
    for y in 0..12 {
        for x in 0..12 {
            let p = Point { x, y };
            let trunk = line.contains(&p);
            assert_eq!(at(&world, p) == "t_trunk", trunk, "{p:?}");
        }
    }
    idle.advance_time(98_114).unwrap();
    let (worked, waited) = (world.needs().unwrap(), idle.needs().unwrap());
    assert_eq!(waited.stored_kcal - worked.stored_kcal, 13);
    assert_eq!(worked.thirst - waited.thirst, 1);
    assert_eq!(worked.fatigue - waited.fatigue, 2);
    let stamina = |w: &World<'_>| w.survivor().unwrap().stamina;
    assert_eq!(stamina(&idle) - stamina(&world), 104);
    let mut fall = Vec::new();
    sounds(&save(&world), 140, &mut fall);
    assert!(!fall.is_empty());
}

/// Checks BN `map::batter` under the fall: another tree breaks into its long
/// sticks and splinters, and a chair under the survivor breaks without hurting
/// anybody.
#[test]
fn the_falling_trunk_breaks_what_it_hits() {
    let mut world = yard();
    set(&mut world, EAST, "t_tree");
    let mut rolls = Random(3);
    world.batter_down(EAST, FALL_FORCE, FALL_TRIES, &mut rolls);
    let pile_of_tree = pile(&world, EAST);
    assert!((3..=10).contains(&pile_of_tree["stick_long"]));
    assert!((10..=25).contains(&pile_of_tree["splinter"]));

    let mut chair = world.map.at(HOME).unwrap();
    chair.furniture = data().furniture("f_chair");
    world.edit_site(HOME, chair);
    let health = world.hp;
    world.batter_down(HOME, FALL_FORCE, FALL_TRIES, &mut rolls);
    assert!(world.map.at(HOME).unwrap().furniture.is_none());
    assert!(!pile(&world, HOME).is_empty());
    assert_eq!(world.hp, health);
}

/// The squares that any fall to the east can reach.
fn east_reach() -> impl Iterator<Item = Point> {
    (7..=10).flat_map(|x| (3..=7).map(move |y| Point { x, y }))
}

/// Checks BN `chop_tree_finish`, which lays the trunk on every square of its
/// line: deep water gets a bridge and stairs are covered. How: fill all that a
/// fall to the east can reach, fell, compare with the line of the dice, and
/// load the save again.
#[test]
fn the_trunk_covers_water_and_stairs() {
    for terrain in ["t_water_dp", "t_stairs_down"] {
        let fresh = || {
            let mut world = yard_of(Some(Wave::CURRENT), 8, "t_tree");
            give(&mut world, "ax");
            world
        };
        let mut world = fresh();
        for p in east_reach() {
            set(&mut world, p, terrain);
        }
        let mut probe = world.clone();
        start(&mut probe, &CHOP_TREE, "", 1);
        let line = line_of(probe.current_work().unwrap(), EAST, [1, 0]);
        fell_to(&mut world, EAST_WAY);
        for p in east_reach() {
            let want = if line.contains(&p) {
                "t_trunk"
            } else {
                terrain
            };
            assert_eq!(at(&world, p), want, "{terrain} {p:?}");
        }
        let saved = save(&world);
        assert_eq!(save(&load(fresh(), &saved).unwrap()), saved);
    }
}

/// Checks BN `map::bash_vehicle`: each try hits one part of the square, drawn
/// from all of them, with BN's aimed blow. A crash into the whole mount would
/// take health from every part. How: one try and then five on the middle of a
/// parked car, over many dice.
#[test]
fn the_fall_hits_one_part_of_a_vehicle_at_a_time() {
    let mut base = yard();
    base.enable_vehicles(data().vehicle_catalog().unwrap(), noon())
        .unwrap();
    let origin = Point { x: 8, y: 2 };
    let id = base
        .spawn_vehicle("car", origin, Direction::East, 50)
        .unwrap();
    let before = base.vehicle(id).unwrap().clone();
    let here: Vec<usize> = (0..before.parts.len())
        .filter(|&i| before.position(before.parts[i].offset) == Some(origin))
        .collect();
    assert!(here.len() > 2);
    let mut hit = std::collections::BTreeSet::new();
    for seed in 0..60 {
        let mut world = base.clone();
        world.batter_down(origin, FALL_FORCE, 1, &mut Random(seed));
        let after = world.vehicle(id).unwrap();
        let changed: Vec<usize> = (0..before.parts.len())
            .filter(|&i| after.parts[i].hp != before.parts[i].hp)
            .collect();
        assert!(changed.len() <= 1, "{changed:?}");
        assert!(changed.iter().all(|i| here.contains(i)));
        hit.extend(changed);
        assert_eq!(
            at(&world, origin),
            "t_dirt",
            "the vehicle spares the ground"
        );
    }
    assert!(hit.len() > 1, "{hit:?}");
}

fn noon() -> Calendar {
    Calendar::new(0, 12, 14).unwrap()
}

/// Checks BN `bash_field`: a web takes the blow, so furniture under it is
/// spared and the tries end.
#[test]
fn a_web_takes_the_blow() {
    let mut world = yard();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_environment(noon(), 2).unwrap();
    world.enable_thermoregulation().unwrap();
    world.enable_hazard_fields().unwrap();
    world.enable_web_fields().unwrap();
    let mut chair = world.map.at(EAST).unwrap();
    chair.furniture = data().furniture("f_chair");
    world.edit_site(EAST, chair);
    world.add_field(EAST, FieldKind::Web, 3).unwrap();
    world.batter_down(EAST, FALL_FORCE, FALL_TRIES, &mut Random(3));
    assert!(world.map.at(EAST).unwrap().furniture.is_some());
    assert_eq!(world.tear_web(EAST), 0, "the web is gone");
    world.batter_down(EAST, FALL_FORCE, FALL_TRIES, &mut Random(3));
    assert!(world.map.at(EAST).unwrap().furniture.is_none());
}

/// Checks BN `map::bash_items`: every try shatters each glass item with one
/// chance in two, and its liquid stays. Dirt takes three tries, so about one
/// bottle in eight lives. How: 40 bottles of water under one batter.
#[test]
fn the_fall_shatters_glass_and_keeps_its_water() {
    let mut world = yard();
    let bottle = data().item_kind("bottle_glass").unwrap();
    let water = data().item_kind("water_clean").unwrap();
    put(&mut world, EAST, &[("bottle_glass", 40)], false).unwrap();
    let bottles: Vec<u64> = world
        .instances()
        .filter(|i| i.kind == bottle)
        .map(|i| i.id)
        .collect();
    assert_eq!(bottles.len(), 40);
    for &id in &bottles {
        world.place_liquid(id, water, 1).unwrap();
    }
    world.batter_down(EAST, FALL_FORCE, FALL_TRIES, &mut Random(11));
    let left = world.instances().filter(|i| i.kind == bottle).count();
    assert!(left < 15, "{left}");
    let loose = world.instances().filter(|i| i.kind == water).count();
    assert!(loose >= 1, "{loose}");
    let mut heard = Vec::new();
    sounds(&save(&world), 70, &mut heard);
    assert!(!heard.is_empty());
    let saved = save(&world);
    assert_eq!(save(&load(yard(), &saved).unwrap()), saved);
}

/// Acceptance 1. Checks sawing a carried log and splitting the trunk under the
/// worker's own feet.
#[test]
fn a_carried_log_and_the_own_square_work() {
    let mut world = yard();
    give(&mut world, "log");
    drop_at(&mut world, WEST, "hatchet");
    let report = start(&mut world, &CHOP_PLANKS, "", LONG);
    assert_eq!(report.end, WorkEnd::Finished);
    let log = data().item_kind("log").unwrap();
    assert!(world.instances().all(|i| i.kind != log));
    assert!(pile(&world, HOME).contains_key("splinter"));

    let mut world = yard();
    set(&mut world, HOME, "t_trunk");
    give(&mut world, "ax");
    let report = start(&mut world, &CHOP_LOGS, "", LONG);
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(at(&world, HOME), "t_dirt");
    assert!(pile(&world, HOME)["log"] >= 2);
}

/// Checks BN `chop_tree_finish` for an NPC: it draws one of the nine
/// directions, so the trunk mostly reaches two squares or more from the tree.
/// With no direction it would stay next to the stump. How: a resident's work
/// with many dice.
#[test]
fn a_resident_draws_the_direction() {
    let mut base = yard_of(Some(Wave::CURRENT), 8, "t_tree");
    let people = crate::community::CommunityCatalog::from_json(
        &json!([
            {"type":"faction","id":"camp","name":"camp","likes_u":2,"respects_u":1},
            {"type":"npc_class","id":"helper","name":"helper","job_description":"guard"},
            {"type":"npc","id":"guard","name_suffix":"guard","class":"helper","faction":"camp"}
        ])
        .to_string(),
    )
    .unwrap();
    base.enable_community(&people).unwrap();
    base.spawn_npc("guard", Point { x: 7, y: 5 }).unwrap();
    drop_at(&mut base, Point { x: 7, y: 5 }, "ax");
    let line = base
        .work_offers(Worker::Resident(1), &Target::Square(EAST))
        .remove(0);
    let plan = line.plan.unwrap();
    let (mut far, mut near, mut sides) = (0, 0, std::collections::BTreeSet::new());
    for seed in 0..270 {
        let mut world = base.clone();
        let mut work = Work::new(&world, &CHOP_TREE, line.order.clone(), &plan);
        assert_eq!(work.order.answer, Answer::None);
        work.rolls = Random(seed);
        fell(&mut world, &mut work).unwrap();
        let mut reach = 0;
        for y in 0..12_u16 {
            for x in 0..12_u16 {
                if at(&world, Point { x, y }) != "t_trunk" {
                    continue;
                }
                let (dx, dy) = (i32::from(x) - 6, i32::from(y) - 5);
                reach = reach.max(dx.abs().max(dy.abs()));
                if dx.abs().max(dy.abs()) >= 2 {
                    sides.insert((dx.signum(), dy.signum()));
                }
            }
        }
        if reach >= 2 {
            far += 1;
        } else {
            near += 1;
        }
    }
    assert!(far > 180 && near > 0, "{far} {near}");
    assert_eq!(sides.len(), 8, "{sides:?}");
}

/// Checks that only a minute that begins during the work sounds, BN
/// `once_every_this_tick`. How: stop at 0:01:10, wait until 0:05:30 and go on.
#[test]
fn a_pause_does_not_sound_at_once() {
    let mut world = yard();
    set(&mut world, EAST, "t_trunk");
    give(&mut world, "ax");
    start(&mut world, &CHOP_LOGS, "", 7_000);
    world.advance_time(26_000).unwrap();
    world.continue_work(1_000).unwrap();
    assert_eq!(world.current_work().unwrap().notes, json!(1));
    world.continue_work(3_000).unwrap();
    assert_eq!(world.current_work().unwrap().notes, json!(6));
}

fn native(z: i32) -> NativeFloor {
    NativeFloor {
        bare: Default::default(),
        origin: [0, 0, z],
        saved: 1,
        connections: [0; 6],
        offsets: Default::default(),
        sky: [((0, 0), [0; 12])].into(),
        sites: Default::default(),
    }
}

/// Checks BN `collapse_at` at the stump: the treetop above the tree opens.
/// A tree without a roof in the data falls without an error.
#[test]
fn the_crown_comes_down_with_the_tree() {
    let mut world = yard();
    world.map.native = Some(Arc::new(native(0)));
    set(&mut world, EAST, "t_tree");
    let mut above = Map::from_cells(data(), 12, 12, {
        let mut cells = vec![tile("t_flat_roof"); 144];
        cells[5 * 12 + 6] = tile("t_treetop");
        cells
    });
    above.native = Some(Arc::new(native(1)));
    above.set_elevation(1);
    let above = World::new(above, HOME).unwrap();
    world.enter_zone("above", Some(above)).unwrap();
    world.enter_zone("valley", None).unwrap();
    give(&mut world, "ax");
    assert_eq!(fell_to(&mut world, WEST_WAY).end, WorkEnd::Finished);
    let crown = world.zone_map("above").unwrap().at(EAST).unwrap();
    assert_eq!(crown.terrain.id, "t_open_air");

    let mut cacao = yard();
    set(&mut cacao, EAST, "t_tree_cacao");
    give(&mut cacao, "ax");
    assert_eq!(fell_to(&mut cacao, EAST_WAY).end, WorkEnd::Finished);
    assert_eq!(at(&cacao, EAST), "t_stump");
}

/// Acceptance 1. Checks BN `chop_logs_finish` on a trunk and a stump: the
/// time is that of a tree, the yields span BN's ranges over 200 dice and the
/// square becomes dirt. A lake trunk is not offered.
#[test]
fn splitting_gives_bn_yields() {
    for (terrain, logs, other, least, most) in [
        ("t_trunk", [2, 3], "stick_long", 0, 1),
        ("t_stump", [0, 2], "splinter", 5, 15),
    ] {
        let mut base = yard();
        set(&mut base, EAST, terrain);
        give(&mut base, "ax");
        let line = offers(&base, &CHOP_LOGS).remove(0);
        let plan = line.plan.unwrap();
        assert_eq!(plan.moves, 104_000);
        let work = Work::new(&base, &CHOP_LOGS, line.order.clone(), &plan);
        assert_eq!(base.work_time(&work), Some(98_114));
        let (mut seen_logs, mut seen_other) = ([9, 0], [99, 0]);
        for seed in 0..200 {
            let mut world = base.clone();
            let mut work = work.clone();
            work.rolls = Random(seed);
            split(&mut world, &mut work).unwrap();
            assert_eq!(at(&world, EAST), "t_dirt");
            let pile = pile(&world, EAST);
            let count = |id: &str| pile.get(id).copied().unwrap_or(0);
            seen_logs = [
                seen_logs[0].min(count("log")),
                seen_logs[1].max(count("log")),
            ];
            seen_other = [
                seen_other[0].min(count(other)),
                seen_other[1].max(count(other)),
            ];
        }
        assert_eq!(seen_logs, logs, "{terrain}");
        assert_eq!(seen_other, [least, most], "{terrain}");
    }
    let mut lake = yard();
    set(&mut lake, EAST, "t_lake_trunk");
    give(&mut lake, "ax");
    assert!(offers(&lake, &CHOP_LOGS).is_empty());
}

/// Acceptance 1. Checks sawing: twenty minutes with a hatchet (BN pace 105,
/// 114286 world moves) or a circular saw (pace 100), no axe of level one,
/// a log beside the survivor is refused, the log goes at the start, and the
/// products are BN's formula on the dice of the work.
#[test]
fn sawing_a_log_gives_bn_planks() {
    let mut world = yard();
    drop_at(&mut world, HOME, "log");
    drop_at(&mut world, WEST, "hatchet");
    let line = offers(&world, &CHOP_PLANKS).remove(0);
    let plan = line.plan.clone().unwrap();
    assert_eq!(plan.moves, 120_000);
    assert_eq!(
        plan.note.clone().unwrap().en,
        "about 2 planks, uses the log at once"
    );
    let work = Work::new(&world, &CHOP_PLANKS, line.order.clone(), &plan);
    assert_eq!(world.work_time(&work), Some(114_286));
    let mut probe = world.clone();
    start(&mut probe, &CHOP_PLANKS, "", 1);
    assert!(!pile(&probe, HOME).contains_key("log"));
    assert_eq!(
        probe.current_work().unwrap().order.target,
        Target::Square(HOME)
    );
    let mut rolls = probe.current_work().unwrap().rolls;
    let cut = 2. + rolls.normal_offset(1.);
    let Planks { planks, scraps } = numbers::planks(cut, &mut rolls);
    let report = start(&mut world, &CHOP_PLANKS, "", LONG);
    assert_eq!((report.moves, report.end), (114_286, WorkEnd::Finished));
    let pile = pile(&world, HOME);
    assert!(!pile.contains_key("log"));
    assert_eq!(pile.get("2x4").copied().unwrap_or(0), planks);
    assert_eq!(pile.get("splinter").copied().unwrap_or(0), scraps);
    assert!(report
        .said
        .iter()
        .any(|w| w.en == "You waste a lot of the wood."));

    let mut saw_only = yard();
    drop_at(&mut saw_only, HOME, "log");
    drop_at(&mut saw_only, WEST, "circsaw_on");
    let line = offers(&saw_only, &CHOP_PLANKS).remove(0);
    let plan = line.plan.unwrap();
    let work = Work::new(&saw_only, &CHOP_PLANKS, line.order, &plan);
    assert_eq!(saw_only.work_time(&work), Some(120_000));

    let mut weak = yard();
    drop_at(&mut weak, HOME, "log");
    drop_at(&mut weak, WEST, "hand_axe");
    assert_eq!(
        offers(&weak, &CHOP_PLANKS)[0].plan.clone().unwrap_err().en,
        "There is no tool for this in reach."
    );

    let mut aside = yard();
    drop_at(&mut aside, EAST, "log");
    drop_at(&mut aside, WEST, "hatchet");
    let line = offers(&aside, &CHOP_PLANKS).remove(0);
    let refused = line.plan.unwrap_err();
    assert_eq!(refused.en, "Stand on the log or pick it up first.");
    assert_eq!(refused.ko, "통나무 위에 서거나 통나무를 들어야 합니다.");
    let before = save(&aside);
    assert!(aside.start_work(CHOP_PLANKS.id, line.order, LONG).is_err());
    assert_eq!(save(&aside), before);
}

/// Checks BN `chop_tree_do_turn`: one sound of 85 at the work for each minute
/// that begins, none before the first. The job remembers the last minute.
#[test]
fn the_tool_sounds_once_a_minute() {
    let mut world = yard();
    set(&mut world, EAST, "t_trunk");
    give(&mut world, "ax");
    start(&mut world, &CHOP_LOGS, "", 5_900);
    assert!(world.current_work().unwrap().notes.is_null());
    world.continue_work(200).unwrap();
    assert_eq!(world.current_work().unwrap().notes, json!(1));
    let mut heard = Vec::new();
    sounds(&save(&world), u64::from(CHOP_VOLUME), &mut heard);
    assert!(!heard.is_empty() && heard.iter().all(|&at| (6_000..=6_100).contains(&at)));
}

/// Checks BN's charges: the repair kit pays five once at the start, not again
/// on resumption, and four are refused without any change.
#[test]
fn a_powered_kit_pays_once() {
    let charged = |charges: u32| {
        let mut world = yard();
        set(&mut world, EAST, "t_trunk");
        let kit = StartingItem {
            id: "misc_repairkit".into(),
            count: 1,
            charges: Some(charges),
            ammo: Some("duct_tape".into()),
            ..StartingItem::default()
        };
        world.place_overflowing(WEST, &[kit], false).unwrap();
        let kit = world
            .instances()
            .find(|i| i.position == Some(WEST))
            .unwrap();
        (world, kit.id)
    };
    let (mut world, kit) = charged(5);
    start(&mut world, &CHOP_LOGS, "", 100);
    assert_eq!(world.tool_charges(kit), Some(0));
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    assert_eq!(world.tool_charges(kit), Some(0));

    let (mut short, _) = charged(4);
    let line = offers(&short, &CHOP_LOGS).remove(0);
    assert_eq!(
        line.plan.unwrap_err().en,
        "The tool does not have enough charges."
    );
    let before = save(&short);
    assert!(short.start_work(CHOP_LOGS.id, line.order, LONG).is_err());
    assert_eq!(save(&short), before);
}

/// Checks that BN's effort can kill, after the tree is down.
#[test]
fn the_effort_can_be_the_last() {
    let mut world = yard();
    set(&mut world, EAST, "t_tree");
    give(&mut world, "ax");
    start(&mut world, &CHOP_TREE, "", LONG);
    world.needs.as_mut().unwrap().stored_kcal = 13;
    say(&mut world, EAST_WAY);
    assert_eq!(at(&world, EAST), "t_stump");
    assert_eq!(world.hp, 0);
}

/// Acceptance 2. Checks that a new enemy stops a split, and that a save and a
/// fresh load at any cut end like one run: the same map, items, dice, needs
/// and notes. The same for a tree, which then asks for its direction.
#[test]
fn split_and_reloaded_work_ends_like_one_run() {
    for (job, terrain) in [(&CHOP_LOGS, "t_trunk"), (&CHOP_TREE, "t_tree")] {
        let tree = job.id == CHOP_TREE.id;
        let fresh = || {
            let mut world = yard_of(Some(Wave::CURRENT), 8, terrain);
            give(&mut world, "ax");
            world
        };
        let mut whole = fresh();
        let report = if tree {
            fell_to(&mut whole, NORTH)
        } else {
            start(&mut whole, job, "", LONG)
        };
        assert_eq!(report.moves, 98_114);
        for cut in [1, 5_999, 6_000, 6_001, 98_113] {
            let mut first = fresh();
            let report = start(&mut first, job, "", cut);
            assert_eq!((report.moves, report.end), (cut, WorkEnd::Spent));
            let saved = save(&first);
            let mut copy = load(fresh(), &saved).unwrap();
            assert_eq!(save(&copy), saved, "{cut}");
            let mut report = copy.continue_work(LONG).unwrap();
            assert_eq!(report.moves, 98_114 - cut);
            if tree {
                // The question survives a load too.
                copy = load(fresh(), &save(&copy)).unwrap();
                report = say(&mut copy, NORTH);
            }
            assert_eq!(report.end, WorkEnd::Finished);
            assert_eq!(save(&copy), save(&whole), "{cut}");
        }
    }
    let mut world = yard();
    set(&mut world, EAST, "t_trunk");
    give(&mut world, "ax");
    start(&mut world, &CHOP_LOGS, "", 6_000);
    world
        .spawn_monster(Point { x: 9, y: 5 }, "mon_zombie")
        .unwrap();
    let report = world.continue_work(LONG).unwrap();
    assert_eq!(report.end, WorkEnd::Disturbed);
    assert!(world.current_work().unwrap().remaining() > 0);
}

/// Acceptance 2. Checks BN `iuse::lumber`: the log is used when the sawing
/// starts and `no_resume` loses the work, so an interruption loses the log.
#[test]
fn an_interrupted_sawing_loses_the_log() {
    let mut world = yard();
    drop_at(&mut world, HOME, "log");
    drop_at(&mut world, WEST, "hatchet");
    start(&mut world, &CHOP_PLANKS, "", 60_000);
    world
        .spawn_monster(Point { x: 10, y: 5 }, "mon_zombie")
        .unwrap();
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Disturbed);
    world.advance_time(100).unwrap();
    assert!(world.current_work().is_none());
    assert!(pile(&world, HOME).is_empty());
    assert!(offers(&world, &CHOP_PLANKS).is_empty());
}

/// Checks that running work does not look for its wood again, as BN's handlers
/// do not: a tree that is gone still falls, and a trunk that is gone turns the
/// square into dirt without anything to pick up.
#[test]
fn vanished_wood_ends_as_in_bn() {
    let mut world = yard();
    set(&mut world, EAST, "t_tree");
    give(&mut world, "ax");
    start(&mut world, &CHOP_TREE, "", 100);
    set(&mut world, EAST, "t_dirt");
    let report = world.continue_work(LONG).unwrap();
    assert_eq!(report.end, WorkEnd::Stopped(which_way()));
    assert_eq!(say(&mut world, EAST_WAY).end, WorkEnd::Finished);
    assert_eq!(at(&world, EAST), "t_stump");

    let mut world = yard();
    set(&mut world, EAST, "t_trunk");
    give(&mut world, "ax");
    start(&mut world, &CHOP_LOGS, "", 100);
    set(&mut world, EAST, "t_floor");
    let report = world.continue_work(LONG).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(at(&world, EAST), "t_dirt");
    assert!(pile(&world, EAST).is_empty());
}

/// Checks the saved fields that only these jobs write: a restored minute must
/// lie between the start and now, no job has a pick, and only a tree has one
/// of the nine answers.
#[test]
fn a_save_that_play_cannot_write_is_refused() {
    let mut world = yard();
    set(&mut world, EAST, "t_trunk");
    give(&mut world, "ax");
    start(&mut world, &CHOP_LOGS, "", 6_100);
    let work = world.current_work().unwrap().clone();
    let refused = |change: &dyn Fn(&mut Work)| {
        let mut work = work.clone();
        change(&mut work);
        check(&world, &work, Kind::Logs).is_err()
    };
    assert!(!refused(&|_| {}));
    assert!(!refused(&|w| w.notes = Value::Null));
    assert!(refused(&|w| w.notes = json!(2)));
    assert!(refused(&|w| w.notes = json!("1")));
    assert!(refused(&|w| w.order.pick = "n".into()));
    assert!(refused(&|w| w.order.target = Target::Item(1)));
    assert!(refused(&|w| w.order.answer = Answer::Amount(3)));
    for (answer, good) in [(1, true), (9, true), (10, false), (0, false)] {
        let mut tree = work.clone();
        tree.order.answer = Answer::Amount(answer);
        assert_eq!(check(&world, &tree, Kind::Tree).is_ok(), good, "{answer}");
    }
}

/// Checks a BN activity of each job: `placement` and the axe are read, a
/// tree then asks for its direction, sawing needs no log, and the time left is
/// BN's (4000 moves at pace 106 take 3774).
#[test]
fn bn_activities_go_on() {
    for (job, id, terrain) in [
        (&CHOP_TREE, "ACT_CHOP_TREE", "t_tree"),
        (&CHOP_LOGS, "ACT_CHOP_LOGS", "t_stump"),
        (&CHOP_PLANKS, "ACT_CHOP_PLANKS", "t_dirt"),
    ] {
        let mut world = yard();
        set(&mut world, EAST, terrain);
        let ax = give(&mut world, "ax");
        let planks = job.id == CHOP_PLANKS.id;
        let row = json!({"type": id, "placement": [6, 5, 0], "tools": if planks { json!([]) } else { json!([{}]) }});
        let saved = SavedActivity {
            row: &row,
            absolute: &|_| Some(EAST),
            bubble: &|_| None,
            item: &|_| Some(ax),
        };
        let activity = job.activities[0];
        assert_eq!(activity.id, id);
        let read = (activity.read)(&world, Worker::Survivor, &saved).unwrap();
        assert!(read.order.pick.is_empty() && read.notes.is_null());
        let work = Work::imported(&world, job, read.order, 104_000, 4_000).unwrap();
        let report = world.resume_work(work, LONG).unwrap();
        assert_eq!(report.moves, 3_774, "{id}");
        if job.id == CHOP_TREE.id {
            assert_eq!(report.end, WorkEnd::Stopped(which_way()));
            assert_eq!(say(&mut world, NORTH).end, WorkEnd::Finished);
        } else {
            assert_eq!(report.end, WorkEnd::Finished, "{id}");
        }

        let lost = SavedActivity {
            absolute: &|_| None,
            ..saved
        };
        assert!((activity.read)(&world, Worker::Survivor, &lost).is_err());
    }
}

/// Checks BN's backlog: a split that an earlier order left paused comes back
/// after a tree is felled, although the tree waits one command for its way.
/// How: half a split, a whole tree, a reload while it asks, the answer.
#[test]
fn a_felled_tree_gives_the_paused_split_back() {
    let mut world = yard();
    give(&mut world, "ax");
    set(&mut world, WEST, "t_trunk");
    set(&mut world, EAST, "t_tree");
    start(&mut world, &CHOP_LOGS, "", 1_000);
    let split = world.current_work().unwrap().clone();
    assert!(split.worked > 0);

    let cut = start(&mut world, &CHOP_TREE, "", LONG);
    assert_eq!(cut.end, WorkEnd::Stopped(which_way()));
    let asked = offers(&world, &CHOP_TREE);
    assert_eq!(asked[0].label, Some(which_way()));
    // Asking again keeps both.
    assert_eq!(world.continue_work(LONG).unwrap().end, cut.end);

    let saved = save(&world);
    let mut copy = load(yard(), &saved).unwrap();
    assert_eq!(save(&copy), saved);
    assert_eq!(say(&mut copy, EAST_WAY).end, WorkEnd::Finished);
    assert_eq!(copy.current_work(), Some(&split));
    assert!(save(&copy)["features"]["work"].get("held").is_none());
    assert_eq!(say(&mut world, EAST_WAY).end, WorkEnd::Finished);
    assert_eq!(world.current_work(), Some(&split));
}

/// Checks that giving up the cut tree gives up what it held, and that a save
/// with paused work beside unfinished work is refused.
#[test]
fn paused_work_is_held_only_beside_done_work() {
    let mut world = yard();
    give(&mut world, "ax");
    set(&mut world, WEST, "t_trunk");
    set(&mut world, EAST, "t_tree");
    start(&mut world, &CHOP_LOGS, "", 1_000);
    start(&mut world, &CHOP_TREE, "", LONG);
    let mut forged = save(&world);
    let record = &mut forged["features"]["work"];
    assert!(record.get("held").is_some());
    record["work"]["worked"] = json!(0);
    let sound = save(&world);
    assert!(load(yard(), &sound).is_ok());
    assert!(load(yard(), &forged).is_err());
    world.cancel_work().unwrap();
    assert!(save(&world)["features"].get("work").is_none());
}

/// Checks BN `bash_ter_furn`: a blow that breaks nothing is heard, at 70 dB
/// without a `sound_fail_vol`, and a solid tile that cannot be bashed at 80.
/// How: blows without force on rock, on a fault and on shallow water.
#[test]
fn a_blow_that_breaks_nothing_is_heard() {
    for (terrain, volume) in [("t_rock", 70), ("t_fault", 80), ("t_water_sh", 0)] {
        let mut world = yard();
        set(&mut world, EAST, terrain);
        world.batter_down(EAST, 0, FALL_TRIES, &mut Random(3));
        assert_eq!(at(&world, EAST), terrain);
        for loud in [70, 80] {
            let mut heard = Vec::new();
            sounds(&save(&world), loud, &mut heard);
            assert_eq!(!heard.is_empty(), loud == volume, "{terrain} {loud}");
        }
    }
}

fn each_object(value: &mut Value, visit: &mut dyn FnMut(&mut serde_json::Map<String, Value>)) {
    match value {
        Value::Object(map) => {
            visit(map);
            map.values_mut().for_each(|v| each_object(v, visit));
        }
        Value::Array(list) => list.iter_mut().for_each(|v| each_object(v, visit)),
        _ => {}
    }
}

/// Checks that the liquid of a shattered bottle keeps what cold did to its
/// age, as BN moves the content item itself. How: a cooled bottle of milk
/// shatters, and the game is saved and loaded.
#[test]
fn the_liquid_of_a_shattered_bottle_keeps_its_age() {
    let warm = || {
        let mut world = yard();
        world.enable_environment(noon(), 42).unwrap();
        world.enable_food_temperature().unwrap();
        world
    };
    let mut world = warm();
    let milk = data().item_kind("milk").unwrap();
    put(&mut world, EAST, &[("bottle_glass", 1)], false).unwrap();
    let bottle = world.instances().last().unwrap().id;
    world.place_liquid(bottle, milk, 1).unwrap();
    assert!(world.advance_guided_activity(1_000, |_| true).unwrap());
    // Cool the milk, as a fridge would have.
    let mut cooled = save(&world);
    each_object(&mut cooled, &mut |object| {
        if object.contains_key("liquid") {
            object.insert("rot_delta".into(), json!(-1_000));
        }
    });
    let mut world = load(warm(), &cooled).unwrap();
    world.shatter(bottle, EAST);
    let saved = save(&world);
    let mut ages = Vec::new();
    each_object(&mut saved.clone(), &mut |object| {
        ages.extend(object.get("rot_delta").and_then(Value::as_i64));
    });
    assert_eq!(ages, [-1_000]);
    assert_eq!(save(&load(warm(), &saved).unwrap()), saved);
}

/// Acceptance 3. Checks a campaign of the last release before this one: no
/// offers, a refused start, and a save without any new key.
#[test]
fn an_earlier_campaign_has_no_wood_work() {
    let old = Wave::of_release("0.208.0").unwrap();
    let mut world = yard_with(Some(old), 8);
    set(&mut world, EAST, "t_tree");
    set(&mut world, WEST, "t_trunk");
    give(&mut world, "ax");
    drop_at(&mut world, HOME, "log");
    for job in [&CHOP_TREE, &CHOP_LOGS, &CHOP_PLANKS] {
        assert!(offers(&world, job).is_empty(), "{}", job.id);
    }
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(EAST),
        pick: String::new(),
        tool: None,
        answer: Default::default(),
    };
    let before = save(&world);
    assert!(world.start_work(CHOP_TREE.id, order, 100).is_err());
    assert_eq!(save(&world), before);
    assert!(before.get("features").is_none());
}
