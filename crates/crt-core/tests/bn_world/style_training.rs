//! Train with the owner of a real BN mission and verify the saved history
//! independently of the current instructor's latest assignment.
use super::*;

pub(super) fn source() -> Files {
    let files = Files::new();
    edit_native(&files, "test.sav", |row| {
        row["active_monsters"] = json!([]);
        let p = &mut row["player"];
        p["worn"] = json!([{"typeid":"backpack"}]);
        p["inv"] = json!([{"typeid":"manual_karate"}]);
        p["active_missions"] = json!([7, 8]);
        p["skills"] =
            json!({"melee":{"level":0,"exercise":27},"unarmed":{"level":0,"exercise":61}});
        p["martial_arts_data"] = json!({
            "ma_styles":["style_none","style_kicks","style_judo"],
            "style_selected":"style_judo"
        });
    });
    edit_native(&files, "o.-1.-1", |o| {
        let n = &mut o["npcs"][0];
        n["martial_arts_data"] = json!({
            "ma_styles":["style_none","style_kicks","style_wingchun","style_judo",
                "style_karate","style_karate","style_aikido","style_unknown"],
            "style_selected":"style_aikido"
        });
        n["op_of_u"] = json!({"owed":1600});
        n["chatbin"]["missions_assigned"] = json!([7, 8]);
        n["chatbin"]["mission_selected"] = json!(7);
    });
    edit_native(&files, "master.gsav", |master| {
        master["next_mission_id"] = json!(9);
        master["active_missions"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "uid":8,"type_id":"MISSION_KILL_JABBERWOCK","npc_id":2,"player_id":1,
                "status":"in_progress","deadline":0,"step":1,"value":200000,
                "target":[-1,-1,0],"monster_kill_goal":-1,"follow_up":"MISSION_KILL_100_Z"
            }));
    });
    files
}

pub(super) fn opening(save: &BnSave, styles: bool) -> World<'static> {
    let mut w = event_start(save);
    w.enable_martial_arts(
        w.skill("unarmed"),
        &save.martial_styles().collect::<Vec<_>>(),
    )
    .unwrap();
    w.set_martial_style(save.selected_style()).unwrap();
    w.enable_mission_rewards().unwrap();
    w.enable_mission_payments(42).unwrap();
    w.enable_mission_standing(42).unwrap();
    w.enable_teacher_skills(42).unwrap();
    w.enable_mission_training().unwrap();
    if styles {
        w.enable_style_training().unwrap();
    }
    w
}

pub(super) fn styles(w: &World<'_>) -> Vec<String> {
    w.teachable_styles(1)
        .unwrap()
        .into_iter()
        .map(|r| r.id.to_owned())
        .collect()
}

fn train(id: &str) -> NpcAction {
    NpcAction::TrainStyle {
        skills: Default::default(),
        style: id.into(),
    }
}

pub(super) fn bytes(w: &World<'_>) -> Vec<u8> {
    serde_json::to_vec(&w.snapshot().unwrap()).unwrap()
}

fn reload(w: &World<'_>, save: &BnSave) -> World<'static> {
    let mut loaded = opening(save, true);
    loaded
        .restore_snapshot(
            &serde_json::from_slice(&bytes(w)).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&loaded), bytes(w));
    loaded
}

/// A legacy top-level list overrides the nested one, even when empty.
/// Invalid or duplicate entries cannot manufacture a second lesson.
#[test]
fn style_training_reads_bn_order_and_respects_the_older_revision() {
    let files = source();
    let save = files.load().unwrap();
    let mut old = opening(&save, false);
    assert!(old.teachable_styles(1).is_none());
    let before = bytes(&old);
    assert!(old.interact_npc(1, train("style_karate")).is_err());
    assert_eq!(bytes(&old), before);
    assert!(save
        .warnings()
        .contains("Unknown NPC martial arts were omitted."));
    let mut current = opening(&save, true);
    assert_eq!(
        styles(&current),
        ["style_wingchun", "style_karate", "style_aikido"]
    );
    assert!(current.teachable_styles(2).is_none());
    for bad in [
        "style_none",
        "style_kicks",
        "style_judo",
        "style_unknown",
        "speech",
    ] {
        let before = bytes(&current);
        assert!(current.interact_npc(1, train(bad)).is_err());
        assert_eq!(bytes(&current), before);
    }
    for (raw, expected) in [
        (json!(["style_aikido", "style_judo"]), vec!["style_aikido"]),
        (json!([]), vec![]),
    ] {
        edit_native(&files, "o.-1.-1", |o| o["npcs"][0]["ma_styles"] = raw);
        assert_eq!(styles(&opening(&files.load().unwrap(), true)), expected);
    }
    for raw in [
        json!("style_judo"),
        json!([1]),
        json!([""]),
        json!(["style_judo\n"]),
    ] {
        edit_native(&files, "o.-1.-1", |o| o["npcs"][0]["ma_styles"] = raw);
        assert!(files.load().is_err());
    }
}

