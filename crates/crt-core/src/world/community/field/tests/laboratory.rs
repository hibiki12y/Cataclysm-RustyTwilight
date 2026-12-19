//! Lab expeditions shorten walking and combat only. All floor transitions,
//! generated actors, physical items and resident interactions are real.
use super::*;
use crate::overmap::{LevelCoord, Vertical};

const TRAIN: &str = "MISSION_SCIENCE_REP_4";
const FILES: &str = "MISSION_SCIENCE_REP_5";
const CLEAN: &str = "MISSION_TCL_CLEANUP_1";
const HEAD: &str = "NPC_scientistquestgiver_docmission";
const BOSS: &str = "mon_feral_blackops_boss_bioop";
const DOC: &str = "classified_file_docmission";

fn setup(job: &str) -> (World<'static>, Vec<Building<'static>>) {
    let d = data();
    let (book, giver) = d
        .data
        .community_catalog()
        .unwrap()
        .with_lab_routes(job, None, &d.data, &d.maps, 42)
        .unwrap();
    let route = Building::mission_route(&d.data, &d.maps, &book, job, 42).unwrap();
    let mut w = base(&book, giver.as_deref().unwrap());
    w.enable_settlement(Default::default()).unwrap();
    w.enable_mission_events(None).unwrap();
    w.enable_mission_rewards().unwrap();
    (w, route)
}

