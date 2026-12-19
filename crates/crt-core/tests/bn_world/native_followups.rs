//! BN reserves the saved follow_up after report and only starts it on acceptance.
use super::*;
const BLOOD: &str = "MISSION_GET_ZOMBIE_BLOOD_ANAL";

fn report() -> NpcAction {
    NpcAction::Complete {
        skills: Default::default(),
    }
}

fn doctor() -> Files {
    let f = Files::new();
    edit_native(&f, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"jacket_leather"}]);
        s["player"]["inv"] = json!([{"typeid":"usb_drive","contents":{"items":[
            {"typeid":"software_medical","mission_id":7},{"typeid":"software_blood_data"}]}}]);
    });
    edit_native(&f, "o.-1.-1", |o| {
        o["npcs"][0]["myclass"] = json!("NC_DOCTOR");
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7]);
    });
    f.write("master.gsav", json!({"next_mission_id":51,"active_missions":[
        {"uid":7,"type_id":"MISSION_GET_SOFTWARE","item_id":"software_medical","npc_id":2,
         "player_id":1,"status":"in_progress","deadline":0,"follow_up":BLOOD,"target":[-1,-1,0]},
        {"uid":43,"npc_id":46,"player_id":99}
    ]}));
    f
}

fn resume(s: &BnSave, w: &World) -> World<'static> {
    let mut restored = event_start(s);
    restored
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    restored
}

/// The doctor sets follow_up at assignment. Preserve the first UID,
/// reserve a new one, grant supplies on acceptance and consume actual data.
#[test]
fn native_followups_doctor_reports_real_data_once() {
    let f = doctor();
    let s = f.load().unwrap();
    drop(f);
    let before = s.mission_info();
    assert!(s.includes_native_followups());
    let mut w = event_start(&s);
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, 80000);
    let mut w = resume(&s, &w);
    let q = &w.npc(1).unwrap().other_quests[0];
    assert_eq!(
        (q.native_uid, q.followup_of, q.status),
        (Some(51), Some(7), QuestStatus::Offered)
    );
    assert_eq!(q.id, BLOOD);
    assert!(q.accepted_at.is_none() && q.deadline.is_none());
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
    let accepted = w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    assert_eq!(accepted.received.len(), 2);
    let mut w = resume(&s, &w);
    assert_eq!(w.npc(1).unwrap().other_quests[0].accepted_at, Some(100));
    assert!(matches!(
        w.native_objective(51),
        Some(crt_core::community::NativeObjective::Ready)
    ));
    assert!(w.interact_npc_quest(1, 1, NpcAction::Accept).is_err());
    assert_eq!(w.interact_npc_quest(1, 1, report()).unwrap().credit, 330000);
    let mut w = resume(&s, &w);
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
    assert_eq!(w.npc(1).unwrap().credit, 330000);
    assert_eq!(
        w.instances()
            .filter(|i| w.item_id(i.kind) == "usb_drive")
            .count(),
        2
    );
    assert!(!w
        .instances()
        .any(|i| w.item_id(i.kind) == "software_blood_data"));
    assert_eq!(before, s.mission_info());
    let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, value) in [
        ("/community/native_actions/51/0/event/analysis", json!(9999)),
        ("/community/native_actions/51/0/when", json!(0)),
        ("/community/native_actions/51", json!([])),
    ] {
        let mut bad = snap.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let mut copy = event_start(&s);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
    }
}

