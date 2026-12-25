use super::*;
use crate::{
    character::CharacterProfile,
    work::{Offer, WorkEnd},
    Calendar, Catalog, MapSpec, Survivor, Wave,
};
use serde_json::{json, Value};
use std::sync::OnceLock;

const ALL: u32 = u32::MAX;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// The survivor stands on (0, 1) of an open yard at noon. `R` is rock, `P` is
/// pavement, `T` a tree, `~` deep water, `r` a rack and `t` a table.
fn yard_of(rows: &[&str], wave: Wave, survival: u8) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt",
        "terrain": {"R": "t_rock", "P": "t_pavement", "T": "t_tree", "~": "t_water_dp"},
        "furniture": {"r": "f_butcher_rack", "t": "f_table"}
    }))
    .unwrap();
    let data = data();
    let mut w = World::new(spec.build(data).unwrap(), p(0, 1)).unwrap();
    w.enable_wave(wave).unwrap();
    let noon = Calendar::new(20, 12, 14).unwrap();
    w.enable_settlement(noon).unwrap();
    let survivor = Survivor::new(data);
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 15);
    profile.skills.insert("survival".into(), survival);
    w.enable_training(&profile).unwrap();
    w.enable_lifecycle(3).unwrap();
    w.enable_corpse_decay().unwrap();
    w.enable_death_effects().unwrap();
    w.enable_death_spawns().unwrap();
    w.enable_death_blasts().unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_environment(noon, 42).unwrap();
    w
}

fn yard(rows: [&str; 3]) -> World<'static> {
    yard_of(&rows, Wave::CURRENT, 0)
}

fn carry(w: &mut World<'_>, id: &str) {
    w.give_starting_item(data().item_kind(id).unwrap()).unwrap();
}

fn zone(w: &mut World<'_>, kind: &str, from: Point, to: Point) {
    w.add_loot_zone(kind, from, to).unwrap();
}

fn offer(w: &World<'_>, job: &str) -> Option<Offer> {
    w.work_offers(Worker::Survivor, &Target::Here)
        .into_iter()
        .find(|offer| offer.job.id == job)
}

fn run(w: &mut World<'_>, job: &str, budget: u32) -> crate::work::WorkReport {
    let order = offer(w, job).expect("offered").order;
    w.start_work(job, order, budget).unwrap()
}

