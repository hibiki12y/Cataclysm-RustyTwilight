use super::*;
use crate::{
    overmap::{LevelCoord, RegionCoord, Vertical},
    Calendar,
};

const JOB: &str = "MISSION_BEGGAR_2_PERMISSION";
const DAVE: &str = "refugee_beggar2";
const WEST: Point = Point { x: 25, y: 38 };
const EAST: Point = Point { x: 45, y: 38 };
const STAIRS: Point = Point { x: 24, y: 37 };
const DOOR: Point = Point { x: 26, y: 41 };
type Area = Building<'static>;

fn start() -> (World<'static>, Vec<Area>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_roof_permission(Some(JOB), &d.data, &d.maps, 42)
        .unwrap()
        .with_mission_chains(JOB, None, &d.data, &d.maps, 42)
        .unwrap();
    assert_eq!(owner.as_deref(), Some(DAVE));
    let route = Building::mission_route(&d.data, &d.maps, &rules, JOB, 42).unwrap();
    assert_eq!(
        route.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["evac_center_19", "evac_center_8"]
    );
    let mut w = base(&rules, DAVE);
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_settlement(Calendar::new(15, 12, 30).unwrap())
        .unwrap();
    (w, route)
}

fn visit(w: &mut World<'static>, route: &[Area], n: usize) {
    let b = &route[n - 1];
    let zone = RegionCoord::new(n as i32, 0).zone_id();
    let fresh = w.zone_map(&zone).is_none().then(|| b.fresh(0).unwrap());
    w.enter_zone_at(&zone, fresh, b.gate(Direction::West).unwrap())
        .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

fn resume(w: &World<'static>, route: &[Area], initial: &World<'static>) -> World<'static> {
    let mut copy = initial.clone();
    let bytes = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    copy.restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |zone| {
        let at = LevelCoord::from_zone_id(zone).unwrap();
        route[at.region.x as usize - 1].fresh(at.z)
    })
    .unwrap();
    assert_eq!(
        serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
        bytes
    );
    copy.validate_layered_zones().unwrap();
    copy
}

fn roof(w: &mut World<'static>, b: &Area) {
    assert!(w.walking_route(STAIRS).is_some());
    w.player = STAIRS;
    b.travel(w, Vertical::Up).unwrap();
    w.populate_residents(b.sections(1), 42).unwrap();
    assert_eq!(w.player(), STAIRS);
}

fn verify(w: &World<'_>, broken: bool) {
    let ground = w.zone_map(&RegionCoord::new(2, 0).zone_id()).unwrap();
    for map in [ground, w.map()] {
        assert_eq!(
            map.at(WEST).unwrap().terrain.id,
            if broken {
                "t_mdoor_frame"
            } else {
                "t_door_metal_c"
            }
        );
        assert_eq!(map.at(EAST).unwrap().terrain.id, "t_door_metal_c");
    }
    let map = w.map();
    let name = |x, y| {
        map.at(Point { x, y })
            .unwrap()
            .furniture
            .map(|f| f.id.as_str())
    };
    assert_eq!(name(26, 41), Some("f_cardboard_door"));
    assert_eq!(name(24, 41), Some("f_cardboard_wall"));
    assert_eq!(name(25, 42), Some("f_cardboard_floor"));
    assert_eq!(name(27, 42), Some("f_cardboard_box"));
    assert_eq!(name(27, 45), Some("f_floor_mattress"));
    assert_eq!(map.overhead.len(), 36);
    for y in 40..46 {
        for x in 24..30 {
            let p = Point { x, y };
            let tile = map.overhead_at(p).unwrap();
            assert_eq!(tile.terrain.id, "t_open_air");
            assert_eq!(tile.furniture.unwrap().id, "f_cardboard_roof");
            assert!(w.sheltered(p));
        }
    }
    assert!(map.overhead_at(Point { x: 25, y: 46 }).is_none());
    assert!(w.walking_route(Point { x: 26, y: 42 }).is_some());
    assert!(map.at(Point { x: 21, y: 36 }).unwrap().furniture.is_none());
    for template in ["evac_merchant", DAVE] {
        assert_eq!(w.npcs().filter(|n| n.template == template).count(), 1);
    }
}

