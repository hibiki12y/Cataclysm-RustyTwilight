//! Dig a pit with the shipped BN data through the public calls of a client.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Answer, Target, WorkEnd},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::json;

const HERE: Point = Point { x: 1, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    })
}

fn yard() -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["...", "...", "..."],
        "fill_ter": "t_dirt"
    }))
    .unwrap();
    let mut world = World::new(map.build(data()).unwrap(), HERE).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world
}

/// Why: a client finds the job in the menu, answers where the soil goes and
/// keeps half-done digging in its save. How: take the line under the feet,
/// work a part, restore the snapshot into a new world and finish there.
#[test]
fn a_saved_pit_is_finished_after_the_load() {
    let mut world = yard();
    let shovel = data().item_kind("shovel").unwrap();
    world.give_starting_item(shovel).unwrap();
    let mut order = world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "dig_pit" && o.order.target == Target::Square(HERE))
        .unwrap()
        .order;
    order.answer = Answer::Amount(3);
    let report = world.start_work("dig_pit", order, 30_000).unwrap();
    assert_eq!(report.end, WorkEnd::Spent);

    let saved = world.snapshot().unwrap();
    let mut loaded = yard();
    loaded.restore_snapshot(&saved, |_| unreachable!()).unwrap();
    let report = loaded.continue_work(u32::MAX).unwrap();
    assert_eq!(report.end, WorkEnd::Finished);
    assert!(loaded.current_work().is_none());
}
