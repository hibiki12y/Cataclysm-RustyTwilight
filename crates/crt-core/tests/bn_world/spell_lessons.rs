//! Compare the last turn of a native ACT_TRAIN with a paid enrollment.
//! All checks use an imported instructor, spellbook and unrelated active job.
use super::*;

const SUBJECT: &str = "magic_missile";

fn lesson(student: Option<u32>, expert: u8, remaining: u32, paused: bool) -> Files {
    let book = student.map_or_else(|| json!([]), |xp| json!([{"id":SUBJECT, "xp":xp}]));
    let files = books(json!([{"id":SUBJECT,"xp":13723}]), book);
    edit_native(&files, "test.sav", |record| {
        let p = &mut record["player"];
        let activity = json!({
            "type":"ACT_TRAIN","index":2,"actor":null,"name":SUBJECT,"values":[expert],
            "moves_total": if student.is_some() {360_000} else {720_000},
            "moves_left":remaining
        });
        if paused {
            p["backlog"] = json!([activity]);
            p["activity"] = json!({"type":"ACT_NULL"});
        } else {
            p["activity"] = activity;
        }
    });
    edit_native(&files, "master.gsav", |m| {
        m["active_missions"][0]["deadline"] = json!(86_523);
    });
    edit_native(&files, "o.-1.-1", |map| {
        let npc = &mut map["npcs"][0];
        npc["chatbin"] = json!({"first_topic":"TALK_REFUGEE_Uyen_1","missions_assigned":[7]});
        npc["op_of_u"] = json!({"owed":5000});
    });
    files
}

fn start(save: &BnSave) -> World<'static> {
    let mut world = opening(save).unwrap();
    world.enable_scripted_rewards().unwrap();
    world.enable_companion_rewards(Some(save)).unwrap();
    world.enable_native_training(save).unwrap();
    world.enable_private_training().unwrap();
    world.enable_resumed_tuition(save).unwrap();
    world
}

fn restored(save: &BnSave, world: &World<'_>) -> World<'static> {
    let snapshot = bytes(world);
    let mut w = start(save);
    w.restore_snapshot(
        &serde_json::from_slice(&snapshot).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(bytes(&w), snapshot);
    w
}

fn buy() -> NpcAction {
    NpcAction::PrivateSpell {
        spell: SUBJECT.to_owned(),
    }
}

/// The first class ends after 21 units. Reopen without any source files and
/// check both the taught spell and the automatic, level-zero Magus grants.
#[test]
fn spell_training_native_new_class_waits_for_the_last_turn() {
    let files = lesson(None, 1, 21, false);
    let save = read(&files).unwrap();
    drop(files);
    let mut w = start(&save);
    assert!(!w.has_mutation("MAGUS"));
    assert!(w.spell_progress(SUBJECT).is_none());
    assert_eq!(w.pending_lesson(1).unwrap().remaining(), 21);
    assert!(w.private_training(1).is_none());
    w = restored(&save, &w);
    let report = w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    assert_eq!((report.elapsed, report.credit), (100, 5000));
    let w = restored(&save, &w);
    assert!(w.has_mutation("MAGUS"));
    let completed = &w.mission_lessons().unwrap()[&1];
    assert!(completed.learned_new_spell());
    assert_eq!((completed.xp, completed.worked), (0, 720_000));
    assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, 0);
    for grant in ["create_rune_magus", "crystallize_mana"] {
        let castable = w.spell_progress(grant).map(|p| p.xp);
        let inactive = w
            .inactive_class_spells()
            .and_then(|s| s.get(grant))
            .copied();
        assert_ne!(castable.is_some(), inactive.is_some(), "{grant}");
        assert_eq!(castable.or(inactive.map(u32::from)), Some(0));
    }
    assert_eq!(
        w.npc(1).unwrap().quests().next().unwrap().status,
        QuestStatus::Active
    );
    let mut w = w;
    let before = bytes(&w);
    assert!(w.interact_npc(1, NpcAction::ResumeLesson).is_err());
    assert_eq!(bytes(&w), before);
}

/// The same suspended, known spell can be continued for free or explicitly
/// requested again. Only the latter action pays for the remaining work.
#[test]
fn spell_training_preserves_level_difference_and_recharges_only_on_request() {
    let save = read(&lesson(Some(6632), 3, 30_021, true)).unwrap();
    assert_eq!(save.native_lesson().unwrap().expert, Some(3));
    for paid in [false, true] {
        let mut w = start(&save);
        assert!(w.pending_lesson(1).unwrap().paused);
        let action = if paid { buy() } else { NpcAction::ResumeLesson };
        let first = w.interact_npc(1, action).unwrap();
        assert_eq!(first.elapsed, if paid { 30_100 } else { 30_000 });
        assert_eq!(first.credit, if paid { 4500 } else { 5000 });
        assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, 6632);
        assert_eq!(w.pending_lesson(1).unwrap().remaining(), 21);
        assert!(w.interact_npc(1, buy()).is_err());
        let mut w = restored(&save, &w);
        w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
        let w = restored(&save, &w);
        let done = &w.mission_lessons().unwrap()[&1];
        assert!(!done.learned_new_spell());
        assert!(matches!(done.xp, 3 | 4));
        assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, 6632 + done.xp);
        assert_eq!(w.npc(1).unwrap().credit, first.credit);
        assert_eq!(w.skill("spellcraft"), 0);
    }
}

