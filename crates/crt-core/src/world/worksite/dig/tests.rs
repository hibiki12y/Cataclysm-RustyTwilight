//! Earth work on a yard of dirt with the real data. The numbers are BN's.

use std::collections::BTreeMap;

use serde_json::Value;

use super::*;
use crate::{
    world::work::{Offer, WorkEnd, WorkReport},
    Action, Calendar, Cell, Direction, Map, Outcome, Survivor, Wave, WorldSnapshot,
};

const HOME: Point = Point { x: 5, y: 5 };
const EAST: Point = Point { x: 6, y: 5 };
const WEST: Point = Point { x: 4, y: 5 };
const LONG: u32 = 10_000_000;
/// The answer that puts the spoil east.
const EASTWARD: u64 = 3;

fn data() -> &'static crate::Catalog {
    crate::catalog::checkout::data()
}

fn tile(id: &str) -> Cell<'static> {
    Cell {
        terrain: data().terrain(id).unwrap(),
        furniture: None,
    }
}

/// A 12 by 12 field of dirt and a survivor of STR 8 in the middle.
fn yard_of(wave: Wave) -> World<'static> {
    let map = Map::from_cells(data(), 12, 12, vec![tile("t_dirt"); 144]);
    let mut world = World::new(map, HOME).unwrap();
    world.enable_wave(wave).unwrap();
    let mut survivor = Survivor::new(data());
    (survivor.strength, survivor.dexterity) = (8, 8);
    world.set_survivor(survivor).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_needs().unwrap();
    assert_eq!(world.speed(), 100);
    world
}

fn yard() -> World<'static> {
    yard_of(Wave::CURRENT)
}

fn set(world: &mut World<'static>, at: Point, id: &str) {
    world.lay_terrain(at, id).unwrap();
}

fn give(world: &mut World<'static>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    world.give_starting_item(kind).unwrap()
}

fn at(world: &World<'_>, p: Point) -> String {
    world.map.at(p).unwrap().terrain.id.clone()
}

/// The units on a square by item id.
fn pile(world: &World<'_>, p: Point) -> BTreeMap<String, u32> {
    let mut pile = BTreeMap::new();
    for item in world.instances().filter(|i| i.position == Some(p)) {
        *pile.entry(world.item_id(item.kind).to_owned()).or_default() += 1;
    }
    pile
}

fn line(world: &World<'_>, job: &Job, target: Point) -> Option<Offer> {
    world
        .nearby_offers()
        .into_iter()
        .find(|offer| offer.job.id == job.id && offer.order.target == Target::Square(target))
}

fn order(world: &World<'_>, job: &Job, target: Point, way: Option<u64>) -> Order {
    let mut order = line(world, job, target).unwrap().order;
    if let Some(way) = way {
        order.answer = Answer::Amount(way);
    }
    order
}

fn run(
    world: &mut World<'static>,
    job: &Job,
    target: Point,
    way: Option<u64>,
    budget: u32,
) -> WorkReport {
    let order = order(world, job, target, way);
    world.start_work(job.id, order, budget).unwrap()
}

fn planned(world: &World<'_>, job: &Job, target: Point) -> Result<u32, String> {
    let line = line(world, job, target).ok_or_else(|| "no line".to_owned())?;
    line.plan.map(|p| p.moves).map_err(|why| why.en)
}

fn save(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: &Value) -> World<'static> {
    let saved: WorldSnapshot = serde_json::from_value(saved.clone()).unwrap();
    fresh.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    fresh
}

/// Every sound of this volume that a save holds.
fn sounds(value: &Value, volume: u64) -> usize {
    match value {
        Value::Object(map) => {
            let own = map.get("volume").and_then(Value::as_u64) == Some(volume);
            usize::from(own) + map.values().map(|v| sounds(v, volume)).sum::<usize>()
        }
        Value::Array(list) => list.iter().map(|v| sounds(v, volume)).sum(),
        _ => 0,
    }
}