fn said(report: &crate::work::WorkReport) -> Vec<&str> {
    report.said.iter().map(|w| w.en.as_str()).collect()
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(rows: [&'static str; 3], saved: &Value) -> World<'static> {
    let mut fresh = yard(rows);
    fresh
        .restore_snapshot(&serde_json::from_value(saved.clone()).unwrap(), |_| {
            Ok(yard(rows))
        })
        .unwrap();
    fresh
}

fn terrain<'a>(w: &'a World<'_>, at: Point) -> &'a str {
    &w.map().at(at).unwrap().terrain.id
}

fn items(w: &World<'_>) -> Vec<(String, Option<Point>)> {
    let mut all: Vec<_> = w
        .instances()
        .map(|it| (w.item_id(it.kind).to_owned(), it.position))
        .collect();
    all.sort_by_key(|(id, at)| (id.clone(), at.map(|p| (p.x, p.y))));
    all
}

/// Lay a dead `species` east of the survivor.
fn body_east(w: &mut World<'_>, species: &str) {
    w.spawn_monster(p(1, 1), species).unwrap();
    for _ in 0..600 {
        if w.monsters().is_empty() {
            return;
        }
        w.apply(crate::Action::Step(crate::Direction::East));
    }
    panic!("the {species} lives");
}

/// What: a mining zone is dug square by square with BN's `ACT_PICKAXE` time,
/// pavement at half of it, and a save in the middle changes nothing. Why: the
/// zone work must give what BN's single dig gives. How: a strength-8 survivor
/// with a pickaxe needs 180000 + 16 * 22500 moves for rock.
#[test]
fn mining_takes_bn_time_and_survives_a_save() {
    const ROWS: [&str; 3] = ["    ", " RP ", "    "];
    let mut w = yard(ROWS);
    carry(&mut w, "pickaxe");
    zone(&mut w, "MINING", p(1, 1), p(2, 1));
    let plan = offer(&w, "multi_mine").unwrap().plan.unwrap();
    assert_eq!(plan.moves, 540_000);

    let first = run(&mut w, "multi_mine", 100_000);
    assert_eq!(first.end, WorkEnd::Spent);
    let mut other = load(ROWS, &save(&w));
    assert_eq!(save(&other), save(&w));
    let report = w.continue_work(ALL).unwrap();
    other.continue_work(ALL).unwrap();
    assert_eq!(save(&other), save(&w));
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(terrain(&w, p(1, 1)), "t_rock_floor");
    assert!(!crate::world::items::has_flag(
        w.map().at(p(2, 1)).unwrap(),
        "MINEABLE"
    ));
    assert!(said(&report).iter().any(|l| l.contains("actions: 2")));
    assert!(w.current_work().is_none());
}

/// What: every kind without its tool refuses with its reason, and a reason is
/// told once however many squares it covers. Why: acceptance line 1. How: two
/// squares each of rock and trees with empty hands.
#[test]
fn a_missing_tool_skips_and_says_why_once() {
    let mut w = yard(["    ", " RR ", " TT "]);
    zone(&mut w, "MINING", p(1, 1), p(2, 1));
    zone(&mut w, "CHOP_TREES", p(1, 2), p(2, 2));
    for (job, why) in [
        ("multi_mine", "Skipped rock: no digging tool."),
        ("multi_chop_trees", "Skipped trees: no axe."),
    ] {
        let kind = Kind::of(job).unwrap();
        assert_eq!(offer(&w, job).unwrap().plan.unwrap_err().en, why);
        let mut notes = Gathering::default();
        assert!(w
            .clone()
            .zone_gather(kind, Worker::Survivor, &mut notes)
            .is_none());
        assert_eq!(notes.lines().len(), 1);
        w.clone().zone_gather(kind, Worker::Survivor, &mut notes);
        assert!(notes.lines().is_empty());
    }
    // A tool for one kind does the work and leaves the other alone.
    carry(&mut w, "pickaxe");
    let report = run(&mut w, "multi_mine", ALL);
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(terrain(&w, p(1, 2)), "t_tree");
}

/// What: the zone butchery gives the same products and takes the same time as
/// the single full butchery. Why: acceptance line 2. How: the same body in two
/// equal games, one butchered by each way, also with a save in the middle.
#[test]
fn butchery_in_a_zone_equals_the_single_action() {
    const ROWS: [&str; 3] = ["r   ", "    ", "t   "];
    let setup = || {
        let mut w = yard(ROWS);
        carry(&mut w, "knife_butcher");
        body_east(&mut w, "mon_dog");
        w
    };
    let mut single = setup();
    let order = single
        .work_offers(
            Worker::Survivor,
            &Target::Corpse(single.corpses().next().unwrap().slot),
        )
        .into_iter()
        .find(|o| o.job.id == "butcher_full")
        .unwrap()
        .order;
    let report = single.start_work("butcher_full", order, ALL).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);

    let mut zoned = setup();
    let body = zoned.corpses().next().unwrap().position;
    zone(&mut zoned, "LOOT_CORPSE", body, body);
    let first = run(&mut zoned, "multi_butcher", 1_000);
    assert_eq!(first.end, WorkEnd::Spent);
    let saved = save(&zoned);
    let mut resumed = setup();
    zone(&mut resumed, "LOOT_CORPSE", body, body);
    let fresh = serde_json::from_value(saved).unwrap();
    let mut blank = yard(ROWS);
    blank.spawn_monster(p(1, 1), "mon_dog").unwrap();
    blank.restore_snapshot(&fresh, |_| Ok(yard(ROWS))).unwrap();
    let rest = blank.continue_work(ALL).unwrap();
    assert_eq!(rest.end, WorkEnd::Finished);
    assert_eq!(first.moves + rest.moves, report.moves);
    assert_eq!(items(&blank), items(&single));
    assert!(blank.corpses().next().is_none());
}

/// What: felling in a zone asks for the way like the single action, takes its
/// time, and goes on with the trunks and the stump. Why: acceptance line 2,
/// BN's `ACT_CHOP_TREE` and `ACT_CHOP_LOGS`. How: one tree with an axe, the
/// tree falls east inside the zone, with a save while it waits.
#[test]
fn trees_are_felled_and_split() {
    const ROWS: [&str; 3] = ["      ", " T    ", "      "];
    let mut w = yard(ROWS);
    carry(&mut w, "ax");
    zone(&mut w, "CHOP_TREES", p(1, 0), p(5, 2));
    let single = w
        .work_offers(Worker::Survivor, &Target::Square(p(1, 1)))
        .into_iter()
        .find(|o| o.job.id == "chop_tree")
        .unwrap()
        .plan
        .unwrap()
        .moves;
    assert_eq!(
        offer(&w, "multi_chop_trees").unwrap().plan.unwrap().moves,
        single
    );
    let report = run(&mut w, "multi_chop_trees", ALL);
    assert!(
        matches!(report.end, WorkEnd::Stopped(_)),
        "{:?}",
        report.end
    );
    assert_eq!(terrain(&w, p(1, 1)), "t_tree");
    let mut w = load(ROWS, &save(&w));
    let mut order = offer(&w, "multi_chop_trees").unwrap().order;
    order.answer = Answer::Amount(3);
    let report = w.start_work("multi_chop_trees", order, ALL).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{:?}", said(&report));
    for x in 1..6 {
        for y in 0..3 {
            assert!(
                !matches!(terrain(&w, p(x, y)), "t_tree" | "t_trunk" | "t_stump"),
                "{x} {y} {}",
                terrain(&w, p(x, y))
            );
        }
    }
    assert!(items(&w).iter().any(|(id, _)| id == "log"));
}

/// What: the logs of a wood zone become planks where they lay. Why: BN's
/// `chop_plank_activity` needs only an axe. How: two logs on one square.
#[test]
fn planks_are_sawn_from_the_logs_of_a_zone() {
    let mut w = yard(["    ", "    ", "    "]);
    carry(&mut w, "ax");
    w.place_item_by_id(p(2, 1), "log", 2).unwrap();
    zone(&mut w, "LOOT_WOOD", p(2, 1), p(2, 1));
    let report = run(&mut w, "multi_chop_planks", ALL);
    assert_eq!(report.end, WorkEnd::Finished, "{:?}", said(&report));
    let all = items(&w);
    assert!(!all.iter().any(|(id, _)| id == "log"), "{all:?}");
    assert!(all
        .iter()
        .any(|(id, at)| id == "2x4" && *at == Some(p(2, 1))));
}

/// What: fishing at a zone spot catches the same fish as the single rod in the
/// same time. Why: acceptance line 2. How: equal games in the best water of BN
/// with a skilled angler, one with each job, the same five hours.
#[test]
fn fishing_in_a_zone_equals_the_single_rod() {
    let mut rows = vec!["~".repeat(120); 120];
    rows[1].replace_range(0..1, " ");
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let setup = || {
        let mut w = yard_of(&rows, Wave::CURRENT, 10);
        carry(&mut w, "fishing_rod_professional");
        w
    };
    let caught =
        |w: &World<'_>| -> Vec<String> { w.corpses().map(|body| body.monster.clone()).collect() };
    let mut single = setup();
    let order = single
        .work_offers(Worker::Survivor, &Target::Square(p(0, 0)))
        .into_iter()
        .find(|o| o.job.id == "fish")
        .unwrap()
        .order;
    single.start_work("fish", order, 1_800_000).unwrap();
    let mut zoned = setup();
    zone(&mut zoned, "FISHING_SPOT", p(0, 0), p(0, 0));
    let report = run(&mut zoned, "multi_fish", 1_800_000);
    assert_eq!(report.end, WorkEnd::Spent, "{:?}", said(&report));
    assert!(!caught(&single).is_empty());
    assert_eq!(caught(&zoned), caught(&single));
}

/// What: a released campaign has none of the new work and its save is as
/// before. Why: the gate. How: the same zone and tool under 0.209.0.
#[test]
fn an_older_campaign_has_no_gathering_work() {
    let mut w = yard_of(
        &["    ", " R  ", "    "],
        Wave::of_release("0.209.0").unwrap(),
        0,
    );
    carry(&mut w, "pickaxe");
    zone(&mut w, "MINING", p(1, 1), p(1, 1));
    let before = save(&w);
    assert!(w
        .work_offers(Worker::Survivor, &Target::Here)
        .iter()
        .all(|o| Kind::of(o.job.id).is_none()));
    assert_eq!(save(&w), before);
}

/// What: when the worker lacks the tool but one lies in a loot zone, the
/// chore fetches it into the pack, survives a save mid-fetch, and finishes
/// mining; an earlier release refuses `multi_mine` and `multi_dissect`.
/// Why: `ui-multi-work-gather` tool fetching and wave gate. How: place a
/// `pickaxe` inside `LOOT_WORKSHOP_TOOLS` away from the rock zone.
#[test]
fn a_missing_tool_is_fetched_from_a_loot_zone() {
    const ROWS: [&str; 3] = ["       ", " R     ", "     P "];
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ROWS, "fill_ter": "t_dirt",
        "terrain": {"R": "t_rock", "P": "t_dirt"}
    }))
    .unwrap();
    let blank = |wave| {
        let data = data();
        let mut w = World::new(spec.build(data).unwrap(), p(0, 1)).unwrap();
        w.enable_wave(wave).unwrap();
        let noon = Calendar::new(20, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_combat().unwrap();
        w.enable_environment(noon, 42).unwrap();
        w.set_manual_pickup(true);
        w
    };
    let setup = |wave| {
        let mut w = blank(wave);
        w.set_manual_pickup(false);
        w.place_item_by_id(p(0, 0), "backpack", 1).unwrap();
        let pack = w.instances().next().unwrap().id;
        let picked = w.apply(crate::Action::Pickup(pack));
        assert!(
            matches!(
                picked,
                crate::Outcome::PickedUp(_) | crate::Outcome::Worn(_) | crate::Outcome::Wielded(_)
            ),
            "{picked:?}"
        );
        if w.load().storage_ml < 15_000 {
            w.apply(crate::Action::ToggleInstance(pack));
        }
        w.set_manual_pickup(true);
        assert_eq!(w.load().storage_ml, 15_000);
        w.place_item_by_id(p(5, 2), "pickaxe", 1).unwrap();
        zone(&mut w, "LOOT_WORKSHOP_TOOLS", p(5, 2), p(5, 2));
        zone(&mut w, "MINING", p(1, 1), p(1, 1));
        w
    };
    let old = setup(Wave::of_release("0.209.0").unwrap());
    assert!(offer(&old, "multi_mine").is_none());
    assert!(offer(&old, "multi_dissect").is_none());

    let mut w = setup(Wave::CURRENT);
    let first = run(&mut w, "multi_mine", 100);
    assert_eq!(first.end, WorkEnd::Spent);
    let saved = save(&w);
    let mut bad = saved.clone();
    bad["features"]["work"]["work"]["notes"]["fetches"] = json!(FETCH_LIMIT + 1);
    let mut bad_loaded = blank(Wave::CURRENT);
    assert!(bad_loaded
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| Ok(blank(
            Wave::CURRENT
        )))
        .is_err());
    let mut loaded = blank(Wave::CURRENT);
    loaded
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| {
            Ok(blank(Wave::CURRENT))
        })
        .unwrap();
    let report = w.continue_work(ALL).unwrap();
    loaded.continue_work(ALL).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{:?}", said(&report));
    assert_eq!(terrain(&w, p(1, 1)), "t_rock_floor");
    assert_eq!(save(&loaded), save(&w));
    assert!(w
        .instances()
        .any(|it| w.item_id(it.kind) == "pickaxe" && it.position.is_none()));

    // Catalog-derived mining requirements also accept `propick_alpha` (`DIG_TOOL`)
    // and `elec_jackhammer` at its BN `charges_per_use` (200), not hardcoded 3500.
    let mut propick_world = blank(Wave::CURRENT);
    propick_world.set_manual_pickup(false);
    propick_world
        .place_item_by_id(p(0, 0), "backpack", 1)
        .unwrap();
    let pack = propick_world.instances().next().unwrap().id;
    propick_world.apply(crate::Action::Pickup(pack));
    if propick_world.load().storage_ml < 15_000 {
        propick_world.apply(crate::Action::ToggleInstance(pack));
    }
    propick_world.set_manual_pickup(true);
    let ej_req = propick_world.tool_requirements(Kind::Mine);
    let ej_count = ej_req.tools[0]
        .iter()
        .find(|c| c.id == "elec_jackhammer")
        .map(|c| c.count);
    assert_eq!(ej_count, Some(200));
    propick_world
        .place_item_by_id(p(5, 2), "propick_alpha", 1)
        .unwrap();
    zone(&mut propick_world, "LOOT_WORKSHOP_TOOLS", p(5, 2), p(5, 2));
    zone(&mut propick_world, "MINING", p(1, 1), p(1, 1));
    let mined = run(&mut propick_world, "multi_mine", ALL);
    assert_eq!(mined.end, WorkEnd::Finished, "{:?}", said(&mined));
    assert_eq!(terrain(&propick_world, p(1, 1)), "t_rock_floor");

    // Closed-gate and resident-worker `check()` guards reject invalid jobs.
    let old_w = blank(Wave::of_release("0.209.0").unwrap());
    let mut work = Work::new(
        &w,
        &DISSECT,
        Order {
            worker: Worker::Resident(1),
            target: Target::Here,
            pick: String::new(),
            tool: None,
            answer: Default::default(),
        },
        &Default::default(),
    );
    work.notes = json!({});
    assert!(check(&w, &work, Kind::Dissect).is_err());
    work.order.worker = Worker::Survivor;
    assert!(check(&old_w, &work, Kind::Dissect).is_err());
}

