//! BN reserves the saved follow_up after report and only starts it on acceptance.
use super::*;
use crt_core::{Action, Outcome};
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
        rewind(&mut raw, "0.131.0");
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

/// Use the only action of the phone, which puts out its light. That makes it
/// another item type with the same id.
fn darken(w: &mut World<'_>) -> u64 {
    let of = |w: &World<'_>, id| w.item_id(w.instance(id).unwrap().kind).to_owned();
    let uses = w.item_uses();
    let it = uses
        .iter()
        .find(|it| w.item_id(it.kind) == "smart_phone_flashlight")
        .unwrap();
    assert_eq!(it.denial, None);
    let (id, slot) = (it.item, it.slot);
    w.use_item(id, slot).unwrap();
    assert_eq!(of(w, id), "smart_phone");
    id
}

/// BN keeps the files of a device when its type changes. A lit phone holds a
/// mission file and the analysis data. Put out the light before the first
/// report, between the two reports or after both. The files must stay in the
/// phone, both reports must be paid, and the game must load after each step.
/// Another type with the same id is still no proof.
#[test]
fn native_followups_files_stay_in_a_phone_that_was_used() {
    let f = doctor();
    edit_native(&f, "test.sav", |s| {
        s["player"]["inv"][0]["typeid"] = json!("smart_phone_flashlight");
        s["player"]["inv"][0]["charges"] = json!(50);
    });
    let s = f.load().unwrap();
    for moment in 0..3 {
        let mut w = event_start(&s);
        let phone = w.native_mission_files()[0].1;
        let use_at = |step, w: World<'static>| {
            let mut w = w;
            if step == moment {
                assert_eq!(darken(&mut w), phone);
            }
            resume(&s, &w)
        };
        w = use_at(0, w);
        assert_eq!(w.native_mission_files(), [(7, phone, "software_medical")]);
        assert_eq!(w.interact_npc(1, report()).unwrap().credit, 80000);
        w = use_at(1, w);
        w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
        assert_eq!(
            w.native_mission_files(),
            [(51, phone, "software_blood_data")]
        );
        w = resume(&s, &w);
        assert_eq!(w.interact_npc_quest(1, 1, report()).unwrap().credit, 330000);
        w = use_at(2, w);
        assert!(w.native_mission_files().is_empty());

        let mut bad = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let carried = bad["inventory"]["carried"].as_array_mut().unwrap();
        let mut rows = carried.iter_mut().map(|it| &mut it["object"]);
        let row = rows.find(|it| it["id"] == phone).unwrap();
        row["kind"] = json!("usb_drive");
        row.as_object_mut().unwrap().remove("charges");
        let bad = serde_json::from_value(bad).unwrap();
        let load = event_start(&s).restore_snapshot(&bad, |_| unreachable!());
        assert!(load
            .unwrap_err()
            .to_string()
            .contains("BN mission evidence"));
    }
}

fn blood_offer(worn: Value, inv: Value) -> Files {
    let f = doctor();
    edit_native(&f, "test.sav", |s| {
        s["player"]["active_missions"] = json!([]);
        s["player"]["worn"] = worn;
        s["player"]["inv"] = inv;
    });
    edit_native(&f, "o.-1.-1", |o| {
        let chat = &mut o["npcs"][0]["chatbin"];
        chat["missions_assigned"] = json!([]);
        chat["missions"] = json!([7]);
    });
    f.write(
        "master.gsav",
        json!({"next_mission_id":8,"active_missions":[
            {"uid":7,"type_id":BLOOD,"item_id":"software_blood_data","item_count":1,
             "npc_id":2,"player_id":-1,"status":"yet_to_start","deadline":0}
        ]}),
    );
    f
}

/// A 250 ml shirt holds the kit exactly. An old drive reduces that
/// space, so only the second gift fits. Never discard existing items.
#[test]
fn native_provision_respects_storage_and_preserves_existing_items() {
    let shirt = json!([{"typeid":"dress_shirt"}]);
    for (worn, inv, carried) in [
        (json!([]), json!([]), [false, false]),
        (shirt.clone(), json!([]), [true, false]),
        (shirt, json!([{"typeid":"usb_drive"}]), [false, true]),
        (
            json!([{"typeid":"jacket_leather"}]),
            json!([]),
            [true, true],
        ),
    ] {
        let f = blood_offer(worn, inv);
        let s = f.load().unwrap();
        assert!(s.includes_native_provision());
        let mut w = event_start(&s);
        let initial = w
            .instances()
            .filter(|i| i.position.is_none())
            .collect::<Vec<_>>();
        let issued = w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(issued.received.len(), 2);
        assert_eq!(issued.credit, 0);
        assert_eq!(issued.elapsed, 100);
        let mut w = resume(&s, &w);
        for i in initial {
            assert_eq!(w.instance(i.id), Some(i));
        }
        for ((id, name), inside) in issued
            .received
            .into_iter()
            .zip(["vacutainer", "usb_drive"])
            .zip(carried)
        {
            let i = w.instance(id).unwrap();
            assert_eq!(w.item_id(i.kind), name);
            assert_eq!(i.position, (!inside).then_some(w.player()));
            assert!(!i.equipped);
        }
        let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        assert!(w.interact_npc(1, NpcAction::Accept).is_err());
        assert!(w.interact_npc(1, report()).is_err());
        assert_eq!(serde_json::to_vec(&w.snapshot().unwrap()).unwrap(), before);
    }
}

