//! BN's six ways to butcher a body: the tools and places they need, the time
//! they take, what they leave of the body and what a save keeps.
use crt_core::{
    character::CharacterProfile,
    work::{Offer, Target, WorkEnd, WorkReport, Worker},
    Action, Catalog, Corpse, Direction, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{cell::Cell, fs, path::Path, sync::OnceLock};

const SECOND: u64 = 100;
const HOUR: u64 = 3600 * SECOND;
const ALL: u32 = u32::MAX;

thread_local! {
    /// One test needs a species that BN does not ship.
    static CATALOG: Cell<Option<&'static Catalog>> = const { Cell::new(None) };
}

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    CATALOG
        .with(Cell::get)
        .unwrap_or_else(|| DATA.get_or_init(|| Catalog::load(&shipped()).unwrap()))
}

/// The catalog of this thread, until the value is dropped.
struct With;

impl With {
    fn new(data: &'static Catalog) -> Self {
        CATALOG.with(|c| c.set(Some(data)));
        Self
    }
}

impl Drop for With {
    fn drop(&mut self) {
        CATALOG.with(|c| c.set(None));
    }
}

fn shipped() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")
}

fn link_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            link_tree(&entry.path(), &target);
        } else if kind.is_file() && fs::hard_link(entry.path(), &target).is_err() {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The shipped data and a zombie dog that has organs, so that it can be
/// dressed and still rises.
fn data_with_reviver() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("butchery-reviver");
        let _ = fs::remove_dir_all(&root);
        link_tree(&shipped(), &root);
        let dog = json!([{"id":"mon_test_reviver","type":"MONSTER",
            "copy-from":"mon_zombie_dog","name":{"str":"reviver"},
            "harvest":"mammal_small_fur"}]);
        fs::write(root.join("test_reviver.json"), dog.to_string()).unwrap();
        Catalog::load(&root).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// The survivor stands on (1, 1). `T` is a tree, `r` a butcher rack and `t` a
/// table.
fn empty(rows: [&str; 3]) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": rows, "fill_ter": "t_dirt",
        "terrain": {"T": "t_tree"},
        "furniture": {"r": "f_butcher_rack", "t": "f_table"}
    }))
    .unwrap();
    World::new(spec.build(data()).unwrap(), p(1, 1)).unwrap()
}

const YARD: [&str; 3] = ["         ", "         ", "         "];

struct Hands {
    wave: Wave,
    survival: u8,
    dexterity: u8,
    seed: u64,
    rows: [&'static str; 3],
}

const PLAIN: Hands = Hands {
    wave: Wave::CURRENT,
    survival: 0,
    dexterity: 8,
    seed: 3,
    rows: YARD,
};

fn world(hands: &Hands, tools: &[&str]) -> World<'static> {
    let mut w = empty(hands.rows);
    w.enable_wave(hands.wave).unwrap();
    let mut survivor = Survivor::new(data());
    survivor.dexterity = hands.dexterity;
    w.set_survivor(survivor).unwrap();
    let mut profile = CharacterProfile::valley(survivor, 15);
    profile.skills.insert("survival".into(), hands.survival);
    w.enable_training(&profile).unwrap();
    w.enable_lifecycle(hands.seed).unwrap();
    w.enable_corpse_decay().unwrap();
    for tool in tools {
        w.give_starting_item(data().item_kind(tool).unwrap())
            .unwrap();
    }
    w
}

/// Spawn a creature east of the survivor and beat it to death.
fn kill(w: &mut World<'_>, species: &str) -> usize {
    w.spawn_monster(p(2, 1), species).unwrap();
    for _ in 0..600 {
        if w.monsters().is_empty() {
            return w.corpses().map(|c| c.slot).max().unwrap();
        }
        w.apply(Action::Step(Direction::East));
    }
    panic!("the {species} lives");
}

fn with_body(hands: &Hands, tools: &[&str], species: &str) -> (World<'static>, usize) {
    let mut w = world(hands, tools);
    let slot = kill(&mut w, species);
    (w, slot)
}

fn body(w: &World<'_>, slot: usize) -> Corpse {
    w.corpses()
        .find(|c| c.slot == slot)
        .expect("a body")
        .clone()
}