/// Agree at the shop, then tell Dave. Try both a fresh site and one with
/// smashed doors, and reload during each phase to catch premature work.
#[test]
fn roof_permission_reports_once_and_preserves_both_broken_doorways() {
    let (initial, route) = start();
    for visited in [false, true] {
        let mut w = initial.clone();
        w.interact_npc(1, NpcAction::Accept).unwrap();
        assert!(w.interact_npc(1, report()).is_err());
        visit(&mut w, &route, 1);
        solve(&mut w);
        let mut w = resume(&w, &route, &initial);
        assert_eq!(
            w.mission_variables().unwrap().player["npctalk_var_mission_Dave_Permission"],
            "yes"
        );
        if visited {
            visit(&mut w, &route, 2);
            assert!(w.walking_route(STAIRS).is_none());
            for p in [WEST, EAST] {
                assert_eq!(w.map().at(p).unwrap().terrain.id, "t_door_metal_locked");
            }
            assert!(w.bash_with_force(WEST, 250).unwrap());
            roof(&mut w, &route[1]);
            assert!(w.map().overhead.is_empty());
            assert!(w.map().at(DOOR).unwrap().furniture.is_none());
            assert_eq!(w.map().at(EAST).unwrap().terrain.id, "t_door_metal_locked");
            assert!(w.bash_with_force(WEST, 250).unwrap());
            w = resume(&w, &route, &initial);
            route[1].travel(&mut w, Vertical::Down).unwrap();
        }
        w.enter_zone("valley", None).unwrap();
        assert_ne!(w.npc_topic(1).unwrap(), "TALK_DINODAVE_1");
        let reply = w.interact_npc(1, report()).unwrap();
        let greetings = &initial.community.as_ref().unwrap().data.0.greetings;
        assert_eq!(reply.message, greetings["TALK_REFUGEE_BEGGAR_2_PERMISSION"]);
        let mission = w.mission_definition(JOB).unwrap();
        let original = data().data.community_catalog().unwrap();
        assert_eq!(
            mission.mission_line(crate::community::MissionTopic::Success),
            Some(original.missions()[JOB].success.as_str())
        );
        assert_ne!(mission.success, reply.message);
        let mut w = resume(&w, &route, &initial);
        assert_eq!(w.npc_topic(1).unwrap(), "TALK_DINODAVE_1");
        assert_eq!(
            w.talk_npc(1).unwrap().greeting,
            greetings["TALK_DINODAVE_1"]
        );
        assert!(w.interact_npc(1, report()).is_err());
        let vars = &w.mission_variables().unwrap().player;
        assert_eq!(vars["npctalk_var_dave_castle_stage"], "1");
        assert_eq!(
            vars["npctalk_var_counter_refugee_center_refugee_happiness"],
            "1"
        );
        visit(&mut w, &route, 2);
        roof(&mut w, &route[1]);
        verify(&w, visited);
        let w = resume(&w, &route, &initial);
        verify(&w, visited);
    }
}

/// The permission speaker and its exact successful finish are required.
/// A direct merchant delivery must keep the two stairwells locked.
#[test]
fn roof_permission_requires_both_source_dialogues() {
    let d = data();
    let mut rules = d.data.community_catalog().unwrap().clone();
    assert!(rules
        .clone()
        .with_roof_permission(Some("MISSION_FREE_MERCHANTS_EVAC_4"), &d.data, &d.maps, 42)
        .unwrap()
        .permission_region()
        .is_none());
    for topic in [
        "TALK_FREE_MERCHANTS_MERCHANT_DavePermission3",
        "TALK_REFUGEE_BEGGAR_2_PERMISSION",
    ] {
        let effects = &mut std::sync::Arc::make_mut(&mut rules.0).roof_effects;
        let original = effects.remove(topic).unwrap();
        assert!(rules
            .clone()
            .with_roof_permission(Some(JOB), &d.data, &d.maps, 42)
            .is_err());
        std::sync::Arc::make_mut(&mut rules.0)
            .roof_effects
            .insert(topic.into(), original);
    }
}