/// The original save must contain an eligible doctor and real data.
/// Neither a target coordinate nor another owner's file creates a reward.
#[test]
fn native_followups_doctor_does_not_generate_a_missing_target() {
    for case in 0..4 {
        let f = doctor();
        match case {
            0 => edit_native(&f, "test.sav", |s| {
                s["player"]["inv"][0]["contents"]["items"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }),
            1 => edit_native(&f, "test.sav", |s| {
                s["player"]["inv"][0]["contents"]["items"][1]["mission_id"] = json!(44)
            }),
            2 => edit_native(&f, "o.-1.-1", |o| {
                o["npcs"][0]["myclass"] = json!("NC_SCAVENGER")
            }),
            _ => edit_native(&f, "master.gsav", |m| {
                m["active_missions"][0]["follow_up"] = json!("MISSION_NULL")
            }),
        }
        let s = f.load().unwrap();
        let mut w = event_start(&s);
        assert_eq!(w.interact_npc(1, report()).unwrap().credit, 80000);
        assert_eq!(
            resume(&s, &w).npc(1).unwrap().quests().count(),
            1,
            "case {case}"
        );
    }
}

/// A saved local override wins over the default. An obsolete master counter
/// must skip other survivors' slots. Replaying events verifies the new link,
/// the reservation counter, and the deadline based on the actual acceptance.
#[test]
fn native_followups_verify_instance_link_and_acceptance_deadline() {
    let f = uyen_files();
    edit_native(&f, "master.gsav", |m| {
        m["next_mission_id"] = json!(6);
        m["active_missions"][0]["follow_up"] = json!("MISSION_GET_ANTIBIOTICS");
        m["active_missions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"uid":76,"npc_id":45}));
    });
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    w.interact_npc(1, report()).unwrap();
    let q = &w.npc(1).unwrap().other_quests[1];
    assert_eq!(
        (q.native_uid, q.followup_of, q.deadline),
        (Some(77), Some(7), None)
    );
    assert_eq!(q.id, "MISSION_GET_ANTIBIOTICS");
    w.advance_time(300).unwrap();
    let mut w = resume(&s, &w);
    w.interact_npc_quest(1, 2, NpcAction::Accept).unwrap();
    let q = &w.npc(1).unwrap().other_quests[1];
    assert_eq!(q.accepted_at, Some(400));
    let end = q.deadline.unwrap();
    assert!(end > 400);
    let snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, value) in [
        ("/community/events/next_mission_id", json!(77)),
        ("/community/npcs/0/other_quests/1/native_uid", json!(8)),
        ("/community/npcs/0/other_quests/1/followup_of", json!(8)),
        (
            "/community/npcs/0/other_quests/1/deadline",
            json!(end + 100),
        ),
        ("/community/events/history/1/uid", json!(76)),
    ] {
        let mut bad = snap.clone();
        *bad.pointer_mut(path).unwrap() = value;
        let mut copy = event_start(&s);
        assert!(
            copy.restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(copy.elapsed_moves(), 0);
    }
    let mut w = resume(&s, &w);
    w.interact_npc_quest(1, 2, report()).unwrap();
    assert_eq!(
        resume(&s, &w).npc(1).unwrap().other_quests[1].status,
        QuestStatus::Completed
    );
}

/// Imported 0.131 worlds keep template-based links and unnumbered
/// local offers when reloaded, even after a fresh cycle of event replay.
#[test]
fn native_followups_old_journal_remains_on_legacy_rules() {
    for (f, expected) in [(doctor(), 1), (uyen_files(), 3)] {
        let mut raw = serde_json::to_value(f.load().unwrap()).unwrap();
        raw["missions"]
            .as_object_mut()
            .unwrap()
            .remove("next_mission_id");
        let s: BnSave = serde_json::from_value(raw).unwrap();
        assert!(!s.includes_native_followups());
        let mut w = event_start(&s);
        w.interact_npc(1, report()).unwrap();
        let w = resume(&s, &w);
        let n = w.npc(1).unwrap();
        assert_eq!(n.quests().count(), expected);
        if expected == 3 {
            assert_eq!(n.other_quests[1].native_uid, None);
            assert_eq!(n.other_quests[1].followup_of, None);
        }
    }
}

/// The Hub mercenary's gold contract is explicitly repeatable in BN.
/// Each reservation gets its own UID and needs another full 200 units.
#[test]
fn native_followups_gold_uses_fresh_items_and_distinct_uids() {
    let f = Files::new();
    let job = "MISSION_ROBOFAC_MERC_1_GOLD";
    edit_native(&f, "test.sav", |s| {
        s["active_monsters"] = json!([]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"gold_small","charges":400}]);
    });
    edit_native(&f, "o.-1.-1", |o| {
        o["npcs"][0]["chatbin"]["missions_assigned"] = json!([7])
    });
    f.write(
        "master.gsav",
        json!({"next_mission_id":83,"active_missions":[{"uid":7,"type_id":job,
        "npc_id":2,"player_id":1,"status":"in_progress","deadline":0,"follow_up":job}]}),
    );
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    for (slot, credit) in [(0, 50000), (1, 100000)] {
        assert_eq!(
            w.interact_npc_quest(1, slot, report()).unwrap().credit,
            credit
        );
        assert!(w.interact_npc_quest(1, slot, report()).is_err());
        let q = &w.npc(1).unwrap().other_quests[slot];
        assert_eq!(q.native_uid, Some(83 + slot as i32));
        assert_eq!(q.followup_of, Some(if slot == 0 { 7 } else { 83 }));
        assert_eq!(q.status, QuestStatus::Offered);
        let accepted = w
            .interact_npc_quest(1, slot + 1, NpcAction::Accept)
            .unwrap();
        assert_eq!(accepted.message, "Wonderful.");
        w = resume(&s, &w);
    }
    let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
    assert!(w.interact_npc_quest(1, 2, report()).is_err());
    assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
    assert_eq!(w.npc(1).unwrap().credit, 100000);
}

/// The data belongs to a saved device, never to its square. Talking to
/// the giver cannot use that file while the USB is dropped, even nearby.
#[test]
fn native_followups_analysis_moves_with_the_original_medium() {
    use crt_core::{Action, Outcome};
    let f = doctor();
    edit_native(&f, "test.sav", |s| {
        s["player"]["inv"][0]["contents"]["items"]
            .as_array_mut()
            .unwrap()
            .pop();
    });
    let mut cells = map();
    cells[0]["items"] = json!([6,5,[{"typeid":"usb_drive","contents":{"items":[{"typeid":"software_blood_data"}]}}]]);
    f.map(&cells);
    let s = f.load().unwrap();
    let mut w = event_start(&s);
    w.interact_npc(1, report()).unwrap();
    w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    let id = w
        .instances()
        .find(|i| w.item_id(i.kind) == "usb_drive" && i.position == Some(Point { x: 66, y: 65 }))
        .unwrap()
        .id;
    assert!(w.native_mission_files().is_empty());
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    let mut w = resume(&s, &w);
    assert_eq!(w.native_mission_files(), [(51, id, "software_blood_data")]);
    w.apply(Action::Drop {
        id,
        count: 1,
        position: w.player(),
    });
    let mut w = resume(&s, &w);
    assert!(w.interact_npc_quest(1, 1, report()).is_err());
    assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
    assert_eq!(w.interact_npc_quest(1, 1, report()).unwrap().credit, 330000);
    let w = resume(&s, &w);
    assert!(w.native_mission_files().is_empty());
    assert!(w.instance(id).is_some());
}