/// The offer of a job for a body, the plain one.
fn offer(w: &World<'_>, slot: usize, job: &str) -> Offer {
    w.work_offers(Worker::Survivor, &Target::Corpse(slot))
        .into_iter()
        .find(|o| o.job.id == job && !o.order.pick.ends_with('!'))
        .expect("offered")
}

fn refused(w: &World<'_>, slot: usize, job: &str) -> String {
    offer(w, slot, job).plan.unwrap_err().en
}

fn start(w: &mut World<'_>, slot: usize, job: &str, budget: u32) -> anyhow::Result<WorkReport> {
    let order = offer(w, slot, job).order;
    w.start_work(job, order, budget)
}

/// Do the whole job and return the world time it took.
fn finish(w: &mut World<'_>, slot: usize, job: &str) -> u64 {
    let report = start(w, slot, job, ALL).unwrap();
    assert_eq!(report.end, WorkEnd::Finished, "{job}");
    u64::from(report.moves)
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Load into a fresh game that was set up as the saved one, with its one
/// spawned creature.
fn load(
    hands: &Hands,
    tools: &[&str],
    species: &str,
    saved: Value,
) -> anyhow::Result<World<'static>> {
    let mut fresh = world(hands, tools);
    fresh.spawn_monster(p(2, 1), species)?;
    let rows = hands.rows;
    fresh.restore_snapshot(&serde_json::from_value(saved)?, |_| Ok(empty(rows)))?;
    Ok(fresh)
}

/// What: the time of a job. Why: acceptance line 2 asks for BN's size and
/// method times divided by one speed of skill, tool and dexterity. How: a
/// medium body (raw 45000 moves) with real tools; each number is
/// ceil(45000 * 100 / rate) of BN's `moves_per_turn`.
#[test]
fn the_speed_enters_the_time_once() {
    for (survival, tools, dexterity, moves) in [
        (0, &["sharp_rock"][..], 8, 45_000),
        (0, &["honey_scraper"][..], 8, 34_616),
        (0, &["honey_scraper"][..], 13, 33_089),
        (5, &["knife_butcher", "honey_scraper"][..], 8, 18_596),
        (0, &["sharp_rock"][..], 1, 48_388),
    ] {
        let hands = Hands {
            survival,
            dexterity,
            ..PLAIN
        };
        let (mut w, slot) = with_body(&hands, tools, "mon_ant_fungus");
        let before = w.elapsed_moves();
        assert_eq!(
            finish(&mut w, slot, "butcher_quick"),
            moves,
            "{survival} {tools:?} {dexterity}"
        );
        assert_eq!(w.elapsed_moves() - before, moves);
    }
}

/// What: strength. Why: acceptance line 2, BN takes strength for quartering
/// and dismembering in place of dexterity. How: the same dismembering by a
/// weak and a strong survivor, who also differ in nothing else.
#[test]
fn a_strong_arm_dismembers_faster() {
    let time = |strength| {
        let mut w = empty(PLAIN.rows);
        w.enable_wave(PLAIN.wave).unwrap();
        let mut survivor = Survivor::new(data());
        survivor.strength = strength;
        w.set_survivor(survivor).unwrap();
        w.enable_training(&CharacterProfile::valley(survivor, 15))
            .unwrap();
        w.enable_lifecycle(PLAIN.seed).unwrap();
        w.give_starting_item(data().item_kind("honey_scraper").unwrap())
            .unwrap();
        let slot = kill(&mut w, "mon_ant_fungus");
        finish(&mut w, slot, "dismember")
    };
    assert!(time(14) < time(8), "{} {}", time(14), time(8));
}