/// Reject the wrong expert multiplier or teacher in an optional BN record.
/// On a CRT reload an edited result or a missing class is a hard error.
#[test]
fn spell_training_rejects_mismatched_activity_and_forged_awards() {
    for (student, expert) in [(None, 2), (Some(6632), 1), (Some(0), 3), (Some(13723), 6)] {
        let save = read(&lesson(student, expert, 21, false)).unwrap();
        assert!(save.native_lesson().is_none());
        assert!(save
            .warnings()
            .iter()
            .any(|s| s.contains("unsupported BN lesson")));
    }
    let save = read(&lesson(Some(0), 5, 21, false)).unwrap();
    let mut w = start(&save);
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let original: Value = serde_json::from_slice(&bytes(&restored(&save, &w))).unwrap();
    for (path, value) in [
        ("/community/events/lessons/1/xp", json!(255)),
        ("/community/events/lessons/1/teacher", json!(4)),
        (
            "/community/events/history/0/phase/study/spell/previous",
            json!(99),
        ),
        ("/magic/progression/xp/magic_missile", json!(0)),
        ("/magic/progression/xp/magic_missile", json!(9)),
        ("/community/events/spell_training/classes", json!(["MAGUS"])),
    ] {
        let mut row = original.clone();
        *row.pointer_mut(path).unwrap_or_else(|| panic!("{path}")) = value;
        let mut fresh = start(&save);
        let before = bytes(&fresh);
        assert!(
            fresh
                .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                .is_err(),
            "{path}"
        );
        assert_eq!(bytes(&fresh), before);
    }
}

/// BN resumes the original lesson even when the survivor has since learned
/// the spell or reached the teacher's level. Charge for current knowledge,
/// retain the first multiplier and never award a class a second time.
#[test]
fn spell_training_resumes_after_the_student_has_advanced() {
    for (initial, multiplier, current, total) in [
        (None, 1, 6632, 720_000),
        (Some(0), 5, 6632, 360_000),
        (Some(0), 5, 13723, 360_000),
    ] {
        let files = lesson(initial, multiplier, 21, true);
        edit_native(&files, "test.sav", |s| {
            s["player"]["magic"]["spellbook"] = json!([{"id":SUBJECT,"xp":current}]);
            s["player"]["mutations"] = json!({"MAGUS":{}});
        });
        let save = read(&files).unwrap();
        let w = start(&save);
        let offer = w.teachable_spells(1).unwrap().remove(0);
        assert_eq!(
            (offer.price(false), offer.required, offer.expert),
            (500, total, multiplier)
        );
        assert_eq!(offer.student, Some(if current == 13723 { 5 } else { 2 }));
        let mut w = restored(&save, &w);
        let report = w.interact_npc(1, buy()).unwrap();
        assert_eq!((report.elapsed, report.credit), (200, 4500));
        let w = restored(&save, &w);
        let done = &w.mission_lessons().unwrap()[&1];
        assert_eq!(done.spell_expert(), Some(multiplier));
        assert_eq!(done.worked, total);
        assert!(!done.learned_new_spell());
        assert!(done.xp == u32::from(multiplier) || done.xp == u32::from(multiplier) + 1);
        assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, current + done.xp);
        assert!(w.has_mutation("MAGUS"));
        assert!(w.spell_progress("crystallize_mana").is_none());
        if current == 13723 {
            assert!(w.teachable_spells(1).unwrap().is_empty());
        }
    }
}