/// What: zone dissection matches single `dissect` in time and drops, skips
/// when only a butcher knife without `CUT_FINE` is carried, and survives a
/// save mid-cut. Why: `ui-multi-work-gather` `ACT_MULTIPLE_DISSECT`. How:
/// compare `dissect` and `multi_dissect` on equal `mon_dog` corpses.
#[test]
fn dissect_in_a_zone_equals_the_single_action() {
    const ROWS: [&str; 3] = ["r   ", "    ", "t   "];
    let setup = |tool: &str| {
        let mut w = yard(ROWS);
        carry(&mut w, tool);
        body_east(&mut w, "mon_dog");
        w
    };
    let mut no_fine = setup("knife_butcher");
    let body = no_fine.corpses().next().unwrap().position;
    zone(&mut no_fine, "LOOT_CORPSE", body, body);
    assert_eq!(
        offer(&no_fine, "multi_dissect")
            .unwrap()
            .plan
            .unwrap_err()
            .en,
        "Skipped corpses: no dissecting tool."
    );

    let mut single = setup("scalpel");
    let order = single
        .work_offers(
            Worker::Survivor,
            &Target::Corpse(single.corpses().next().unwrap().slot),
        )
        .into_iter()
        .find(|o| o.job.id == "dissect")
        .unwrap()
        .order;
    let single_report = single.start_work("dissect", order, ALL).unwrap();
    assert_eq!(single_report.end, WorkEnd::Finished);

    let mut zoned = setup("scalpel");
    let body = zoned.corpses().next().unwrap().position;
    zone(&mut zoned, "LOOT_CORPSE", body, body);
    let first = run(&mut zoned, "multi_dissect", 1_000);
    assert_eq!(first.end, WorkEnd::Spent);
    let saved = save(&zoned);
    let mut blank = yard(ROWS);
    blank.spawn_monster(p(1, 1), "mon_dog").unwrap();
    blank
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(yard(ROWS)))
        .unwrap();
    let rest = blank.continue_work(ALL).unwrap();
    assert_eq!(rest.end, WorkEnd::Finished, "{:?}", said(&rest));
    assert_eq!(first.moves + rest.moves, single_report.moves);
    assert_eq!(items(&blank), items(&single));
    assert!(blank.corpses().next().is_none());
}