/// What: each of the six methods on one species. Why: acceptance line 1. How:
/// a medium body with all tissues and a tool of level 3 (speed 130): the time
/// is BN's, the body goes or keeps its mark, and quartering yields nothing.
#[test]
fn each_method_does_its_work() {
    let rack = Hands {
        rows: ["r t      ", "         ", "         "],
        ..PLAIN
    };
    for (job, moves, stays) in [
        ("butcher_quick", 34_616, false),
        ("butcher_full", 207_693, false),
        ("field_dress", 34_616, true),
        ("skin_body", 34_616, true),
        ("dismember", 3_462, false),
    ] {
        let (mut w, slot) = with_body(&rack, &["honey_scraper"], "mon_ant_fungus");
        assert_eq!(finish(&mut w, slot, job), moves, "{job}");
        assert_eq!(w.corpses().count(), usize::from(stays), "{job}");
    }
    let (mut w, slot) = with_body(&rack, &["honey_scraper"], "mon_ant_fungus");
    assert_eq!(
        refused(&w, slot, "quarter_body"),
        "You need to perform field dressing before quartering."
    );
    finish(&mut w, slot, "field_dress");
    assert!(body(&w, slot).carved().is_dressed());
    let items = w.instances().count();
    assert_eq!(finish(&mut w, slot, "quarter_body"), 8_654);
    assert_eq!(w.instances().count(), items);
    assert_eq!(body(&w, slot).carved().quarters_left(), Some(4));
    assert_eq!(
        refused(&w, slot, "quarter_body"),
        "This is already quartered."
    );
}