/// Why: BN digs a shallow pit in 60 and a deep one in 120 minutes, divided by
/// STR/10 and the DIG quality, and the soil goes where the player says. How:
/// STR 8 with a shovel (DIG 3) digs both, with a save and resume in between.
#[test]
fn a_shovel_digs_both_pits_and_gives_soil() {
    let mut world = yard();
    give(&mut world, "shovel");
    assert_eq!(planned(&world, &DIG_PIT, HOME), Ok(150_000));

    let report = run(&mut world, &DIG_PIT, HOME, Some(EASTWARD), 6_100);
    assert_eq!(report.end, WorkEnd::Spent);
    assert!(sounds(&save(&world), 60) > 0);
    let saved = save(&world);
    let mut world = load(yard(), &saved);
    assert_eq!(save(&world), saved);
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    assert_eq!(at(&world, HOME), "t_pit_shallow");
    let soil = world
        .instances()
        .filter(|i| world.item_id(i.kind) == "material_soil")
        .count();
    assert!((36..=44).contains(&soil), "{soil}");

    assert_eq!(planned(&world, &DIG_PIT, HOME), Ok(300_000));
    assert_eq!(
        run(&mut world, &DIG_PIT, HOME, Some(EASTWARD), LONG).end,
        WorkEnd::Finished
    );
    assert_eq!(at(&world, HOME), "t_pit");
}

/// Why: BN asks for DIG 2 to deepen a pit, clear diggable ground and a
/// passable place for the soil. How: each condition is broken once.
#[test]
fn a_pit_needs_tool_ground_and_a_place() {
    let mut world = yard();
    give(&mut world, "digging_stick");
    set(&mut world, HOME, "t_pit_shallow");
    assert_eq!(
        planned(&world, &DIG_PIT, HOME).unwrap_err(),
        "You don't have a good enough digging tool to dig there!"
    );
    give(&mut world, "shovel");
    set(&mut world, HOME, "t_dirt");
    set(&mut world, EAST, "t_rock");
    let refused = order(&world, &DIG_PIT, HOME, Some(EASTWARD));
    assert!(world.start_work(DIG_PIT.id, refused, LONG).is_err());
    let plank = data().item_kind("2x4").unwrap();
    world.place_ground_stack(HOME, plank, 1).unwrap();
    assert!(planned(&world, &DIG_PIT, HOME)
        .unwrap_err()
        .starts_with("You can't dig a pit here."));
}

/// Why: BN's channel needs flowing water beside it and becomes shallow moving
/// water. How: refused on dry ground, then dug next to a stream.
#[test]
fn a_channel_fills_with_water_only_beside_a_current() {
    let mut world = yard();
    give(&mut world, "shovel");
    assert_eq!(
        planned(&world, &DIG_CHANNEL, HOME).unwrap_err(),
        "You can't dig a channel here. It must be clear diggable ground next to flowing water."
    );
    set(&mut world, WEST, "t_water_moving_sh");
    assert_eq!(planned(&world, &DIG_CHANNEL, HOME), Ok(150_000));
    let report = run(&mut world, &DIG_CHANNEL, HOME, Some(EASTWARD), LONG);
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(at(&world, HOME), "t_water_moving_sh");
    assert!(pile(&world, EAST).contains_key("material_soil"));
}

/// Why: BN fills a shallow pit to dirt in 10 minutes and a deep one to a
/// shallow one in 15, at a price in calories. How: both are filled, one with a
/// save in between.
#[test]
fn pits_are_filled_back() {
    let mut world = yard();
    give(&mut world, "shovel");
    set(&mut world, EAST, "t_pit_shallow");
    set(&mut world, WEST, "t_pit");
    assert_eq!(planned(&world, &FILL_PIT, EAST), Ok(60_000));
    assert_eq!(planned(&world, &FILL_PIT, WEST), Ok(90_000));
    let kcal = world.needs.as_ref().unwrap().stored_kcal;
    run(&mut world, &FILL_PIT, EAST, None, 6_100);
    assert!(sounds(&save(&world), 60) > 0);
    let mut world = load(yard(), &save(&world));
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    assert_eq!(at(&world, EAST), "t_dirt");
    assert!(kcal - world.needs.as_ref().unwrap().stored_kcal >= 30);
    run(&mut world, &FILL_PIT, WEST, None, LONG);
    assert_eq!(at(&world, WEST), "t_pit_shallow");
}

