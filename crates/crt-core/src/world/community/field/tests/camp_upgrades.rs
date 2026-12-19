use super::*;
use crate::overmap::RegionCoord;

const SHOVEL: &str = "MISSION_BUILD_CAMP_5";
const SMOKER: &str = "MISSION_BUILD_CAMP_6";
const TRADE: &str = "npctalk_var_dialogue_trade_smoked_meat_tradeable";

fn start(id: &str) -> (World<'static>, Building<'static>) {
    let d = data();
    let source = d.data.community_catalog().unwrap().clone();
    let (rules, owner) = source
        .with_camp_upgrades(Some(id), &d.data, &d.maps)
        .unwrap()
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    assert_eq!(owner.as_deref(), Some("NPC_homeless_broker"));
    let mut route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
    assert_eq!(route.len(), 1);
    let camp = route.pop().unwrap();
    assert_eq!(camp.id, "homelesscamp");
    let mut initial = base(&rules, owner.as_deref().unwrap());
    initial.enable_mission_events(None).unwrap();
    initial.enable_mission_rewards().unwrap();
    initial.enable_settlement(Default::default()).unwrap();
    (initial, camp)
}

fn enter(w: &mut World<'static>, camp: &Building<'static>) {
    let zone = RegionCoord::new(1, 0).zone_id();
    let new = w.zone_map(&zone).is_none().then(|| camp.fresh(0).unwrap());
    w.enter_zone_at(&zone, new, camp.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(camp.sections(0), 42).unwrap();
}

fn check(w: &World<'_>, door: Option<&str>, smoker: bool) {
    let map = w.zone_map(&Building::REGION.zone_id()).unwrap();
    let section = map.section.as_ref().unwrap();
    assert_eq!(section.map, "homelesscamp");
    let tile = |x, y| {
        let at = section.translate(Point { x, y }).unwrap();
        let c = map.at(at).unwrap();
        (c.terrain.id.as_str(), c.furniture.map(|f| f.id.as_str()))
    };
    let built = door.is_some();
    assert_eq!(
        tile(2, 7),
        (if built { "t_pit_shallow" } else { "t_dirt" }, None)
    );
    assert_eq!(tile(3, 7), (door.unwrap_or("t_grass"), None));
    for x in [2, 3] {
        assert_eq!(
            tile(x, 8),
            (if built { "t_wall_wood" } else { "t_grass" }, None)
        );
    }
    assert_eq!(
        tile(14, 19),
        if smoker {
            ("t_dirt", Some("f_kiln_empty"))
        } else {
            ("t_shrub", None)
        }
    );
    assert_eq!(
        tile(15, 19),
        if smoker {
            ("t_dirt", Some("f_smoking_rack"))
        } else {
            ("t_grass", None)
        }
    );
}

fn hand_in(w: &mut World<'_>, mission: &str, item: &str, credit: u32) {
    let bytes = |w: &World<'_>| serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert_eq!(w.npc_quest(1).unwrap().id, mission);
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let before = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), before);
    let id = w.place_single_by_id(Point { x: 1, y: 1 }, item).unwrap();
    assert_eq!(w.item_id(w.instance(id).unwrap().kind), item);
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.completed.as_deref(), Some(mission));
    assert_eq!(reward.credit, credit);
    assert!(w.instance(id).is_none());
    let paid = bytes(w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes(w), paid);
}