/// Coordinate hints on a BN translation never constrain the search.
/// A spare lock anywhere inside the target section must unlock, while
/// another lock a single square across the section edge stays locked.
#[test]
fn roof_permission_translates_the_section_and_stops_at_its_edge() {
    let (initial, route) = start();
    let center = &route[1];
    let work = &initial.mission_definition(JOB).unwrap().site.worksites;
    for z in [0, 1] {
        let site = &work[z as usize];
        let section = center
            .sections(z)
            .unwrap()
            .iter()
            .find(|s| s.map == site.map)
            .unwrap();
        let mut floor = center.fresh(z).unwrap();
        let inside = section.translate(Point { x: 0, y: 2 }).unwrap();
        let outside = inside.neighbor(Direction::West).unwrap();
        for at in [inside, outside] {
            let mut cell = floor.map.at(at).unwrap();
            cell.terrain = data().data.terrain("t_door_metal_locked").unwrap();
            floor.map.rebuild_tile(at, cell);
        }
        site.paint(&mut floor.map, section, None).unwrap();
        assert_eq!(floor.map.at(inside).unwrap().terrain.id, "t_door_metal_c");
        assert_eq!(
            floor.map.at(outside).unwrap().terrain.id,
            "t_door_metal_locked"
        );
    }
}

const SMALL: &str = "MISSION_BEGGAR_2_BOX_SMALL";
const LARGE: &str = "MISSION_BEGGAR_2_BOX_LARGE";
const HAPPY: &str = "npctalk_var_general_recruit_dave_happy";

fn shopping(id: &str) -> (World<'static>, Vec<Area>) {
    let d = data();
    let (rules, owner) = d
        .data
        .community_catalog()
        .unwrap()
        .clone()
        .with_dave_permission_offer(Some(id), &d.data, &d.maps, 42)
        .unwrap()
        .with_mission_chains(id, None, &d.data, &d.maps, 42)
        .unwrap();
    assert_eq!(owner.as_deref(), Some(DAVE));
    assert_eq!(rules.missions()[LARGE].followup, None);
    let route = Building::mission_route(&d.data, &d.maps, &rules, id, 42).unwrap();
    assert_eq!(
        route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        ["evac_center_19", "evac_center_8"]
    );
    let mut w = base(&rules, DAVE);
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_settlement(Calendar::new(15, 12, 30).unwrap())
        .unwrap();
    (w, route)
}

fn deliver(w: &mut World<'static>, item: &str, count: u32) {
    use crate::community::DaveReply;
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(w.dave_dialogue(1).is_none());
    assert!(w.interact_npc(1, NpcAction::Dave(DaveReply::Ask)).is_err());
    assert!(w.interact_npc(1, report()).is_err());
    w.place_item_by_id(Point { x: 1, y: 1 }, item, count)
        .unwrap();
    w.interact_npc(1, report()).unwrap();
}

