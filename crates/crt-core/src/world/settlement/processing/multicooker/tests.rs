use super::*;
use crate::work::{Offer, Worker};
use crate::{Calendar, Catalog, MapSpec, Wave};
use std::path::Path;

const PLAIN: Point = Point { x: 2, y: 1 };
const IMPROVED: Point = Point { x: 0, y: 1 };
const BATTERY: Point = Point { x: 2, y: 0 };

fn data() -> &'static Catalog {
    static DATA: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn yard(wave: Wave) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(serde_json::json!(
        {"rows": ["...", "...", "..."], "fill_ter": "t_floor"}
    ))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), Point { x: 1, y: 1 }).unwrap();
    w.enable_wave(wave).unwrap();
    w.enable_environment(Calendar::new(0, 8, 91).unwrap(), 7)
        .unwrap();
    w.enable_senses(Calendar::new(0, 8, 91).unwrap()).unwrap();
    w.enable_settlement(Calendar::new(0, 8, 91).unwrap())
        .unwrap();
    w
}

fn furnish(w: &mut World<'_>, at: Point, id: &str) {
    let mut cell = w.map.at(at).unwrap();
    cell.furniture = w.map.catalog().furniture(id);
    w.edit_site(at, cell);
}

fn kind(w: &World<'_>, id: &str) -> crate::Item {
    w.map().catalog().item_kind(id).unwrap()
}

/// Both cookers, a battery with `kj`, a pot, raw meat, a bottle of water and an
/// empty bottle.
fn kitchen(wave: Wave, kj: u64) -> World<'static> {
    let mut w = yard(wave);
    furnish(&mut w, PLAIN, "f_multicooker");
    furnish(&mut w, IMPROVED, "f_multicooker_improved");
    furnish(&mut w, BATTERY, "f_battery");
    w.site_mut().stored_kj = kj;
    let pot = kind(&w, "pot");
    w.give_starting_item(pot).unwrap();
    let meat = kind(&w, "meat");
    for _ in 0..3 {
        w.give_starting_item(meat).unwrap();
    }
    let bottle = kind(&w, "bottle_plastic");
    let water = kind(&w, "water");
    let player = w.player();
    let bottle = w.insert_items(bottle, 1, Some(player)).unwrap();
    w.place_liquid(bottle, water, 2).unwrap();
    // An empty one for the product.
    let empty = w.items.batch(bottle).unwrap().1.kind;
    w.insert_items(empty, 1, Some(player)).unwrap();
    w
}

fn count(w: &World<'_>, id: &str) -> u32 {
    w.instances()
        .filter(|it| w.item_id(it.kind) == id)
        .map(|it| w.pack_charges(it.id).map_or(u32::from(it.count), u32::from))
        .sum()
}

fn stored(w: &World<'_>) -> u64 {
    w.grid_at(PLAIN).unwrap().stored_kj
}

fn offers(w: &World<'_>, at: Point, job: &str) -> Vec<Offer> {
    w.work_offers(Worker::Survivor, &Target::Square(at))
        .into_iter()
        .filter(|offer| offer.job.id == job)
        .collect()
}

/// The charges of a liquid in all vessels.
fn liquid(w: &World<'_>, id: &str) -> u32 {
    w.instances()
        .filter_map(|it| w.contents(it.id))
        .filter(|stack| w.item_id(stack.kind) == id)
        .map(|stack| u32::from(stack.charges))
        .sum()
}

/// Pick a job of the menu and run it; returns the English report.
fn run(w: &mut World<'_>, at: Point, job: &str, pick: &str, batch: u64) -> String {
    let offer = offers(w, at, job)
        .into_iter()
        .find(|offer| offer.order.pick == pick)
        .unwrap_or_else(|| panic!("{job} {pick} is not offered"));
    let mut order = offer.order;
    if batch > 0 {
        order.answer = Answer::Amount(batch);
    }
    match w.start_work(job, order, 1000) {
        Ok(report) => report.said.iter().map(|words| words.en.clone()).collect(),
        Err(error) => error.to_string(),
    }
}

fn pass_seconds(w: &mut World<'_>, seconds: u64) {
    w.work(u32::try_from(seconds * SECOND).unwrap()).unwrap();
}

