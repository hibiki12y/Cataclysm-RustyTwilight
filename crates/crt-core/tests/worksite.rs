//! Jobs on a neighbouring square, as a client uses them, with the real data.

use std::{path::Path, sync::OnceLock};

use crt_core::{work::WorkEnd, Calendar, Catalog, MapSpec, Point, Survivor, Wave, World};
use serde_json::{json, Value};

const HOME: Point = Point { x: 1, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        Catalog::load(&root).unwrap()
    })
}

/// A yard with one trunk east of the survivor.
fn yard() -> World<'static> {
    let map: MapSpec = serde_json::from_value(json!({
        "rows": ["......", "..=...", "......"],
        "fill_ter": "t_dirt",
        "terrain": {"=": "t_trunk"},
    }))
    .unwrap();
    let mut world = World::new(map.build(data()).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data())).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world
}

fn saved(world: &World<'_>) -> Value {
    serde_json::to_value(world.snapshot().unwrap()).unwrap()
}

/// Checks that a menu finds the split of a trunk with an axe and that a game
/// saved in the middle of it goes on to BN's 98114 moves and leaves dirt.
/// How: offers, start, save as JSON text, restore in a fresh game, continue.
#[test]
fn a_split_trunk_goes_on_after_a_reload() {
    let mut world = yard();
    let ax = data().item_kind("ax").unwrap();
    world.give_starting_item(ax).unwrap();
    let offer = world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "chop_logs")
        .unwrap();
    assert_eq!(offer.job.name, ("통나무 쪼개기", "Split trunk"));
    let report = world.start_work("chop_logs", offer.order, 50_000).unwrap();
    assert_eq!((report.moves, report.end), (50_000, WorkEnd::Spent));

    let text = serde_json::to_string(&world.snapshot().unwrap()).unwrap();
    let mut copy = yard();
    copy.restore_snapshot(&serde_json::from_str(&text).unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(saved(&copy), saved(&world));
    let report = copy.continue_work(100_000).unwrap();
    assert_eq!((report.moves, report.end), (48_114, WorkEnd::Finished));
    assert!(copy.current_work().is_none());
    let trunk = copy.nearby_offers();
    assert!(trunk.iter().all(|o| o.job.id != "chop_logs"));
}