/// The avatar already exceeds the usual lifting limit. The doctor's
/// direct gift still fits in a backpack and must not replace the anvil.
#[test]
fn native_provision_ignores_weight_when_volume_fits() {
    let s = blood_offer(json!([{"typeid":"backpack"}]), json!([]))
        .load()
        .unwrap();
    let mut w = event_start(&s);
    let anvil = w
        .give_starting_item(data().item_kind("anvil").unwrap())
        .unwrap();
    assert!(w.load().weight_mg > w.load().capacity_mg);
    let issued = w.interact_npc(1, NpcAction::Accept).unwrap();
    assert_eq!(issued.received.len(), 2);
    let restored = resume(&s, &w);
    for id in issued.received.into_iter().chain([anvil]) {
        let item = restored.instance(id).unwrap();
        assert!(item.position.is_none() && !item.equipped);
    }
}

/// Board a bicycle with a basket on the driver's tile. Only gifts
/// received aboard may join the existing cargo and survive a restart.
#[test]
fn native_provision_stows_overflow_only_on_the_occupied_mount() {
    use crt_core::vehicles::VehicleAction;
    let f = blood_offer(json!([]), json!([]));
    let mut cells = map();
    let bicycle = &mut cells[0]["vehicles"][0];
    bicycle["posy"] = json!(6);
    bicycle["parts"].as_array_mut().unwrap().push(json!({
        "id":"saddle","base":{"typeid":"saddle"},"mount_dx":0,"mount_dy":0
    }));
    f.map(&cells);
    let s = f.load().unwrap();
    let make = || {
        let mut w = s.build_nearby(data()).unwrap();
        w.import_bn_save(&s).unwrap();
        w.enable_environment(s.calendar(), 81).unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_vehicles(data().vehicle_catalog().unwrap(), s.calendar())
            .unwrap();
        w.enable_vehicle_refrigeration().unwrap();
        s.populate_nearby(&mut w).unwrap();
        w.enable_mission_events(Some(&s)).unwrap();
        w
    };
    for aboard in [false, true] {
        let mut w = make();
        let mut expected = w.vehicle(1).unwrap().cargo.clone();
        assert_eq!(expected.len(), 1);
        if aboard {
            w.vehicle_action(1, VehicleAction::Board).unwrap();
        }
        let issued = w.interact_npc(1, NpcAction::Accept).unwrap();
        assert_eq!(issued.received.len(), 2);
        assert_eq!(issued.elapsed, 100);
        if aboard {
            expected.extend(&issued.received);
        }
        let mut restored = make();
        restored
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(restored.cargo_holds(1)[0].items, expected);
        for id in issued.received {
            assert_eq!(restored.cargo_item(id).is_some(), aboard);
            if !aboard {
                assert_eq!(
                    restored.instance(id).unwrap().position,
                    Some(restored.player())
                );
            }
        }
    }
}

/// A pre-provision import must leave both gifts at the player's feet.
/// Mixing a new delivery policy with the old save must fail validation.
#[test]
fn native_provision_keeps_legacy_delivery_and_binds_snapshots() {
    let s = doctor().load().unwrap();
    let mut raw = serde_json::to_value(&s).unwrap();
    raw.as_object_mut()
        .unwrap()
        .remove("native_records")
        .unwrap();
    assert!(serde_json::from_value::<BnSave>(raw)
        .unwrap()
        .validate()
        .is_err());
    let mut raw = serde_json::to_value(&s).unwrap();
    rewind(&mut raw, "0.137.0");
    let old: BnSave = serde_json::from_value(raw).unwrap();
    assert!(!old.includes_native_provision());
    let mut w = event_start(&old);
    w.interact_npc(1, report()).unwrap();
    let issued = w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    assert_eq!(issued.received.len(), 2);
    let w = resume(&old, &w);
    for id in issued.received {
        assert_eq!(w.instance(id).unwrap().position, Some(w.player()));
    }
    assert!(event_start(&s)
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
}

/// Stand on NOITEM terrain with and without a legal adjacent square.
/// A failed second gift must undo the first and keep the offer actionable.
#[test]
fn native_provision_never_loses_overflow_on_restricted_terrain() {
    use crt_core::{Action, Direction, Outcome};
    for (worn, step) in [
        (json!([]), false),
        (json!([{"typeid":"dress_shirt"}]), true),
        (json!([{"typeid":"jacket_leather"}]), true),
    ] {
        let f = blood_offer(worn, json!([]));
        let mut row = map();
        // The starting tile is on the southern edge of a three-row thicket.
        row[0]["terrain"] = json!([["t_floor", 36], ["t_tree_young", 36], ["t_floor", 72]]);
        row[0]["items"] = json!([]);
        row[0]["furniture"] = json!([]);
        f.map(&row);
        let s = f.load().unwrap();
        let mut w = event_start(&s);
        if step {
            assert_eq!(w.apply(Action::Step(Direction::North)), Outcome::Moved);
        }
        assert!(!w.can_drop_at(w.player()));
        let before = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
        let result = w.interact_npc(1, NpcAction::Accept);
        if w.load().storage_ml == 250 {
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("no space for mission supply"));
            assert_eq!(before, serde_json::to_vec(&w.snapshot().unwrap()).unwrap());
            assert_eq!(
                w.npc(1).unwrap().quest.as_ref().unwrap().status,
                QuestStatus::Offered
            );
            continue;
        }
        let ids = result.unwrap().received;
        assert_eq!(ids.len(), 2);
        let restored = resume(&s, &w);
        for id in ids {
            let pos = restored.instance(id).unwrap().position;
            if step {
                assert!(pos.is_none());
            } else {
                assert!(restored.can_drop_at(pos.unwrap()));
            }
        }
    }
}