/// Visit first and then deliver both real items. The second upgrade must
/// preserve a door opened and a different work site changed after the first.
#[test]
fn camp_upgrades_reuse_one_parked_map_and_preserve_work_across_both_reports() {
    let (initial, camp) = start(SHOVEL);
    let mut w = initial.clone();
    enter(&mut w, &camp);
    check(&w, None, false);
    w.enter_zone("valley", None).unwrap();
    let mut w = restore(&w, &camp, &initial);
    hand_in(&mut w, SHOVEL, "shovel", 2500);
    check(&w, Some("t_door_c"), false);
    let mut w = restore(&w, &camp, &initial);
    enter(&mut w, &camp);
    let pos = |x, y| {
        camp.sections(0).unwrap()[0]
            .translate(Point { x, y })
            .unwrap()
    };
    assert!(w.map.change_door(pos(3, 7), true));
    for at in [pos(14, 19), pos(13, 19)] {
        let mut cell = w.map().at(at).unwrap();
        cell.furniture = Some(data().data.furniture("f_chair").unwrap());
        w.edit_site(at, cell);
    }
    w.enter_zone("valley", None).unwrap();
    let mut w = restore(&w, &camp, &initial);
    hand_in(&mut w, SMOKER, "char_smoker", 7500);
    check(&w, Some("t_door_o"), true);
    let mut w = restore(&w, &camp, &initial);
    assert_eq!(w.mission_variables().unwrap().residents[&1][TRADE], "yes");
    enter(&mut w, &camp);
    let w = restore(&w, &camp, &initial);
    check(&w, Some("t_door_o"), true);
    assert_eq!(
        w.map().at(pos(13, 19)).unwrap().furniture.unwrap().id,
        "f_chair"
    );
}

/// Complete before travelling and reload in the shelter. Starting directly
/// with the smoker can only enable the kiln and rack, even after a revisit.
#[test]
fn camp_upgrades_can_precede_the_first_visit_without_granting_skipped_work() {
    for id in [SHOVEL, SMOKER] {
        let (initial, camp) = start(id);
        let mut w = initial.clone();
        if id == SHOVEL {
            hand_in(&mut w, SHOVEL, "shovel", 2500);
        }
        hand_in(
            &mut w,
            SMOKER,
            "char_smoker",
            if id == SHOVEL { 7500 } else { 5000 },
        );
        assert!(w.zone_map(&Building::REGION.zone_id()).is_none());
        let mut w = restore(&w, &camp, &initial);
        enter(&mut w, &camp);
        check(
            &restore(&w, &camp, &initial),
            (id == SHOVEL).then_some("t_door_c"),
            true,
        );
    }
}

/// Refuse the wrong nested footprint before any exchange. An independent
/// smoker start never has to decode a skipped, malformed latrine update.
#[test]
fn camp_upgrades_validate_only_the_selected_chain() {
    let d = data();
    let mut rules = d.data.community_catalog().unwrap().clone();
    let first = std::sync::Arc::make_mut(&mut rules.0)
        .missions
        .get_mut(SHOVEL)
        .unwrap();
    first.site.camp_update.as_mut().unwrap()["place_nested"][0]["x"] = json!(1);
    assert!(rules
        .clone()
        .with_camp_upgrades(Some(SHOVEL), &d.data, &d.maps)
        .is_err());
    assert!(rules
        .with_camp_upgrades(Some(SMOKER), &d.data, &d.maps)
        .is_ok());
}

fn deliver_materials(w: &mut World<'_>, item: &str, count: u32, credit: u32) {
    let at = Point { x: 1, y: 1 };
    w.interact_npc(1, NpcAction::Accept).unwrap();
    w.place_item_by_id(at, item, count - 1).unwrap();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(bytes, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    let id = w.place_single_by_id(at, item).unwrap();
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, credit);
    assert!(w.instance(id).is_none());
}

