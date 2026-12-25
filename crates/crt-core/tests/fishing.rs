//! BN's fishing rod and fish trap: the grade of a water, five hours with a rod,
//! a trap that catches after three hours and the bodies of what was caught.

use crt_core::{
    character::CharacterProfile,
    work::{Answer, Offer, Order, Pace, Target, WorkEnd, Worker},
    Action, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn p(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A lake of `wide` by `high` squares of deep water, with a bank of dirt on its
/// west side where the survivor stands.
fn lake(wide: usize, high: usize) -> Vec<String> {
    (0..high.max(3))
        .map(|y| {
            let water = if y < high { wide } else { 0 };
            format!(".{}{}", "~".repeat(water), ".".repeat(wide - water))
        })
        .collect()
}

/// Water all around one square of dirt in the middle: a water of grade 5.
fn sea() -> Vec<String> {
    let mut rows = vec!["~".repeat(120); 120];
    rows[60].replace_range(60..61, ".");
    rows
}

struct Setup<'a> {
    rows: &'a [String],
    at: Point,
    survival: u8,
    rules: Wave,
    /// Ids of the carried things.
    items: &'a [&'a str],
}

impl Default for Setup<'_> {
    fn default() -> Self {
        Self {
            rows: &[],
            at: p(0, 0),
            survival: 0,
            rules: Wave::CURRENT,
            items: &[],
        }
    }
}

impl Setup<'_> {
    fn build(&self) -> World<'static> {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows":self.rows,"fill_ter":"t_dirt","terrain":{"~":"t_water_dp"}
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), self.at).unwrap();
        let mut profile = CharacterProfile::valley(Survivor::new(data), 0);
        profile.skills.insert("survival".into(), self.survival);
        world.set_survivor(profile.survivor(data)).unwrap();
        world.enable_wave(self.rules).unwrap();
        world.enable_training(&profile).unwrap();
        world.enable_lifecycle(11).unwrap();
        world.enable_corpse_decay().unwrap();
        world.enable_death_effects().unwrap();
        world.enable_death_spawns().unwrap();
        world.enable_death_blasts().unwrap();
        for id in self.items {
            let kind = data.item_kind(id).unwrap();
            world.give_starting_item(kind).unwrap();
        }
        world
    }
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

/// Save, load into a fresh start of the same game and compare.
fn reload(w: &World<'_>, setup: &Setup<'_>) -> World<'static> {
    let mut next = setup.build();
    let text = save(w).to_string();
    next.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(save(&next), save(w));
    next
}

fn refused(state: Value, setup: &Setup<'_>) -> bool {
    let mut next = setup.build();
    let before = save(&next);
    let loaded = serde_json::from_value(state)
        .map_err(anyhow::Error::from)
        .and_then(|state| next.restore_snapshot(&state, |_| unreachable!()));
    assert_eq!(save(&next), before);
    loaded.is_err()
}

fn offers(w: &World<'_>, job: &str, at: Point) -> Vec<Offer> {
    let mut offers = w.work_offers(Worker::Survivor, &Target::Square(at));
    offers.retain(|offer| offer.job.id == job);
    offers
}

/// Every line of `job` around the survivor.
fn around(w: &World<'_>, job: &str) -> Vec<Offer> {
    let mut offers = w.nearby_offers();
    offers.retain(|offer| offer.job.id == job);
    offers
}

fn order(w: &World<'_>, job: &str, at: Point) -> Order {
    offers(w, job, at)[0].order.clone()
}

fn set_trap(w: &mut World<'_>, at: Point, bait: u64) -> u64 {
    let order = Order {
        answer: Answer::Amount(bait),
        ..order(w, "set_fish_trap", at)
    };
    let trap = order.tool.unwrap();
    let report = w.start_work("set_fish_trap", order, 100_000).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    trap
}

/// Carry `packs` of 20 loose bait, picked up from a square in reach.
fn take_bait(w: &mut World<'_>, from: Point, packs: u32) {
    for _ in 0..packs {
        take_pack(w, from);
    }
}

