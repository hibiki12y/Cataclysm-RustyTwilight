//! Personal hygiene: shower, bath, shave and haircut through the `work` job
//! engine, verifying morale gains, resource drain, save/resume idempotency,
//! clean vs regular water, and wave gating.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    character::CharacterProfile,
    work::{Answer, Order, Target, Worker},
    Action, Calendar, Catalog, FieldKind, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::json;

fn checkout() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

fn world_with_furn(furn: &str, wave: Option<Wave>) -> World<'static> {
    let data = checkout();
    let mut spec: MapSpec = serde_json::from_value(json!({
        "rows": ["...", "..."],
        "fill_ter": "t_floor",
        "furniture": {"S": furn},
    }))
    .unwrap();
    spec.rows[0] = "S..".to_owned();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    let survivor = Survivor::new(data);
    let profile = CharacterProfile::valley(survivor, 0);
    w.set_survivor(survivor).unwrap();
    if let Some(wave) = wave {
        w.enable_wave(wave).unwrap();
    }
    w.enable_settlement(Calendar::default()).unwrap();
    w.enable_environment(Calendar::default(), 42).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&profile).unwrap();
    w
}

fn give(w: &mut World<'_>, id: &str) -> u64 {
    let item = w.place_single_by_id(Point { x: 1, y: 0 }, id).unwrap();
    assert!(matches!(
        w.apply(Action::Pickup(item)),
        Outcome::PickedUp(_)
    ));
    item
}

fn place_water(w: &mut World<'_>, container: &str, liquid: &str, charges: u16) -> u64 {
    let kind = checkout().item_kind(liquid).unwrap();
    let id = w
        .place_single_by_id(Point { x: 1, y: 0 }, container)
        .unwrap();
    w.place_liquid(id, kind, charges).unwrap();
    id
}

fn order_here(pick: &str) -> Order {
    Order {
        worker: Worker::Survivor,
        target: Target::Here,
        pick: pick.to_owned(),
        tool: None,
        answer: Answer::None,
    }
}

fn morale_points(w: &World<'_>, kind: &str) -> Option<i32> {
    w.training()?
        .morale_sources()
        .into_iter()
        .find(|s| s.kind == kind)
        .map(|s| s.points)
}

/// Bathing without water is refused, and earlier rule waves refuse `wash_self`.
#[test]
fn wash_requires_wave_and_water() {
    let mut old = world_with_furn("f_shower", Wave::of_release("0.209.0"));
    assert!(old
        .start_work("wash_self", order_here("cold"), 100_000)
        .is_err());
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    assert!(w
        .start_work("wash_self", order_here("cold"), 100_000)
        .is_err());
}

/// Showering with clean water drains water once, saves/resumes without
/// double-spending, and grants `morale_shower`.
#[test]
fn shower_save_resume_does_not_double_spend_water() {
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    let jug1 = place_water(&mut w, "jug_plastic", "water_clean", 15);
    let jug2 = place_water(&mut w, "jug_plastic", "water_clean", 15);
    let left = |w: &World<'_>| {
        w.contents(jug1).map_or(0, |c| c.charges) + w.contents(jug2).map_or(0, |c| c.charges)
    };
    let before = left(&w);
    let report = w
        .start_work("wash_self", order_here("cold"), 1_000)
        .unwrap();
    let after_start = left(&w);
    assert_eq!(before - after_start, 24);
    assert_eq!(report.moves, 1_000);
    assert!(w.current_work().is_some());
    assert_eq!(w.current_work().unwrap().notes["clean_water"], json!(true));
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let saved = serde_json::from_value(saved).unwrap();
    let mut restored = world_with_furn("f_shower", Some(Wave::CURRENT));
    restored
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(left(&restored), after_start);
    // Cancel mid-wash does not refund or double-charge.
    assert!(restored.cancel_work().is_some());
    assert_eq!(left(&restored), after_start);
    // Completing a fresh shower grants morale_shower (+6).
    let mut w2 = world_with_furn("f_shower", Some(Wave::CURRENT));
    place_water(&mut w2, "jug_plastic", "water_clean", 15);
    place_water(&mut w2, "jug_plastic", "water_clean", 9);
    w2.start_work("wash_self", order_here("cold"), 200_000)
        .unwrap();
    assert!(w2.current_work().is_none());
    assert_eq!(morale_points(&w2, "morale_shower"), Some(6));
}

