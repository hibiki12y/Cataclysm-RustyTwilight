//! Animals and monsters that bear young or lay eggs, through the public world.
use crt_core::{Catalog, MapSpec, Point, Wave, World, WorldSnapshot};
use serde_json::{json, Value};
use std::sync::OnceLock;

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","move_cost":2,"symbol":".","flags":"TRANSPARENT"},
                {"type":"material","id":"flesh","rotting":true,"chip_resist":1},
                {"type":"MONSTER","id":"mite","material":"flesh","weight":"1 g","hp":2,"speed":0,"flags":["IMMOBILE"]},
                // An hour between dates: no ANIMAL, so no scaling.
                {"type":"MONSTER","id":"queen","copy-from":"mite",
                 "reproduction":{"baby_monster":"mite","baby_count":1,"baby_timer":"1 h"}}
            ])
            .to_string(),
        )
        .unwrap()
    })
}

fn empty() -> World<'static> {
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".......";7],"fill_ter":"t_dirt"})).unwrap();
    World::new(spec.build(data()).unwrap(), Point { x: 0, y: 0 }).unwrap()
}

fn nest(seed: u64, wave: Wave) -> World<'static> {
    let mut w = empty();
    w.enable_wave(wave).unwrap();
    w.enable_lifecycle(seed).unwrap();
    w.spawn_monster(Point { x: 3, y: 3 }, "queen").unwrap();
    w
}

fn save(w: &World<'_>) -> Value {
    serde_json::to_value(w.snapshot().unwrap()).unwrap()
}

fn load(mut fresh: World<'static>, saved: Value) -> World<'static> {
    let saved: WorldSnapshot = serde_json::from_value(saved).unwrap();
    fresh.restore_snapshot(&saved, |_| Ok(empty())).unwrap();
    fresh
}

/// Wait past the first midnight, 16 hours after the start, in two halves with
/// a save between them. The hourly dates since the start are walked there, and
/// the run that was loaded in the middle saves the same as the run that was not.
#[test]
fn a_wait_over_midnight_is_the_same_after_a_load() {
    let half = 8 * 3600 * 100;
    let mut born = 0;
    for seed in 0..8 {
        let mut w = nest(seed, Wave::CURRENT);
        w.advance_time(half - 100).unwrap();
        assert_eq!(w.monsters().len(), 1);
        let mut back = load(nest(seed, Wave::CURRENT), save(&w));
        w.advance_time(half + 200).unwrap();
        back.advance_time(half + 200).unwrap();
        assert_eq!(save(&back), save(&w));
        born += w.monsters().len() - 1;
    }
    assert!(born > 0);
}

/// The same wait in a campaign of 0.209.0 bears nothing and writes no date.
#[test]
fn an_earlier_release_waits_without_young() {
    let wave = Wave::of_release("0.209.0").unwrap();
    for seed in 0..4 {
        let mut w = nest(seed, wave);
        w.advance_time(17 * 3600 * 100).unwrap();
        assert_eq!(w.monsters().len(), 1);
        assert!(save(&w)["features"].get("breeding").is_none());
    }
}