fn take_pack(w: &mut World<'_>, from: Point) {
    w.place_item_by_id(from, "fish_bait", 1).unwrap();
    let kind = data().item_kind("fish_bait").unwrap();
    let id = w
        .instances()
        .find(|item| item.kind == kind && item.position == Some(from))
        .unwrap()
        .id;
    w.apply(Action::Pickup(id));
    assert_eq!(w.instance(id).unwrap().position, None);
}

fn bait_carried(w: &World<'_>) -> u32 {
    let kind = data().item_kind("fish_bait").unwrap();
    w.instances()
        .filter(|item| item.kind == kind && item.position.is_none())
        .map(|item| u32::from(w.pack_charges(item.id).unwrap()))
        .sum()
}

fn bodies(w: &World<'_>) -> Vec<(String, Point, u64)> {
    w.corpses()
        .map(|body| (body.monster.clone(), body.position, body.died_at))
        .collect()
}

fn survival_experience(w: &World<'_>) -> Value {
    serde_json::to_value(w.training().unwrap()).unwrap()
}

/// Why: acceptance line 1. A water of 100 squares has grade 1 and a smaller one
/// cannot be fished. How: the lines and the refusal at both sizes, and a water
/// on three sides of the survivor, which gives one line for the first square
/// in BN's order.
#[test]
fn a_water_needs_a_hundred_squares() {
    let rows = lake(10, 10);
    let setup = Setup {
        rows: &rows,
        items: &["fishing_rod_basic"],
        ..Setup::default()
    };
    let w = setup.build();
    let offer = &around(&w, "fish")[..];
    assert_eq!(offer.len(), 1);
    assert_eq!(offer[0].order.target, Target::Square(p(1, 0)));
    let plan = offer[0].plan.clone().unwrap();
    assert_eq!(plan.moves, 1_800_000);
    assert_eq!(
        plan.note.unwrap().en,
        "You doubt you will catch too much here, but surely there's some."
    );

    let mut rows = lake(10, 10);
    rows[9].replace_range(10..11, ".");
    let setup = Setup {
        rows: &rows,
        ..setup
    };
    let mut w = setup.build();
    let offer = around(&w, "fish");
    assert_eq!(offer.len(), 1);
    let reason = offer[0].plan.clone().unwrap_err();
    assert_eq!(
        reason.en,
        "You doubt you will catch anything here, best look elsewhere."
    );
    let before = save(&w);
    assert!(w
        .start_work("fish", offer[0].order.clone(), 100_000)
        .is_err());
    assert_eq!(save(&w), before);

    let rows: Vec<String> = ["~~~~~~~~~~~~", "~.~~~~~~~~~~", "~~~~~~~~~~~~"]
        .iter()
        .cycle()
        .take(10)
        .map(|row| row.to_string())
        .collect();
    let setup = Setup {
        rows: &rows,
        at: p(1, 1),
        items: &["fishing_rod_basic"],
        ..Setup::default()
    };
    let w = setup.build();
    let offer = around(&w, "fish");
    assert_eq!(offer.len(), 1);
    assert_eq!(offer[0].order.target, Target::Square(p(0, 0)));
}

/// Why: acceptance line 2. Five hours of fishing end the same however the time
/// is cut, with a save and a load in between. How: one long command, and many
/// commands of odd sizes with a reload after each, then the whole saves.
#[test]
fn five_hours_of_fishing_do_not_depend_on_the_commands() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 10,
        items: &["fishing_rod_professional"],
        ..Setup::default()
    };
    let mut whole = setup.build();
    let start = order(&whole, "fish", p(59, 59));
    let report = whole.start_work("fish", start.clone(), u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(report.said[0].en, "You finish fishing.");
    let caught = bodies(&whole);
    assert!(!caught.is_empty(), "this seed catches");
    for (fish, at, _) in &caught {
        assert!(data().monster_definition(fish).is_some());
        assert_eq!(*at, p(60, 60), "a fish is landed where the angler stands");
    }
    assert!(report.said[1].en.starts_with("You caught: "));
    assert_ne!(
        survival_experience(&whole),
        survival_experience(&setup.build())
    );

    let mut parts = setup.build();
    let mut report = parts.start_work("fish", start, 1).unwrap();
    let budgets = [99, 101, 359_799].into_iter().chain([250_000; 40]);
    for budget in budgets {
        if report.end == WorkEnd::Finished {
            break;
        }
        assert_eq!(report.end, WorkEnd::Spent);
        parts = reload(&parts, &setup);
        report = parts.continue_work(budget).unwrap();
    }
    assert_eq!(report.end, WorkEnd::Finished);
    assert_eq!(save(&parts), save(&whole));
}

