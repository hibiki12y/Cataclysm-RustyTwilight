//! Prying, pulling nails, picking locks and cracking safes, and the doors that
//! open only from inside (the package w-locks). The numbers come from BN.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    community::NpcAction,
    work::{Job, Offer, SavedActivity, Target, WorkEnd, WorkReport, Worker},
    Action, BnSave, BodyPart, Calendar, Catalog, Direction, MapLibrary, MapSpec, Outcome, Point,
    Survivor, TimedEventKind, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 3, y: 3 };
const AT: Point = Point { x: 4, y: 3 };
const LONG: u32 = 2_000_000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

/// A new game at noon on open ground, with `id` east of the survivor.
#[derive(Clone)]
struct Yard {
    rows: Vec<String>,
    terrain: Vec<(char, &'static str)>,
    furniture: Option<&'static str>,
    mechanics: u8,
    fabrication: u8,
    traits: &'static [&'static str],
    bionics: &'static [&'static str],
    power: u64,
    lifecycle: bool,
    release: Option<&'static str>,
    data: fn() -> &'static Catalog,
}

impl Yard {
    fn new(id: &'static str) -> Self {
        let mut rows = vec![".......".to_owned(); 7];
        rows[3] = "....T..".into();
        Self {
            rows,
            terrain: vec![('T', id)],
            furniture: None,
            mechanics: 0,
            fabrication: 0,
            traits: &[],
            bionics: &[],
            power: 0,
            lifecycle: true,
            release: None,
            data,
        }
    }

    fn furniture(id: &'static str) -> Self {
        Self {
            furniture: Some(id),
            ..Self::new("t_dirt")
        }
    }

    fn mechanics(mut self, level: u8) -> Self {
        self.mechanics = level;
        self
    }

    fn map(&self, player: Point) -> World<'static> {
        let mut terrain = serde_json::Map::new();
        let mut furniture = serde_json::Map::new();
        for &(mark, id) in &self.terrain {
            terrain.insert(mark.into(), json!(id));
        }
        if let Some(id) = self.furniture {
            furniture.insert("T".into(), json!(id));
        }
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": self.rows, "fill_ter": "t_dirt",
            "terrain": terrain, "furniture": furniture,
        }))
        .unwrap();
        World::new(spec.build((self.data)()).unwrap(), player).unwrap()
    }

    fn at(&self, player: Point) -> World<'static> {
        let mut w = self.map(player);
        let wave = self
            .release
            .map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap());
        w.enable_wave(wave).unwrap();
        w.seed_combat(1);
        let survivor = Survivor::new((self.data)());
        let mut profile = CharacterProfile::valley(survivor, 0);
        profile.skills.insert("mechanics".into(), self.mechanics);
        profile
            .skills
            .insert("fabrication".into(), self.fabrication);
        w.set_survivor(profile.survivor((self.data)())).unwrap();
        w.enable_training(&profile).unwrap();
        if !self.traits.is_empty() {
            w.enable_mutations(self.traits).unwrap();
            // Traits change hearing only with progression, as in a new game.
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_mutation_progression().unwrap();
        }
        if !self.bionics.is_empty() {
            w.enable_bionics(self.bionics, self.power).unwrap();
        }
        let noon = Calendar::new(0, 12, 14).unwrap();
        w.enable_settlement(noon).unwrap();
        if self.lifecycle {
            w.enable_lifecycle(5).unwrap();
        }
        w.enable_senses(noon).unwrap();
        w
    }

    fn world(&self) -> World<'static> {
        self.at(HOME)
    }
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let kind = data().item_kind(id).unwrap();
    w.give_starting_item(kind).unwrap()
}

/// The line of one job for the square east of the survivor.
fn offer(w: &World<'_>, job: &str) -> Option<Offer> {
    w.work_offers(Worker::Survivor, &Target::Square(AT))
        .into_iter()
        .find(|o| o.job.id == job)
}

fn moves(w: &World<'_>, job: &str) -> u32 {
    offer(w, job).unwrap().plan.unwrap().moves
}

fn run_for(w: &mut World<'_>, job: &str, budget: u32) -> WorkReport {
    let order = offer(w, job).unwrap().order;
    w.start_work(job, order, budget).unwrap()
}

fn run(w: &mut World<'_>, job: &str) -> WorkReport {
    run_for(w, job, LONG)
}

fn terrain(w: &World<'_>, at: Point) -> String {
    w.map().at(at).unwrap().terrain.id.clone()
}

fn furniture(w: &World<'_>, at: Point) -> Option<String> {
    w.map().at(at).unwrap().furniture.map(|f| f.id.clone())
}

fn count(w: &World<'_>, at: Point, id: &str) -> u32 {
    let kind = data().item_kind(id).unwrap();
    w.items_at(at)
        .iter()
        .filter(|(k, _)| *k == kind)
        .map(|&(_, n)| n)
        .sum()
}

