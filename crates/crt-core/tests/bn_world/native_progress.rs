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

/// A BN save just before day 23 already includes six days of survival.
/// Check the actual dialogue and hand-in on either side of the seventh midnight.
#[test]
fn imported_survivor_week_becomes_reportable_at_midnight() {
    use crt_core::community::NativeObjective;

    const DAY: i64 = 86_400;
    const MISSION: &str = "MISSION_PROVE_YOU_ARE_A_SURVIVOR";
    let files = jobs(vec![
        json!({"uid":7,"type_id":MISSION,"npc_id":2,"player_id":1,
        "status":"in_progress","deadline":15 * DAY}),
    ]);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(22 * DAY - 2);
        s["calendar_start"] = json!(15 * DAY);
    });
    let save = files.load().unwrap();
    let mut w = event_start(&save);
    w.enable_senses(save.calendar()).unwrap();
    let mut loaded = w.clone();
    assert!(!w.quest_ready(1));
    assert!(w.native_objective(7).is_none());
    assert!(w.interact_npc(1, complete()).is_err());
    w.interact_npc(1, NpcAction::Open).unwrap();
    assert_eq!(w.days_since_cataclysm(), Some(6));
    let replies = |w: &World<'_>| {
        w.conversation(1)
            .unwrap()
            .replies
            .into_iter()
            .map(|r| r.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(replies(&w), ["Not yet.", "No.  I'll get back to it, bye!"]);
    loaded
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(replies(&loaded), replies(&w));
    loaded.advance_time(crt_core::MOVES_PER_TURN).unwrap();
    assert_eq!(loaded.days_since_cataclysm(), Some(7));
    assert!(loaded.quest_ready(1));
    assert!(matches!(
        loaded.native_objective(7),
        Some(NativeObjective::Ready)
    ));
    assert_eq!(replies(&loaded), ["Mission success!"]);
    loaded.interact_npc(1, NpcAction::Leave).unwrap();
    assert_eq!(
        loaded
            .interact_npc(1, complete())
            .unwrap()
            .completed
            .as_deref(),
        Some(MISSION)
    );
    assert!(!loaded.quest_ready(1));
    assert!(loaded.native_objective(7).is_none());
    assert!(loaded.interact_npc(1, complete()).is_err());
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
    rewind(&mut old, "0.125.0");
    let journal = &mut old["missions"];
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

fn target_job(id: &str) -> Value {
    json!({"uid":7,"type_id":id,"npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"step":0,"target":[-1,-1,0],"monster_kill_goal":-1})
}

/// A file inside a ground USB device keeps the original mission UID after
/// pickup. A carried copy of the same file from a different job cannot pay.
#[test]
fn native_targets_only_the_tagged_software_can_be_delivered() {
    use crt_core::{Action, Outcome};
    let mut job = target_job("MISSION_GET_SOFTWARE");
    job["item_id"] = json!("software_useless");
    let f = jobs(vec![job]);
    edit_native(&f, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
        s["player"]["inv"] = json!([{"typeid":"usb_drive","contents":{"items":[{"typeid":"software_useless","mission_id":42}]}}])
    });
    let mut map = map();
    map[0]["items"] = json!([5,5,[{"typeid":"usb_drive","contents":{"items":[{"typeid":"software_useless","mission_id":7}]}}]]);
    f.map(&map);
    let save = f.load().unwrap();
    let mut w = event_start(&save);
    assert!(save.includes_native_targets());
    assert_eq!(w.npc(1).unwrap().quests().count(), 1);
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, complete()).is_err());
    let id = w
        .instances()
        .find(|i| w.item_id(i.kind) == "usb_drive" && i.position.is_some())
        .unwrap()
        .id;
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let mut w = restored(&save, &w);
    assert!(w.quest_ready(1));
    w.apply(Action::Drop {
        id,
        count: 1,
        position: w.player(),
    });
    assert!(!w.quest_ready(1));
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 80000);
    let mut w = restored(&save, &w);
    assert!(w.instance(id).is_some());
    assert!(w.native_mission_files().is_empty());
    assert_eq!(
        w.instances()
            .filter(|i| w.item_id(i.kind) == "usb_drive")
            .count(),
        2
    );
    assert!(w.interact_npc(1, complete()).is_err());
    let mut legacy = serde_json::to_value(&save).unwrap();
    rewind(&mut legacy, "0.129.0");
    legacy["missions"]["records"]["7"]["read_only"] = json!("world target or scripted progress");
    let legacy: BnSave = serde_json::from_value(legacy).unwrap();
    assert!(event_start(&legacy).npc(1).unwrap().quest.is_none());
}