/// Why: acceptance line 2, BN's `suspendable: false`: a disturbed angler starts
/// again, and the fish that were caught stay. How: pause after a catch, do
/// something else, and look at the job, the bodies and the new time.
#[test]
fn a_disturbed_angler_starts_over() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 10,
        items: &["fishing_rod_professional"],
        ..Setup::default()
    };
    let mut w = setup.build();
    let start = order(&w, "fish", p(59, 59));
    w.start_work("fish", start.clone(), u32::MAX).unwrap();
    let caught = bodies(&w);
    let mut w = setup.build();
    w.start_work("fish", start.clone(), 1_700_000).unwrap();
    let so_far = bodies(&w);
    assert!(
        !so_far.is_empty(),
        "this seed catches before the disturbance"
    );
    assert!(caught.starts_with(&so_far));
    w.advance_time(100).unwrap();
    assert!(w.current_work().is_none());
    assert_eq!(bodies(&w), so_far);
    let report = w.start_work("fish", start, 100).unwrap();
    assert_eq!(report.end, WorkEnd::Spent);
    assert_eq!(w.current_work().unwrap().total, 1_800_000);
    assert!(w.current_work().unwrap().worked <= 200);
}

/// Why: BN calls `fish_do_turn` once a second and a faster angler does more
/// work in it, so it casts once a second and not once for 100 moves, and
/// practises when an hour of the clock is over. How: a survivor who fishes
/// faster than 100, the casts after some minutes against the seconds of the
/// world, and the practice before and after the first full hour.
#[test]
fn a_rod_is_cast_once_a_second_at_any_pace() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 10,
        items: &["fishing_rod_professional"],
        ..Setup::default()
    };
    let mut w = setup.build();
    let pace = match w.activity_pace("ACT_FISH", Worker::Survivor) {
        Pace::Worker(rate) | Pace::Fixed(rate) => rate,
    };
    assert!(pace > 120, "{pace}");
    let start = order(&w, "fish", p(59, 59));
    w.start_work("fish", start, 300_000).unwrap();
    let casts = |w: &World<'_>| w.current_work().unwrap().notes["casts"].as_u64().unwrap();
    assert!((2_998..=3_000).contains(&casts(&w)), "{}", casts(&w));
    // 3000 seconds at this pace are more than 3600 casts of 100 moves.
    assert_eq!(survival_experience(&w), survival_experience(&setup.build()));
    w.continue_work(70_000).unwrap();
    assert!((3_698..=3_700).contains(&casts(&w)), "{}", casts(&w));
    assert_ne!(survival_experience(&w), survival_experience(&setup.build()));
}