/// Why: BN's examine action lays one plank over a pit and gives it back on the
/// survivor's square. How: refused without a plank, covered, then uncovered
/// after a save.
#[test]
fn a_pit_is_covered_and_uncovered() {
    let mut world = yard();
    set(&mut world, EAST, "t_pit");
    assert_eq!(
        planned(&world, &COVER_PIT, EAST).unwrap_err(),
        "You need a plank to cover the pit."
    );
    give(&mut world, "2x4");
    run(&mut world, &COVER_PIT, EAST, None, LONG);
    assert_eq!(at(&world, EAST), "t_pit_covered");
    assert!(world.inventory().all(|(_, n)| n == 0));
    let mut world = load(yard(), &save(&world));
    run(&mut world, &UNCOVER_PIT, EAST, None, LONG);
    assert_eq!(at(&world, EAST), "t_pit");
    assert_eq!(pile(&world, HOME).get("2x4"), Some(&1));
}

fn trap_yard() -> World<'static> {
    let mut world = yard();
    world.seed_combat(42);
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world.enable_traps(42).unwrap();
    world
}

/// A plank suspends a discovered hazard. Cover each sort of pit after one
/// search and compare the warning and the next step with and without a reload.
#[test]
fn a_known_pit_stays_known_under_its_cover() {
    for (terrain, trap) in [
        ("t_pit", "tr_pit"),
        ("t_pit_spiked", "tr_spike_pit"),
        ("t_pit_glass", "tr_glass_pit"),
    ] {
        let mut direct = trap_yard();
        set(&mut direct, EAST, terrain);
        give(&mut direct, "2x4");
        assert_eq!(direct.apply(Action::Wait), Outcome::Waited);
        assert_eq!(direct.known_trap(EAST).unwrap().id, trap);
        run(&mut direct, &COVER_PIT, EAST, None, LONG);
        let covered = save(&direct);
        let mut resumed = load(trap_yard(), &covered);
        for world in [&mut direct, &mut resumed] {
            assert!(world.known_trap(EAST).is_none());
            assert!(world.step_warning(Direction::East).is_none());
            run(world, &UNCOVER_PIT, EAST, None, LONG);
            assert!(
                matches!(
                    world.step_warning(Direction::East),
                    Some(crate::StepWarning::Danger(ref dangers))
                        if matches!(dangers.as_slice(), [crate::StepDanger::Trap(t)] if t.id == trap)
                ),
                "{terrain}"
            );
            assert_eq!(world.apply(Action::Step(Direction::East)), Outcome::Moved);
            let event = world.trap_event().unwrap();
            assert_eq!(event.id, trap);
            assert_eq!(event.outcome, crate::TrapOutcome::Avoided);
        }
        assert_eq!(save(&direct), save(&resumed), "{terrain}");
    }
}