/// Bathing in `f_bathtub` with regular water drains 180 charges, marks
/// `clean_water: false`, and grants `morale_bath` (+14).
#[test]
fn bathtub_regular_water_grants_bath_morale() {
    let mut w = world_with_furn("f_bathtub", Some(Wave::CURRENT));
    place_water(&mut w, "jug_plastic", "water", 15);
    // Under 180 charges is refused.
    assert!(w
        .start_work("wash_self", order_here("cold"), 300_000)
        .is_err());
    // Fill three 20 L jerrycans (60 + 60 + 60 = 180 charges).
    let mut w = world_with_furn("f_bathtub", Some(Wave::CURRENT));
    let c1 = place_water(&mut w, "jerrycan_big", "water", 60);
    let c2 = place_water(&mut w, "jerrycan_big", "water", 60);
    let c3 = place_water(&mut w, "jerrycan_big", "water", 60);
    w.start_work("wash_self", order_here("cold"), 1_000)
        .unwrap();
    assert_eq!(w.current_work().unwrap().notes["clean_water"], json!(false));
    assert_eq!(w.current_work().unwrap().notes["mode"], json!("bath"));
    assert!(w.contents(c1).is_none() && w.contents(c2).is_none() && w.contents(c3).is_none());
    w.continue_work(300_000).unwrap();
    assert!(w.current_work().is_none());
    assert_eq!(morale_points(&w, "morale_bath"), Some(14));
}

/// `survivor_hairtrimmer` needs no charges and grants `morale_haircut` (+3)
/// after 30 minutes.
#[test]
fn haircut_with_manual_trimmer_grants_morale() {
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    let kit = give(&mut w, "survivor_hairtrimmer");
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Item(kit),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    w.start_work("haircut", order, 300_000).unwrap();
    assert!(w.current_work().is_none());
    assert_eq!(morale_points(&w, "morale_haircut"), Some(3));
}

