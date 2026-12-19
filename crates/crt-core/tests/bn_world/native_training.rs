//! A saved BN lesson has already started. It cannot report the teacher's
//! current job or charge the player when the first CRT turn is committed.
use super::style_training::{bytes, opening, source, styles};
use super::*;

fn native(subject: &str, remaining: u32, paused: bool) -> BnSave {
    let files = source();
    edit_native(&files, "test.sav", |s| {
        let student = &mut s["player"];
        student["skills"]["speech"] = json!({"level":1,"exercise":73});
        let total = if subject == "speech" { 8500 } else { 180000 };
        let work = json!({"type":"ACT_TRAIN","index":2,"actor":null,"name":subject,
            "moves_total":total,"moves_left":remaining,"values":[1],"position":0});
        if paused {
            student["activity"] = json!({"type":"ACT_NULL"});
            student["backlog"] = json!([work]);
        } else {
            student["activity"] = work;
        }
    });
    edit_native(&files, "o.-1.-1", |row| {
        row["npcs"][0]["skills"] = json!({"speech":{"level":5}});
    });
    files.load().unwrap()
}

fn build(save: &BnSave) -> World<'static> {
    let mut w = opening(save, true);
    w.enable_native_training(save).unwrap();
    w
}

fn resume(save: &BnSave, w: &World<'_>) -> World<'static> {
    let mut fresh = build(save);
    let checkpoint = bytes(w);
    fresh
        .restore_snapshot(
            &serde_json::from_slice(&checkpoint).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&fresh), checkpoint);
    fresh
}

/// Compare a live and suspended save at the measured 6,681-unit boundary.
/// No earlier activity time, payment or unrelated active mission is replayed.
#[test]
fn native_training_restarts_only_the_remaining_work() {
    for paused in [false, true] {
        let save = native("speech", 6681, paused);
        assert_eq!(save.native_lesson().unwrap().paused, paused);
        let mut w = build(&save);
        assert!(w.enable_native_training(&save).is_err());
        let start = w.pending_lesson(1).unwrap();
        assert_eq!((start.worked, start.remaining()), (1819, 6681));
        assert!(start.mission.is_none());
        assert_eq!(w.elapsed_moves(), 0);
        let quests = serde_json::to_value(w.npc(1).unwrap().quests().collect::<Vec<_>>()).unwrap();
        let mut w = resume(&save, &w);
        for expected in [3681, 681, 0] {
            let report = w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
            assert!(report.completed.is_none());
            assert_eq!(report.credit, 1600);
            assert!(report.received.is_empty());
            assert_eq!(w.mission_lessons().unwrap()[&1].remaining(), expected);
            let earned = if expected == 0 { 200 } else { 0 };
            let t = w.training().unwrap();
            assert_eq!(t.practice["speech"], 73 + earned);
            assert_eq!(t.experience, 161 + u64::from(earned));
            w = resume(&save, &w);
        }
        assert_eq!(w.elapsed_moves(), 6700);
        assert_eq!(w.skill("speech"), 1);
        assert_eq!(
            serde_json::to_value(w.npc(1).unwrap().quests().collect::<Vec<_>>()).unwrap(),
            quests
        );
        assert!(w.npc(1).unwrap().completed.is_empty());
        let done = bytes(&w);
        assert!(w.interact_npc(1, NpcAction::ResumeLesson).is_err());
        assert_eq!(bytes(&w), done);
    }
}

/// A partial final tick grants the full award once. A fictitious
/// reward link, an altered start or missing imported XP must not pass validation.
#[test]
fn native_training_checks_the_imported_balance_and_first_tick_on_restore() {
    let save = native("speech", 21, false);
    let mut w = build(&save);
    assert_eq!(w.lesson_duration(w.pending_lesson(1).unwrap()), 100);
    let report = w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    assert_eq!(report.elapsed, 100);
    assert_eq!(w.training().unwrap().practice["speech"], 273);
    assert!(w.confirms_lesson(1, 0, false));
    assert!(!w.confirms_lesson(1, 0, true));
    let done = bytes(&resume(&save, &w));
    for (path, value) in [
        (
            "/community/events/history/0/mission",
            json!("MISSION_GET_ANTIBIOTICS"),
        ),
        (
            "/community/events/history/0/phase/study/after_report",
            json!(true),
        ),
        ("/community/events/lessons/1/worked", json!(8499)),
        ("/community/events/lessons/1/started_at", json!(1)),
        ("/training/practice/speech", json!(272)),
    ] {
        let mut edited: Value = serde_json::from_slice(&done).unwrap();
        *edited.pointer_mut(path).unwrap_or_else(|| panic!("{path}")) = value;
        let mut fresh = build(&save);
        let before = bytes(&fresh);
        let result =
            fresh.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!());
        assert!(result.is_err(), "{path}");
        assert_eq!(bytes(&fresh), before);
    }
}

/// A previously selected style must survive finishing another art. The
/// teacher cannot offer the pending art again. Its book stays in the pack.
#[test]
fn native_training_restores_a_paused_style_without_a_reward() {
    let save = native("style_karate", 6010, true);
    let mut w = build(&save);
    let xp = w.training().unwrap().experience;
    assert_eq!(styles(&w), ["style_wingchun", "style_aikido"]);
    let manual = w
        .instances()
        .find(|i| w.item_id(i.kind) == "manual_karate")
        .unwrap()
        .id;
    assert!(w.study_martial_manual(manual).is_err());
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let mut w = resume(&save, &w);
    assert_eq!(w.pending_lesson(1).unwrap().remaining(), 10);
    assert!(!w.known_styles().any(|s| s.id == "style_karate"));
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let w = resume(&save, &w);
    assert!(w.known_styles().any(|s| s.id == "style_karate"));
    assert_eq!(w.martial_style().unwrap().id, "style_judo");
    assert_eq!(w.elapsed_moves(), 6100);
    assert_eq!(w.training().unwrap().experience, xp);
    assert_eq!(w.npc(1).unwrap().balance(), 1600);
    assert_eq!(w.instance(manual).unwrap().position, None);
    assert_eq!(w.mission_lessons().unwrap()[&1].xp, 0);
}
