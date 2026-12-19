//! Match master.gsav to the same native avatar, resident and local terrain.
use super::*;

fn jobs(rows: Vec<Value>) -> Files {
    let files = Files::new();
    let ids: Vec<_> = rows.iter().map(|r| r["uid"].clone()).collect();
    edit_native(&files, "test.sav", |body| {
        body["active_monsters"] = json!([]);
        body["player"]["active_missions"] = json!(ids);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!(ids);
    });
    files.write("master.gsav", json!({"active_missions":rows}));
    files
}

fn complete() -> NpcAction {
    NpcAction::Complete {
        skills: Default::default(),
    }
}

/// A saved step must be tied to the correct giver and goal. The terminal
/// and hunt resolve separately, including the single real hunt follow-up.
#[test]
fn earned_steps_are_bound_to_the_slot_and_return_marker() {
    let files = jobs(vec![
        json!({"uid":7,"type_id":"MISSION_KILL_JABBERWOCK","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":1,"target":[-1,-1,0],"value":200000,"monster_kill_goal":-1,"follow_up":"MISSION_KILL_100_Z"}),
        json!({"uid":8,"type_id":"MISSION_OLD_GUARD_NEC_COMMO_2","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":1,"target":[-1,-1,0],"value":150000,"monster_kill_goal":-1}),
        json!({"uid":9,"type_id":"MISSION_KILL_JABBERWOCK","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":1,"target":[7,7,0]}),
        json!({"uid":10,"type_id":"MISSION_KILL_ZOMBIE_MOM","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":0,"target":[4,2,0]}),
        json!({"uid":11,"type_id":"MISSION_KILL_ZOMBIE_MOM","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":1,"target":[-1,-1,0],"dimension_id":"other"}),
        json!({"uid":12,"type_id":"MISSION_KILL_ZOMBIE_MOM","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":2,"target":[-1,-1,0]}),
        json!({"uid":13,"type_id":"MISSION_KILL_ZOMBIE_MOM","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":1,"target":[-1,-1,0],"value":125000}),
    ]);
    let save = files.load().unwrap();
    assert!(save.includes_native_progress());
    let mut w = event_start(&save);
    let npc = w.npc(1).unwrap();
    assert_eq!(npc.quests().count(), 2);
    assert_eq!(npc.native_contact.as_ref().unwrap().unavailable, 5);
    assert!(w.quest_ready(1));
    assert_eq!(
        w.interact_npc_quest(1, 1, complete()).unwrap().credit,
        150000
    );
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 350000);
    assert!(!w.quest_ready(1));
    let mut restored = event_start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert!(restored.interact_npc(1, complete()).is_err());
    assert_eq!(restored.npc(1), w.npc(1));
    let jobs: Vec<_> = w.npc(1).unwrap().quests().map(|q| q.id.as_str()).collect();
    assert_eq!(
        jobs,
        [
            "MISSION_KILL_JABBERWOCK",
            "MISSION_OLD_GUARD_NEC_COMMO_2",
            "MISSION_KILL_100_Z"
        ]
    );
    let mut edited = serde_json::to_value(&save).unwrap();
    edited["missions"]["records"]["7"]["terms"]["step"] = json!(0);
    let changed: BnSave = serde_json::from_value(edited).unwrap();
    let mut world = changed.build_nearby(data()).unwrap();
    world
        .enable_vehicles(data().vehicle_catalog().unwrap(), changed.calendar())
        .unwrap();
    assert!(changed.populate_nearby(&mut world).is_err());
}