/// Why: acceptance line 3. A trap catches strictly after three hours, by BN's
/// score: 205 at grade 5 with survival 9 and 20 bait gives 2 to 4 fish. How:
/// 105 moves to load 20 bait, then the state one second before and at the time,
/// with a reload while it waits.
#[test]
fn a_trap_catches_after_three_hours() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 9,
        items: &["fish_trap"],
        ..Setup::default()
    };
    let mut w = setup.build();
    let water = p(61, 60);
    assert!(offers(&w, "set_fish_trap", water)[0].plan.is_err());
    let before = save(&w);
    let empty = order(&w, "set_fish_trap", water);
    assert!(w.start_work("set_fish_trap", empty, 100_000).is_err());
    assert_eq!(save(&w), before);

    take_bait(&mut w, p(59, 60), 1);
    let plan = offers(&w, "set_fish_trap", water)[0].plan.clone().unwrap();
    assert_eq!(plan.moves, 105);
    assert_eq!(plan.note.unwrap().en, "bait 20/20, about 3 hours");
    let trap = set_trap(&mut w, water, 20);
    let set_at = w.elapsed_moves();
    assert_eq!(bait_carried(&w), 0);
    assert_eq!(w.instance(trap).unwrap().position, Some(water));
    assert_eq!(w.tool_charges(trap), Some(20));
    assert_eq!(w.fish_trap_left(trap), Some(1_080_100));
    w.advance_time(1_080_000).unwrap();
    assert_eq!(w.tool_charges(trap), Some(20));
    assert!(bodies(&w).is_empty());
    let mut loaded = reload(&w, &save_setup(&setup, &w));
    w.advance_time(100).unwrap();
    loaded.advance_time(100).unwrap();
    assert_eq!(save(&w), save(&loaded));
    assert_eq!(w.tool_charges(trap), Some(0));
    assert_eq!(w.fish_trap_left(trap), None);
    assert!(save(&w)["features"].get("fish_traps").is_none());
    let caught = bodies(&w);
    assert!((2..=4).contains(&caught.len()), "{caught:?}");
    assert!(caught.iter().all(|(_, at, _)| *at == water));
    assert_eq!(w.kills(), 0);
    // BN's birthday of each fish: at some second of the three hours after the
    // trap was set, so it has rotted since then, and only once.
    let ages = |w: &World<'_>| {
        for body in w.corpses() {
            assert!((set_at..=set_at + 1_080_000).contains(&body.died_at));
            assert_eq!(
                body.age_seconds,
                Some((w.elapsed_moves() - body.died_at) / 100)
            );
        }
    };
    ages(&w);
    let haul = w.elapsed_moves();
    assert!(caught.iter().any(|(_, _, died_at)| *died_at + 100 < haul));
    w.advance_time(360_000).unwrap();
    ages(&w);
    reload(&w, &setup);
}

/// A game starts with its items, so the same start loads any later save.
fn save_setup<'a>(setup: &Setup<'a>, _: &World<'_>) -> Setup<'a> {
    Setup {
        rows: setup.rows,
        at: setup.at,
        survival: setup.survival,
        rules: setup.rules,
        items: setup.items,
    }
}

/// Why: acceptance line 3, the score also below zero: a small water with the
/// best survival catches nothing and the bait is gone, with 10 to 25 points of
/// practice. How: a trap at grade 1 with survival 9, score -15.
#[test]
fn a_hopeless_trap_only_eats_the_bait() {
    let rows = lake(12, 12);
    let setup = Setup {
        rows: &rows,
        survival: 9,
        items: &["fish_trap"],
        ..Setup::default()
    };
    let mut w = setup.build();
    take_bait(&mut w, p(0, 1), 1);
    let water = p(1, 0);
    let note = offers(&w, "set_fish_trap", water)[0]
        .plan
        .clone()
        .unwrap()
        .note;
    assert_eq!(
        note.unwrap().en,
        "With your survival skill and this much bait, you will never catch a fish here."
    );
    let trap = set_trap(&mut w, water, 20);
    let before = survival_experience(&w);
    w.advance_time(1_080_100).unwrap();
    assert_eq!(w.tool_charges(trap), Some(0));
    assert!(bodies(&w).is_empty());
    assert_ne!(survival_experience(&w), before);
}

/// Why: bait goes into the trap by the answer, and a trap keeps it when it is
/// picked up, which ends the wait. How: 5 of 20 bait, an hour, pick up, then an
/// answer of 12 adds 7, and the same content takes no time.
#[test]
fn a_trap_that_is_picked_up_keeps_its_bait() {
    let rows = lake(12, 12);
    let setup = Setup {
        rows: &rows,
        items: &["fish_trap"],
        ..Setup::default()
    };
    let mut w = setup.build();
    take_bait(&mut w, p(0, 1), 1);
    let water = p(1, 0);
    let trap = set_trap(&mut w, water, 5);
    assert_eq!(bait_carried(&w), 15);
    w.advance_time(360_000).unwrap();
    w.apply(Action::Pickup(trap));
    assert_eq!(w.instance(trap).unwrap().position, None);
    assert_eq!(w.fish_trap_left(trap), None);
    w.advance_time(1_080_100).unwrap();
    assert_eq!(w.tool_charges(trap), Some(5));
    assert!(bodies(&w).is_empty());
    assert!(save(&w)["features"].get("fish_traps").is_none());

    set_trap(&mut w, water, 12);
    assert_eq!(w.tool_charges(trap), Some(12));
    assert_eq!(bait_carried(&w), 8);
    w.apply(Action::Pickup(trap));
    let plan = offers(&w, "set_fish_trap", water)[0].plan.clone().unwrap();
    assert!(plan.moves > 0, "the menu offers all the bait");
    let order = Order {
        answer: Answer::Amount(12),
        ..order(&w, "set_fish_trap", water)
    };
    let at = w.elapsed_moves();
    w.start_work("set_fish_trap", order, 100_000).unwrap();
    assert_eq!(w.elapsed_moves(), at);
    assert_eq!(bait_carried(&w), 8);
}

