//! `lua-core-plumbing`: showers and bathtubs that take their water from a
//! fluid network and the energy of warm water from the electric grid.

use crt_core::{
    character::CharacterProfile,
    work::{Target, Worker},
    Action, Calendar, Catalog, MapSpec, Outcome, Point, Survivor, Wave, World,
};
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;

/// Moves of ten minutes.
const PERIOD: u32 = 60_000;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load_with_start_maps(&root).unwrap().0
    })
}

fn p(x: u16) -> Point {
    Point { x, y: 0 }
}

/// A row of furniture; the survivor stands on its first square.
fn world(wave: Wave, row: &str, seed: u64) -> World<'static> {
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [row, ".".repeat(row.len())],
        "fill_ter": "t_dirt",
        "furniture": {
            "H": "f_shower", "A": "f_bathtub", "T": "f_standing_tank_plumbed",
            "B": "f_battery", "S": "f_solar_unit",
        },
    }))
    .unwrap();
    let mut w = World::new(spec.build(data()).unwrap(), p(0)).unwrap();
    w.enable_wave(wave).unwrap();
    let survivor = Survivor::new(data());
    w.set_survivor(survivor).unwrap();
    w.enable_injuries().unwrap();
    w.enable_needs().unwrap();
    w.enable_training(&CharacterProfile::valley(survivor, 0))
        .unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    w.enable_settlement(noon).unwrap();
    w.enable_environment(noon, seed).unwrap();
    w
}

fn stored(w: &World<'_>, id: &str) -> u64 {
    let omt = w.fluid_omt_of(p(0));
    w.fluid_storage_stats_at(omt)
        .stored_by_type
        .get(id)
        .copied()
        .unwrap_or(0)
}

fn fill(w: &mut World<'_>, id: &str, charges: u32) {
    let omt = w.fluid_omt_of(p(0));
    assert_eq!(
        w.fluid_add_liquid_charges(omt, id, charges).unwrap(),
        charges
    );
}