/// An item mission still consumes a real object. A targeted species job
/// subtracts the pre-assignment total and rejects invented prior kills.
#[test]
fn targeted_items_and_kill_counters_keep_their_real_requirements() {
    let files = jobs(vec![
        json!({"uid":7,"type_id":"MISSION_GET_DEPUTY_BADGE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"item_id":"badge_deputy","item_count":1,"target":[5,-8,0],"step":0,"monster_kill_goal":-1}),
        json!({"uid":8,"type_id":"MISSION_KILL_100_Z","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[17,-99,0],"monster_species":"ZOMBIE","monster_kill_goal":100,"kill_count_to_reach":116}),
        json!({"uid":9,"type_id":"MISSION_GET_ANTIBIOTICS","npc_id":2,"player_id":1,"status":"in_progress","deadline":122,"item_id":"antibiotics","item_count":1,"target":[5,-8,0]}),
    ]);
    edit_native(&files, "test.sav", |r| {
        r["kill_tracker"] = json!({"kills":{"mon_zombie":115,"mon_dog":14}})
    });
    let save = files.load().unwrap();
    let mut w = event_start(&save);
    assert_eq!(w.npc(1).unwrap().other_quests[0].kills, 99);
    assert_eq!(w.npc(1).unwrap().quests().count(), 2);
    assert!(w.interact_npc(1, complete()).is_err());
    assert!(w.interact_npc_quest(1, 1, complete()).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    let mut edited = serde_json::to_value(&save).unwrap();
    edited["missions"]["records"]["8"]["prior_kills"] = json!(100);
    let changed: BnSave = serde_json::from_value(edited).unwrap();
    let mut world = changed.build_nearby(data()).unwrap();
    world
        .enable_vehicles(data().vehicle_catalog().unwrap(), changed.calendar())
        .unwrap();
    assert!(changed.populate_nearby(&mut world).is_err());
    edit_native(&files, "test.sav", |r| {
        r["kill_tracker"]["kills"]["mon_zombie"] = json!(116);
        r["player"]["inv"] = json!([{"typeid":"badge_deputy"}]);
    });
    let mut w = event_start(&files.load().unwrap());
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 150000);
    assert!(!w.instances().any(|it| w.item_id(it.kind) == "badge_deputy"));
    assert_eq!(
        w.interact_npc_quest(1, 1, complete()).unwrap().credit,
        400000
    );
}

/// A negative absolute map-square position must round down to the correct
/// overmap tile. Distinguish a visited terrain type from a distant marker.
#[test]
fn current_coordinates_and_terrain_can_certify_a_visit() {
    let files = jobs(vec![
        json!({"uid":7,"type_id":"MISSION_ISHERWOOD_BARRY_1","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[-2,-1,0]}),
        json!({"uid":8,"type_id":"MISSION_REACH_FARM_HOUSE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[-1,-1,0]}),
        json!({"uid":9,"type_id":"MISSION_ISHERWOOD_BARRY_1","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[1,-1,0]}),
        json!({"uid":10,"type_id":"MISSION_ISHERWOOD_BARRY_1","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[-2,-2,1]}),
    ]);
    edit_native(&files, "o.-1.-1", |o| {
        o["layers"][10] = json!([["field", 32399], ["farm_2_west", 1]])
    });
    let save = files.load().unwrap();
    let mut w = event_start(&save);
    assert_eq!(w.npc(1).unwrap().quests().count(), 2);
    assert!(w.quest_ready(1));
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 20000);
    assert_eq!(
        w.interact_npc_quest(1, 1, complete()).unwrap().credit,
        80000
    );
    let mut old = serde_json::to_value(&save).unwrap();
    let journal = &mut old["missions"];
    journal.as_object_mut().unwrap().remove("source_kills");
    for uid in ["7", "8"] {
        journal["records"][uid]["read_only"] = json!("world target or scripted progress");
    }
    let old: BnSave = serde_json::from_value(old).unwrap();
    assert!(!old.includes_native_progress());
    assert!(event_start(&old).npc(1).unwrap().quest.is_none());
}

/// A visit is a live location test in BN. Reach the actual quest giver
/// downstairs and confirm the surface destination no longer qualifies.
#[test]
fn a_visit_cannot_be_reported_on_a_different_floor() {
    use crt_core::{overmap::Vertical, Action, Direction, Outcome};
    let files = native_column();
    edit_native(&files, "test.sav", |body| {
        body["active_monsters"] = json!([])
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["layers"][10] = json!([["field", 32399], ["farm_2", 1]]);
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7]);
    });
    files.write("master.gsav",json!({"active_missions":[
        {"uid":7,"type_id":"MISSION_REACH_FARM_HOUSE","npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"target":[-1,-1,0]}
    ]}));
    let save = files.load().unwrap();
    let mut w = layered(&save);
    assert!(w.quest_ready(1));
    w.travel_native(Vertical::Down).unwrap();
    assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
    assert!(!w.quest_ready(1));
    assert!(w.talk_npc(1).is_ok());
    let before = w.elapsed_moves();
    assert!(w.interact_npc(1, complete()).is_err());
    assert_eq!(w.elapsed_moves(), before);
    assert_eq!(w.npc(1).unwrap().credit, 0);
}