/// Finish the five real deliveries, decline once, then try each promise.
/// A resumed game must still require the merchant and produce only one home.
#[test]
fn dave_permission_offer_follows_the_list_only_after_a_promise() {
    use crate::community::{DaveReply::*, Duty, QuestStatus};
    let (initial, route) = shopping(SMALL);
    let mut w = initial.clone();
    for (item, count) in [
        ("box_small", 40),
        ("duct_tape", 1),
        ("box_medium", 10),
        ("plastic_sheet", 10),
        ("box_large", 5),
    ] {
        deliver(&mut w, item, count);
    }
    let mut w = resume(&w, &route, &initial);
    let finished = w.npc(1).unwrap();
    assert_eq!(finished.completed.len(), 5);
    assert_eq!(finished.quest.as_ref().unwrap().id, LARGE);
    assert_eq!(
        finished.quest.as_ref().unwrap().status,
        QuestStatus::Completed
    );
    assert!(!w.mission_variables().unwrap().player.contains_key(HAPPY));
    assert!(w.interact_npc(1, NpcAction::Accept).is_err());
    assert!(w.interact_npc(1, NpcAction::Dave(Promise)).is_err());
    w.interact_npc(1, NpcAction::Dave(Ask)).unwrap();
    assert_eq!(w.mission_variables().unwrap().player[HAPPY], "yes");
    assert_eq!(
        w.dave_dialogue(1).unwrap().topic,
        "TALK_REFUGEE_BEGGAR_2_JOBSDONE"
    );
    w.interact_npc(1, NpcAction::Dave(Decline)).unwrap();
    assert!(w.interact_npc(1, NpcAction::Dave(Promise)).is_err());
    w.interact_npc(1, NpcAction::Dave(Ask)).unwrap();
    for invite in [false, true] {
        let mut w = resume(&w, &route, &initial);
        if invite {
            w.interact_npc(1, NpcAction::Dave(Invite)).unwrap();
            assert_eq!(
                w.dave_dialogue(1).unwrap().topic,
                "TALK_REFUGEE_BEGGAR_2_JOIN"
            );
            assert_ne!(w.npc(1).unwrap().duty, Duty::Follow);
            assert!(w.interact_npc(1, NpcAction::Dave(Invite)).is_err());
        }
        w.interact_npc(1, NpcAction::Dave(Promise)).unwrap();
        let mut w = resume(&w, &route, &initial);
        let q = w.npc(1).unwrap().quest.as_ref().unwrap();
        assert_eq!(q.id, JOB);
        assert_eq!(q.status, QuestStatus::Active);
        assert!(w.interact_npc(1, NpcAction::Dave(Promise)).is_err());
        assert!(w.interact_npc(1, report()).is_err());
        visit(&mut w, &route, 1);
        solve(&mut w);
        w.enter_zone("valley", None).unwrap();
        w.interact_npc(1, report()).unwrap();
        let mut w = resume(&w, &route, &initial);
        assert_eq!(w.npc_topic(1).unwrap(), "TALK_DINODAVE_1");
        assert!(w.dave_dialogue(1).is_none());
        assert!(w.interact_npc(1, NpcAction::Dave(Ask)).is_err());
        assert_eq!(w.npc(1).unwrap().completed.len(), 6);
        visit(&mut w, &route, 2);
        roof(&mut w, &route[1]);
        verify(&w, false);
    }
}

/// Dave stays behind when the others have already left. Check both the
/// conditional line and an attempt to force the now hidden invitation.
#[test]
fn dave_permission_offer_hides_join_and_rejects_missing_history() {
    use crate::community::DaveReply::*;
    let (mut initial, route) = shopping(LARGE);
    initial
        .community
        .as_mut()
        .unwrap()
        .state
        .events
        .as_mut()
        .unwrap()
        .variables
        .player
        .insert(
            "npctalk_var_general_recruit_beggars_recruited".into(),
            "yes".into(),
        );
    let mut w = initial.clone();
    deliver(&mut w, "box_large", 5);
    w.interact_npc(1, NpcAction::Dave(Ask)).unwrap();
    let mut w = resume(&w, &route, &initial);
    let scene = w.dave_dialogue(1).unwrap();
    assert!(scene.greeting.contains("the others have left"));
    assert_eq!(
        scene.replies.iter().map(|r| r.0).collect::<Vec<_>>(),
        [Promise, Decline]
    );
    assert!(w.interact_npc(1, NpcAction::Dave(Invite)).is_err());
    w.interact_npc(1, NpcAction::Dave(Promise)).unwrap();
    let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let events = &mut bad["community"]["events"];
    events["history"].as_array_mut().unwrap().remove(2);
    events["variables"]["player"]
        .as_object_mut()
        .unwrap()
        .remove(HAPPY);
    let mut copy = initial.clone();
    assert!(copy
        .restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
        .is_err());
}