/// At the cap BN still adds the last ACT_TRAIN award. Only the authentic
/// receipt may explain XP above the last level threshold.
#[test]
fn spell_training_at_the_cap_preserves_only_the_recorded_overflow() {
    let files = lesson(Some(0), 2, 21, true);
    edit_native(&files, "o.-1.-1", |m| {
        m["npcs"][0]["magic"]["spellbook"][0]["xp"] = json!(173_588);
    });
    edit_native(&files, "test.sav", |s| {
        s["player"]["magic"]["spellbook"][0]["xp"] = json!(173_588);
    });
    let save = read(&files).unwrap();
    let mut w = start(&save);
    assert_eq!(w.pending_lesson(1).unwrap().spell_expert(), Some(2));
    w.interact_npc(1, buy()).unwrap();
    let w = restored(&save, &w);
    let progress = w.spell_progress(SUBJECT).unwrap();
    assert_eq!(progress.next, None);
    assert!(w
        .known_spells()
        .any(|(s, level)| s.id == SUBJECT && level == 20));
    assert!(matches!(progress.xp, 173_590 | 173_591));
    assert!(w.teachable_spells(1).unwrap().is_empty());
    let mut edited = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    edited["magic"]["progression"]["xp"][SUBJECT] = json!(progress.xp + 1);
    let mut fresh = start(&save);
    assert!(fresh
        .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .is_err());
}

/// Read a real manual between starting the lesson and its last turn.
/// Continuing should train the spell once, using the introductory multiplier.
#[test]
fn spell_training_after_a_book_uses_the_current_spellbook() {
    let files = lesson(None, 1, 21, false);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(43_200);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"wizard_beginner"}]);
    });
    let save = read(&files).unwrap();
    let mut w = start(&save);
    let book = catalog().item_kind("wizard_beginner").unwrap();
    let id = w
        .instances()
        .find(|it| it.kind == book && it.position.is_none())
        .unwrap()
        .id;
    assert!(w.study_spell(id, SUBJECT).unwrap());
    let mut w = restored(&save, &w);
    assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, 0);
    assert_eq!(w.pending_lesson(1).unwrap().remaining(), 21);
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let w = restored(&save, &w);
    let receipt = &w.mission_lessons().unwrap()[&1];
    assert!(matches!(receipt.xp, 1 | 2));
    assert!(!receipt.learned_new_spell());
    assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, receipt.xp);
    assert!(!w.has_mutation("MAGUS"));
}