/// Items of a kind on the square and next to it.
fn around(w: &World<'_>, at: Point, id: &str) -> u32 {
    let mut total = count(w, at, id);
    for d in Direction::ALL {
        total += at.neighbor(d).map_or(0, |p| count(w, p, id));
    }
    total
}

fn wanted(w: &World<'_>) -> Option<u64> {
    w.timed_events()
        .iter()
        .find(|e| e.kind == TimedEventKind::Wanted)
        .map(|e| e.until)
}

fn said(report: &WorkReport) -> Vec<&str> {
    report.said.iter().map(|w| w.en.as_str()).collect()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// The damage of every stored item, from the snapshot.
fn damages(w: &World<'_>) -> Vec<u64> {
    fn walk(v: &Value, found: &mut Vec<u64>) {
        match v {
            Value::Object(map) => {
                if map.contains_key("kind") && map.contains_key("count") {
                    found.push(map.get("damage").and_then(Value::as_u64).unwrap_or(0));
                }
                map.values().for_each(|v| walk(v, found));
            }
            Value::Array(rows) => rows.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk(&saved(w), &mut found);
    found.sort_unstable();
    found
}

/// Try seeds until `wanted` holds after `job`, and return that world and report.
fn seek(
    base: &World<'static>,
    job: &str,
    wanted: impl Fn(&World<'static>, &WorkReport) -> bool,
) -> (World<'static>, WorkReport) {
    for seed in 0..4000 {
        let mut w = base.clone();
        w.seed_combat(seed);
        let report = run(&mut w, job);
        if wanted(&w, &report) {
            return (w, report);
        }
    }
    panic!("no seed gave the wanted result");
}

/// The acceptance line for doors and windows: a PRY tool opens them with the
/// time of BN, a failed attempt can break the glass into shards with its
/// noise, and a tool that is too weak does nothing. Runs the real terrain and
/// searches seeds for each of the three results.
#[test]
fn prying_opens_breaks_or_holds_a_door_and_a_window() {
    let mut door = Yard::new("t_door_locked").world();
    give(&mut door, "halligan");
    // diff 11 - (4 - 1) * 3 = 2, moves max(20, 100 - 80).
    assert_eq!(moves(&door, "pry"), 20);
    let (opened, report) = seek(&door, "pry", |w, _| terrain(w, AT) == "t_door_o");
    assert_eq!(report.moves, 20);
    assert_eq!(said(&report), ["You pry open the door."]);
    assert!(wanted(&opened).is_none());
    assert_eq!(around(&opened, AT, "2x4"), 0);

    let mut window = Yard::new("t_window_no_curtains").world();
    give(&mut window, "claw_bar");
    assert_eq!(moves(&window, "pry"), 320);
    assert!(offer(&window, "pry").unwrap().plan.unwrap().note.is_some());
    let (open, _) = seek(&window, "pry", |w, _| {
        terrain(w, AT) == "t_window_no_curtains_open"
    });
    assert_eq!(around(&open, AT, "glass_shard"), 0);
    let (broken, report) = seek(&window, "pry", |w, _| {
        terrain(w, AT) == "t_window_frame_domestic"
    });
    assert_eq!(said(&report), ["You break the glass."]);
    assert!((1..=3).contains(&around(&broken, AT, "glass_shard")));
    assert_eq!(broken.sound_at(AT), 24);
    let (held, _) = seek(&window, "pry", |_, r| {
        said(r) == ["You pry, but cannot pry open the window."]
    });
    assert_eq!(terrain(&held, AT), "t_window_no_curtains");

    let mut peep = Yard::new("t_door_locked_peep").world();
    give(&mut peep, "halligan");
    seek(&peep, "pry", |w, _| terrain(w, AT) == "t_door_o_peep");

    let mut bars = Yard::new("t_door_bar_locked").world();
    give(&mut bars, "hammer");
    let refused = offer(&bars, "pry").unwrap().plan.unwrap_err();
    assert!(refused.en.contains("prying 4"), "{refused}");
    let order = offer(&bars, "pry").unwrap().order;
    let before = saved(&bars);
    assert!(bars.start_work("pry", order, LONG).is_err());
    assert_eq!(saved(&bars), before);
}

/// The acceptance line for nails: boards give back nails and planks at the
/// feet of the survivor, after the time of BN, with one point of fabrication
/// up to level 1.
#[test]
fn pulling_nails_gives_nails_and_planks() {
    let mut w = Yard::new("t_window_boarded").world();
    give(&mut w, "hammer");
    assert_eq!(moves(&w, "pull_nails"), 3000);
    let report = run(&mut w, "pull_nails");
    assert_eq!(report.moves, 2885);
    assert_eq!(terrain(&w, AT), "t_window_frame");
    assert_eq!(count(&w, HOME, "nail"), 8);
    assert_eq!(count(&w, HOME, "2x4"), 4);

    let mut strong = Yard::new("t_window_reinforced").world();
    give(&mut strong, "crowbar");
    assert_eq!(run(&mut strong, "pull_nails").moves, 2831);
    assert_eq!(terrain(&strong, AT), "t_window_boarded");
    assert_eq!(
        (count(&strong, HOME, "nail"), count(&strong, HOME, "2x4")),
        (16, 8)
    );
    run(&mut strong, "pull_nails");
    assert_eq!(terrain(&strong, AT), "t_window_frame");
    assert_eq!(
        (count(&strong, HOME, "nail"), count(&strong, HOME, "2x4")),
        (24, 12)
    );

    let mut fence = Yard::new("t_fence").world();
    give(&mut fence, "hammer");
    run(&mut fence, "pull_nails");
    assert_eq!(terrain(&fence, AT), "t_fence_post");
    assert_eq!(
        (count(&fence, HOME, "nail"), count(&fence, HOME, "2x4")),
        (8, 5)
    );

    for (level, gained) in [(1, 1), (2, 0)] {
        let mut yard = Yard::new("t_fence");
        yard.fabrication = level;
        let mut w = yard.world();
        give(&mut w, "hammer");
        let before = w.training().unwrap().experience;
        run(&mut w, "pull_nails");
        assert_eq!(w.training().unwrap().experience - before, gained, "{level}");
    }

    let mut crowbar = Yard::new("t_window_boarded").world();
    give(&mut crowbar, "makeshift_crowbar");
    assert!(offer(&crowbar, "pull_nails").unwrap().plan.is_err());
}

/// The acceptance line for picks: the time follows the quality and the skill,
/// a success opens about 22 of 120 times and practises the lock roll, and a
/// durable pick is never damaged.
#[test]
fn picking_a_lock_follows_the_tool_and_the_skill() {
    let mut crude = Yard::new("t_door_locked").world();
    give(&mut crude, "crude_picklock");
    assert_eq!(moves(&crude, "pick_lock"), 23_600);
    let mut pin = Yard::new("t_door_locked").world();
    give(&mut pin, "hairpin_picklock");
    assert_eq!(moves(&pin, "pick_lock"), 29_600);
    let mut skilled = Yard::new("t_door_locked").mechanics(2).world();
    give(&mut skilled, "crude_picklock");
    assert_eq!(moves(&skilled, "pick_lock"), 19_000);

    let mut opened = 0;
    let mut damaged = 0;
    for seed in 0..1200 {
        let mut w = crude.clone();
        w.seed_combat(seed);
        let before = w.training().unwrap().experience;
        let report = run(&mut w, "pick_lock");
        assert_eq!(report.moves, 22_265);
        let gain = w.training().unwrap().experience - before;
        if terrain(&w, AT) == "t_door_c" {
            opened += 1;
            // The lock roll is at most the pick roll of 22.
            assert!((3..=24).contains(&gain), "{gain}");
        } else {
            assert_eq!(gain, 2);
            damaged += u32::from(damages(&w) == [1]);
        }
    }
    assert!(
        (f64::from(opened) / 1200. - 22. / 120.).abs() < 0.05,
        "{opened}"
    );
    assert!(
        (f64::from(damaged) / 1200. - 87. / 120.).abs() < 0.05,
        "{damaged}"
    );

    let mut durable = Yard::new("t_door_locked").world();
    give(&mut durable, "picklocks");
    assert_eq!(moves(&durable, "pick_lock"), 11_600);
    for seed in 0..100 {
        let mut w = durable.clone();
        w.seed_combat(seed);
        run(&mut w, "pick_lock");
        assert_eq!(damages(&w), [0]);
    }
}

/// A damaging failure wears one pick of a stack, and a pick at its last level
/// is gone after the next one.
#[test]
fn a_failed_pick_wears_and_at_last_breaks() {
    let mut w = Yard::new("t_door_locked").world();
    let kind = data().item_kind("skewer_bone").unwrap();
    w.place_item(Point { x: 3, y: 4 }, kind, 3).unwrap();
    let hurt = |w: &World<'_>, r: &WorkReport| {
        terrain(w, AT) == "t_door_locked" && said(r)[0].contains("damage your tool")
    };
    let (mut w, _) = seek(&w, "pick_lock", hurt);
    assert_eq!(damages(&w), [0, 1]);
    assert_eq!(count(&w, Point { x: 3, y: 4 }, "skewer_bone"), 3);
    for level in 2..=4 {
        w = seek(&w, "pick_lock", hurt).0;
        assert_eq!(damages(&w), [0, level]);
    }
    let gone = |_: &World<'_>, r: &WorkReport| said(r)[0].contains("destroy your tool");
    let (w, _) = seek(&w, "pick_lock", gone);
    assert_eq!(count(&w, Point { x: 3, y: 4 }, "skewer_bone"), 2);
    assert_eq!(damages(&w), [0]);
}

/// The acceptance line for safes: nothing inside can be taken before it is
/// open. Cracking unlocks a closed safe that the survivor then opens; prying
/// opens it at once; without the tools only the dial is offered.
#[test]
fn a_safe_keeps_its_items_until_it_is_open() {
    let yard = Yard::furniture("f_safe_l");
    let mut w = yard.world();
    w.place_item_by_id(AT, "2x4", 1).unwrap();
    assert!(!w.can_access_items(AT));
    assert!(offer(&w, "crack_safe").is_none());
    assert_eq!(moves(&w, "try_dial"), 1000);
    let tried = {
        let mut dial = w.clone();
        run(&mut dial, "try_dial")
    };
    assert_eq!(tried.moves, 1000);

    let mut ear = w.clone();
    give(&mut ear, "stethoscope");
    assert!(offer(&ear, "try_dial").is_none());
    assert_eq!(moves(&ear, "crack_safe"), 660_000);
    assert_eq!(run(&mut ear, "crack_safe").end, WorkEnd::Finished);
    assert_eq!(furniture(&ear, AT).as_deref(), Some("f_safe_c"));
    assert!(!ear.can_access_items(AT));
    // Walking into the closed safe leaves it shut.
    assert_ne!(ear.apply(Action::Step(Direction::East)), Outcome::Opened);
    assert_eq!(furniture(&ear, AT).as_deref(), Some("f_safe_c"));
    assert_eq!(ear.apply(Action::Open(Direction::East)), Outcome::Opened);
    assert_eq!(furniture(&ear, AT).as_deref(), Some("f_safe_o"));
    assert!(ear.can_access_items(AT));

    let mut bar = w.clone();
    give(&mut bar, "halligan");
    let (pried, _) = seek(&bar, "pry", |w, _| {
        furniture(w, AT).as_deref() == Some("f_safe_o")
    });
    assert!(pried.can_access_items(AT));

    let skilled = yard.mechanics(5).world();
    assert_eq!(moves(&skilled, "crack_safe"), 420_000);
}

/// The dial opens a safe once in 27000 attempts, then directly.
#[test]
fn the_dial_can_open_a_safe_by_luck() {
    let w = Yard::furniture("f_safe_l").world();
    let mut lucky = 0;
    for seed in 0..60_000 {
        // A clone for each attempt would copy the map, so only a few are played.
        let mut copy = w.clone();
        copy.seed_combat(seed);
        run(&mut copy, "try_dial");
        if furniture(&copy, AT).as_deref() == Some("f_safe_o") {
            lucky += 1;
            break;
        }
    }
    assert_eq!(lucky, 1);
}

/// The acceptance line for the alarm: a failed pick and a pry that opens or
/// breaks the alarmed door call the police once; a successful pick and a plain
/// failed pry are silent.
#[test]
fn the_alarm_calls_the_police_once() {
    let yard = Yard::new("t_door_locked_alarm");
    let mut w = yard.world();
    give(&mut w, "picklocks");
    let (mut failed, report) = seek(&w, "pick_lock", |w, _| terrain(w, AT) != "t_door_c");
    assert!(said(&report).contains(&"An alarm sounds!"));
    assert_eq!(failed.sound_at(HOME), 90);
    let due = wanted(&failed).unwrap();
    assert_eq!(due, failed.elapsed_moves() / 100 + 1800);
    run(&mut failed, "pick_lock");
    assert_eq!(wanted(&failed), Some(due));
    assert_eq!(failed.timed_events().len(), 1);

    let (quiet, _) = seek(&w, "pick_lock", |w, _| terrain(w, AT) == "t_door_c");
    assert!(wanted(&quiet).is_none());
    assert_eq!(quiet.sound_at(HOME), 0);

    let mut bar = yard.world();
    give(&mut bar, "claw_bar");
    for result in ["t_door_o_peep", "t_door_b_peep"] {
        let (loud, _) = seek(&bar, "pry", |w, _| terrain(w, AT) == result);
        assert_eq!(loud.sound_at(HOME), 100, "{result}");
        assert!(wanted(&loud).is_some());
    }
    let (held, _) = seek(&bar, "pry", |w, _| terrain(w, AT) == "t_door_locked_alarm");
    assert!(wanted(&held).is_none());
    assert_eq!(held.sound_at(HOME), 0);

    let mut alone = Yard {
        lifecycle: false,
        ..yard
    }
    .world();
    give(&mut alone, "picklocks");
    let (alone, _) = seek(&alone, "pick_lock", |w, r| {
        terrain(w, AT) != "t_door_c" && r.end == WorkEnd::Finished
    });
    assert!(wanted(&alone).is_none());
}

/// A tool that runs on charges pays for each attempt, also a failed one.
#[test]
fn a_powered_tool_pays_each_attempt() {
    let mut w = Yard::furniture("f_crate_c").world();
    give(&mut w, "large_repairkit");
    let cell = give(&mut w, "medium_battery_cell");
    w.set_initial_charge(cell, 25).unwrap();
    let (mut used, _) = seek(&w, "pry", |w, _| {
        furniture(w, AT).as_deref() == Some("f_crate_c")
    });
    assert_eq!(used.battery(cell).unwrap().charges, 0);
    let refused = offer(&used, "pry").unwrap().plan.unwrap_err();
    assert_eq!(refused.en, "The tool lacks charges.");
    let order = offer(&used, "pry").unwrap().order;
    assert!(used.start_work("pry", order, LONG).is_err());
}

/// The real data with the implant rules, under which the toolset installs.
fn implant_data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let mut data = Catalog::load(&root).unwrap();
        data.enable_implant_rules();
        data
    })
}