/// Why: acceptance line 4, BN has no stock of fish, so a place is never fished
/// out. How: thirty traps in turn on the same square, each with at least two
/// fish, and a last save and load with all their bodies.
#[test]
fn the_same_water_gives_fish_again_and_again() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 9,
        items: &["fish_trap"; 30],
        ..Setup::default()
    };
    let mut w = setup.build();
    let water = p(61, 60);
    let mut all = 0;
    for _ in 0..30 {
        take_bait(&mut w, p(59, 60), 1);
        set_trap(&mut w, water, 20);
        w.advance_time(1_080_100).unwrap();
        let now = bodies(&w).len();
        assert!(now >= all + 2, "{now} after {all}");
        all = now;
    }
    reload(&w, &setup);
}

/// Why: two equal traps lie in one stack, and each keeps its own bait and time.
/// How: set them ten seconds apart and watch each work at its own time.
#[test]
fn two_traps_on_one_square_work_each_on_its_own() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 9,
        items: &["fish_trap", "fish_trap"],
        ..Setup::default()
    };
    let mut w = setup.build();
    take_bait(&mut w, p(59, 60), 2);
    let water = p(61, 60);
    let first = set_trap(&mut w, water, 20);
    w.advance_time(1_000).unwrap();
    let second = set_trap(&mut w, water, 20);
    assert_ne!(first, second);
    let left = w.fish_trap_left(first).unwrap();
    let w2 = reload(&w, &setup);
    assert_eq!(w2.fish_trap_left(second), Some(1_080_100));
    w.advance_time(left as u32).unwrap();
    assert_eq!(w.tool_charges(first), Some(0));
    assert_eq!(w.tool_charges(second), Some(20));
    w.advance_time(w.fish_trap_left(second).unwrap() as u32)
        .unwrap();
    assert_eq!(w.tool_charges(second), Some(0));
    assert!(bodies(&w).len() >= 4);
}

/// Why: a wait ends the same in one command and in many parts, so a trap does
/// not depend on where the time is cut. How: ten hours both ways.
#[test]
fn a_long_wait_and_many_short_ones_catch_the_same() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 9,
        items: &["fish_trap"],
        ..Setup::default()
    };
    let mut start = setup.build();
    take_bait(&mut start, p(59, 60), 1);
    set_trap(&mut start, p(61, 60), 20);
    let mut long = start.clone();
    long.advance_time(3_600_000).unwrap();
    for _ in 0..600 {
        start.advance_time(6_000).unwrap();
    }
    assert!(!bodies(&long).is_empty());
    assert_eq!(bodies(&long), bodies(&start));
    assert_eq!(survival_experience(&long), survival_experience(&start));
}

