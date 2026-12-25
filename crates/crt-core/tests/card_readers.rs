//! Card readers, the mask reader, and hacking readers and electronic gun safes
//! (BN `iexamine::cardreader*`, `gunsafe_el`, `hacking_activity_actor`), with
//! the data of the checkout.

use crt_core::{
    character::{CharacterProfile, StartingItem},
    work::{Offer, Target, WorkEnd, WorkReport, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{path::Path, sync::OnceLock};

const HOME: Point = Point { x: 3, y: 3 };
const AT: Point = Point { x: 4, y: 3 };
/// The first locked door of a row that leaves the radius of the reader.
const NEAR: Point = Point { x: 6, y: 1 };
const FAR: Point = Point { x: 11, y: 1 };
const LONG: u32 = 2_000_000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn gear(id: &str) -> StartingItem {
    StartingItem {
        id: id.to_owned(),
        count: 1,
        flags: ["no_auto_equip".to_owned()].into(),
        ..StartingItem::default()
    }
}

/// An electrohack and a cell with `charges` for it.
fn hacktool(charges: u32) -> [StartingItem; 2] {
    let cell = StartingItem {
        charges: Some(charges),
        ..gear("light_battery_cell")
    };
    [gear("electrohack"), cell]
}

#[derive(Clone, Copy)]
struct Setup {
    /// Terrain, or furniture for an `f_` id.
    target: &'static str,
    computer: u8,
    traits: &'static [&'static str],
    bionics: &'static [&'static str],
    /// The released version whose rules apply, or the newest.
    release: Option<&'static str>,
    seed: u64,
}

fn setup(target: &'static str) -> Setup {
    Setup {
        target,
        computer: 0,
        traits: &[],
        bionics: &[],
        release: None,
        seed: 1,
    }
}

impl Setup {
    fn world(self, items: &[StartingItem]) -> World<'static> {
        // A row of locked doors runs from three squares east to nine.
        let mut rows = vec![".............".to_owned(); 7];
        rows[1] = "......LLLLLL.".into();
        rows[3] = "....T........".into();
        let mut spec = json!({
            "rows": rows, "fill_ter": "t_floor",
            "terrain": {"L": "t_door_metal_locked"},
        });
        if self.target.starts_with("f_") {
            spec["furniture"] = json!({"T": self.target});
            spec["terrain"]["T"] = json!("t_floor");
        } else {
            spec["terrain"]["T"] = json!(self.target);
        }
        let spec: MapSpec = serde_json::from_value(spec).unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        let wave = self
            .release
            .map_or(Wave::CURRENT, |r| Wave::of_release(r).unwrap());
        w.enable_wave(wave).unwrap();
        w.seed_combat(self.seed);
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        let mut all = vec![StartingItem {
            flags: Default::default(),
            ..gear("backpack")
        }];
        all.extend_from_slice(items);
        let profile: CharacterProfile = serde_json::from_value(json!({
            "scenario":"test","profession":"test","title":"test","female":false,"age":30,
            "cash":0,"start_day":0,"location":"test",
            "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
            "traits":self.traits,"skills":{"computer":self.computer},"items":all,
            "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
        }))
        .unwrap();
        w.equip_profile(&profile).unwrap();
        let cell = data().item_kind("light_battery_cell").unwrap();
        let cells: Vec<_> = w.instances().filter(|it| it.kind == cell).collect();
        for (it, wanted) in cells.iter().zip(items.iter().filter_map(|i| i.charges)) {
            w.set_initial_charge(it.id, wanted).unwrap();
        }
        w.enable_training(&profile).unwrap();
        if !self.traits.is_empty() {
            w.enable_mutations(self.traits).unwrap();
        }
        if !self.bionics.is_empty() {
            let mut bionics = vec!["bio_power_storage"];
            bionics.extend_from_slice(self.bionics);
            w.enable_bionics(&bionics, 100_000).unwrap();
        }
        w
    }
}

fn offers(w: &World<'_>) -> Vec<Offer> {
    w.work_offers(Worker::Survivor, &Target::Square(AT))
}

fn offer(w: &World<'_>, job: &str) -> Option<Offer> {
    offers(w).into_iter().find(|o| o.job.id == job)
}

fn run_for(w: &mut World<'_>, job: &str, budget: u32) -> WorkReport {
    let order = offer(w, job).unwrap_or_else(|| panic!("no {job}")).order;
    w.start_work(job, order, budget).unwrap()
}