/// The running toolset of `bio_tools` pries with PRY 1 and takes 1 kJ of
/// bionic power, as BN's `find_best_prying_tool`. How: a crate with no tool in
/// the hand, with the implant off, with a little less and with enough power.
#[test]
fn the_toolset_pries_for_a_kilojoule() {
    let yard = |power| {
        let mut w = Yard {
            data: implant_data,
            ..Yard::furniture("f_crate_c")
        }
        .world();
        w.enable_injuries().unwrap();
        w.enable_surgery(&["bio_power_storage", "bio_tools"], power, 20)
            .unwrap();
        w
    };
    let mut off = yard(5000);
    let refused = offer(&off, "pry").unwrap().plan.unwrap_err();
    assert_eq!(refused.en, "There is no tool for this in reach.");
    off.set_bionic("bio_tools", true).unwrap();
    assert!(offer(&off, "pry").unwrap().plan.is_ok());

    let mut low = yard(999);
    low.set_bionic("bio_tools", true).unwrap();
    let refused = offer(&low, "pry").unwrap().plan.unwrap_err();
    assert_eq!(refused.en, "Not enough bionic power.");
    let order = offer(&low, "pry").unwrap().order;
    assert!(low.start_work("pry", order, LONG).is_err());
    assert_eq!(low.bionic_power_j(), 999);

    let mut full = yard(5000);
    full.set_bionic("bio_tools", true).unwrap();
    assert!(offer(&full, "pry").unwrap().order.tool.is_none());
    let before = full.bionic_power_j();
    run(&mut full, "pry");
    assert_eq!(before - full.bionic_power_j(), 1000);
}

