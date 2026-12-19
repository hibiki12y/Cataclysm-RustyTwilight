use super::*;
use crate::overmap::{LevelCoord, Vertical};

const NAILS: &str = "MISSION_LUMBERMILL_GET_6800_NAILS";
const BLANKETS: &str = "MISSION_LUMBERMILL_GET_6_BLANKETS";
const TRADE: &str = "MISSION_LUMBERMILL_SET_TRADE_ROUTE";
const GATE: Point = Point { x: 35, y: 24 };
const EDGE: Point = Point { x: 46, y: 65 };

fn start(id: &str) -> (World<'static>, Building<'static>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_lumbermill_worksites(Some(id), &d.data, &d.maps)
        .unwrap()
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    let [mill, depot]: [_; 2] = Building::mission_route(&d.data, &d.maps, &rules, id, 42)
        .unwrap()
        .try_into()
        .ok()
        .unwrap();
    assert_eq!(mill.id, "Occupied Lumbermill");
    assert_eq!(depot.id, "evac_center_18");
    assert_eq!(mill.sections(0).unwrap().len(), 6);
    assert_eq!(mill.sections(1).unwrap().len(), 4);
    let mut w = base(&rules, owner.as_deref().unwrap());
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_settlement(Default::default()).unwrap();
    (w, mill)
}

fn enter(w: &mut World<'static>, mill: &Building<'static>) {
    let zone = Building::REGION.zone_id();
    let new = w.zone_map(&zone).is_none().then(|| mill.fresh(0).unwrap());
    w.enter_zone_at(&zone, new, mill.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(mill.sections(0), 42).unwrap();
    assert_eq!(
        w.npcs()
            .filter(|n| n.template == "NPC_lumbermill_merchant")
            .count(),
        1
    );
    assert_eq!(
        w.npcs()
            .filter(|n| n.template == "NPC_lumbermill_logger")
            .count(),
        15
    );
    assert!(w
        .walking_route(mill.gate(Direction::East).unwrap())
        .is_some());
}

fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, mill: &Building<'static>, initial: &World<'static>) -> World<'static> {
    let state = bytes(w);
    let mut copy = initial.clone();
    copy.restore_snapshot(
        &serde_json::from_slice::<WorldSnapshot>(&state).unwrap(),
        |zone| mill.fresh(LevelCoord::from_zone_id(zone).unwrap().z),
    )
    .unwrap();
    assert_eq!(bytes(&copy), state);
    copy.validate_layered_zones().unwrap();
    copy
}

fn deliver(w: &mut World<'_>, id: &str, item: &str, stacks: u32, credit: u32) {
    let at = Point { x: 1, y: 1 };
    assert_eq!(w.npc_quest(1).unwrap().id, id);
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.place_item_by_id(at, item, stacks - 1).unwrap();
    let spare = (id == BLANKETS).then(|| w.place_single_by_id(at, "down_blanket").unwrap());
    let before = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), before);
    let last = w.place_single_by_id(at, item).unwrap();
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, credit);
    assert!(w.instance(last).is_none());
    if let Some(spare) = spare {
        assert!(w.instance(spare).is_some());
    }
    let after = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), after);
}