/// A data drive keeps its imported files when it was an ingredient of a job
/// that is then abandoned: it comes back under a new number. BN gives the
/// same object back, files inside. How: the doctor's drive with a software
/// file and a blood analysis goes into a job twice, with a save in the middle,
/// and after each return the file is still read and handed in.
#[test]
fn native_followups_abandoned_work_returns_the_files_of_a_drive() {
    let f = doctor();
    edit_native(&f, "test.sav", |s| {
        let skill = json!({"level":10});
        s["player"]["skills"] = json!({"computer":skill,"electronics":skill});
        s["player"]["worn"] = json!([{"typeid":"duffelbag"}]);
        let inv = s["player"]["inv"].as_array_mut().unwrap();
        // The files sit in a laptop, which BN's control_laptop takes apart.
        inv[0]["typeid"] = json!("laptop");
        inv.extend([
            json!({"typeid":"soldering_iron","charges":100}),
            json!({"typeid":"solder_wire","charges":100}),
            json!({"typeid":"control_laptop","charges":100}),
            json!({"typeid":"screwdriver"}),
            json!({"typeid":"receiver"}),
            json!({"typeid":"receiver"}),
            json!({"typeid":"e_scrap"}),
            json!({"typeid":"e_scrap"}),
            json!({"typeid":"antenna"}),
        ]);
    });
    let s = f.load().unwrap();
    drop(f);
    let begin = || {
        let mut w = event_start(&s);
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w
    };
    let reload = |w: &World| {
        let mut other = begin();
        let state = w.snapshot().unwrap();
        other.restore_snapshot(&state, |_| unreachable!()).unwrap();
        assert_eq!(
            serde_json::to_value(other.snapshot().unwrap()).unwrap(),
            serde_json::to_value(state).unwrap()
        );
        other
    };
    let abandon = |w: World<'static>| {
        let old = w.native_mission_files()[0];
        let (uid, id, file) = (old.0, old.1, old.2.to_owned());
        let mut w = w;
        let recipes = data().recipe_catalog().unwrap();
        w.craft_for(recipes, "control_laptop", 1, 100).unwrap();
        assert!(w.instance(id).is_none() && w.native_mission_files().is_empty());
        let mut w = reload(&w);
        // A damaged save that names a medium without records is refused at
        // once. Accepted, it would end in a save that does not load.
        let mut state = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let groups = state["unfinished_craft"]["groups"].as_array_mut().unwrap();
        let mut held = groups
            .iter_mut()
            .flat_map(|g| g["parts"].as_array_mut().unwrap());
        let medium = held.find_map(|p| p.pointer_mut("/own/medium")).unwrap();
        *medium = json!(999_999);
        let state = serde_json::from_value(state).unwrap();
        assert!(begin()
            .restore_snapshot(&state, |_| unreachable!())
            .is_err());
        w.cancel_craft().unwrap().unwrap();
        let mut w = reload(&w);
        // The job puts what comes back on the floor.
        let back = w
            .instances()
            .find(|i| w.item_id(i.kind) == "laptop" && i.position.is_some());
        let back = back.unwrap().id;
        assert!(matches!(
            w.apply(Action::Pickup(back)),
            Outcome::PickedUp(_)
        ));
        let w = reload(&w);
        let found = w.native_mission_files();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].0, found[0].2), (uid, file.as_str()));
        assert_ne!(found[0].1, id);
        w
    };
    let mut w = abandon(begin());
    assert_eq!(w.interact_npc(1, report()).unwrap().credit, 80000);
    w.interact_npc_quest(1, 1, NpcAction::Accept).unwrap();
    let mut w = abandon(w);
    assert_eq!(w.interact_npc_quest(1, 1, report()).unwrap().credit, 330000);
    let w = reload(&w);
    assert!(w.native_mission_files().is_empty());
}