/// An imported `ACT_LOCKPICK` with a pick in the hand is read, though BN
/// writes its null item (not JSON null) where there is no fingerpick. How: the
/// reader of the job gets the actor data in each form.
#[test]
fn a_saved_lock_picking_is_read() {
    let w = Yard::new("t_door_locked").world();
    let (job, activity) = Job::of_activity("ACT_LOCKPICK").unwrap();
    assert_eq!(job.id, "pick_lock");
    let read = |fake: Value| {
        let row = json!({"actor":{"actor_data":{
            "lockpick": 7, "fake_lockpick": fake, "target": [4, 3, 0]
        }}});
        (activity.read)(
            &w,
            Worker::Survivor,
            &SavedActivity {
                row: &row,
                absolute: &|_| Some(AT),
                bubble: &|_| None,
                item: &|v| v.as_u64(),
            },
        )
    };
    for fake in [json!({"typeid":"null"}), Value::Null] {
        let order = read(fake).unwrap().order;
        assert_eq!(order.tool, Some(7));
        assert_eq!(order.target, Target::Square(AT));
    }
    assert!(read(json!({"typeid":"pseudo_bio_picklock"})).is_err());
}

/// The fingerpick takes 50 J and five seconds, always opens, and never wakes
/// an alarm. CRT cannot install this implant yet, so a small catalog gives it
/// a power store, which makes it installable.
#[test]
fn the_fingerpick_opens_in_silence() {
    let records = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
         "flags":"TRANSPARENT"},
        {"type":"terrain","id":"t_door_c","copy-from":"t_floor"},
        {"type":"terrain","id":"t_door_locked_alarm","copy-from":"t_floor","move_cost":0,
         "flags":["ALARMED"],"lockpick_result":"t_door_c"},
        {"type":"activity_type","id":"ACT_LOCKPICK","activity_level":"NO_EXERCISE",
         "verb":"picking lock","based_on":"speed",
         "complex_moves":{"speed":true,"stats":[["DEX"]]}},
        {"type":"bionic","id":"bio_lockpick","name":"Fingerpick","description":"",
         "capacity":"200 J","act_cost":"50 J","flags":["BIONIC_TOOLS"]}
    ]);
    // Activity rules load only from a data directory.
    let dir = std::env::temp_dir().join(format!("crt-locks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("records.json"), records.to_string()).unwrap();
    let catalog = Catalog::load(&dir).unwrap();
    let world = |power| {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":[".T."],"fill_ter":"t_floor","terrain":{"T":"t_door_locked_alarm"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(&catalog).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let mut body = Survivor::new(&catalog);
        body.dexterity = 14;
        w.set_survivor(body).unwrap();
        w.enable_bionics(&["bio_lockpick"], power).unwrap();
        w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
            .unwrap();
        w
    };
    let door = Point { x: 1, y: 0 };
    let line = |w: &World<'_>, job: &str| {
        w.work_offers(Worker::Survivor, &Target::Square(door))
            .into_iter()
            .find(|o| o.job.id == job)
            .unwrap()
    };
    let mut w = world(49);
    assert!(line(&w, "pick_lock_bionic").plan.is_err());
    let mut full = world(120);
    let offered = line(&full, "pick_lock_bionic");
    assert_eq!(offered.plan.unwrap().moves, 500);
    // The implant is not a lock pick in the hand.
    assert!(line(&full, "pick_lock").plan.is_err());
    let before = full.bionic_power_j();
    let report = full
        .start_work("pick_lock_bionic", offered.order, LONG)
        .unwrap();
    // BN applies the pace of ACT_LOCKPICK: DEX 14 is faster than the plan.
    assert!(report.moves < 500, "{}", report.moves);
    assert_eq!(full.map().at(door).unwrap().terrain.id, "t_door_c");
    assert_eq!(before - full.bionic_power_j(), 50);
    assert!(wanted(&full).is_none());

    let order = line(&w, "pick_lock_bionic").order;
    assert!(w.start_work("pick_lock_bionic", order, LONG).is_err());
    assert_eq!(w.bionic_power_j(), 49);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A deaf survivor cannot crack a safe by ear, but one who can decode it
/// still can, and takes longer.
#[test]
fn deafness_stops_cracking_by_ear() {
    let mut yard = Yard::furniture("f_safe_l").mechanics(4);
    yard.traits = &["DEAF"];
    let mut w = yard.world();
    give(&mut w, "stethoscope");
    let refused = offer(&w, "crack_safe").unwrap().plan.unwrap_err();
    assert_eq!(refused.en, "You can't crack a safe while deaf!");

    let skilled = yard.mechanics(5).world();
    // 7200 - 3000 + 300 seconds.
    assert_eq!(moves(&skilled, "crack_safe"), 450_000);

    let mut hearing = Yard::furniture("f_safe_l").world();
    give(&mut hearing, "stethoscope");
    hearing.enable_injuries().unwrap();
    hearing.enable_needs().unwrap();
    hearing.enable_disease_progression().unwrap();
    hearing.enable_parasites().unwrap();
    run_for(&mut hearing, "crack_safe", 1000);
    hearing.deafen(3000).unwrap();
    let report = hearing.continue_work(LONG).unwrap();
    assert!(matches!(report.end, WorkEnd::Stopped(_)), "{report:?}");
    assert!(hearing.current_work().is_some());
}

/// A house with a roof: the locked and the latched doors open only from
/// inside, for keys and for planned walks.
#[test]
fn a_latched_door_opens_only_from_inside() {
    let mut rows = vec![".........".to_owned(); 9];
    rows[2] = "..#####..".into();
    rows[3] = "..#fff#..".into();
    rows[4] = "..Dfff#..".into();
    rows[5] = "..#fff#..".into();
    rows[6] = "..#####..".into();
    let house = |release| Yard {
        rows: rows.clone(),
        terrain: vec![('#', "t_wall"), ('f', "t_floor"), ('D', "t_door_locked")],
        release,
        ..Yard::new("t_dirt")
    };
    let p = |x, y| Point { x, y };
    let mut street = house(None).at(p(1, 4));
    let start = street.elapsed_moves();
    for action in [Action::Step(Direction::East), Action::Open(Direction::East)] {
        assert_eq!(street.apply(action), Outcome::Blocked);
    }
    assert_eq!(street.elapsed_moves(), start);
    assert_eq!(terrain(&street, p(2, 4)), "t_door_locked");
    assert!(street.walking_route(p(4, 4)).is_none());
    assert_eq!(
        street.locked_door(p(2, 4)).unwrap().en,
        "The door is locked."
    );

    let mut inside = house(None).at(p(3, 4));
    assert!(inside.walking_route(p(1, 4)).is_some());
    assert_eq!(inside.apply(Action::Step(Direction::West)), Outcome::Opened);
    assert_eq!(terrain(&inside, p(2, 4)), "t_door_o");

    // Older rules open it from the street.
    let mut old = house(Some("0.209.0")).at(p(1, 4));
    assert!(old.walking_route(p(4, 4)).is_some());
    assert_eq!(old.apply(Action::Step(Direction::East)), Outcome::Opened);
    assert_eq!(old.locked_door(p(2, 4)), None);
}

/// A resident who follows the player into a house stays outside its locked
/// door. With the older rules they open it and come in.
#[test]
fn a_resident_stays_outside_a_latched_door() {
    static PEOPLE: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    let (catalog, _) = PEOPLE.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_maps(&root).unwrap()
    });
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".......",
                "..#####",
                "..Dfff#",
                "..#####",
                "......."],
        "fill_ter":"t_dirt",
        "terrain":{"#":"t_wall","f":"t_floor","D":"t_door_locked"}
    }))
    .unwrap();
    let inside = Point { x: 3, y: 2 };
    let fresh = || World::new(spec.build(catalog).unwrap(), inside).unwrap();
    for (release, stays) in [(None, true), (Some("0.209.0"), false)] {
        let mut w = fresh();
        let wave = release.map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap());
        w.enable_wave(wave).unwrap();
        w.enable_community(catalog.community_catalog().unwrap())
            .unwrap();
        let id = w.spawn_npc("guard", Point { x: 4, y: 2 }).unwrap();
        w.interact_npc(id, NpcAction::Follow).unwrap();
        // Put the follower out on the street through the save.
        let state = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
        assert_eq!(state.matches("\"x\":4,\"y\":2").count(), 1);
        let state = state.replace("\"x\":4,\"y\":2", "\"x\":1,\"y\":2");
        let mut w = fresh();
        w.enable_wave(wave).unwrap();
        w.enable_community(catalog.community_catalog().unwrap())
            .unwrap();
        w.restore_snapshot(&serde_json::from_str(&state).unwrap(), |_| Ok(fresh()))
            .unwrap();
        for _ in 0..10 {
            w.apply(Action::Wait);
        }
        let at = w.npc(id).unwrap().position;
        let door = &w.map().at(Point { x: 2, y: 2 }).unwrap().terrain.id;
        assert_eq!(at == Point { x: 1, y: 2 }, stays, "{release:?} {at:?}");
        assert_eq!(door == "t_door_locked", stays, "{release:?} {door}");
    }
}