/// Rebuild the fence in order. Three shared cells turn from planks into
/// the palisade. The open gate must survive the next three reports.
#[test]
fn camp_upgrades_follow_the_wooden_walls_with_a_working_pulley() {
    let (initial, camp) = start("MISSION_BUILD_CAMP_1");
    let mut w = initial.clone();
    let zone = Building::REGION.zone_id();
    let pos = |x, y| {
        camp.sections(0).unwrap()[0]
            .translate(Point { x, y })
            .unwrap()
    };
    let terrain = |w: &World<'_>, x, y| {
        w.zone_map(&zone)
            .unwrap()
            .at(pos(x, y))
            .unwrap()
            .terrain
            .id
            .clone()
    };
    enter(&mut w, &camp);
    w.enter_zone("valley", None).unwrap();
    deliver_materials(&mut w, "2x4", 100, 10_000);
    assert_eq!(terrain(&w, 1, 6), "t_wall_wood");
    assert_eq!(terrain(&w, 1, 12), "t_wall_wood");
    assert_ne!(terrain(&w, 9, 7), "t_wall_wood");
    let mut w = restore(&w, &camp, &initial);
    deliver_materials(&mut w, "2x4", 150, 25_000);
    assert_eq!(terrain(&w, 9, 7), "t_wall_wood");
    assert_eq!(terrain(&w, 1, 12), "t_wall_wood");
    deliver_materials(&mut w, "rope_6", 6, 27_500);
    let mut w = restore(&w, &camp, &initial);
    enter(&mut w, &camp);
    assert_eq!(terrain(&w, 1, 11), "t_palisade");
    for y in 12..=14 {
        assert_eq!(terrain(&w, 1, y), "t_palisade_gate");
    }
    let now = w.elapsed_moves();
    assert!(w.toggle_gate(pos(0, 11)).unwrap());
    assert_eq!(w.elapsed_moves() - now, 1800);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
    assert_eq!(w.player(), pos(2, 12));
    assert!(!w.toggle_gate(pos(2, 11)).unwrap());
    assert_eq!(terrain(&w, 1, 12), "t_palisade_gate");
    assert!(w.toggle_gate(pos(2, 11)).unwrap());
    for _ in 0..2 {
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    }
    w.enter_zone("valley", None).unwrap();
    let mut w = restore(&w, &camp, &initial);
    hand_in(&mut w, "MISSION_BUILD_CAMP_4", "misc_repairkit", 30_000);
    hand_in(&mut w, SHOVEL, "shovel", 32_500);
    hand_in(&mut w, SMOKER, "char_smoker", 37_500);
    let mut w = restore(&w, &camp, &initial);
    enter(&mut w, &camp);
    check(&w, Some("t_door_c"), true);
    assert_eq!(terrain(&w, 1, 6), "t_wall_wood");
    assert_eq!(terrain(&w, 9, 7), "t_wall_wood");
    for y in 12..=14 {
        assert_eq!(terrain(&w, 1, y), "t_palisade_gate_o");
    }
}

/// A start partway through the chain must not construct any skipped wall,
/// even when all work is reported before the first visit to the camp.
#[test]
fn camp_upgrades_do_not_backfill_an_earlier_wall_or_gate() {
    for first in 2..=4 {
        let id = format!("MISSION_BUILD_CAMP_{first}");
        let (initial, camp) = start(&id);
        let mut w = initial.clone();
        let credit = if first == 2 { 15_000 } else { 0 };
        if first == 2 {
            deliver_materials(&mut w, "2x4", 150, credit);
        }
        if first <= 3 {
            deliver_materials(&mut w, "rope_makeshift_6", 6, credit + 2500);
        }
        hand_in(
            &mut w,
            "MISSION_BUILD_CAMP_4",
            "saw",
            if first <= 3 { credit + 5000 } else { 2500 },
        );
        enter(&mut w, &camp);
        let w = restore(&w, &camp, &initial);
        let tile = |x, y| w.map().at(Point { x, y }).unwrap().terrain.id.as_str();
        assert_ne!(tile(1, 6), "t_wall_wood");
        assert_eq!(tile(9, 7) == "t_wall_wood", first == 2);
        assert_eq!(tile(1, 12) == "t_palisade_gate", first <= 3);
        assert_eq!(tile(3, 7), "t_grass");
    }
}

/// The broker's two hunts already lead to distinct fields. A camp added
/// at the end must never place its walls in either hunting ground.
#[test]
fn camp_upgrades_append_one_camp_to_the_broker_hunting_route() {
    let d = data();
    for (id, fields) in [("MISSION_KILL_SLIMES", 2), ("MISSION_HUNT_ANTS", 1)] {
        let (rules, owner) = d
            .data
            .community_catalog()
            .unwrap()
            .clone()
            .with_camp_upgrades(Some(id), &d.data, &d.maps)
            .unwrap()
            .with_mission_chains(id, None, &d.data, &d.maps, 42)
            .unwrap();
        assert_eq!(owner.as_deref(), Some("NPC_homeless_broker"));
        let route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
        assert_eq!(route.len(), fields + 1);
        assert!(route[..fields].iter().all(|b| b.id == "field"));
        assert_eq!(route[fields].id, "homelesscamp");
        assert_eq!(
            rules.missions()[SHOVEL].site.camp_region,
            Some(RegionCoord::new(fields as i32 + 1, 0))
        );
    }
}