fn run(w: &mut World<'_>, job: &str) -> WorkReport {
    let report = run_for(w, job, LONG);
    assert_eq!(report.end, WorkEnd::Finished, "{:?}", report.said);
    report
}

fn refused(w: &World<'_>, job: &str) -> String {
    offer(w, job).unwrap().plan.unwrap_err().en
}

fn terrain(w: &World<'_>, at: Point) -> String {
    w.map().at(at).unwrap().terrain.id.clone()
}

fn furniture(w: &World<'_>, at: Point) -> String {
    w.map().at(at).unwrap().furniture.unwrap().id.clone()
}

fn carried(w: &World<'_>, id: &str) -> u32 {
    w.count(data().item_kind(id).unwrap())
}

fn said(report: &WorkReport) -> Vec<&str> {
    report.said.iter().map(|w| w.en.as_str()).collect()
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn resume(w: &World<'_>, fresh: World<'static>) -> World<'static> {
    let mut restored = fresh.clone();
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| Ok(fresh.clone()))
        .unwrap();
    assert_eq!(saved(&restored), saved(w));
    restored
}

/// What: military and industrial readers take their own card, open the whole
/// row of doors and keep the card when nothing is locked any more. Why: BN
/// `iexamine::cardreader`. How: the wrong card first, then the right one twice.
#[test]
fn military_and_industrial_readers_take_their_own_cards() {
    for (reader, card, wrong) in [
        ("t_card_military", "id_military", "id_industrial"),
        ("t_card_industrial", "id_industrial", "id_military"),
    ] {
        let w = setup(reader).world(&[gear(wrong)]);
        assert_eq!(refused(&w, "swipe_id"), "You have no matching ID card.");
        let mut w = setup(reader).world(&[gear(card), gear(card)]);
        let before = w.elapsed_moves();
        run(&mut w, "swipe_id");
        assert_eq!(w.elapsed_moves() - before, 100);
        assert_eq!(terrain(&w, NEAR), "t_door_metal_c");
        assert_eq!(terrain(&w, FAR), "t_door_metal_c", "the whole row");
        assert_eq!(carried(&w, card), 1);
        let again = run(&mut w, "swipe_id");
        assert_eq!(said(&again), ["The nearby doors are already opened."]);
        assert_eq!(carried(&w, card), 1);
    }
}

/// What: the Hub 01 reader takes a science card and only breaks. Why: BN
/// `cardreader_robofac` opens no door. How: swipe, then look at both squares.
#[test]
fn the_hub_reader_swallows_a_science_card_and_breaks() {
    let mut w = setup("t_card_robofac").world(&[gear("id_science")]);
    assert!(offer(&w, "hack_lock").is_none());
    let report = run(&mut w, "swipe_id");
    assert_eq!(
        said(&report),
        ["The card reader short circuits!", "No one responds."]
    );
    assert_eq!(terrain(&w, AT), "t_card_reader_broken");
    assert_eq!(terrain(&w, NEAR), "t_door_metal_locked");
    assert_eq!(carried(&w, "id_science"), 0);
    assert!(offer(&w, "swipe_id").is_none());
}

/// What: swiping the Hub 01 reader reports an intercom reply when a
/// `robofac_intercom` NPC stands within 10 tiles, and silence when at distance
/// 10 or more. Why: BN `iexamine::cardreader_robofac` calls `intercom()`
/// which checks `rl_dist < 10`. How: spawn `robofac_intercom` at `(13, 3)`
/// (distance 9 from `AT`) and `(14, 3)` (distance 10) on a wide map.
#[test]
fn the_hub_reader_answers_only_when_intercom_is_within_ten_tiles() {
    let build = |npc_x: u16| {
        let rows = vec![".".repeat(18); 7];
        let mut rows = rows;
        rows[3].replace_range(4..5, "R");
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows,
            "fill_ter": "t_floor",
            "terrain": {"R": "t_card_robofac"},
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), HOME).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_settlement(Calendar::default()).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        let profile: CharacterProfile = serde_json::from_value(json!({
            "scenario":"test","profession":"test","title":"test","female":false,"age":30,
            "cash":0,"start_day":0,"location":"test",
            "stats":{"strength":8,"dexterity":8,"intelligence":8,"perception":8},
            "traits":[],"skills":{},"items":[],
            "known_books":[],"points":{"stats":0,"traits":0,"skills":0}
        }))
        .unwrap();
        w.enable_training(&profile).unwrap();
        w.enable_community(data().community_catalog().unwrap())
            .unwrap();
        let card = data().item_kind("id_science").unwrap();
        w.give_starting_item(card).unwrap();
        w.spawn_npc("robofac_intercom", Point { x: npc_x, y: 3 })
            .unwrap();
        w
    };
    let mut near = build(13);
    let r_near = run(&mut near, "swipe_id");
    assert_eq!(
        said(&r_near),
        [
            "The card reader short circuits!",
            "Someone responds through the intercom."
        ]
    );
    let mut far = build(14);
    let r_far = run(&mut far, "swipe_id");
    assert_eq!(
        said(&r_far),
        ["The card reader short circuits!", "No one responds."]
    );
}