/// The raw moves of a full butchery in this place, or why not.
fn try_full(rows: [&'static str; 3], tools: &[&str], species: &str) -> Result<u32, String> {
    let hands = Hands { rows, ..PLAIN };
    let (w, slot) = with_body(&hands, tools, species);
    let plan = offer(&w, slot, "butcher_full").plan;
    plan.map(|p| p.moves).map_err(|why| why.en)
}

fn why(rows: [&'static str; 3], tools: &[&str]) -> String {
    try_full(rows, tools, "mon_ant_fungus").unwrap_err()
}

fn full(rows: [&'static str; 3], tools: &[&str]) -> Option<u32> {
    try_full(rows, tools, "mon_ant_fungus").ok()
}

/// What: the rack and the table of a full butchery. Why: acceptance line 1,
/// BN's `consider_butchery`. How: a medium body with nothing, with a rope but
/// no tree, with a tree but no table, with a tarp, with furniture; a small
/// body needs none of it.
#[test]
fn full_butchery_needs_a_hook_and_a_table() {
    let knife = "knife_butcher";
    assert!(why(YARD, &[knife]).starts_with("You need a butchering rack"));
    assert!(why(YARD, &[knife, "rope_30"]).starts_with("You have a rope"));
    let tree = ["T        ", "         ", "         "];
    assert!(why(tree, &[knife, "rope_30"]).starts_with("You need a table"));
    let far = ["        T", "         ", "         "];
    assert!(why(far, &[knife, "rope_30"]).starts_with("You have a rope"));
    assert_eq!(
        full(tree, &[knife, "rope_30", "leather_tarp"]),
        Some(270_000)
    );
    let rack = ["r t      ", "         ", "         "];
    assert_eq!(full(rack, &[knife]), Some(270_000));
    assert_eq!(
        full(YARD, &[knife, "metal_butcher_rack", "leather_tarp"]),
        Some(270_000)
    );
    assert_eq!(try_full(YARD, &[knife], "mon_dog").ok(), Some(180_000));
}

/// What: BN's two questions about a tool. Why: the survivor needs a cutting
/// tool of their own, and BUTCHER of any level within reach. How: no tool, a
/// knife on the ground alone, a scalpel (fine cutting, no BUTCHER) with and
/// without that knife, and the worst butcher tool.
#[test]
fn a_tool_of_ones_own_and_one_in_reach() {
    let (mut w, slot) = with_body(&PLAIN, &[], "mon_ant_fungus");
    let own = "You don't have a butchering tool.";
    assert_eq!(refused(&w, slot, "butcher_quick"), own);
    w.place_item_by_id(p(1, 0), "knife_butcher", 1).unwrap();
    assert_eq!(refused(&w, slot, "butcher_quick"), own);

    let (mut w, slot) = with_body(&PLAIN, &["scalpel"], "mon_ant_fungus");
    assert_eq!(
        refused(&w, slot, "butcher_quick"),
        "None of your cutting tools are suitable for butchering."
    );
    w.place_item_by_id(p(1, 0), "knife_butcher", 1).unwrap();
    assert!(offer(&w, slot, "butcher_quick").plan.is_ok());

    let (w, slot) = with_body(&PLAIN, &["sharp_rock"], "mon_ant_fungus");
    assert!(offer(&w, slot, "butcher_quick").plan.is_ok());
    let (w, slot) = with_body(&PLAIN, &["knife_butcher"], "mon_zombie");
    assert_eq!(refused(&w, slot, "field_dress"), "This body has no organs.");
    assert_eq!(refused(&w, slot, "skin_body"), "This body has no skin.");
}

/// What: the rot of a dressed body. Why: acceptance line 3, x0.75 from a clean
/// dressing on and no slowing after a bad one. How: a skilled cut gives the
/// clean dressing; hours later the age is the time before it plus three
/// quarters of the time after it, and a save in between changes nothing. A
/// clumsy hand (dexterity 4, no skill) spoils some seeds; those rot at the
/// full rate. Neither can be dressed again.
#[test]
fn a_dressed_body_rots_more_slowly() {
    let skilled = Hands {
        survival: 5,
        ..PLAIN
    };
    let (mut w, slot) = with_body(&skilled, &["knife_butcher"], "mon_dog");
    finish(&mut w, slot, "field_dress");
    let carved = body(&w, slot);
    assert!(carved.carved().is_dressed() && !carved.carved().badly_dressed());
    let (died, dressed) = (carved.died_at, w.elapsed_moves());
    let mut copy = load(&skilled, &["knife_butcher"], "mon_dog", save(&w)).unwrap();
    for _ in 0..700 {
        w.advance_time(7).unwrap();
    }
    w.advance_time((4 * HOUR - 4900) as u32).unwrap();
    copy.advance_time((4 * HOUR) as u32).unwrap();
    assert_eq!(save(&w), save(&copy));
    let moves = (dressed - died) * 4 + (w.elapsed_moves() - dressed) * 3;
    assert_eq!(body(&w, slot).age_seconds, Some(moves / 4 / SECOND));
    assert_eq!(
        refused(&w, slot, "field_dress"),
        "This corpse is already field dressed."
    );

    let clumsy = |seed| Hands {
        dexterity: 4,
        seed,
        ..PLAIN
    };
    let spoiled = (0..40)
        .find_map(|seed| {
            let (mut w, slot) = with_body(&clumsy(seed), &["knife_butcher"], "mon_dog");
            finish(&mut w, slot, "field_dress");
            let bad = body(&w, slot).carved().badly_dressed();
            bad.then_some((w, slot, seed))
        })
        .expect("a bad dressing");
    let (mut w, slot, seed) = spoiled;
    w.advance_time((4 * HOUR) as u32).unwrap();
    let after = body(&w, slot);
    assert_eq!(
        after.age_seconds,
        Some((w.elapsed_moves() - after.died_at) / SECOND)
    );
    assert_eq!(
        refused(&w, slot, "field_dress"),
        "This corpse is already field dressed."
    );
    let loaded = load(&clumsy(seed), &["knife_butcher"], "mon_dog", save(&w));
    assert_eq!(save(&loaded.unwrap()), save(&w));
}

/// What: cut bodies and resurrection. Why: acceptance line 4, BN's
/// `can_revive`. How: quarter a zombie, which rises on its own otherwise, and
/// wait past its six hours; the quarters save and load.
#[test]
fn a_quartered_zombie_never_rises() {
    let (mut w, slot) = with_body(&PLAIN, &["knife_butcher"], "mon_zombie");
    assert!(body(&w, slot).revive_at.is_some());
    finish(&mut w, slot, "quarter_body");
    let cut = body(&w, slot);
    assert!(cut.revive_at.is_none() && !cut.can_rise());
    w.advance_time((8 * HOUR) as u32).unwrap();
    assert!(w.monsters().is_empty());
    let loaded = load(&PLAIN, &["knife_butcher"], "mon_zombie", save(&w));
    assert_eq!(save(&loaded.unwrap()), save(&w));
}

/// What: the four quarters. Why: in BN they are four items and one command
/// takes one. How: quarter a zombie, skin one quarter (a quarter of the time,
/// no skin) and butcher them one by one until nothing is left.
#[test]
fn one_command_takes_one_quarter() {
    let rack = Hands {
        rows: ["r t      ", "         ", "         "],
        ..PLAIN
    };
    let (mut w, slot) = with_body(&rack, &["knife_butcher"], "mon_ant_fungus");
    finish(&mut w, slot, "field_dress");
    finish(&mut w, slot, "quarter_body");
    let raw = |w: &World<'_>, job| offer(w, slot, job).plan.unwrap().moves;
    assert_eq!(raw(&w, "skin_body"), 11_250);
    finish(&mut w, slot, "skin_body");
    let chitin = w.instances().count();
    assert_eq!(body(&w, slot).carved().quarters_left(), Some(4));
    for left in [3, 2, 1] {
        finish(&mut w, slot, "butcher_quick");
        assert_eq!(body(&w, slot).carved().quarters_left(), Some(left));
        let loaded = load(&rack, &["knife_butcher"], "mon_ant_fungus", save(&w)).unwrap();
        assert_eq!(save(&loaded), save(&w));
    }
    assert!(w.instances().count() > chitin);
    finish(&mut w, slot, "butcher_quick");
    assert_eq!(w.corpses().count(), 0);
}

/// What: stamina and a pause. Why: BN takes 20 stamina for each turn of the
/// work, and CRT keeps the rest of a paused job. How: the same job in one
/// piece, and cut in the middle with a save and load, ends in the same bytes.
#[test]
fn a_paused_cut_goes_on_after_a_reload() {
    let make = || with_body(&PLAIN, &["honey_scraper"], "mon_ant_fungus");
    let (mut whole, slot) = make();
    finish(&mut whole, slot, "butcher_quick");
    let (mut w, slot) = make();
    let report = start(&mut w, slot, "butcher_quick", 10_000).unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    assert!(w.survivor().unwrap().stamina < w.stamina_max());
    let mut w = load(&PLAIN, &["honey_scraper"], "mon_ant_fungus", save(&w)).unwrap();
    assert_eq!(w.continue_work(ALL).unwrap().end, WorkEnd::Finished);
    assert_eq!(save(&w), save(&whole));
}

/// What: forged saves. Why: a save must not hold a state that play cannot
/// write. How: change one field of a skinned body or of a paused job and load.
#[test]
fn forged_cuts_and_work_are_refused() {
    fn set(v: &mut Value, key: &str, value: &Value) -> usize {
        match v {
            Value::Object(map) => {
                let mut found = 0;
                if map.contains_key(key) {
                    map.insert(key.into(), value.clone());
                    found = 1;
                }
                found + map.values_mut().map(|v| set(v, key, value)).sum::<usize>()
            }
            Value::Array(list) => list.iter_mut().map(|v| set(v, key, value)).sum(),
            _ => 0,
        }
    }
    let make = |saved| load(&PLAIN, &["honey_scraper"], "mon_ant_fungus", saved);
    let (mut w, slot) = with_body(&PLAIN, &["honey_scraper"], "mon_ant_fungus");
    start(&mut w, slot, "skin_body", 10_000).unwrap();
    let paused = save(&w);
    w.continue_work(ALL).unwrap();
    let skinned = save(&w);
    for (saved, key, value) in [
        (&skinned, "carved", json!({})),
        (&skinned, "carved", Value::Null),
        (&skinned, "carved", json!({"skinned": true, "other": 1})),
        (&skinned, "carved", json!({"quarters": {"left": 0}})),
        (&skinned, "carved", json!({"quarters": {"left": 5}})),
        (
            &skinned,
            "carved",
            json!({"skinned": true, "quarters": {"left": 2, "flayed": 1}}),
        ),
        (
            &skinned,
            "carved",
            json!({"dressed": null, "skinned": true}),
        ),
        (
            &skinned,
            "carved",
            json!({"dressed": {"at": 999_999_999, "clean": true}}),
        ),
        (&paused, "total", json!(1)),
        (&paused, "total", json!(270_000)),
        (&paused, "species", json!("mon_dog")),
        (&paused, "pick", json!("0360000")),
        (&paused, "pick", json!("!")),
    ] {
        let mut forged = saved.clone();
        assert!(set(&mut forged, key, &value) > 0, "{key}");
        assert!(make(forged).is_err(), "{key} {value}");
    }
    for saved in [paused, skinned] {
        assert_eq!(save(&make(saved.clone()).unwrap()), saved);
    }
}

/// What: human remains. Why: BN asks before it cuts up a person, and takes 50
/// morale at once. How: the plain order is refused with the question and
/// changes nothing; the deliberate one starts, and going on costs nothing
/// more.
#[test]
fn human_remains_need_a_deliberate_order() {
    let (mut w, slot) = with_body(&PLAIN, &["knife_butcher"], "mon_feral_human_pipe");
    let mood = |w: &World<'_>| {
        let sources = w.training().unwrap().morale_sources();
        sources
            .iter()
            .find(|s| s.kind == "morale_butcher")
            .map(|s| s.points)
    };
    let before = save(&w);
    assert!(start(&mut w, slot, "butcher_quick", ALL).is_err());
    assert_eq!(save(&w), before);
    assert!(refused(&w, slot, "butcher_quick").starts_with("Would you dare"));
    let deliberate = w
        .work_offers(Worker::Survivor, &Target::Corpse(slot))
        .into_iter()
        .find(|o| o.job.id == "butcher_quick" && o.order.pick.ends_with('!'))
        .unwrap();
    w.start_work("butcher_quick", deliberate.order, 1_000)
        .unwrap();
    assert_eq!(mood(&w), Some(-50));
    w.continue_work(ALL).unwrap();
    assert_eq!(mood(&w), Some(-50));
    assert_eq!(w.corpses().count(), 0);
}

/// What: a campaign of an earlier release. Why: it must butcher and save as
/// before. How: under the rules of 0.209.0 no job is offered, the old command
/// works and no record of cuts is written.
#[test]
fn an_earlier_campaign_has_no_methods() {
    let older = Hands {
        wave: Wave::of_release("0.209.0").unwrap(),
        ..PLAIN
    };
    let (w, slot) = with_body(&older, &["knife_butcher"], "mon_dog");
    assert!(!w.butchery_methods_enabled());
    assert!(w
        .work_offers(Worker::Survivor, &Target::Corpse(slot))
        .is_empty());
    assert!(!save(&w).to_string().contains("carved"));
}

/// What: claws as the only tool. Why: acceptance line 1 names them, and they
/// give no BUTCHER level and no speed. How: a survivor with claws and no item
/// cuts a medium body from the start to the end.
#[test]
fn claws_alone_butcher_a_body() {
    let mut w = world(&PLAIN, &[]);
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_mutations(&["CLAWS"]).unwrap();
    w.enable_mutation_progression().unwrap();
    let slot = kill(&mut w, "mon_ant_fungus");
    assert_eq!(finish(&mut w, slot, "butcher_quick"), 45_000);
    assert_eq!(w.corpses().count(), 0);
}

/// What: a folded bionic blade as the only tool. Why: BN's two questions at
/// the start count every installed implant, on or off. How: bionic claws that
/// are never switched on start and finish a cut.
#[test]
fn retracted_bionic_claws_butcher_a_body() {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    let implants = DATA.get_or_init(|| {
        let mut data = Catalog::load(&shipped()).unwrap();
        data.enable_implant_rules();
        data
    });
    let _catalog = With::new(implants);
    let mut w = world(&PLAIN, &[]);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_surgery(&["bio_power_storage", "bio_claws"], 100_000, 8)
        .unwrap();
    let slot = kill(&mut w, "mon_ant_fungus");
    assert!(!w.bionic_active("bio_claws"));
    let plan = offer(&w, slot, "butcher_quick").plan.unwrap();
    assert_eq!(plan.moves, 45_000);
    finish(&mut w, slot, "butcher_quick");
    assert_eq!(w.corpses().count(), 0);
}

/// What: the time of a paused job whose body is on another floor. Why: a save
/// must not shorten the work. How: pause a quick cut, leave the zone, and load
/// the save with the time of a quarter.
#[test]
fn a_paused_cut_on_another_floor_keeps_its_time() {
    let (mut w, slot) = with_body(&PLAIN, &["honey_scraper"], "mon_ant_fungus");
    start(&mut w, slot, "butcher_quick", 5_000).unwrap();
    w.enter_zone("far", Some(empty(YARD))).unwrap();
    let saved = save(&w);
    let make = |saved| load(&PLAIN, &["honey_scraper"], "mon_ant_fungus", saved);
    assert_eq!(save(&make(saved.clone()).unwrap()), saved);
    let text = saved.to_string();
    let forged = text.replace("\"total\":45000", "\"total\":11250");
    assert_ne!(forged, text);
    let why = make(serde_json::from_str(&forged).unwrap()).err().unwrap();
    assert!(
        format!("{why:#}").contains("does not fit the body"),
        "{why:#}"
    );
}

/// What: dressing and skinning stop a revival. Why: acceptance line 4, BN's
/// `can_revive`. How: a dog that rises after six hours is dressed well,
/// dressed badly or skinned, saved, loaded and left for eight hours; the one
/// that nobody touches rises.
#[test]
fn a_dressed_or_skinned_body_never_rises() {
    let _catalog = With::new(data_with_reviver());
    let dog = "mon_test_reviver";
    let tools: &[&str] = &["knife_butcher"];
    let wait = |w: &mut World<'_>| w.advance_time((8 * HOUR) as u32).unwrap();

    let (mut w, slot) = with_body(&PLAIN, tools, dog);
    assert!(body(&w, slot).revive_at.is_some());
    wait(&mut w);
    assert_eq!(w.monsters().len(), 1, "an untouched body rises");

    let cut = |job: &str, survival, dexterity, botched: bool| {
        (0..60).any(|seed| {
            let hands = Hands {
                survival,
                dexterity,
                seed,
                ..PLAIN
            };
            let (mut w, slot) = with_body(&hands, tools, dog);
            finish(&mut w, slot, job);
            let Some(cut) = w.corpses().find(|c| c.slot == slot).cloned() else {
                return false;
            };
            if cut.carved().badly_dressed() != botched {
                return false;
            }
            assert!(cut.revive_at.is_none() && !cut.can_rise(), "{job}");
            let mut loaded = load(&hands, tools, dog, save(&w)).unwrap();
            assert_eq!(save(&loaded), save(&w));
            wait(&mut loaded);
            assert!(loaded.monsters().is_empty(), "{job}");
            true
        })
    };
    assert!(cut("field_dress", 5, 8, false), "no clean dressing");
    assert!(cut("field_dress", 0, 4, true), "no bad dressing");
    assert!(cut("skin_body", 0, 8, false), "no skinning");
}

/// The blood draw kit draws from the body under the survivor, as BN: the test
/// tube gets the blood of the species, and a species without a blood entry
/// gives nothing. The survivor kills a creature, steps onto it and draws.
#[test]
fn the_blood_draw_kit_draws_from_the_body_on_the_square() {
    for (species, has_blood) in [("mon_deer", true), ("mon_ant", false)] {
        let (mut w, _) = with_body(&PLAIN, &["vacutainer"], species);
        let kit = w
            .instances()
            .find(|it| w.item_id(it.kind) == "vacutainer")
            .unwrap()
            .id;
        assert!(!w.can_draw_corpse_blood(), "one square away");
        w.apply(Action::Step(Direction::East));
        assert_eq!(w.can_draw_corpse_blood(), has_blood, "{species}");
        if has_blood {
            assert!(w.draw_blood(kit, true).unwrap().from_corpse);
            let contents = w.contents(kit).unwrap();
            assert_eq!(w.item_id(contents.kind), "animal_blood");
        } else {
            assert!(w.draw_blood(kit, true).is_err());
        }
    }
}

/// What: the acid blood of a body damages the kit one time in three, as BN
/// `inc_damage(DT_ACID)`. Why: the kit came out unharmed. How: draw from an
/// acidic zombie in many games until both ends are seen.
#[test]
fn acidic_blood_damages_the_kit() {
    let mut seen = [false; 2];
    for seed in 0..60 {
        let hands = Hands { seed, ..PLAIN };
        let (mut w, _) = with_body(&hands, &["vacutainer"], "mon_zombie_acidic");
        // Seed `wear_rolls` so each loop checks a distinct acid-damage roll.
        w.seed_combat(seed);
        let kit = w
            .instances()
            .find(|it| w.item_id(it.kind) == "vacutainer")
            .unwrap()
            .id;
        w.apply(Action::Step(Direction::East));
        let drawn = w.draw_blood(kit, true).unwrap();
        assert!(drawn.acid);
        let hurt = drawn.damaged || drawn.melted;
        assert_eq!(w.instance(kit).is_none(), drawn.melted);
        seen[usize::from(hurt)] = true;
        if seen == [true; 2] {
            return;
        }
    }
    panic!("{seen:?}");
}