/// A null entry means the student was new. Deleting it must not be a
/// second way to encode that state in either a lesson or its final event.
#[test]
fn spell_training_requires_an_explicit_unknown_level_and_previous_xp() {
    let save = read(&lesson(None, 1, 21, false)).unwrap();
    let mut w = start(&save);
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    let original = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    for (path, field) in [
        ("/community/events/lessons/1", "student"),
        ("/community/events/history/0/phase/study/spell", "previous"),
    ] {
        let mut row = original.clone();
        assert_eq!(
            row.pointer_mut(path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(field),
            Some(Value::Null)
        );
        assert!(
            serde_json::from_value::<crt_core::WorldSnapshot>(row).is_err(),
            "{path}"
        );
    }
}

/// Study from a physical book while the instructor's introductory course
/// is paused. Replay the same reading before either a paid or a free finish.
#[test]
fn book_spell_classes_merge_reading_and_training_on_the_original_timeline() {
    let files = lesson(None, 1, 21, true);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(43_200);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
        s["player"]["inv"] = json!([{"typeid":"wizard_beginner"}]);
    });
    let save = read(&files).unwrap();
    let open = || {
        let mut w = start(&save);
        w.enable_spellbook_classes().unwrap();
        w
    };
    let reopen = |world: &World<'_>| {
        let mut copy = open();
        copy.restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(bytes(&copy), bytes(world));
        copy
    };
    let mut w = open();
    let book = catalog().item_kind("wizard_beginner").unwrap();
    let id = w
        .instances()
        .find(|it| it.kind == book && it.position.is_none())
        .unwrap()
        .id;
    let duration = w.spell_study_time(SUBJECT).unwrap();
    assert_eq!(w.teachable_spells(1).unwrap()[0].price(false), 1000);
    assert!(w.study_spell(id, SUBJECT).unwrap());
    let w = reopen(&w);
    assert_eq!(w.elapsed_moves(), u64::from(duration));
    assert_eq!(w.teachable_spells(1).unwrap()[0].price(false), 500);
    assert!(w.has_mutation("MAGUS"));
    assert_eq!(w.known_spells().count(), 3);
    assert!(w.is_class_bonus_spell("create_rune_magus"));
    assert!(w.is_class_bonus_spell("crystallize_mana"));
    assert!(!w.is_class_bonus_spell(SUBJECT));
    assert_eq!(w.pending_lesson(1).unwrap().remaining(), 21);
    let mut legacy = start(&save);
    let initial = bytes(&legacy);
    assert!(legacy
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&legacy), initial);
    for paid in [false, true] {
        let mut student = reopen(&w);
        let action = if paid { buy() } else { NpcAction::ResumeLesson };
        let report = student.interact_npc(1, action).unwrap();
        assert_eq!(report.credit, if paid { 4500 } else { 5000 });
        let student = reopen(&student);
        let finished = &student.mission_lessons().unwrap()[&1];
        assert_eq!(finished.spell_expert(), Some(1));
        assert!(!finished.learned_new_spell());
        assert!(matches!(finished.xp, 1 | 2));
        assert_eq!(student.known_spells().count(), 3);
        assert_eq!(student.spell_progress(SUBJECT).unwrap().xp, finished.xp);
        let original: Value = serde_json::from_slice(&bytes(&student)).unwrap();
        for (path, value) in [
            ("/community/events/spell_training/books/read/0/at", json!(1)),
            (
                "/community/events/spell_training/books/read/0/moves",
                json!(duration - 1),
            ),
            (
                "/community/events/spell_training/books/read/0/spell",
                json!("crystallize_mana"),
            ),
            (
                "/community/events/spell_training/books/bonus",
                json!([SUBJECT]),
            ),
            ("/community/events/spell_training/classes", json!([])),
            ("/magic/studied/magic_missile", json!("priest_beginner")),
        ] {
            let mut row = original.clone();
            *row.pointer_mut(path).unwrap_or_else(|| panic!("{path}")) = value;
            let mut fresh = open();
            let before = bytes(&fresh);
            assert!(
                fresh
                    .restore_snapshot(&serde_json::from_value(row).unwrap(), |_| unreachable!())
                    .is_err(),
                "{path}"
            );
            assert_eq!(before, bytes(&fresh));
        }
    }
}

/// A directly read, classless scroll has priority over later automatic
/// grants of that same spell. A second reading cannot reset either source.
#[test]
fn book_spell_classes_remember_a_scroll_read_before_enrollment() {
    let files = lesson(None, 1, 21, false);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(43_200);
        s["player"]["inv"] = json!([{"typeid":"spell_scroll_crystallize_mana"}]);
        s["player"]["worn"] = json!([{"typeid":"backpack"}]);
    });
    let save = read(&files).unwrap();
    let mut fresh = start(&save);
    fresh.enable_spellbook_classes().unwrap();
    let mut w = fresh.clone();
    let book = catalog()
        .item_kind("spell_scroll_crystallize_mana")
        .unwrap();
    let id = w
        .instances()
        .find(|it| it.kind == book && it.position.is_none())
        .unwrap()
        .id;
    let shared = "crystallize_mana";
    assert!(w.study_spell(id, shared).unwrap());
    assert_eq!(w.known_spells().count(), 1);
    assert!(!w.has_mutation("MAGUS"));
    w.interact_npc(1, NpcAction::ResumeLesson).unwrap();
    fresh
        .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&fresh), bytes(&w));
    assert_eq!(fresh.known_spells().count(), 3);
    assert!(!fresh.is_class_bonus_spell(shared));
    assert!(!fresh.is_class_bonus_spell(SUBJECT));
    assert!(fresh.is_class_bonus_spell("create_rune_magus"));
    assert!(!fresh.can_study_spell(shared));
    assert!(fresh.study_spell(id, shared).is_err());
    assert_eq!(bytes(&fresh), bytes(&w));
}

#[path = "native_practice.rs"]
mod native_practice;
#[path = "native_reading.rs"]
mod native_reading;

#[path = "book_practice.rs"]
mod book_practice;