/// A passable hatch can be opened from above. Check that opening it once
/// costs 100 moves, leaves the survivor in place and makes a retry free.
#[test]
fn open_a_hatch_underfoot_only_once() {
    let records = json!([
        {"type":"terrain", "id":"shut", "name":"hatch", "symbol":"+", "move_cost":2, "open":"open"},
        {"type":"terrain", "id":"open", "name":"open hatch", "symbol":".", "move_cost":2, "close":"shut"}
    ]);
    let catalog = Catalog::from_json(&records.to_string()).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...","...","..."], "fill_ter":"shut"
    }))
    .unwrap();
    let here = Point { x: 1, y: 1 };
    let mut world = World::new(spec.build(&catalog).unwrap(), here).unwrap();
    assert!(world.can_operate_door(here, true));
    assert_eq!(world.apply(Action::OpenHere), Outcome::Opened);
    assert_eq!(world.player(), here);
    assert_eq!(world.map().at(here).unwrap().terrain.id, "open");
    assert!(world.can_operate_door(here, false));
    assert_eq!(world.apply(Action::OpenHere), Outcome::Blocked);
    assert_eq!(world.elapsed_moves(), 100);
}

/// A window that is open cannot be closed from outside either.
#[test]
fn a_window_latches_from_inside_too() {
    let mut w = Yard::new("t_window_no_curtains").world();
    assert_eq!(w.apply(Action::Open(Direction::East)), Outcome::Blocked);
    assert_eq!(
        w.locked_door(AT).unwrap().en,
        "The window opens only from inside."
    );
    let mut open = Yard::new("t_window_no_curtains_open").world();
    assert_eq!(open.apply(Action::Close(Direction::East)), Outcome::Blocked);
    assert_eq!(terrain(&open, AT), "t_window_no_curtains_open");
}