/// Park the mill before reporting. Verify all four perimeter sections,
/// open the new northern gate and keep it open through the bunkhouse work.
#[test]
fn lumbermill_rebuilds_the_visited_perimeter_and_bunkhouse_in_order() {
    let (initial, mill) = start(NAILS);
    let mut w = initial.clone();
    enter(&mut w, &mill);
    assert_eq!(w.map().at(GATE).unwrap().terrain.id, "t_chainfence");
    assert!(!mill.can_travel(&w, Vertical::Up));
    w.enter_zone("valley", None).unwrap();
    let mut w = reload(&w, &mill, &initial);
    deliver(&mut w, NAILS, "nail", 68, 2_000_000);
    let mut w = reload(&w, &mill, &initial);
    enter(&mut w, &mill);
    for x in [0, 47] {
        for y in [24, 48] {
            assert_eq!(
                w.map().at(Point { x, y }).unwrap().terrain.id,
                "t_wall_wood"
            );
        }
    }
    assert_eq!(w.map().at(GATE).unwrap().terrain.id, "t_rdoor_c");
    assert!(w.map.change_door(GATE, true));
    assert!(w
        .map()
        .at(Point { x: 38, y: 64 })
        .unwrap()
        .furniture
        .is_none());
    w.enter_zone("valley", None).unwrap();
    let mut w = reload(&w, &mill, &initial);
    deliver(&mut w, BLANKETS, "blanket", 6, 2_004_000);
    assert_eq!(w.npc_quest(1).unwrap().id, TRADE);
    enter(&mut w, &mill);
    let mut w = reload(&w, &mill, &initial);
    assert_eq!(w.map().at(GATE).unwrap().terrain.id, "t_rdoor_o");
    for y in [64, 66, 68] {
        for x in [38, 44] {
            assert_eq!(
                w.map().at(Point { x, y }).unwrap().furniture.unwrap().id,
                "f_makeshift_bed"
            );
        }
    }
    assert_eq!(
        w.map().at(Point { x: 41, y: 63 }).unwrap().terrain.id,
        "t_door_c"
    );
    assert_eq!(
        w.map().at(Point { x: 42, y: 63 }).unwrap().terrain.id,
        "t_window"
    );
    assert!(w.walking_route(EDGE).is_some());
    w.player = EDGE;
    mill.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(mill.sections(1), 42).unwrap();
    let mut w = reload(&w, &mill, &initial);
    for y in 39..=45 {
        for x in 37..=45 {
            assert_eq!(
                w.map().at(Point { x, y }).unwrap().terrain.id,
                "t_flat_roof"
            );
        }
    }
    assert_eq!(w.elevation(), 1);
    mill.travel(&mut w, Vertical::Down).unwrap();
    let w = reload(&w, &mill, &initial);
    assert_eq!(w.elevation(), 0);
    assert_eq!(w.player().x, 46);
}

/// A late start must not grant a fence upgrade, even when the roof
/// is earned before the first visit and restored from the shelter.
#[test]
fn lumbermill_blankets_alone_build_only_the_two_bunkhouse_layers() {
    let (initial, mill) = start(BLANKETS);
    let mut w = initial.clone();
    deliver(&mut w, BLANKETS, "blanket", 6, 4000);
    assert_eq!(w.visited_zones().count(), 1);
    let mut w = reload(&w, &mill, &initial);
    enter(&mut w, &mill);
    assert_eq!(w.map().at(GATE).unwrap().terrain.id, "t_chainfence");
    w.player = EDGE;
    mill.travel(&mut w, Vertical::Up).unwrap();
    w.populate_residents(mill.sections(1), 42).unwrap();
    let w = reload(&w, &mill, &initial);
    assert_eq!(w.map().at(w.player()).unwrap().terrain.id, "t_flat_roof");
    assert!(mill.can_travel(&w, Vertical::Down));
}

/// Both earlier orders lead to one mill. Reject a misplaced roof before
/// a hand-in, but let the independent merchant writ retain its own route.
#[test]
fn lumbermill_validates_only_the_selected_work_orders() {
    for id in [
        "MISSION_GET_DRIVEBELTS",
        "MISSION_LUMBERMILL_GET_1000_NAILS",
    ] {
        let (w, _) = start(id);
        assert_eq!(w.npc_quest(1).unwrap().id, id);
    }
    let d = data();
    let mut rules = d.data.community_catalog().unwrap().clone();
    let job = std::sync::Arc::make_mut(&mut rules.0)
        .missions
        .get_mut(BLANKETS)
        .unwrap();
    job.site.mill_update.as_mut().unwrap()[1]["place_nested"][0]["x"] = json!(1);
    assert!(rules
        .clone()
        .with_lumbermill_worksites(Some(NAILS), &d.data, &d.maps)
        .is_err());
    assert!(rules
        .with_lumbermill_worksites(Some(TRADE), &d.data, &d.maps)
        .is_ok());
}