fn wash(w: &mut World<'_>, pick: &str, budget: u32) -> Result<(), String> {
    let offer = w
        .work_offers(Worker::Survivor, &Target::Here)
        .into_iter()
        .find(|o| o.job.id == "wash_self" && o.order.pick == pick)
        .ok_or("no offer")?;
    offer.plan.map_err(|e| e.en)?;
    w.start_work("wash_self", offer.order, budget)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn morale(w: &World<'_>, kind: &str) -> Option<i32> {
    w.training()?
        .morale_sources()
        .into_iter()
        .find(|s| s.kind == kind)
        .map(|s| s.points)
}

/// What: a shower takes 6 L and a bath 45 L of the network, clean water
/// first. Why: BN draws 24 and 180 charges. How: fill a plumbed tank, wash,
/// and compare the stored volume and the morale of the wash job.
#[test]
fn shower_and_bath_use_the_water_of_the_network() {
    for (row, ml, kind, bonus) in [
        ("HTT", 6_000, "morale_shower", 6),
        ("ATT", 45_000, "morale_bath", 14),
    ] {
        let mut w = world(Wave::CURRENT, row, 42);
        fill(&mut w, "water", 200);
        fill(&mut w, "water_clean", 200);
        wash(&mut w, "cold", 1_000_000).unwrap();
        assert_eq!(stored(&w, "water_clean"), 50_000 - ml);
        assert_eq!(stored(&w, "water"), 50_000);
        assert_eq!(morale(&w, kind), Some(bonus));
    }
}

/// What: too little water refuses the wash and says how much is there. Why:
/// BN does not mix clean and regular water, nor take what is not on the grid.
/// How: one charge less than a shower needs; then a little clean water beside
/// much regular water.
#[test]
fn too_little_water_refuses_with_the_amounts() {
    let mut w = world(Wave::CURRENT, "HT", 42);
    fill(&mut w, "water", 23);
    assert_eq!(
        wash(&mut w, "cold", 1_000_000).unwrap_err(),
        "Need 6.0 L of water for a shower, currently: 0.0 L clean / 5.8 L regular."
    );
    assert_eq!(stored(&w, "water"), 5_750);
    // Two tanks keep clean and regular water apart.
    let mut w = world(Wave::CURRENT, "HTT", 42);
    fill(&mut w, "water", 123);
    fill(&mut w, "water_clean", 4);
    assert_eq!(
        wash(&mut w, "cold", 1_000_000).unwrap_err(),
        "Need 6.0 L of water for a shower, currently: 1.0 L clean / 30.8 L regular."
    );
    assert!(w.current_work().is_none());
}

/// What: warm water takes 500 kJ of the electric grid once. Why: BN drains
/// the grid at the start. How: in cold weather, wash with and without a grid
/// that holds energy.
#[test]
fn warm_water_takes_the_power_of_the_grid() {
    let cold = (0..4_000)
        .find(|&seed| {
            world(Wave::CURRENT, "HT", seed)
                .work_offers(Worker::Survivor, &Target::Here)
                .iter()
                .any(|o| o.order.pick == "warm")
        })
        .expect("a cold noon");
    let mut dark = world(Wave::CURRENT, "HT", cold);
    fill(&mut dark, "water", 100);
    assert!(wash(&mut dark, "warm", 1_000_000).is_err());
    assert_eq!(stored(&dark, "water"), 25_000);

    let mut w = world(Wave::CURRENT, "HTBSSSS", cold);
    fill(&mut w, "water", 100);
    for _ in 0..30 {
        w.advance_time(PERIOD).unwrap();
    }
    if !w
        .work_offers(Worker::Survivor, &Target::Here)
        .iter()
        .any(|o| o.order.pick == "warm")
    {
        panic!("the weather turned warm");
    }
    let before = w.grid_at(p(0)).unwrap().available_kj();
    assert!(before >= 500, "no energy: {before}");
    wash(&mut w, "warm", 1).unwrap();
    assert_eq!(w.grid_at(p(0)).unwrap().available_kj(), before - 500);
}

/// What: a cold wash cools each part of the body by 2.4 °C and not below 34 °C,
/// a warm one heats it by 2 °C and to at most 40 °C, and no clothing keeps the
/// water out. Why: BN `finish_wash` sets the temperatures and drenches the body
/// without a look at waterproof gear. How: in cold weather, wash in a hazmat suit,
/// stop just before the end, finish and compare.
#[test]
fn a_wash_changes_the_temperature_of_the_body() {
    let start = |seed| {
        let mut w = world(Wave::CURRENT, "HTBSSSS", seed);
        w.enable_thermoregulation().unwrap();
        w.seed_combat(seed);
        w.enable_radiation(0).unwrap();
        w
    };
    let offers_warm = |w: &World<'_>| {
        w.work_offers(Worker::Survivor, &Target::Here)
            .iter()
            .any(|o| o.order.pick == "warm")
    };
    let cold = (0..4_000)
        .find(|&seed| offers_warm(&start(seed)))
        .expect("a cold noon");
    for (pick, change, least, most) in [("cold", -240, 3400, 5500), ("warm", 200, 3700, 4000)] {
        let mut w = start(cold);
        let suit = data().item_kind("hazmat_suit").unwrap();
        let id = w.give_starting_item(suit).unwrap();
        assert_eq!(w.apply(Action::ToggleInstance(id)), Outcome::Worn(suit));
        fill(&mut w, "water", 100);
        if pick == "warm" {
            for _ in 0..30 {
                w.advance_time(PERIOD).unwrap();
            }
            assert!(offers_warm(&w), "the weather turned warm");
        }
        // The climate ticks on whole minutes, so the wash ends between two.
        w.advance_time(100).unwrap();
        wash(&mut w, pick, 100).unwrap();
        let left = w.current_work().unwrap().remaining();
        w.continue_work(left - 50).unwrap();
        assert!(w.thermal_clothing().unwrap()[0].waterproof);
        let before = w.exposure().unwrap().parts.unwrap();
        w.continue_work(1_000).unwrap();
        assert!(w.current_work().is_none());
        let after = w.exposure().unwrap();
        for (old, new) in before.iter().zip(after.parts.unwrap()) {
            let expected = (old.centi_c + change).clamp(least, most);
            assert_eq!(new.centi_c, expected, "{pick} {:?}", old.part);
            assert_eq!(new.wetness, 100, "{pick} {:?}", old.part);
        }
        assert_eq!(after.wetness, 100);
        let saved = w.snapshot().unwrap();
        start(cold)
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
    }
}

/// What: a bath that is saved in its middle ends as one without a save, and
/// pays once. Why: water is taken at the start. How: start with a small
/// budget, save as JSON text, restore into a new world and finish both.
#[test]
fn a_saved_bath_resumes_with_the_same_result() {
    let mut w = world(Wave::CURRENT, "AT", 42);
    fill(&mut w, "water", 200);
    wash(&mut w, "cold", 1_000).unwrap();
    assert!(w.current_work().is_some());
    let text = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    let mut copy = world(Wave::CURRENT, "AT", 42);
    copy.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(
        serde_json::to_string(&copy.snapshot().unwrap()).unwrap(),
        text
    );
    for world in [&mut w, &mut copy] {
        world.continue_work(1_000_000).unwrap();
        assert!(world.current_work().is_none());
        assert_eq!(stored(world, "water"), 5_000);
        assert_eq!(morale(world, "morale_bath"), Some(14));
    }
    assert_eq!(
        serde_json::to_string(&w.snapshot().unwrap()).unwrap(),
        serde_json::to_string(&copy.snapshot().unwrap()).unwrap()
    );
}

/// What: a game of an earlier wave cannot wash and keeps its store. Why:
/// released saves must replay unchanged. How: the same map under 0.209.0.
#[test]
fn an_older_campaign_does_not_change() {
    let mut w = world(Wave::of_release("0.209.0").unwrap(), "HT", 42);
    assert_eq!(wash(&mut w, "cold", 1_000_000).unwrap_err(), "no offer");
    let raw = serde_json::to_string(&w.snapshot().unwrap()).unwrap();
    assert!(!raw.contains("fluid") && !raw.contains("wash"));
}