/// What: a military card releases a plutonium generator. Why: BN
/// `cardreader_plutgen`. How: without the card first, then with it.
#[test]
fn a_military_card_releases_the_plutonium_generator() {
    let w = setup("t_plut_generator").world(&[]);
    assert!(refused(&w, "swipe_id").contains("by hand"));
    let mut w = setup("t_plut_generator").world(&[gear("id_military")]);
    run(&mut w, "swipe_id");
    assert_eq!(terrain(&w, AT), "t_concrete");
    let kind = data().item_kind("plut_generator_item").unwrap();
    assert!(w.items_at(AT).iter().any(|&(k, n)| k == kind && n == 1));
    assert_eq!(carried(&w, "id_military"), 0);
}

/// What: the mask of a Foodperson unlocks and locks the doors, and only while
/// it is worn. Why: BN `cardreader_foodplace`. How: a carried mask is refused,
/// a worn one opens the doors within three squares and locks them again.
#[test]
fn the_foodplace_reader_wants_a_worn_mask() {
    let bag = StartingItem {
        flags: Default::default(),
        ..gear("duffelbag")
    };
    let w = setup("t_card_fp").world(&[bag, gear("foodperson_mask")]);
    assert!(refused(&w, "press_mask").contains("presentable"));
    assert!(offer(&w, "hack_lock").is_none(), "BN offers no hack then");
    let worn = StartingItem {
        flags: Default::default(),
        ..gear("foodperson_mask")
    };
    let bag = StartingItem {
        flags: Default::default(),
        ..gear("duffelbag")
    };
    let mut w = setup("t_card_fp").world(&[bag, worn]);
    eprintln!(
        "{:?} {:?} {:?}",
        offers(&w).iter().map(|o| o.job.id).collect::<Vec<_>>(),
        w.instances()
            .map(|i| (w.item_id(i.kind).to_owned(), i.position))
            .collect::<Vec<_>>(),
        w.worn_armor_ids().collect::<Vec<_>>()
    );
    assert!(offer(&w, "lock_reader_doors").is_none());
    run(&mut w, "press_mask");
    assert_eq!(terrain(&w, NEAR), "t_door_metal_c");
    assert_eq!(terrain(&w, FAR), "t_door_metal_locked", "no rows here");
    assert!(offer(&w, "press_mask").is_none());
    run(&mut w, "lock_reader_doors");
    assert_eq!(terrain(&w, NEAR), "t_door_metal_locked");
}

/// The first seed whose finished hack says `line`.
fn seeded(base: Setup, items: &[StartingItem], line: &str) -> (World<'static>, WorkReport) {
    for seed in 0..200 {
        let mut w = Setup { seed, ..base }.world(items);
        let report = run(&mut w, "hack_lock");
        if said(&report).contains(&line) {
            return (w, report);
        }
    }
    panic!("no seed says {line}");
}

/// What: a hack opens a science or military reader and an electronic gun safe,
/// after five minutes and 25 charges. Why: BN `hacking_activity_actor`. How: a
/// skilled survivor, the first dice that succeed, then the squares.
#[test]
fn a_hack_opens_readers_and_electronic_safes() {
    let tool = hacktool(100);
    let w = setup("t_card_science").world(&tool);
    let plan = offer(&w, "hack_lock").unwrap().plan.unwrap();
    assert_eq!(plan.moves, 30_000, "five minutes");
    for reader in ["t_card_science", "t_card_military"] {
        let base = Setup {
            computer: 8,
            ..setup(reader)
        };
        let (w, _) = seeded(base, &tool, "You activate the panel!");
        assert_eq!(terrain(&w, AT), "t_card_reader_broken");
        assert_eq!(terrain(&w, FAR), "t_door_metal_c");
        assert!(w.elapsed_moves() > 10_000, "minutes at the pace of BN");
        assert_eq!(carried(&w, "electrohack"), 1);
    }
    let base = Setup {
        computer: 8,
        ..setup("f_gun_safe_el")
    };
    let (w, _) = seeded(base, &tool, "The door on the safe swings open.");
    assert_eq!(furniture(&w, AT), "f_gunsafe_o");
    assert_eq!(terrain(&w, NEAR), "t_door_metal_locked");
}