/// A hostile twin shares the mission monster's type. Only the exact tagged
/// original may complete this job, even across a save between both kills.
#[test]
fn native_targets_a_designated_kill_is_not_a_species_counter() {
    use crt_core::{Action, Direction, Outcome};
    let f = jobs(vec![target_job("MISSION_KILL_ZOMBIE_MOM")]);
    edit_native(&f, "test.sav", |s| {
        s["active_monsters"] = json!([
            {"typeid":"mon_zombie","pos_abs":[-6,-7,0],"hp":1,"mission_id":8,"speed":1},
            {"typeid":"mon_zombie","pos_abs":[-7,-6,0],"hp":1,"mission_id":7,"speed":1}
        ])
    });
    let save = f.load().unwrap();
    let mut w = event_start(&save);
    assert!(w.npc(1).unwrap().quest.is_some());
    let hit = |w: &mut World, d| {
        for _ in 0..30 {
            if w.apply(Action::Step(d)) == Outcome::Killed {
                break;
            }
        }
    };
    hit(&mut w, Direction::East);
    assert_eq!(w.kills(), 1);
    assert!(!w.quest_ready(1));
    let mut w = restored(&save, &w);
    hit(&mut w, Direction::South);
    assert_eq!(w.kills(), 2);
    assert!(w.quest_ready(1));
    let mut w = restored(&save, &w);
    assert!(w.interact_npc(1, complete()).is_ok());
    assert!(restored(&save, &w).interact_npc(1, complete()).is_err());
}

/// Confirm the conversation with the NPC selected by target_npc_id.
/// A neighbor with the same class and name must not satisfy the objective.
#[test]
fn native_targets_talk_joins_the_exact_overmap_resident() {
    let mut j = target_job("MISSION_ISHERWOOD_CARLOS_2");
    j["target_npc_id"] = json!(3);
    let f = jobs(vec![j]);
    edit_native(&f, "o.-1.-1", |r| {
        let mut n = r["npcs"][0].clone();
        n["chatbin"]["missions_assigned"] = json!([]);
        n["id"] = json!(3);
        n["abs_pos"] = json!([-6, -7, 0]);
        r["npcs"].as_array_mut().unwrap().push(n);
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    assert!(!w.quest_contact(1));
    assert!(w.quest_contact(2));
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, NpcAction::Talk).is_err());
    w.interact_npc(2, NpcAction::Talk).unwrap();
    let mut w = restored(&s, &w);
    assert!(!w.quest_contact(2));
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 20000);
    assert_eq!(restored(&s, &w).npc(1).unwrap().credit, 20000);
    edit_native(&f, "master.gsav", |m| {
        m["active_missions"][0]["target_npc_id"] = json!(4)
    });
    assert!(event_start(&f.load().unwrap())
        .npc(1)
        .unwrap()
        .quest
        .is_none());
}

fn console(uid: i32, operation: &str) -> Value {
    json!([{"version":30,"coordinates":[-1,-1,0],"terrain":[["t_floor",66],"t_console",["t_floor",77]],
        "computers":[[6,5],{"name":"Workstation","mission":uid,"security":0,"options":[{"name":"Use","action":operation,"security":0}]}]}])
}