fn reload(w: &World<'_>, initial: &World<'static>, b: &Building<'static>) -> World<'static> {
    let state = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    let mut out = initial.clone();
    out.restore_snapshot(
        &serde_json::from_slice::<WorldSnapshot>(&state).unwrap(),
        |zone| b.fresh(LevelCoord::from_zone_id(zone).unwrap().z),
    )
    .unwrap();
    out.validate_layered_zones().unwrap();
    out.validate_resident_zones().unwrap();
    assert_eq!(serde_json::to_vec(&out.snapshot().unwrap()).unwrap(), state);
    out
}

fn enter(w: &mut World<'static>, b: &Building<'static>) {
    assert!(!b.available(w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(b.available(w));
    w.enter_zone_at(
        &Building::REGION.zone_id(),
        Some(b.fresh(0).unwrap()),
        b.gate(Direction::West).unwrap(),
    )
    .unwrap();
    w.populate_residents(b.sections(0), 42).unwrap();
}

fn change(w: &mut World<'static>, b: &Building<'static>, dir: Vertical) {
    if !b.can_travel(w, dir) {
        let map = w.map();
        w.player = (0..map.height())
            .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
            .find(|&p| dir.available(map.at(p).unwrap()) && w.npc_square_free(p))
            .unwrap_or_else(|| panic!("no {dir:?} staircase at {:?}", w.level_coord()));
    }
    let before = w.elapsed_moves();
    b.travel(w, dir).unwrap();
    assert!(w.elapsed_moves() > before);
    w.populate_residents(b.sections(w.level_coord().unwrap().z), 42)
        .unwrap();
}

fn kill(w: &mut World<'_>, name: &str) -> Point {
    let index = w
        .monsters()
        .iter()
        .position(|m| m.kind.id() == name)
        .unwrap();
    let at = w.monsters()[index].position;
    assert!(w.kill_monster(index));
    at
}

fn ground(w: &World<'_>, kind: &str) -> Vec<(u64, Point)> {
    w.instances()
        .filter(|i| w.item_id(i.kind) == kind)
        .filter_map(|i| Some((i.id, i.position?)))
        .collect()
}

/// A lift only departs next to its live control, and the foreman alone
/// drops the real map. Check both ends and reload before handing it in.
#[test]
fn lab_routes_lift_and_foreman_unlock_the_station() {
    let (initial, route) = setup(TRAIN);
    assert_eq!(route.len(), 2);
    let b = &route[0];
    let mut w = initial.clone();
    enter(&mut w, b);
    assert!(!route[1].available(&w));
    w.player = Point { x: 18, y: 19 };
    assert!(!b.can_travel(&w, Vertical::Down));
    w.player = Point { x: 16, y: 21 };
    assert!(!b.can_travel(&w, Vertical::Up));
    change(&mut w, b, Vertical::Down);
    assert_eq!(w.level_coord().unwrap().z, -2);
    assert_eq!(w.player(), Point { x: 40, y: 21 });
    let mut w = reload(&w, &initial, b);
    kill(&mut w, "mon_zombie_supply_sergeant");
    assert!(ground(&w, "labmap_mission").is_empty());
    let at = kill(&mut w, "mon_zombie_foreman");
    let mut w = reload(&w, &initial, b);
    let found = ground(&w, "labmap_mission");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, at);
    approach(&mut w, at);
    assert!(matches!(
        w.apply(Action::Pickup(found[0].0)),
        Outcome::PickedUp(_)
    ));
    w.player = Point { x: 40, y: 21 };
    change(&mut w, b, Vertical::Up);
    assert_eq!(w.player(), Point { x: 16, y: 21 });
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(TRAIN)
    );
    let mut w = reload(&w, &initial, b);
    assert_eq!(w.npc_quest(1).unwrap().id, FILES);
    assert!(!route[1].available(&w));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    assert!(route[1].available(&w));
    assert!(w.interact_npc(1, report()).is_err());
}

/// Walk the security stairs, check the rotated holdout and locked file,
/// then return with one cleanup reward. Reload each side of the kill.
#[test]
fn lab_routes_scientist_rewards_the_real_target_once() {
    let (initial, route) = setup(FILES);
    let b = &route[0];
    let mut w = initial.clone();
    enter(&mut w, b);
    for _ in 0..4 {
        change(&mut w, b, Vertical::Down);
    }
    let mut w = reload(&w, &initial, b);
    let staff = w
        .npcs()
        .filter(|n| n.faction == "tcl_holdouts")
        .collect::<Vec<_>>();
    assert_eq!(staff.len(), 4);
    let id = staff.iter().find(|n| n.template == HEAD).unwrap().id;
    assert_eq!(w.npc_quest(id).unwrap().id, CLEAN);
    let files = ground(&w, DOC);
    assert_eq!(files.len(), 1);
    let (locked, p) = files[0];
    assert_eq!(p, Point { x: 62, y: 11 });
    assert_eq!(w.map().faction_owner(p), Some("tcl_holdouts"));
    assert_eq!(w.map().faction_owner(Point { x: 0, y: 0 }), None);
    assert_eq!(
        w.map()
            .initial_traps()
            .iter()
            .filter(|t| t.id == "tr_cot")
            .count(),
        4
    );
    assert!(w
        .map()
        .at(p)
        .unwrap()
        .furniture
        .unwrap()
        .flags
        .contains("SEALED"));
    assert!(!matches!(w.pickup_preview(locked), Outcome::PickedUp(_)));
    let at = Point { x: 64, y: 13 };
    assert!(!w.in_talking_range(w.npc(id).unwrap()));
    assert!(w.npc_square_free(at));
    w.player = at;
    assert!(w.in_talking_range(w.npc(id).unwrap()));
    let greeting = w.talk_npc(id).unwrap();
    assert!(greeting.offer.unwrap().contains("security zone"));
    let cards = w.interact_npc(id, NpcAction::Accept).unwrap().received;
    assert_eq!(cards.len(), 3);
    for card in cards {
        assert_eq!(w.item_id(w.instance(card).unwrap().kind), "id_science");
        assert!(matches!(
            w.apply(Action::Pickup(card)),
            Outcome::PickedUp(_)
        ));
    }
    assert!(w.interact_npc(id, report()).is_err());
    change(&mut w, b, Vertical::Down);
    let mut w = reload(&w, &initial, b);
    assert_eq!(w.level_coord().unwrap().z, -5);
    assert!(!w.quest_ready(id));
    kill(&mut w, BOSS);
    let mut w = reload(&w, &initial, b);
    change(&mut w, b, Vertical::Up);
    w.player = at;
    let result = w.interact_npc(id, report()).unwrap();
    assert_eq!(result.completed.as_deref(), Some(CLEAN));
    assert_eq!(result.received.len(), 1);
    let reward = result.received[0];
    assert_ne!(reward, locked);
    assert_eq!(w.item_id(w.instance(reward).unwrap().kind), DOC);
    assert!(matches!(
        w.apply(Action::Pickup(reward)),
        Outcome::PickedUp(_)
    ));
    let mut w = reload(&w, &initial, b);
    assert!(w.interact_npc(id, report()).is_err());
    assert!(w
        .talk_npc(id)
        .unwrap()
        .greeting
        .contains("most dangerous threat"));
    let vars = &w.mission_variables().unwrap().residents[&id];
    assert_eq!(
        vars["npctalk_var_mission_docmission_5_cleanup_killed"],
        "yes"
    );
    assert_eq!(
        vars["npctalk_var_mission_docmission_5_docs_obtained"],
        "yes"
    );
    assert_eq!(ground(&w, DOC), files);
    for _ in 0..4 {
        change(&mut w, b, Vertical::Up);
    }
    w.enter_zone("valley", None).unwrap();
    w.populate_residents(None, 42).unwrap();
    assert_eq!(
        w.interact_npc(1, report()).unwrap().completed.as_deref(),
        Some(FILES)
    );
    let mut w = reload(&w, &initial, b);
    assert!(w.instance(reward).is_none());
    assert!(w.interact_npc(1, report()).is_err());
}

/// The supply drop keeps its own negotiation state. Its doctor now has
/// both of the deeper mission sites ready after the original first three.
#[test]
fn lab_routes_follow_the_doctor_from_the_supply_drop() {
    let (world, route) = setup("MISSION_SCIENCE_REP_1");
    assert_eq!(world.npc(1).unwrap().template, "science_rep");
    assert_eq!(
        route.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        [
            "field",
            "lab",
            "ice_lab",
            "4x4_microlab_surface",
            "lab_mutagen_6_level"
        ]
    );
    assert!(route[3].sections(-2).is_some());
    assert!(route[4].sections(-5).is_some());
}
mod anomaly;

mod rooms;