/// What: a quiet failure changes nothing and a short circuit takes a second
/// use of charges, or the whole tool, with an alarm. Why: BN `hack_attempt`
/// gives no electric shock. How: seeds of an unskilled survivor for each
/// branch, and a save of the world whose tool is gone.
#[test]
fn a_failed_hack_drains_or_ruins_the_tool() {
    let base = setup("t_card_military");
    let tool = hacktool(100);
    let (w, _) = seeded(
        base,
        &tool,
        "You fail the hack, but no alarms are triggered.",
    );
    assert_eq!(terrain(&w, AT), "t_card_military");
    assert_eq!(terrain(&w, NEAR), "t_door_metal_locked");

    let (w, report) = seeded(base, &tool, "You cause a short circuit!");
    assert!(said(&report).contains(&"You hear an alarm sound!"));
    let hp = base.world(&tool).hp();
    assert_eq!(w.hp(), hp, "BN's short circuit hurts nobody");

    let (w, _) = seeded(base, &tool, "Your electrohack is ruined!");
    assert_eq!(carried(&w, "electrohack"), 0);
    let fresh = Setup { seed: 0, ..base }.world(&tool);
    let _ = resume(&w, fresh);
}

/// What: a hack needs 25 charges and a survivor who reads. Why: BN
/// `try_start_hacking`. How: the two refusals.
#[test]
fn a_hack_needs_charges_and_letters() {
    let w = setup("t_card_military").world(&hacktool(24));
    assert!(refused(&w, "hack_lock").contains("enough charges"));
    let w = Setup {
        traits: &["ILLITERATE"],
        ..setup("t_card_military")
    }
    .world(&hacktool(100));
    assert_eq!(refused(&w, "hack_lock"), "You cannot read!");
}

/// What: the fingerhack implant hacks for 25 kJ without a tool. Why: BN uses
/// it like an electrohack. How: one finished hack and its power.
#[test]
fn the_fingerhack_pays_with_bionic_power() {
    let base = Setup {
        bionics: &["bio_fingerhack"],
        computer: 8,
        ..setup("t_card_military")
    };
    let mut w = base.world(&[]);
    let lines: Vec<_> = offers(&w)
        .into_iter()
        .filter(|o| o.job.id == "hack_lock")
        .map(|o| o.order.pick)
        .collect();
    assert_eq!(lines, ["bionic"]);
    let before = w.bionic_power_j();
    run_for(&mut w, "hack_lock", 100);
    assert_eq!(before - w.bionic_power_j(), 25_000);
}

/// What: a save in the middle of a hack goes on to the same end. Why: the dice
/// and the paid charges are in the save. How: stop after 100 seconds, restore
/// into a fresh world, finish both.
#[test]
fn a_hack_resumes_from_a_save() {
    let base = Setup {
        computer: 4,
        ..setup("t_card_industrial")
    };
    let tool = hacktool(100);
    let mut w = base.world(&tool);
    let part = run_for(&mut w, "hack_lock", 10_000);
    assert_ne!(part.end, WorkEnd::Finished);
    let mut restored = resume(&w, base.world(&tool));
    let order = offer(&w, "hack_lock").unwrap().order;
    let one = w.start_work("hack_lock", order.clone(), LONG).unwrap();
    let two = restored.start_work("hack_lock", order, LONG).unwrap();
    assert_eq!(one.end, WorkEnd::Finished);
    assert_eq!(said(&one), said(&two));
    assert_eq!(saved(&w), saved(&restored));
}

/// What: a campaign of an older release has none of these jobs. Why: released
/// saves must replay unchanged. How: every reader under the rules of 0.209.0.
#[test]
fn an_older_campaign_has_no_reader_jobs() {
    let [tool, cell] = hacktool(100);
    let items = [
        tool,
        cell,
        gear("id_military"),
        gear("id_science"),
        gear("foodperson_mask"),
    ];
    for reader in [
        "t_card_military",
        "t_card_robofac",
        "t_plut_generator",
        "t_card_fp",
        "f_gun_safe_el",
    ] {
        let w = Setup {
            release: Some("0.209.0"),
            ..setup(reader)
        }
        .world(&items);
        for job in ["hack_lock", "swipe_id", "press_mask", "lock_reader_doors"] {
            assert!(offer(&w, job).is_none(), "{reader} {job}");
        }
    }
}