/// Only an unlocked action on the associated console can supply
/// software. The physical download and the empty drive survive independently.
#[test]
fn native_targets_download_requires_console_uid_and_drive() {
    let mut j = target_job("MISSION_GET_SOFTWARE");
    j["item_id"] = json!("software_useless");
    let f = jobs(vec![j]);
    f.map(&console(8, "download_software"));
    assert!(event_start(&f.load().unwrap())
        .npc(1)
        .unwrap()
        .quest
        .is_none());
    let mut bad = console(7, "download_software");
    bad[0]["computers"][1]["security"] = json!(2);
    f.map(&bad);
    assert!(event_start(&f.load().unwrap())
        .npc(1)
        .unwrap()
        .quest
        .is_none());
    bad[0]["computers"][1]["security"] = json!(0);
    bad[0]["computers"][0] = json!([5, 5]);
    f.map(&bad);
    assert!(event_start(&f.load().unwrap())
        .npc(1)
        .unwrap()
        .quest
        .is_none());
    f.map(&console(7, "download_software"));
    let mut w = event_start(&f.load().unwrap());
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    edit_native(&f, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
        s["player"]["inv"] = json!([{"typeid":"usb_drive"}])
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    assert_eq!(w.field_target().unwrap().1, Point { x: 66, y: 65 });
    w.interact_field_at(0).unwrap();
    assert!(w.field_target().is_none());
    assert!(w.interact_field_at(0).is_err());
    let mut w = restored(&s, &w);
    assert!(w.quest_ready(1));
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 80000);
    let w = restored(&s, &w);
    assert!(!w
        .instances()
        .any(|it| w.item_id(it.kind) == "software_useless"));
    assert!(w.instances().any(|it| w.item_id(it.kind) == "usb_drive"));
}

/// BN links repeater missions by their console action. Charge a single
/// carried part and reject both a wrong option and a repeat interaction.
#[test]
fn native_targets_repeater_consumes_a_real_part_once() {
    let f = jobs(vec![target_job("MISSION_OLD_GUARD_NEC_COMMO_3")]);
    f.map(&console(-1, "complete_disable_external_power"));
    assert!(event_start(&f.load().unwrap())
        .npc(1)
        .unwrap()
        .quest
        .is_none());
    f.map(&console(-1, "repeater_mod"));
    let mut w = event_start(&f.load().unwrap());
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(w.elapsed_moves(), 0);
    edit_native(&f, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["str_max"] = json!(16);
        s["player"]["inv"] = json!([{"typeid":"radio_repeater_mod"}])
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    w.interact_field_at(0).unwrap();
    assert!(!w
        .instances()
        .any(|it| w.item_id(it.kind) == "radio_repeater_mod"));
    let mut w = restored(&s, &w);
    assert!(w.interact_field_at(0).is_err());
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 300000);
    assert_eq!(restored(&s, &w).npc(1).unwrap().credit, 300000);
}

