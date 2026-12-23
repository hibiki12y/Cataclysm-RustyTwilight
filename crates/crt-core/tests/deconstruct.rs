//! Taking a chair apart through the public controls of a game.

use crt_core::{
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path, sync::OnceLock};

const CHAIR: Point = Point { x: 1, y: 0 };
const PLAN: &str = "constr_deconstruct";

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn bare(wave: Wave) -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": [".c...", "....."], "fill_ter": "t_dirt", "furniture": {"c": "f_chair"}
    }))
    .unwrap();
    let mut w = World::new(map.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap();
    w.set_survivor(Survivor::new(data())).unwrap();
    w.enable_wave(wave).unwrap();
    w
}

fn game(wave: Wave) -> World<'static> {
    let mut w = bare(wave);
    let calendar = Calendar::new(0, 12, 14).unwrap();
    w.enable_senses(calendar).unwrap();
    w.enable_settlement(calendar).unwrap();
    w.enable_mobility(2).unwrap();
    for name in ["crowbar", "screwdriver"] {
        w.give_starting_item(data().item_kind(name).unwrap())
            .unwrap();
    }
    w
}

fn saved(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn work(w: &mut World<'_>, budget: u32) -> crt_core::BuildReport {
    let recipes = data().recipe_catalog().unwrap();
    w.construct_for(CHAIR, PLAN, &BTreeMap::new(), &recipes, budget)
        .unwrap()
}

/// A job that is saved half way ends in the same world as one that was never
/// stopped. Why: the job and the changed tile are saved state. How: work half,
/// reload into a fresh game, finish both and compare.
#[test]
fn a_saved_job_resumes_and_leaves_the_same_world() {
    let mut whole = game(Wave::CURRENT);
    let mut half = game(Wave::CURRENT);
    assert!(!work(&mut half, 60_000).completed);
    assert!(!work(&mut whole, 60_000).completed);
    let mut loaded = game(Wave::CURRENT);
    loaded
        .restore_snapshot(
            &serde_json::from_value(saved(&half)).unwrap(),
            |_| Ok(bare(Wave::CURRENT)),
        )
        .unwrap();
    let done = work(&mut loaded, u32::MAX);
    work(&mut whole, u32::MAX);
    assert!(done.completed);
    let result = done.takedown.unwrap();
    assert_eq!(result.failed, None);
    let amount = |id: &str| -> u32 {
        result
            .pieces
            .iter()
            .filter(|p| p.id == id)
            .map(|p| p.amount)
            .sum()
    };
    assert_eq!((amount("2x4"), amount("nail")), (4, 8));
    assert!(loaded.map().at(CHAIR).unwrap().furniture.is_none());
    assert_eq!(saved(&loaded), saved(&whole));
    let mut again = game(Wave::CURRENT);
    again
        .restore_snapshot(
            &serde_json::from_value(saved(&loaded)).unwrap(),
            |_| Ok(bare(Wave::CURRENT)),
        )
        .unwrap();
    assert_eq!(saved(&again), saved(&loaded));
}

/// A campaign of an earlier release neither offers nor runs a takedown. Why:
/// released saves replay unchanged. How: ask a 0.209.0 world to do it.
#[test]
fn an_earlier_campaign_refuses_the_job() {
    let mut w = game(Wave::of_release("0.209.0").unwrap());
    let before = saved(&w);
    assert_eq!(w.takedowns().count(), 0);
    let error = w
        .construct_for(
            CHAIR,
            PLAN,
            &BTreeMap::new(),
            &data().recipe_catalog().unwrap(),
            100,
        )
        .unwrap_err();
    assert_eq!(error.to_string(), "unsupported construction");
    assert_eq!(saved(&w), before);
}