/// Why: a save must not carry what play cannot reach. How: change the time, the
/// place, the item and the notes of real saves, and a catch into another
/// species, and load each into a fresh start.
#[test]
fn a_changed_save_of_fishing_is_refused() {
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 10,
        items: &["fish_trap", "fishing_rod_professional"],
        ..Setup::default()
    };
    let mut w = setup.build();
    take_bait(&mut w, p(59, 60), 1);
    set_trap(&mut w, p(61, 60), 20);
    let state = save(&w);
    let traps = &state["features"]["fish_traps"]["set"];
    let id = traps.as_object().unwrap().keys().next().unwrap().clone();
    let now = w.elapsed_moves();
    for (key, value) in [
        ("due", json!(now)),
        ("due", json!(now + 1_080_101)),
        ("position", json!({"x":200,"y":0})),
        ("zone", json!("nowhere")),
    ] {
        let mut broken = state.clone();
        broken["features"]["fish_traps"]["set"][&id][key] = value;
        assert!(refused(broken, &setup), "{key}");
    }
    let mut broken = state.clone();
    broken["features"]["fish_traps"]["set"] = json!({});
    assert!(refused(broken, &setup));
    let mut broken = state.clone();
    broken["features"]["fish_traps"]["set"] = json!({ "999999": traps[&id].clone() });
    assert!(refused(broken, &setup));

    let mut w = setup.build();
    let start = order(&w, "fish", p(59, 59));
    w.start_work("fish", start, 1_790_000).unwrap();
    assert!(!bodies(&w).is_empty());
    let state = save(&w);
    for notes in [
        json!({"grade":0}),
        json!({"grade":6}),
        json!({"grade":1,"fish":["mon_zombie"]}),
        json!("five"),
    ] {
        let mut broken = state.clone();
        broken["features"]["work"]["work"]["notes"] = notes;
        assert!(refused(broken, &setup));
    }
    let births = &state["lifecycle"]["zones"]["valley"]["births"];
    for (key, value) in [
        ("kind", json!("mon_zombie")),
        ("side", json!("Friendly")),
        ("cause", json!("fungicide")),
    ] {
        let mut broken = state.clone();
        let birth = &mut broken["lifecycle"]["zones"]["valley"]["births"][0];
        assert_eq!(*birth, births[0]);
        birth[key] = value;
        assert!(refused(broken, &setup), "{key}");
    }
    // A caught fish that a save brings back to life.
    let mut broken = state.clone();
    let changed = broken["lifecycle"]["zones"]["valley"]["changed"]
        .as_object_mut()
        .unwrap();
    changed.clear();
    assert!(refused(broken, &setup));
}

/// Why: a campaign of an earlier release plays as before. How: with the rules
/// of 0.209.0 the same start offers no job, refuses the order and saves nothing
/// of fishing, and a save that has a trap is refused.
#[test]
fn an_earlier_campaign_cannot_fish() {
    let rows = lake(12, 12);
    let setup = Setup {
        rows: &rows,
        items: &["fish_trap", "fishing_rod_basic"],
        ..Setup::default()
    };
    let new = setup.build();
    let start = order(&new, "fish", p(1, 0));
    let old_setup = Setup {
        rules: Wave::of_release("0.209.0").unwrap(),
        ..setup
    };
    let mut old = old_setup.build();
    take_bait(&mut old, p(0, 1), 1);
    assert!(around(&old, "fish").is_empty());
    assert!(around(&old, "set_fish_trap").is_empty());
    let before = save(&old);
    assert!(old.start_work("fish", start, 100).is_err());
    assert_eq!(save(&old), before);
    assert!(before["features"].get("fish_traps").is_none());
    let mut broken = before.clone();
    broken["features"] = json!({"fish_traps":{"set":{"1":
        {"zone":"valley","position":{"x":1,"y":0},"due":old.elapsed_moves() + 100}}}});
    assert!(refused(broken, &old_setup));
}

/// Why: a trap works on every visited map at its time. How: leave the map with
/// a set trap, save and load while away, wait past the time and come back: the
/// fish are those of a survivor who stayed, and the save still loads.
#[test]
fn a_trap_catches_while_the_survivor_is_away() {
    fn next_map() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...","..."],"fill_ter":"t_dirt"})).unwrap();
        World::new(spec.build(data()).unwrap(), p(0, 0)).unwrap()
    }
    let rows = sea();
    let setup = Setup {
        rows: &rows,
        at: p(60, 60),
        survival: 9,
        items: &["fish_trap"],
        ..Setup::default()
    };
    let mut stayed = setup.build();
    take_bait(&mut stayed, p(59, 60), 1);
    let trap = set_trap(&mut stayed, p(61, 60), 20);
    let mut away = stayed.clone();
    away.enter_zone_at("next", Some(next_map()), p(1, 0))
        .unwrap();
    assert!(away.fish_trap_left(trap).is_some());
    let back = |w: &World<'_>| {
        let mut next = setup.build();
        next.restore_snapshot(&w.snapshot().unwrap(), |_| Ok(next_map()))
            .unwrap();
        assert_eq!(save(&next), save(w));
        next
    };
    let mut away = back(&away);
    stayed.advance_time(1_080_100).unwrap();
    away.advance_time(1_080_100).unwrap();
    assert!(away.corpses().next().is_none(), "the fish are not here");
    let mut away = back(&away);
    away.enter_zone_at("valley", None, p(60, 60)).unwrap();
    assert!(!bodies(&away).is_empty());
    assert_eq!(bodies(&away), bodies(&stayed));
    assert_eq!(survival_experience(&away), survival_experience(&stayed));
    assert_eq!(away.tool_charges(trap), Some(0));
    back(&away);
}