/// A filled pit must disappear from the same save that keeps a covered pit.
/// Cross the plank after reloading and check that it causes no trap event.
#[test]
fn crossing_a_covered_pit_is_safe_after_filling_another() {
    let mut world = trap_yard();
    set(&mut world, EAST, "t_pit");
    set(&mut world, WEST, "t_pit");
    give(&mut world, "2x4");
    world.apply(Action::Wait);
    assert_eq!(world.known_traps().count(), 2);
    run(&mut world, &COVER_PIT, EAST, None, LONG);
    set(&mut world, WEST, "t_pit_shallow");
    let covered = save(&world);
    let key = crate::world::settlement::index(&world.map, EAST);
    assert_eq!(
        covered["traps"]["areas"]["valley"]["known"],
        serde_json::json!([[key, "tr_pit"]])
    );
    let mut resumed = load(trap_yard(), &covered);
    assert_eq!(resumed.known_traps().count(), 0);
    assert_eq!(resumed.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert!(resumed.trap_event().is_none());
    assert_eq!(resumed.damage_taken(), 0);
}

/// A plank alone cannot teach a trap. Load an old empty memory, then try a
/// different pit under the same plank and a pit on ground that was filled in.
#[test]
fn pit_memory_needs_the_right_hazard() {
    let mut world = trap_yard();
    set(&mut world, EAST, "t_pit_covered");
    let covered = save(&world);
    let mut resumed = load(trap_yard(), &covered);
    run(&mut resumed, &UNCOVER_PIT, EAST, None, LONG);
    assert!(resumed.known_trap(EAST).is_none());
    assert!(resumed.step_warning(Direction::East).is_none());

    let known = "/traps/areas/valley/known";
    let key = crate::world::settlement::index(&world.map, EAST);
    for (terrain, trap) in [
        ("t_pit_covered", "tr_glass_pit"),
        ("t_pit_shallow", "tr_pit"),
    ] {
        set(&mut world, EAST, terrain);
        let mut altered = save(&world);
        *altered.pointer_mut(known).unwrap() = serde_json::json!([[key, trap]]);
        let snapshot = serde_json::from_value(altered).unwrap();
        let err = trap_yard()
            .restore_snapshot(&snapshot, |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.to_string(), "invalid or repeated known trap");
    }
}

/// Why: BN clears rubble in 30 seconds divided by DIG - 1, with a DIG 2 tool,
/// and drops the furniture's bash items. How: a shovel clears a rock rubble.
#[test]
fn a_shovel_clears_rubble() {
    let mut world = yard();
    give(&mut world, "shovel");
    let mut cell = tile("t_dirt");
    cell.furniture = Some(data().furniture("f_rubble_rock").unwrap());
    world.edit_site(EAST, cell);
    assert_eq!(planned(&world, &CLEAR_RUBBLE, EAST), Ok(1_500));
    let report = run(&mut world, &CLEAR_RUBBLE, EAST, None, LONG);
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(world.map.at(EAST).unwrap().furniture.is_none());
    assert!(!pile(&world, EAST).is_empty());
}

/// Why: BN's pickaxe takes 30 minutes and 225 seconds for each point of STR
/// under 24, half on pavement, and sounds at 90 each minute. How: STR 8 mines
/// rock with a save in between, and pavement is only planned.
#[test]
fn a_pickaxe_mines_in_bn_time_and_noise() {
    let mut world = yard();
    give(&mut world, "pickaxe");
    set(&mut world, WEST, "t_pavement");
    set(&mut world, EAST, "t_rock");
    assert_eq!(planned(&world, &PICKAXE, WEST), Ok(270_000));
    assert_eq!(planned(&world, &PICKAXE, EAST), Ok(540_000));
    run(&mut world, &PICKAXE, EAST, None, 6_100);
    let saved = save(&world);
    assert!(sounds(&saved, 90) > 0);
    let mut world = load(yard(), &saved);
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    let after = world.map.at(EAST).unwrap();
    assert!(after.move_cost().is_some(), "{}", after.terrain.id);
    assert!(!has_flag(after, "MINEABLE"));
}

/// Why: BN's jackhammer takes 10 minutes and 75 seconds for each point of STR
/// under 24, sounds at 130 and takes its charges at the start and at the end.
/// How: 400 charges pay 10 and 10 across a save; 9 charges are refused.
#[test]
fn a_jackhammer_burns_fuel_twice() {
    let fuelled = |charges: u32| {
        let mut world = yard();
        set(&mut world, EAST, "t_rock");
        let hammer = StartingItem {
            id: "jackhammer".into(),
            count: 1,
            charges: Some(charges),
            ammo: Some("gasoline".into()),
            ..StartingItem::default()
        };
        world.place_overflowing(WEST, &[hammer], false).unwrap();
        let id = world
            .instances()
            .find(|i| i.position == Some(WEST))
            .unwrap()
            .id;
        (world, id)
    };
    let (mut world, hammer) = fuelled(400);
    assert_eq!(planned(&world, &JACKHAMMER, EAST), Ok(180_000));
    run(&mut world, &JACKHAMMER, EAST, None, 6_100);
    assert_eq!(world.tool_charges(hammer), Some(390));
    let saved = save(&world);
    assert!(sounds(&saved, 130) > 0);
    let mut world = load(yard(), &saved);
    assert_eq!(world.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    assert_eq!(world.tool_charges(hammer), Some(380));
    assert!(world.map.at(EAST).unwrap().move_cost().is_some());

    let (short, _) = fuelled(9);
    assert_eq!(
        planned(&short, &JACKHAMMER, EAST).unwrap_err(),
        "The tool does not have enough charges."
    );
}

/// Why: a campaign of an older release must not change. How: in the rules of
/// 0.209.0 no line of this file appears and an order is refused without a
/// change of the save.
#[test]
fn an_older_campaign_has_no_earth_work() {
    let mut world = yard_of(Wave::of_release("0.209.0").unwrap());
    give(&mut world, "shovel");
    give(&mut world, "pickaxe");
    give(&mut world, "2x4");
    set(&mut world, EAST, "t_pit");
    set(&mut world, WEST, "t_rock");
    let mine = [
        DIG_PIT,
        DIG_CHANNEL,
        FILL_PIT,
        COVER_PIT,
        UNCOVER_PIT,
        CLEAR_RUBBLE,
        PICKAXE,
        JACKHAMMER,
    ];
    assert!(world
        .nearby_offers()
        .iter()
        .all(|o| mine.iter().all(|job| job.id != o.job.id)));
    let before = save(&world);
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Square(EAST),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    assert!(world.start_work(FILL_PIT.id, order, LONG).is_err());
    assert_eq!(save(&world), before);
}

/// What: a grave can be exhumed with a shovel, keeps progress across a save,
/// places a coffin and records `exhumes_grave`. Why: BN `iuse::dig` and
/// `dig_activity_actor::finish` support exhuming `t_grave`. How: save midway
/// through exhuming `t_grave`, resume, finish, and check coffin, stat, and
/// morale.
fn profile() -> crate::character::CharacterProfile {
    serde_json::from_value(serde_json::json!({
        "scenario":"test","profession":"test","title":"test","female":false,"age":30,
        "cash":0,"start_day":0,"location":"test",
        "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
        "traits":[],"skills":{},"items":[],
        "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
    }))
    .unwrap()
}

#[test]
fn a_grave_can_be_exhumed_across_a_save() {
    let mut world = yard();
    let profile = profile();
    world.enable_training(&profile).unwrap();
    set(&mut world, HOME, "t_grave");
    let weak = (DIG_PIT.plan)(
        &world,
        &Order {
            worker: Worker::Survivor,
            target: Target::Square(HOME),
            pick: String::new(),
            tool: None,
            answer: Answer::Amount(EASTWARD),
        },
    )
    .unwrap_err();
    assert_eq!(
        weak.en,
        "You can't exhume a grave without a better digging tool."
    );
    give(&mut world, "shovel");
    assert_eq!(planned(&world, &DIG_PIT, HOME), Ok(150_000));
    let report = run(&mut world, &DIG_PIT, HOME, Some(EASTWARD), 6_100);
    assert_eq!(report.end, WorkEnd::Spent);
    let saved = save(&world);
    let mut fresh = yard();
    fresh.enable_training(&profile).unwrap();
    let mut world = load(fresh, &saved);
    let done = world.continue_work(LONG).unwrap();
    assert_eq!(done.end, WorkEnd::Finished);
    assert_eq!(at(&world, HOME), "t_pit_shallow");
    let furn = world.map.at(HOME).unwrap().furniture.map(|f| f.id.as_str());
    assert!(
        matches!(furn, Some("f_coffin_c" | "f_coffin_o")),
        "{furn:?}"
    );
    assert!(world
        .statistics()
        .unwrap()
        .rows()
        .any(|(e, n)| *e == Happening::ExhumesGrave && n == 1));
    assert!(
        save(&world).to_string().contains("morale_gravedigger"),
        "missing morale_gravedigger in snapshot"
    );
}

/// Unsupported garments still use the wear draw. Compare the dice against
/// the original roll for both kinds of clothing and keep wear where possible.
#[test]
fn grave_clothing_keeps_the_wear_roll() {
    let world = yard();
    let mut rolls = Random(42);
    let mut expected = rolls;
    for supported in [false, true] {
        let (kind, def) = data()
            .item_entries()
            .find(|(kind, def)| {
                def.kind == "ARMOR"
                    && def.max_damage > 1
                    && !def.count_by_charges
                    && (world.damage_limit(*kind) > 0) == supported
            })
            .expect("the yard supports some, but not all, BN armor");
        let damage = 1 + expected.below(u64::from(def.max_damage - 1)) as u32;
        assert_eq!(
            grave_wear(&world, &def.id, &mut rolls),
            supported.then_some(damage.min(world.damage_limit(kind)))
        );
        assert_eq!(rolls, expected);
    }
    assert_eq!(grave_wear(&world, "rock", &mut rolls), None);
    assert_eq!(rolls, expected);
}

/// Finish a nearly complete dig at different times until the desired roll.
fn exhumed(fresh: &World<'static>, open: bool) -> World<'static> {
    let mut yard = fresh.clone();
    set(&mut yard, HOME, "t_grave");
    give(&mut yard, "shovel");
    let order = order(&yard, &DIG_PIT, HOME, Some(EASTWARD));
    (0..128)
        .find_map(|_| {
            yard.advance_time(100).unwrap();
            let mut trial = yard.clone();
            let work = Work::imported(&trial, &DIG_PIT, order.clone(), 150_000, 100).unwrap();
            assert_eq!(
                trial.resume_work(work, LONG).unwrap().end,
                WorkEnd::Finished
            );
            let coffin = trial.map.at(HOME)?.furniture?;
            (coffin.id == if open { "f_coffin_o" } else { "f_coffin_c" }).then_some(trial)
        })
        .expect("a coffin of the requested kind")
}

/// After a dig BN counts the blocked origin as zero. Walk off the coffin,
/// then check that neither a step nor a route can enter it from outside.
fn leave_coffin(world: &mut World<'_>) {
    assert_eq!(world.player(), HOME);
    assert_eq!(world.map.standing_cost(HOME), None);
    assert_eq!(world.walk_cost(HOME, WEST), Some(50));
    let route = world.walking_route(WEST).unwrap();
    assert_eq!(route.steps, [Direction::West]);
    let before = world.elapsed_moves();
    assert_eq!(world.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert_eq!(world.elapsed_moves() - before, route.moves);
    assert_eq!(world.player(), WEST);
    assert!(world.walking_route(HOME).is_none());
    assert_eq!(world.apply(Action::Step(Direction::East)), Outcome::Blocked);
    assert_eq!(world.player(), WEST);
}

/// A closed coffin also appears under the digger. Restore immediately after
/// the job and reject the same obstacle without a dig or on unrelated ground.
#[test]
fn a_closed_coffin_is_only_a_way_out_for_its_digger() {
    let world = exhumed(&yard(), false);
    let saved = save(&world);
    let mut copy = load(yard(), &saved);
    assert_eq!(save(&copy), saved);
    leave_coffin(&mut copy);
    let mut no_event = world.clone();
    no_event.features.statistics = None;
    let mut wrong_ground = world.clone();
    set(&mut wrong_ground, HOME, "t_dirt");
    let mut barrier = world;
    let mut cell = tile("t_pit_shallow");
    cell.furniture = Some(data().furniture("f_crate_c").unwrap());
    barrier.edit_site(HOME, cell);
    for invalid in [no_event, wrong_ground, barrier] {
        let snap = invalid.snapshot().unwrap();
        let err = yard()
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.root_cause().to_string(), "invalid zone starting point");
    }
}

/// Reload both the live undead and its death so a map spawn cannot stand in
/// for a creature released during play. The open coffin stays underfoot.
#[test]
fn an_exhumed_monster_survives_a_save() {
    let mut fresh = yard();
    fresh.enable_lifecycle(42).unwrap();
    let world = exhumed(&fresh, true);
    let [undead] = world.monsters() else {
        panic!("one creature per coffin");
    };
    assert!(UNDEAD.contains(&undead.kind.id()));
    assert_eq!(undead.position, EAST);
    // The former map spawn rolled detailed death drops from this stream.
    let mut original = fresh.clone();
    original.spawn_monster(EAST, undead.kind.id()).unwrap();
    let drops = original.drop_state_for(original.active_zone(), 0).unwrap();
    assert_eq!(world.drop_rolls, original.drop_rolls);
    assert_eq!(
        world.drop_state_for(world.active_zone(), undead.spawn_index()),
        Some(drops)
    );
    let saved = save(&world);
    let mut copy = load(fresh.clone(), &saved);
    assert_eq!(copy.monsters(), world.monsters());
    assert_eq!(save(&copy), saved);
    assert_eq!(
        copy.drop_state_for(copy.active_zone(), undead.spawn_index()),
        Some(drops)
    );
    assert!(copy.release_wild(&EXHUMED, EAST, undead.kind.id()).is_err());
    assert_eq!(save(&copy), saved);
    assert_eq!(copy.drop_states, world.drop_states);
    assert!(copy.kill_monster(0));
    let dead = save(&copy);
    let mut reloaded = load(fresh, &dead);
    assert_eq!(save(&reloaded), dead);
    leave_coffin(&mut reloaded);
}

/// What: BN `ACT_DIG`, `ACT_DIG_CHANNEL`, and `ACT_CLEAR_RUBBLE` rows resume
/// cleanly, and `BURROW` lets the survivor clear rubble without a shovel.
/// Why: saves imported mid-dig must not drop active earth work. How: pass
/// synthetic BN actor JSON to each job's `read` callback and plan rubble with
/// `BURROW`.
#[test]
fn act_dig_and_clear_rubble_import_and_burrow() {
    let mut world = yard();
    give(&mut world, "shovel");
    let row = serde_json::json!({
        "type": "ACT_DIG",
        "actor": {
            "actor_data": {
                "location": [HOME.x, HOME.y, 0],
                "byproducts_location": [EAST.x, EAST.y, 0],
            }
        }
    });
    let pt = |v: &Value| {
        Some(Point {
            x: v[0].as_u64()? as u16,
            y: v[1].as_u64()? as u16,
        })
    };
    let saved = SavedActivity {
        row: &row,
        absolute: &pt,
        bubble: &pt,
        item: &|_| None,
    };
    let resumed = (DIG_PIT.activities[0].read)(&world, Worker::Survivor, &saved).unwrap();
    assert_eq!(resumed.order.target, Target::Square(HOME));
    assert_eq!(resumed.order.answer, Answer::Amount(EASTWARD));
    let resumed_ch = (DIG_CHANNEL.activities[0].read)(&world, Worker::Survivor, &saved).unwrap();
    assert_eq!(resumed_ch.order.answer, Answer::Amount(EASTWARD));
    let rubble_row = serde_json::json!({
        "type": "ACT_CLEAR_RUBBLE",
        "placement": [EAST.x, EAST.y, 0]
    });
    let saved_rubble = SavedActivity {
        row: &rubble_row,
        absolute: &pt,
        bubble: &pt,
        item: &|_| None,
    };
    let resumed_rub =
        (CLEAR_RUBBLE.activities[0].read)(&world, Worker::Survivor, &saved_rubble).unwrap();
    assert_eq!(resumed_rub.order.target, Target::Square(EAST));

    // BURROW clears rubble at DIG 3 speed through the real work engine with no
    // shovel, and survives a save/resume mid-job.
    let mut burrower = yard();
    burrower.enable_mutations(&["BURROW"]).unwrap();
    let mut cell = tile("t_dirt");
    cell.furniture = Some(data().furniture("f_rubble_rock").unwrap());
    burrower.edit_site(EAST, cell);
    let offer = line(&burrower, &CLEAR_RUBBLE, EAST).unwrap();
    assert_eq!(offer.plan.unwrap().moves, 1_500);
    assert_eq!(offer.order.tool, None);
    let rep = burrower
        .start_work(CLEAR_RUBBLE.id, offer.order, 500)
        .unwrap();
    assert_eq!(rep.end, WorkEnd::Spent);
    let mut fresh = yard();
    fresh.enable_mutations(&["BURROW"]).unwrap();
    let mut resumed = load(fresh, &save(&burrower));
    assert_eq!(resumed.continue_work(LONG).unwrap().end, WorkEnd::Finished);
    assert!(resumed.map.at(EAST).unwrap().furniture.is_none());

    // Pre-wave-3 saves record neither ExhumesGrave nor TriggersAlarm.
    let old = yard_of(Wave::of_release("0.209.0").unwrap());
    assert!(old.statistics().is_none());
}