/// The acceptance "a cooker spends power and ingredients and finishes the
/// chosen dish": pick meat in the menu, check BN's price and time, wait, take.
#[test]
fn a_cooker_spends_power_and_components_and_cooks_the_chosen_dish() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    let meats = offers(&w, PLAIN, "multicooker_start");
    assert!(meats.iter().any(|o| o.order.pick == "meat_cooked"));
    assert!(
        !meats.iter().any(|o| o.order.pick == "water_clean"),
        "BN gives clean water to the improved cooker only"
    );

    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    // 900 s of work: 10 to start and 10 for each minute.
    assert_eq!(stored(&w), 1000 - 160);
    assert_eq!(count(&w, "meat"), 2);
    let job = w.cooker_job(PLAIN).unwrap().clone();
    assert_eq!(job.finishes_at - job.started_at, 900 * SECOND);
    assert!(offers(&w, PLAIN, "multicooker_take").is_empty());
    assert!(offers(&w, PLAIN, "multicooker_start").is_empty());

    pass_seconds(&mut w, 899);
    assert!(offers(&w, PLAIN, "multicooker_take").is_empty());
    pass_seconds(&mut w, 1);
    assert!(offers(&w, PLAIN, "multicooker_stop").is_empty());
    run(&mut w, PLAIN, "multicooker_take", "", 0);
    assert_eq!(count(&w, "meat_cooked"), 1);
    assert!(w.cooker_job(PLAIN).is_none());
    assert!(w.features.cookers.is_none());
}

/// The improved cooker works at 75% of the time for half the price, and it
/// boils water into a vessel in reach.
#[test]
fn the_improved_cooker_is_faster_and_boils_water() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    run(&mut w, IMPROVED, "multicooker_start", "water_clean", 1);
    let job = w.cooker_job(IMPROVED).unwrap();
    assert_eq!(job.finishes_at - job.started_at, 225 * SECOND);
    assert_eq!(stored(&w), 1000 - 24);
    assert_eq!(liquid(&w, "water"), 1);
    pass_seconds(&mut w, 225);
    run(&mut w, IMPROVED, "multicooker_take", "", 0);
    assert_eq!(liquid(&w, "water_clean"), 1);
    assert!(w.cooker_job(IMPROVED).is_none());
}

/// A liquid without a vessel stays in the cooker, so nothing is lost.
#[test]
fn a_liquid_without_a_vessel_stays_in_the_cooker() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    run(&mut w, IMPROVED, "multicooker_start", "water_clean", 2);
    pass_seconds(&mut w, 3600);
    let vessels: Vec<u64> = w
        .instances()
        .filter(|it| matches!(w.item_id(it.kind), "bottle_plastic" | "pot"))
        .map(|it| it.id)
        .collect();
    for id in vessels {
        w.dismiss_item(id);
    }
    let said = run(&mut w, IMPROVED, "multicooker_take", "", 0);
    assert!(said.contains("no suitable container"), "{said}");
    assert!(w.cooker_job(IMPROVED).is_some());
}

/// Too little energy or too few ingredients start nothing and cost nothing.
#[test]
fn a_cooker_refuses_without_power_or_components() {
    let mut low = kitchen(Wave::CURRENT, 9);
    let offer = &offers(&low, PLAIN, "multicooker_start")[0];
    assert_eq!(offer.plan.as_ref().unwrap_err().en, "Batteries are low.");

    let mut short = kitchen(Wave::CURRENT, 1000);
    let before = (stored(&short), count(&short, "meat"));
    run(&mut short, PLAIN, "multicooker_start", "meat_cooked", 4);
    assert_eq!((stored(&short), count(&short, "meat")), before);
    assert!(short.features.cookers.is_none());

    // Enough to start, not enough for the whole job.
    low.site_mut().stored_kj = 159;
    run(&mut low, PLAIN, "multicooker_start", "meat_cooked", 1);
    assert_eq!((stored(&low), count(&low, "meat")), (159, 3));
    assert!(low.cooker_job(PLAIN).is_none());
}

/// BN pays back the minutes that are left when the survivor stops a job.
#[test]
fn a_stop_pays_back_the_time_that_is_left() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    pass_seconds(&mut w, 100);
    run(&mut w, PLAIN, "multicooker_stop", "", 0);
    assert_eq!(stored(&w), 1000 - 160 + 800 * 10 / 60);
    assert!(w.cooker_job(PLAIN).is_none());
    assert_eq!(count(&w, "meat"), 2, "the components are lost");
}

