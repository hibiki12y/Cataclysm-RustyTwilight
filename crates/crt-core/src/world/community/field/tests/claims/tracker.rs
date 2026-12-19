//! Native BN follow-up IDs, fresh cabin residents and the badge start hook.
use super::*;
use crate::community::NativeObjective;

const BADGE: &str = "MISSION_JOIN_TRACKER";
const HORDE: &str = "MISSION_KILL_HORDE_MASTER";

fn offer(cabin: bool, existing: bool, occupied: bool) -> World<'static> {
    let mut player = json!({"turn":43200,"player":{"id":1,"name":"Scout","abs_pos":[2410,2411,0],
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"stamina":8000},
        "active_monsters":[]});
    let mut master = json!({"next_mission_id":4,"active_missions":[{"uid":3,"type_id":TRACKER,
        "npc_id":2,"player_id":-1,"status":"yet_to_start","value":70000,"deadline":0,
        "target_npc_id":-1,"follow_up":HORDE}]});
    let mut region = json!({"layers":vec![json!([["field",32400]]);21],"npcs":[{"id":2,
        "name":"Giver","abs_pos":[2409,2411,0],"my_fac":"your_followers","myclass":"NC_SCAVENGER",
        "attitude":3,"str_max":9,"inv":[],"chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR",
        "missions":[3],"mission_selected":3},"body":{"torso":{"hp_cur":83,"hp_max":87}}}]});
    if cabin {
        region["layers"][10] = json!([["field", 18100], ["cabin_north", 1], ["field", 14299]]);
    }
    if existing || occupied {
        let x = if occupied { 2411 } else { 2410 };
        let y = if occupied { 2411 } else { 2410 };
        region["npcs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":3,"name":"Veteran",
        "abs_pos":[x,y,0],"my_fac":"your_followers","myclass":"NC_COWBOY",
        "attitude":3,"str_max":8,"inv":[],"chatbin":{"first_topic":"TALK_STRANGER_FRIENDLY"},
        "body":{"torso":{"hp_cur":84,"hp_max":84}}}));
    }
    if existing {
        player["player"]["active_missions"] = json!([2]);
        player["player"]["active_mission"] = json!(2);
        region["npcs"][0]["chatbin"]["missions_assigned"] = json!([2]);
        master["active_missions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"uid":2,"type_id":TRACKER,
        "npc_id":2,"player_id":1,"status":"in_progress","value":70000,"deadline":0,
        "target_npc_id":3,"target":[100,100,0],"follow_up":HORDE}));
    }
    let source = fixture(player, master, region);
    let at = source.native_tracker_cabin(&data().data, 42).unwrap();
    assert_eq!(at, cabin.then_some([2411, 2411, 0]));
    let mut start = imported(&source, 42);
    start.enable_native_tracker(at).unwrap();
    start
}

/// A new target owns the next badge UID. Accepting it invokes BN's follow
/// effect immediately. Reporting recruitment leaves the unfulfilled badge.
#[test]
fn native_tracker_badge_acceptance_completes_recruitment_without_consuming_it() {
    let start = offer(true, false, false);
    let mut w = start.clone();
    assert!(w.mission_target_available(1, 0));
    w.interact_npc(1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    let t = w.native_tracker(3).unwrap();
    assert_eq!(t.id, 2);
    assert_eq!(t.faction, "no_faction");
    assert_eq!(w.map().absolute_position(t.position), Some([2411, 2411, 0]));
    assert_eq!(w.native_tracker_target(3), Some([100, 100, 0]));
    assert!(matches!(
        w.native_objective(3),
        Some(NativeObjective::Person { .. })
    ));
    let badge = t.quest.as_ref().unwrap();
    assert_eq!(
        (&*badge.id, badge.native_uid, badge.status),
        (BADGE, Some(4), QuestStatus::Offered)
    );
    let before = bytes(&w);
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(before, bytes(&w));
    w.interact_npc(2, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.npc(2).unwrap().faction, "your_followers");
    assert!(matches!(
        w.native_objective(3),
        Some(NativeObjective::Ready)
    ));
    assert!(w.interact_npc(2, report()).is_err());
    let reward = w.interact_npc(1, report()).unwrap();
    assert_eq!(reward.completed.as_deref(), Some(TRACKER));
    assert_eq!(reward.credit, 0);
    let mut w = resume(&start, &w);
    assert!(w.native_tracker_target(3).is_none());
    let h = &w.npc(1).unwrap().other_quests[0];
    assert_eq!(
        (&*h.id, h.native_uid, h.followup_of),
        (HORDE, Some(5), Some(3))
    );
    assert_eq!(
        w.npc(2).unwrap().quest.as_ref().unwrap().status,
        QuestStatus::Active
    );
    assert!(!w.mission_target_available(1, 1));
    let before = bytes(&w);
    assert!(w.interact_npc_quest(1, 1, NpcAction::Accept).is_err());
    assert!(w.interact_npc(1, report()).is_err());
    assert_eq!(before, bytes(&w));
}

/// A missing cabin or occupied spawn cell must leave the imported offer,
/// NPC list, next ID, elapsed time and credit unchanged.
#[test]
fn native_tracker_rejects_unmapped_or_blocked_cabins_atomically() {
    for (cabin, occupied) in [(false, false), (true, true)] {
        let mut w = offer(cabin, false, occupied);
        assert!(!w.mission_target_available(1, 0));
        let before = bytes(&w);
        assert!(w.interact_npc(1, NpcAction::Accept).is_err());
        assert_eq!(before, bytes(&w));
    }
}

/// The two UID slots share one mission definition. A BN veteran already
/// following the player must never satisfy the new recruit's objective.
#[test]
fn native_tracker_binds_original_and_fresh_targets_to_separate_uids() {
    let start = offer(true, true, false);
    let mut w = start.clone();
    assert_eq!(w.native_tracker(2).unwrap().id, 2);
    assert_eq!(w.native_tracker_target(2), Some([100, 100, 0]));
    assert!(matches!(
        w.native_objective(2),
        Some(NativeObjective::Ready)
    ));
    w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    let mut w = resume(&start, &w);
    assert_eq!(w.native_tracker(2).unwrap().id, 2);
    assert_eq!(w.native_tracker(3).unwrap().id, 3);
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
    w.interact_npc(3, NpcAction::Accept).unwrap();
    assert!(matches!(
        w.native_objective(3),
        Some(NativeObjective::Ready)
    ));
    resume(&start, &w);
}

/// A forged destination, agent, badge UID or next counter must not be
/// installed, even when the other journal entries still look plausible.
#[test]
fn native_tracker_rejects_changed_identity_and_destination_on_restore() {
    let start = offer(true, false, false);
    let mut w = start.clone();
    w.interact_npc(1, NpcAction::Accept).unwrap();
    for pointer in [
        "/events/tracker/cabin/0",
        "/events/tracker/recruits/3/npc",
        "/events/tracker/recruits/3/badge",
        "/events/next_mission_id",
        "/npcs/1/quest/native_uid",
    ] {
        let mut edited = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let value = edited["community"].pointer_mut(pointer).unwrap();
        *value = json!(value.as_i64().unwrap() + 1);
        let mut copy = start.clone();
        let before = bytes(&copy);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{pointer}"
        );
        assert_eq!(before, bytes(&copy));
    }
}