/// What: `fishing_rod_basic` is exposed in `item_uses()` (gated on
/// `ANIMAL_FISHING`), denies casting away from water or on small ponds,
/// reports `grade_words` via `WorldNews::FishingGrade` on cast start, and
/// emits catch or explicit miss feedback + `grade_words` on finish.
/// Why: P1-8 survival UX requires fishing rod use-item exposure and clear
/// water-grade and catch/miss feedback.
/// How: check `item_uses()` on dry land, 99-tile pond, 100-tile lake, and
/// 0.209.0 wave, then run a grade-1 basic-rod session and verify news + `said`.
#[test]
fn fishing_rod_use_item_reports_grade_and_miss_or_catch() {
    use crt_core::{FishingDenial, UseDenial, WorldNews};

    // Dry land: offered with FishingDenial::NoWater.
    let dry_rows = vec!["...".to_owned(); 3];
    let dry = Setup {
        rows: &dry_rows,
        items: &["fishing_rod_basic"],
        ..Setup::default()
    }
    .build();
    let rod_use = dry
        .item_uses()
        .into_iter()
        .find(|u| u.action.action == "FISH_ROD")
        .expect("fishing_rod_basic must appear in item_uses()");
    assert_eq!(
        rod_use.denial,
        Some(UseDenial::Fishing(FishingDenial::NoWater))
    );

    // 99-tile pond: denied with FishingDenial::TooSmall.
    let mut small_rows = lake(10, 10);
    small_rows[9].replace_range(10..11, ".");
    let small = Setup {
        rows: &small_rows,
        items: &["fishing_rod_basic"],
        ..Setup::default()
    }
    .build();
    let small_use = small
        .item_uses()
        .into_iter()
        .find(|u| u.action.action == "FISH_ROD")
        .unwrap();
    assert_eq!(
        small_use.denial,
        Some(UseDenial::Fishing(FishingDenial::TooSmall))
    );

    // Earlier release wave (0.209.0): hidden from item_uses().
    let old_rows = lake(10, 10);
    let old = Setup {
        rows: &old_rows,
        rules: Wave::of_release("0.209.0").unwrap(),
        items: &["fishing_rod_basic"],
        ..Setup::default()
    }
    .build();
    assert!(old
        .item_uses()
        .into_iter()
        .all(|u| u.action.action != "FISH_ROD"));

    // 100-tile lake (grade 1): allowed, emits FishingGrade(1) + finish catch/miss + grade words.
    let lake_rows = lake(10, 10);
    let mut w = Setup {
        rows: &lake_rows,
        survival: 0,
        items: &["fishing_rod_basic"],
        ..Setup::default()
    }
    .build();
    let use_row = w
        .item_uses()
        .into_iter()
        .find(|u| u.action.action == "FISH_ROD")
        .unwrap();
    assert_eq!(use_row.denial, None);
    let (spot, grade, words) = w.fishing_rod_spot().unwrap();
    assert_eq!(grade, 1);
    assert_eq!(words, crt_core::fishing_grade_words(1));
    let report = w
        .start_work("fish", order(&w, "fish", spot), u32::MAX)
        .unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(
        w.take_news()
            .into_iter()
            .any(|n| n == WorldNews::FishingGrade(1)),
        "cast start must emit FishingGrade(1)"
    );
    assert_eq!(report.said[0].en, "You finish fishing.");
    if bodies(&w).is_empty() {
        assert_eq!(report.said[1].en, "You didn't catch anything.");
        assert_eq!(report.said[1].ko, "아무것도 낚지 못했습니다.");
    } else {
        assert!(report.said[1].en.starts_with("You caught: "));
    }
    assert_eq!(report.said[2], words);
}