/// Save in the middle of the jobs that can rest, reload and finish. The
/// result is the same as without the save.
#[test]
fn a_save_in_the_middle_of_a_job_changes_nothing() {
    let cases: [(Yard, &str, &str, u32); 3] = [
        (Yard::new("t_window_boarded"), "hammer", "pull_nails", 1000),
        (
            Yard::furniture("f_safe_l"),
            "stethoscope",
            "crack_safe",
            5000,
        ),
        (
            Yard::new("t_door_locked"),
            "crude_picklock",
            "pick_lock",
            5000,
        ),
    ];
    for (yard, tool, job, part) in cases {
        let mut whole = yard.world();
        give(&mut whole, tool);
        let mut split = whole.clone();
        run(&mut whole, job);
        assert_eq!(run_for(&mut split, job, part).end, WorkEnd::Spent);
        let mut loaded = yard.world();
        loaded
            .restore_snapshot(&split.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(saved(&loaded), saved(&split));
        assert_eq!(loaded.continue_work(LONG).unwrap().end, WorkEnd::Finished);
        assert_eq!(saved(&loaded), saved(&whole), "{job}");
    }
}

/// A damaged pick survives a save; impossible damage and impossible records
/// are refused.
#[test]
fn saved_picks_and_records_are_checked() {
    let yard = Yard::new("t_door_locked");
    let mut base = yard.world();
    give(&mut base, "hairpin_picklock");
    let (w, _) = seek(&base, "pick_lock", |w, _| damages(w) == [1]);
    let load = |yard: &Yard, state: &Value| {
        yard.world().restore_snapshot(
            &serde_json::from_value(state.clone()).unwrap(),
            |_| unreachable!(),
        )
    };
    let state = saved(&w);
    load(&yard, &state).unwrap();
    let text = serde_json::to_string(&state).unwrap();
    assert_eq!(text.matches("\"damage\":1").count(), 1);
    for (level, good) in [(4, true), (5, false)] {
        let changed = text.replace("\"damage\":1", &format!("\"damage\":{level}"));
        let changed: Value = serde_json::from_str(&changed).unwrap();
        assert_eq!(load(&yard, &changed).is_ok(), good, "{level}");
    }
    let mut resting = base.clone();
    run_for(&mut resting, "pick_lock", 5000);
    let text = serde_json::to_string(&saved(&resting)).unwrap();
    for (from, to) in [
        ("\"total\":29600", "\"total\":0"),
        ("\"total\":29600", "\"total\":60001"),
        ("\"total\":29600", "\"notes\":1,\"total\":29600"),
    ] {
        assert!(text.contains(from), "{text}");
        let changed = serde_json::from_str(&text.replace(from, to)).unwrap();
        assert!(load(&yard, &changed).is_err(), "{to}");
    }
}

/// BN writes the damage of a pick in thousandths, also negative ones. The
/// import keeps whole levels, drops reinforcement and refuses more than a
/// pick can have.
#[test]
fn an_imported_pick_keeps_its_damage() {
    let save = |damage: i32| {
        let mut save = json!({
            "turn":90062,"player":{"name":"CRT Import","abs_pos":[-300,60,0],"str_max":8,
            "dex_max":8,"int_max":8,"per_max":8,"base_age":25,"profession":"graffiti_crew",
            "scenario":"evacuee","thirst":30,"fatigue":90,"stamina":7654,
            "stored_calories":17500,"skills":{},
            "inv":[{"typeid":"hairpin_picklock","damaged":damage}]}
        });
        for part in BodyPart::MAIN {
            save["player"]["body"][part.id()] = json!({"hp_cur":84,"hp_max":84});
        }
        BnSave::parse(&format!("# version 30\n{save}"), data())
    };
    for (damage, level) in [(1000, 1), (2400, 2), (4000, 4), (-1000, 0)] {
        let save = save(damage).unwrap();
        let mut w = Yard::new("t_dirt").map(HOME);
        w.set_manual_pickup(true);
        w.import_bn_save(&save).unwrap();
        assert_eq!(damages(&w), [level], "{damage}");
        assert_eq!(
            save.warnings().iter().any(|w| w.contains("reinforcement")),
            damage < 0
        );
    }
    assert!(save(4001).is_err());
}

/// The rules hash of a saved settlement on a door, with and without a lock
/// result in the data.
fn door_rules(release: &str, lock: bool) -> Value {
    let mut door = json!({"type":"terrain","id":"t_door_locked","copy-from":"t_floor",
        "move_cost":0});
    if lock {
        door["lockpick_result"] = json!("t_floor");
    }
    let records = json!([
        {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,
         "flags":"TRANSPARENT"},
        door
    ]);
    let catalog = Catalog::from_json(&records.to_string()).unwrap();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows":[".T."],"fill_ter":"t_floor","terrain":{"T":"t_door_locked"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(&catalog).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.enable_wave(Wave::of_release(release).unwrap_or(Wave::CURRENT))
        .unwrap();
    w.set_survivor(Survivor::new(&catalog)).unwrap();
    w.enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    saved(&w)["settlement"]["rules"].clone()
}

/// An earlier campaign has none of the jobs, opens a locked door from the
/// street and does not record the new rules.
#[test]
fn an_earlier_campaign_does_not_change() {
    let old = Yard {
        release: Some("0.209.0"),
        ..Yard::new("t_door_locked")
    };
    let mut w = old.world();
    give(&mut w, "halligan");
    give(&mut w, "picklocks");
    assert!(w
        .work_offers(Worker::Survivor, &Target::Square(AT))
        .is_empty());
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Opened);
    assert_eq!(terrain(&w, AT), "t_door_o");
    // Its save does not depend on the lock data, a new one does.
    let old = door_rules("0.209.0", false);
    assert!(old.is_u64());
    assert_eq!(old, door_rules("0.209.0", true));
    assert_ne!(door_rules("new", false), door_rules("new", true));
}

/// The house windows copy `t_window` and write only the items of its `bash`
/// block. BN keeps the other fields, so the survivor outside, who cannot open
/// the latch, breaks the glass. Each window is struck until it gives way. With
/// the older rules they cannot be broken, as before.
#[test]
fn a_latched_house_window_can_be_smashed_from_outside() {
    for id in [
        "t_window_domestic",
        "t_curtains",
        "t_window_no_curtains",
        "t_window_domestic_taped",
    ] {
        let mut w = Yard::new(id).world();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Blocked);
        assert!((0..100).any(|_| w.bash_at(AT).unwrap()), "{id}");
        assert_eq!(terrain(&w, AT), "t_window_frame", "{id}");

        let old = Yard {
            release: Some("0.209.0"),
            ..Yard::new(id)
        };
        assert!(old.world().bash_at(AT).is_err(), "{id}");
    }
}