/// The acceptance "the same end time after a visit to another zone and after a
/// save": save in the middle, restore, travel away past the end and return.
#[test]
fn the_end_time_survives_a_save_and_a_visit_to_another_zone() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    let finishes_at = w.cooker_job(PLAIN).unwrap().finishes_at;
    pass_seconds(&mut w, 100);
    w.enter_zone("far", Some(yard(Wave::CURRENT))).unwrap();
    pass_seconds(&mut w, 300);
    assert!(w.cooker_job(PLAIN).is_none(), "not in this zone");
    w.enter_zone("valley", None).unwrap();
    assert_eq!(w.cooker_job(PLAIN).unwrap().finishes_at, finishes_at);
    assert!(offers(&w, PLAIN, "multicooker_take").is_empty());

    // Save while the far zone is the active one, then come back after the end.
    w.enter_zone("far", None).unwrap();
    let snapshot = w.snapshot().unwrap();
    // A load starts from the unfurnished original map.
    let mut loaded = yard(Wave::CURRENT);
    loaded
        .restore_snapshot(&snapshot, |id| {
            assert_eq!(id, "far");
            Ok(yard(Wave::CURRENT))
        })
        .unwrap();
    assert_eq!(
        serde_json::to_value(loaded.snapshot().unwrap()).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
    pass_seconds(&mut loaded, 500);
    loaded.enter_zone("valley", None).unwrap();
    assert_eq!(loaded.cooker_job(PLAIN).unwrap().finishes_at, finishes_at);
    run(&mut loaded, PLAIN, "multicooker_take", "", 0);
    assert_eq!(count(&loaded, "meat_cooked"), 1);
}

/// BN keeps the job in the furniture, so removing the cooker loses it.
#[test]
fn a_removed_cooker_loses_its_job() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    furnish(&mut w, PLAIN, "f_null");
    pass_seconds(&mut w, 1);
    assert!(w.features.cookers.is_none());
    furnish(&mut w, PLAIN, "f_multicooker");
    assert!(w.cooker_job(PLAIN).is_none());
}

/// A campaign of an older release offers no cooker job and saves no state.
#[test]
fn an_older_campaign_has_no_cooker() {
    let w = kitchen(Wave::of_release("0.209.0").unwrap(), 1000);
    assert!(offers(&w, PLAIN, "multicooker_start").is_empty());
    let saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    assert!(!saved.to_string().contains("cookers"));
}

/// What: dragging a running multicooker carries its job to the new square and
/// keeps it across a save. Why: BN moves furniture variables with the cooker.
/// How: start cooking, move the cooker to an adjacent square, reload, finish.
#[test]
fn a_dragged_cooker_keeps_its_job_across_a_save() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    let mut strong = crate::Survivor::new(data());
    strong.strength = 12;
    w.set_survivor(strong).unwrap();
    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    let finishes_at = w.cooker_job(PLAIN).unwrap().finishes_at;
    let moved_to = Point { x: 2, y: 2 };
    w.move_furniture(PLAIN, moved_to).unwrap();
    assert!(w.cooker_job(PLAIN).is_none());
    assert_eq!(w.cooker_job(moved_to).unwrap().finishes_at, finishes_at);

    let snapshot = w.snapshot().unwrap();
    let mut loaded = yard(Wave::CURRENT);
    let mut strong = crate::Survivor::new(data());
    strong.strength = 12;
    loaded.set_survivor(strong).unwrap();
    loaded
        .restore_snapshot(&snapshot, |_| anyhow::bail!("no zone"))
        .unwrap();
    pass_seconds(&mut loaded, 900);
    run(&mut loaded, moved_to, "multicooker_take", "", 0);
    assert_eq!(count(&loaded, "meat_cooked"), 1);
}

/// A save with an impossible job is refused.
#[test]
fn a_tampered_job_is_refused() {
    let mut w = kitchen(Wave::CURRENT, 1000);
    let fresh = w.clone();
    run(&mut w, PLAIN, "multicooker_start", "meat_cooked", 1);
    let good = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (field, value) in [
        ("furniture", serde_json::json!("f_oven")),
        ("result", serde_json::json!("no_such_item")),
        ("count", serde_json::json!(0)),
        ("started_at", serde_json::json!(u64::MAX)),
    ] {
        let mut bad = good.clone();
        bad["features"]["cookers"]["jobs"][0][field] = value;
        let decoded: crate::WorldSnapshot = serde_json::from_value(bad).unwrap();
        assert!(
            fresh
                .clone()
                .restore_snapshot(&decoded, |_| anyhow::bail!("no zone"))
                .is_err(),
            "{field}"
        );
    }
}
