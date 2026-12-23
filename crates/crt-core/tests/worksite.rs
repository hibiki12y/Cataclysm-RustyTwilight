//! Jobs on a neighbouring square, as a client uses them, with the real data.

use std::{path::Path, sync::OnceLock};

use crt_core::{
    work::{Target, WorkEnd, Worker},
    Calendar, Catalog, MapSpec, Point, Survivor, Wave, World,
};
use serde_json::{json, Value};

const HOME: Point = Point { x: 1, y: 1 };

fn data() -> &'static Catalog {
    static DATA: OnceLock<Catalog> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = Catalog::load_for_mission(&root.join("json")).unwrap();
        // For the one spell that makes a resident stronger.
        let magic = root.join("mods/MagicalNights");
        data.load_spells(&magic.join("Spells")).unwrap();
        data.enable_arcana(&magic).unwrap();
        data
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

/// Checks BN `chop_moves` for a blessed resident: BN reads the present
/// strength, so the spell's bonus shortens the split. How: the menu's time for
/// the resident before and after the survivor blesses her.
#[test]
fn a_blessed_resident_splits_faster() {
    let mut world = yard();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_magic(20, &[("bless", 15)]).unwrap();
    world
        .enable_community(data().community_catalog().unwrap())
        .unwrap();
    let beside = Point { x: 3, y: 1 };
    world.spawn_npc("survivor_camper", beside).unwrap();
    world.place_item_by_id(beside, "ax", 1).unwrap();
    let moves = |world: &World<'_>| {
        let trunk = Target::Square(Point { x: 2, y: 1 });
        let offers = world.work_offers(Worker::Resident(1), &trunk);
        let split = offers.iter().find(|o| o.job.id == "chop_logs").unwrap();
        split.plan.clone().unwrap().moves
    };
    let strength = u32::from(world.npc(1).unwrap().strength);
    assert_eq!(moves(&world), (60 - strength) * 20 * 100);
    assert!(world.cast_spell("bless", beside).unwrap().success);
    assert_eq!(moves(&world), (58 - strength) * 20 * 100);
}