/// Begin two classes with one teacher. Reload at the halfway point and
/// after the second award. Neither class can alter the stance or the book.
#[test]
fn style_training_keeps_both_awards_and_rejects_edited_history() {
    let files = source();
    let save = files.load().unwrap();
    drop(files);
    let mut w = opening(&save, true);
    let manual = w
        .instances()
        .find(|item| w.item_id(item.kind) == "manual_karate")
        .unwrap()
        .id;
    let training = w.training().unwrap().clone();
    assert_eq!(w.npc(1).unwrap().balance(), 1600);
    for (index, style) in ["style_wingchun", "style_karate"].into_iter().enumerate() {
        let report = w.interact_npc_quest(1, index, train(style)).unwrap();
        assert!(report.completed.is_some());
        let lesson = w.pending_lesson(1).unwrap();
        assert_eq!(lesson.subject_id(), style);
        assert_eq!(lesson.required, 180_000);
        assert_eq!(lesson.worked, 6_000);
        assert!(lesson.is_style());
        assert!(!styles(&w).iter().any(|id| id == style));
        let before = bytes(&w);
        if index == 1 {
            assert!(w.study_martial_manual(manual).is_err());
            assert_eq!(before, bytes(&w));
        }
        for _ in 1..15 {
            w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        }
        assert_eq!(w.pending_lesson(1).unwrap().remaining(), 90_000);
        assert!(!w.known_styles().any(|s| s.id == style));
        w = reload(&w, &save);
        let mut edited: Value = serde_json::from_slice(&bytes(&w)).unwrap();
        edited["arts"]["known"]
            .as_array_mut()
            .unwrap()
            .push(json!(style));
        let mut fresh = opening(&save, true);
        assert!(fresh
            .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
            .is_err());
        for _ in 15..30 {
            w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        }
        assert!(w.pending_lesson(1).is_none());
        assert!(w.known_styles().any(|s| s.id == style));
        assert_eq!(w.martial_style().unwrap().id, "style_judo");
        assert_eq!(w.npc(1).unwrap().balance(), 1600);
        assert_eq!(w.mission_lessons().unwrap()[&1].xp, 0);
        assert_eq!(w.instance(manual).unwrap().position, None);
        let after = w.training().unwrap();
        assert_eq!(after.skills, training.skills);
        assert_eq!(after.practice, training.practice);
        assert_eq!(after.experience, training.experience);
        w = reload(&w, &save);
    }
    assert_eq!(styles(&w), ["style_aikido"]);
    assert!(w.known_styles().any(|s| s.id == "style_wingchun"));
    assert!(w.interact_npc(1, NpcAction::ResumeLesson).is_err());
    let saved = bytes(&w);
    for (pointer, altered) in [
        ("/community/events/taught_styles", json!(["style_karate"])),
        (
            "/community/events/history/0/lesson/style",
            json!("style_aikido"),
        ),
        ("/community/events/lessons/1/xp", json!(1)),
        ("/community/events/lessons/1/worked", json!(179999)),
        ("/community/events/lessons/1/style", json!("style_judo")),
        ("/arts/manuals", json!(["manual_karate"])),
    ] {
        let mut edited: Value = serde_json::from_slice(&saved).unwrap();
        if pointer == "/arts/manuals" {
            edited["arts"]["manuals"] = altered;
        } else {
            *edited
                .pointer_mut(pointer)
                .unwrap_or_else(|| panic!("{pointer}")) = altered;
        }
        let mut fresh = opening(&save, true);
        let before = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
                .is_err(),
            "{pointer}"
        );
        assert_eq!(bytes(&fresh), before);
    }
}