/// A live assassination needs the exact hostile resident in the overmap.
/// Attacking that NPC uses ordinary combat and leaves only one payable job.
#[test]
fn native_targets_only_the_designated_hostile_death_counts() {
    use crt_core::{Action, Direction, Outcome};
    let mut j = target_job("MISSION_OLD_GUARD_REP_1");
    j["target_npc_id"] = json!(3);
    let f = jobs(vec![j]);
    edit_native(&f, "o.-1.-1", |r| {
        let mut n = r["npcs"][0].clone();
        n["chatbin"]["missions_assigned"] = json!([]);
        n["id"] = json!(3);
        n["abs_pos"] = json!([-6, -7, 0]);
        n["body"]["torso"]["hp_cur"] = json!(1);
        n["attitude"] = json!(10);
        r["npcs"].as_array_mut().unwrap().push(n);
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    assert!(!w.quest_ready(1));
    assert!(w.interact_npc(1, complete()).is_err());
    // Under npc-defense, a single strike can be dodged or hit a limb.
    let mut killed = false;
    for _ in 0..32 {
        match w.apply(Action::Step(Direction::East)) {
            Outcome::Killed => {
                killed = true;
                break;
            }
            Outcome::Hit | Outcome::Missed => {}
            other => panic!("unexpected combat outcome: {other:?}"),
        }
    }
    assert!(killed, "designated hostile should fall");
    assert!(!w.npc(2).unwrap().alive());
    let mut w = restored(&s, &w);
    assert!(w.quest_ready(1));
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 50000);
    assert!(restored(&s, &w).interact_npc(1, complete()).is_err());
}

/// The console event must point to the actual map square and USB drive.
/// Editing the event or removing the evidence after payout must fail restore.
#[test]
fn native_targets_reject_forged_console_evidence() {
    let mut j = target_job("MISSION_GET_SOFTWARE");
    j["item_id"] = json!("software_useless");
    let f = jobs(vec![j]);
    f.map(&console(7, "download_software"));
    edit_native(&f, "test.sav", |s| {
        s["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
        s["player"]["inv"] = json!([{"typeid":"usb_drive"}])
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    w.interact_field_at(0).unwrap();
    w.interact_npc(1, complete()).unwrap();
    let snapshot = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, value) in [
        (
            "/community/native_actions/7/0/event/downloaded/at",
            json!([-7, -7, 0]),
        ),
        (
            "/community/native_actions/7/0/event/downloaded/drive",
            json!(0),
        ),
        (
            "/community/native_actions/7/1/event/delivered",
            json!([99999]),
        ),
        ("/community/native_actions", json!({})),
    ] {
        let mut changed = snapshot.clone();
        *changed.pointer_mut(path).unwrap() = value;
        let mut copy = event_start(&s);
        assert!(
            copy.restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err(),
            "{path}"
        );
    }
}

fn destination_files() -> Files {
    let f = jobs(vec![
        json!({"uid":7,"type_id":"MISSION_REACH_FARM_HOUSE","npc_id":2,"player_id":1,
        "status":"in_progress","deadline":0,"target":[43,71,0]}),
        json!({"uid":8,"type_id":"MISSION_ISHERWOOD_BARRY_1","npc_id":2,"player_id":1,
        "status":"in_progress","deadline":0,"target":[-3,-2,0]}),
        json!({"uid":9,"type_id":"MISSION_ISHERWOOD_BARRY_1","npc_id":2,"player_id":1,
        "status":"in_progress","deadline":0,"target":[-3,-2,1]}),
        json!({"uid":10,"type_id":"MISSION_REACH_FEMA_CAMP","npc_id":2,"player_id":1,
        "status":"in_progress","deadline":0,"target":[-2,-1,0]}),
    ]);
    edit_native(&f, "test.sav", |body| {
        body["player"]["abs_pos"] = json!([-24, -7, 0]);
    });
    edit_native(&f, "o.-1.-1", |o| {
        o["npcs"][0]["abs_pos"] = json!([-24, -6, 0]);
        o["layers"][10] = json!([
            ["field", 32397],
            ["FEMA_entrance_north", 1],
            ["farm_2_west", 1],
            ["field", 1]
        ]);
    });
    for sm in [-2i32, -3] {
        let row = json!([{"version":30,"coordinates":[sm,-1,0],"terrain":[["t_floor",144]]}]);
        fs::write(
            f.0.join(format!("maps/-1.-1.0/{}.-1.0.map", sm.div_euclid(2))),
            row.to_string(),
        )
        .unwrap();
    }
    f
}

/// A step west crosses from a field to the farm. BN checks the live
/// terrain type and rounded two-axis distance independently at report time.
#[test]
fn native_mission_world_arrival_fades_on_departure_and_survives_reload() {
    use crt_core::{community::NativeObjective, Action, Direction, Outcome};
    let f = destination_files();
    let s = f.load().unwrap();
    assert!(s.includes_native_mission_world());
    drop(f);
    let mut w = event_start(&s);
    let npc = w.npc(1).unwrap();
    assert_eq!(npc.quests().count(), 2);
    assert_eq!(npc.native_contact.as_ref().unwrap().unavailable, 2);
    assert!(matches!(
        w.native_objective(7),
        Some(NativeObjective::Travel {
            terrain: Some("farm_2")
        })
    ));
    assert!(matches!(
        w.native_objective(8),
        Some(NativeObjective::Travel { terrain: None })
    ));
    assert!(w.native_objective(9).is_none() && w.native_objective(10).is_none());
    assert!(!w.quest_ready(1));
    for direction in [Direction::West, Direction::East, Direction::West] {
        assert_eq!(w.apply(Action::Step(direction)), Outcome::Moved);
        w = restored(&s, &w);
        let at_site = direction == Direction::West;
        assert_eq!(w.quest_ready(1), at_site);
        for (slot, uid) in [7, 8].into_iter().enumerate() {
            assert_eq!(
                matches!(w.native_objective(uid), Some(NativeObjective::Ready)),
                at_site
            );
            if !at_site {
                let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
                assert!(w.interact_npc_quest(1, slot, complete()).is_err());
                assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
            }
        }
    }
    assert_eq!(
        w.interact_npc_quest(1, 1, complete()).unwrap().credit,
        20000
    );
    assert_eq!(w.interact_npc(1, complete()).unwrap().credit, 80000);
    let mut w = restored(&s, &w);
    for (slot, uid) in [7, 8].into_iter().enumerate() {
        assert!(w.native_objective(uid).is_none());
        assert!(w.interact_npc_quest(1, slot, complete()).is_err());
    }
}

/// A type goal allows a second matching farm, independent of the map
/// marker, but a similarly named terrain or missing submap proves nothing.
#[test]
fn native_mission_world_matches_only_loaded_terrain_types() {
    use crt_core::{Action, Direction, Outcome};
    for (terrain, starts_ready) in [
        ("farm_2_north", true),
        ("farm_20_west", false),
        ("farm_2_other", false),
    ] {
        let f = destination_files();
        edit_native(&f, "o.-1.-1", |o| {
            o["layers"][10] = json!([["field", 32398], ["farm_2_south", 1], [terrain, 1]]);
        });
        let s = f.load().unwrap();
        let mut w = event_start(&s);
        assert_eq!(w.quest_ready(1), starts_ready);
        assert_eq!(w.apply(Action::Step(Direction::West)), Outcome::Moved);
        assert!(restored(&s, &w).quest_ready(1));
    }
    let f = destination_files();
    fs::remove_file(f.0.join("maps/-1.-1.0/-2.-1.0.map")).unwrap();
    let s = f.load().unwrap();
    let w = event_start(&s);
    assert_eq!(w.npc(1).unwrap().quests().count(), 0);
}

/// Removing the new rule cannot make the same assignments playable. The
/// old journal still marks both unreached missions as records after reload.
#[test]
fn native_mission_world_keeps_legacy_eligibility_and_rejects_changed_destinations() {
    let f = destination_files();
    let s = f.load().unwrap();
    let mut raw = serde_json::to_value(&s).unwrap();
    rewind(&mut raw, "0.140.0");
    let reject = |raw: &Value| {
        let changed: BnSave = serde_json::from_value(raw.clone()).unwrap();
        let mut w = changed.build_nearby(data()).unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), changed.calendar())
            .unwrap();
        assert!(changed.populate_nearby(&mut w).is_err());
    };
    reject(&raw);
    for uid in ["7", "8"] {
        raw["missions"]["records"][uid]["read_only"] = json!("world target or scripted progress");
    }
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(!old.includes_native_mission_world());
    let legacy = event_start(&old);
    assert!(restored(&old, &legacy).npc(1).unwrap().quest.is_none());
    assert!(event_start(&s)
        .restore_snapshot(&legacy.snapshot().unwrap(), |_| unreachable!())
        .is_err());

    let mut raw = serde_json::to_value(&s).unwrap();
    raw["missions"]["records"]["8"]["terms"]["target"] = json!([78, 76, 0]);
    reject(&raw);
}

/// BN gives a departing escort their own faction. Restore the completed
/// mission and personal reputation, but reject a missing or unrelated faction.
#[test]
fn native_mission_world_restores_a_departed_escorts_own_faction() {
    let files = jobs(vec![]);
    edit_native(&files, "test.sav", |body| {
        body["player"]["completed_missions"] = json!([7]);
    });
    edit_native(&files, "o.-1.-1", |o| {
        o["npcs"][0]["my_fac"] = json!("solo_Neighbor");
    });
    files.write("master.gsav", json!({
        "active_missions":[{"uid":7,"type_id":"MISSION_REACH_FARM_HOUSE",
            "npc_id":2,"player_id":1,"status":"success","deadline":0}],
        "factions":[
            {"id":"solo_Neighbor","name":"Neighbor","known_by_u":true,"likes_u":17,"respects_u":-3},
            {"id":"no_faction","known_by_u":true,"likes_u":2,"respects_u":1}
        ]
    }));
    let save = files.load().unwrap();
    let w = event_start(&save);
    let npc = w.npc(1).unwrap();
    assert_eq!(npc.faction, "solo_Neighbor");
    assert_eq!(npc.native_contact.as_ref().unwrap().completed, 1);
    assert!(npc.quest.is_none());
    let rep = w.reputation(&npc.faction).unwrap();
    assert_eq!((rep.likes, rep.respect), (17, -3));
    assert_eq!(w.reputation("no_faction").unwrap().likes, 2);
    let mut restored = event_start(&save);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(restored.npc(1), Some(npc));
    assert_eq!(restored.reputation(&npc.faction), Some(rep));
    for (name, known) in [("Stranger", true), ("Neighbor", false)] {
        edit_native(&files, "o.-1.-1", |o| o["npcs"][0]["name"] = json!(name));
        edit_native(&files, "master.gsav", |m| {
            m["factions"][0]["known_by_u"] = json!(known)
        });
        let err = files.load().unwrap_err();
        assert!(err.to_string().contains("invalid BN NPC class or faction"));
    }
}

/// Import a mid-chain save whose faction has never been introduced to the
/// survivor. Its existing bonuses must count once, even across a reload.
#[test]
fn mission_standing_restores_an_unlisted_native_faction_and_its_power() {
    let files = jobs(vec![
        json!({"uid":7,"type_id":"MISSION_KILL_JABBERWOCK","npc_id":2,"player_id":1,
            "status":"in_progress","deadline":0,"step":1,"target":[-1,-1,0],
            "value":200000,"monster_kill_goal":-1,"follow_up":"MISSION_KILL_100_Z"}),
    ]);
    edit_native(&files, "master.gsav", |master| {
        master["factions"] = json!([
            {"id":"no_faction","known_by_u":false,"likes_u":3,"respects_u":3,"power":4},
            {"id":"solo_Unrelated","known_by_u":false,"likes_u":17,"respects_u":2,"power":1}
        ]);
    });
    let save = files.load().unwrap();
    let start = || {
        let mut world = event_start(&save);
        world.enable_mission_standing(42).unwrap();
        world
    };
    let mut w = start();
    let initial = w.reputation("no_faction").unwrap();
    assert_eq!(
        (initial.likes, initial.respect, initial.power),
        (3, 3, Some(4))
    );
    assert!(w.reputation("solo_Unrelated").is_none());
    w.interact_npc(1, complete()).unwrap();
    let rep = w.reputation("no_faction").unwrap();
    assert_eq!((rep.likes, rep.respect, rep.power), (8, 8, Some(9)));
    let mut copy = start();
    copy.restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.reputation("no_faction"), Some(rep));
    assert_eq!(copy.mission_opinions(), w.mission_opinions());
}