/// `shavingkit` starts with 5 soap charges, spends 1 per shave, grants
/// `morale_shave` (+8), and refuses once empty. Earlier wave refuses kits.
#[test]
fn shavekit_requires_soap_and_wave_gate() {
    let mut old = world_with_furn("f_shower", Wave::of_release("0.209.0"));
    let old_kit = give(&mut old, "survivor_hairtrimmer");
    let old_order = Order {
        worker: Worker::Survivor,
        target: Target::Item(old_kit),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    assert!(old.start_work("haircut", old_order, 300_000).is_err());

    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    let kit = give(&mut w, "shavingkit");
    let order = Order {
        worker: Worker::Survivor,
        target: Target::Item(kit),
        pick: String::new(),
        tool: None,
        answer: Answer::None,
    };
    assert_eq!(w.tool_charges(kit), Some(5));
    w.start_work("shave", order.clone(), 100_000).unwrap();
    assert_eq!(w.tool_charges(kit), Some(4));
    assert_eq!(morale_points(&w, "morale_shave"), Some(8));
    for _ in 0..4 {
        w.start_work("shave", order.clone(), 100_000).unwrap();
    }
    assert_eq!(w.tool_charges(kit), Some(0));
    assert!(w.start_work("shave", order, 100_000).is_err());
}

/// Finishing a shower converts a nearby dry `towel` into `towel_wet`.
#[test]
fn wash_finish_wets_nearby_towel() {
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    place_water(&mut w, "jug_plastic", "water_clean", 15);
    place_water(&mut w, "jug_plastic", "water_clean", 9);
    let towel = w.place_single_by_id(Point { x: 1, y: 0 }, "towel").unwrap();
    w.start_work("wash_self", order_here("cold"), 200_000)
        .unwrap();
    assert!(w.instance(towel).is_none());
    assert!(w.instances().any(|it| w.item_id(it.kind) == "towel_wet"));
}

/// A tampered `wash_self` snapshot with an extra key or contradictory
/// `warm: true, cold_wash: true` is rejected by `restore_snapshot`.
#[test]
fn tampered_wash_notes_are_rejected_on_restore() {
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    place_water(&mut w, "jug_plastic", "water_clean", 15);
    place_water(&mut w, "jug_plastic", "water_clean", 9);
    w.start_work("wash_self", order_here("cold"), 1_000)
        .unwrap();
    let base = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for bad in [
        json!({"mode":"shower","warm":false,"cold_wash":false,"clean_water":true,"cleansed":false,"extra":1}),
        json!({"mode":"shower","warm":true,"cold_wash":true,"clean_water":true,"cleansed":false}),
    ] {
        let mut tampered = base.clone();
        tampered["features"]["work"]["work"]["notes"] = bad.clone();
        let saved = serde_json::from_value(tampered).unwrap();
        let mut fresh = world_with_furn("f_shower", Some(Wave::CURRENT));
        assert!(
            fresh.restore_snapshot(&saved, |_| unreachable!()).is_err(),
            "expected tampered notes {bad} to be rejected"
        );
    }
}

/// What: the end of a wash names the soap, also in a save of the wash. Why: BN
/// keeps `cleaner_label` in the activity. How: wash with a soap, save halfway
/// and finish from the save; then a record that names an unknown soap.
#[test]
fn a_wash_names_its_soap() {
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    place_water(&mut w, "jerrycan", "water", 40);
    give(&mut w, "soap");
    let here = Point { x: 0, y: 0 };
    let soap = w.wash_place(here).unwrap().soap.unwrap();
    assert_eq!(w.item_id(soap), "soap");
    w.start_work("wash_self", order_here("cold_cleanse"), 1_000)
        .unwrap();
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let restore = |saved: &serde_json::Value| {
        let saved = serde_json::from_value(saved.clone()).unwrap();
        let mut fresh = world_with_furn("f_shower", Some(Wave::CURRENT));
        fresh
            .restore_snapshot(&saved, |_| unreachable!())
            .map(|()| fresh)
    };
    let mut fresh = restore(&saved).unwrap();
    let report = fresh.continue_work(200_000).unwrap();
    let name = w.item_definition(soap).unwrap().name.clone();
    let said = &report.said.last().unwrap().en;
    assert!(
        said.contains(&format!("You cleansed yourself with {name}.")),
        "{said}"
    );
    let mut bad = saved;
    bad["features"]["work"]["work"]["notes"]["soap"] = json!("no_such_soap");
    assert!(restore(&bad).is_err());
}

/// What: blood around a shower keeps the survivor out until it is cleaned, and
/// a wash without a towel leaves the survivor wet. Why: BN `plumbing.lua`
/// `clean_bloody_room` and `finish_wash`. How: put blood beside the shower, try
/// to wash, clean, and wash with and without a towel in reach.
#[test]
fn a_bloody_shower_has_to_be_cleaned_first() {
    let wash = |w: &mut World<'_>| {
        let report = w
            .start_work("wash_self", order_here("cold"), 200_000)
            .unwrap();
        report.said.last().unwrap().en.clone()
    };
    let here = Point { x: 0, y: 0 };
    let mut w = world_with_furn("f_shower", Some(Wave::CURRENT));
    place_water(&mut w, "jerrycan", "water", 40);
    assert_eq!(w.wash_place(here).unwrap().bloody, 0);
    w.add_field(Point { x: 1, y: 1 }, FieldKind::Blood, 2)
        .unwrap();
    assert_eq!(w.wash_place(here).unwrap().bloody, 1);
    let refused = w
        .work_offers(Worker::Survivor, &Target::Here)
        .into_iter()
        .find(|o| o.job.id == "wash_self")
        .unwrap()
        .plan
        .unwrap_err();
    assert!(refused
        .en
        .starts_with("This shower is too bloody to use.  Blood covers 1 tile(s)."));
    let before = w.elapsed_moves();
    let report = w.start_work("wash_clean", order_here(""), 1).unwrap();
    assert_eq!(report.said[0].en, "You clean the blood from the shower.");
    assert_eq!(w.elapsed_moves(), before, "BN takes no time");
    assert_eq!(w.wash_place(here).unwrap().bloody, 0);

    let mut dry = w.clone();
    assert!(wash(&mut w).ends_with("Without a dry towel, you are soaked."));
    assert!(w.exposure().unwrap().wetness > 0);
    give(&mut dry, "towel");
    assert!(wash(&mut dry).ends_with("You dry off with towel."));
}
