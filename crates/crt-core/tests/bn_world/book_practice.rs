//! Read carried BN manuals on either side of a teacher's final turn.
//! Exercise and spell XP are separate even after the same book is reused.
use super::*;
use crt_core::{FieldKind, SpellPracticeDuration as Duration};

fn student(xp: Option<u32>, speed: u32) -> (World<'static>, u64) {
    let files = books(
        json!([]),
        xp.map_or_else(|| json!([]), |n| json!([{"id":SUBJECT,"xp":n}])),
    );
    equip(&files, speed);
    let save = read(&files).unwrap();
    drop(files);
    let mut w = native_reading::configured(&save);
    w.enable_book_practice().unwrap();
    let manual = carried(&w);
    (w, manual)
}

fn equip(files: &Files, speed: u32) {
    edit_native(files, "test.sav", |s| {
        s["turn"] = json!(43_200);
        let p = &mut s["player"];
        p["speed"] = json!(speed);
        p["worn"] = json!([{"typeid":"backpack"}]);
        p["inv"] = json!([{"typeid":"wizard_beginner"}]);
    });
}

fn carried(world: &World<'_>) -> u64 {
    world
        .instances()
        .find(|it| it.position.is_none() && world.item_id(it.kind) == "wizard_beginner")
        .unwrap()
        .id
}

fn reload<'a>(initial: &World<'a>, played: &World<'_>) -> World<'a> {
    let mut copy = initial.clone();
    copy.restore_snapshot(&played.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(bytes(&copy), bytes(played));
    copy
}

/// Timed practice continues after promotion and spends the final fraction
/// of work as one turn. The estimate for a promotion stays unknown.
#[test]
fn book_practice_estimates_all_durations_and_rounds_the_last_tick() {
    for speed in [83_u32, 100, 137] {
        let (start, manual) = student(Some(4880), speed);
        assert_eq!(start.speed(), speed);
        let mut world = start.clone();
        for (duration, work) in
            Duration::ALL
                .into_iter()
                .zip([180_000_u32, 360_000, 720_000, 1_440_000, 2_880_000, 0])
        {
            assert_eq!(
                world.book_practice_moves(duration),
                (work != 0).then(|| work.div_ceil(speed) * 100)
            );
        }
        let moves = 180_000_u32.div_ceil(speed) * 100;
        assert_eq!(world.spell_study_time(SUBJECT), Some(moves));
        assert!(world.study_spell(manual, SUBJECT).unwrap());
        let copy = reload(&start, &world);
        assert_eq!(copy.elapsed_moves(), u64::from(moves));
        assert!(copy.spell_progress(SUBJECT).unwrap().xp > 4881);
        assert_eq!(copy.skill("spellcraft"), 1);
        assert_eq!(copy.known_spells().count(), 1);
        assert!(!copy.has_mutation("MAGUS"));
        assert_eq!(carried(&copy), manual);
    }
}

/// A timed session can carry experience past the spell cap. Choosing a
/// level goal instead stops on its first point. Neither permits a new run.
#[test]
fn book_practice_stops_at_the_selected_goal_and_refuses_another_at_the_cap() {
    let (start, manual) = student(Some(173_587), 100);
    for goal in [Duration::UntilLevel, Duration::HalfHour] {
        let mut world = start.clone();
        assert!(world.practice_from_book(manual, SUBJECT, goal).unwrap());
        let mut copy = reload(&start, &world);
        let progress = copy.spell_progress(SUBJECT).unwrap();
        assert_eq!(progress.next, None);
        if goal == Duration::UntilLevel {
            assert_eq!(progress.xp, 173_588);
            assert!(copy.elapsed_moves() < 180_000);
            assert_eq!(copy.training().unwrap().experience, 1);
        } else {
            assert!(progress.xp > 173_588);
            assert_eq!(copy.elapsed_moves(), 180_000);
        }
        assert!(copy.practice_from_book(manual, SUBJECT, goal).is_err());
        assert!(copy.study_spell(manual, SUBJECT).is_err());
        assert_eq!(bytes(&copy), bytes(&world));
    }
}

/// First learn from a manual during a suspended course. Read before and
/// after the teacher's turn, and restore each intermediate journal.
#[test]
fn book_practice_orders_first_reading_two_sessions_and_a_teacher() {
    let files = lesson(None, 1, 21, true);
    equip(&files, 100);
    let save = read(&files).unwrap();
    let mut initial = native_reading::configured(&save);
    let mut legacy = initial.clone();
    initial.enable_book_practice().unwrap();
    let manual = carried(&initial);
    let mut world = initial.clone();
    assert!(world
        .practice_from_book(manual, SUBJECT, Duration::OneHour)
        .is_err());
    assert_eq!(bytes(&world), bytes(&initial));
    assert!(world.study_spell(manual, SUBJECT).unwrap());
    let mut world = reload(&initial, &world);
    assert!(world
        .practice_from_book(manual, SUBJECT, Duration::HalfHour)
        .unwrap());
    let mut world = reload(&initial, &world);
    let first = world.spell_progress(SUBJECT).unwrap().xp;
    assert!(first > 0);
    assert_eq!(world.pending_lesson(1).unwrap().remaining(), 21);
    world.interact_npc(1, buy()).unwrap();
    let mut world = reload(&initial, &world);
    let taught = world.spell_progress(SUBJECT).unwrap().xp;
    assert_eq!(taught, first + world.mission_lessons().unwrap()[&1].xp);
    assert!(taught > first);
    let mut direct = world.clone();
    assert!(world
        .practice_from_book(manual, SUBJECT, Duration::OneHour)
        .unwrap());
    let world = reload(&initial, &world);
    assert!(direct
        .practice_from_book(manual, SUBJECT, Duration::OneHour)
        .unwrap());
    assert_eq!(bytes(&world), bytes(&direct));
    assert!(world.spell_progress(SUBJECT).unwrap().xp > taught);
    assert!(world.has_mutation("MAGUS"));
    assert_eq!(world.known_spells().count(), 3);
    assert_eq!(world.npc(1).unwrap().credit, 4500);
    assert!(legacy
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    let mut edited: Value = serde_json::from_slice(&bytes(&world)).unwrap();
    let sessions = &mut edited["community"]["events"]["spell_training"]["books"]["sessions"];
    assert_eq!(sessions.as_array().unwrap().len(), 2);
    sessions[1]["at"] = sessions[0]["at"].clone();
    let mut copy = initial.clone();
    assert!(copy
        .restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&copy), bytes(&initial));
}

/// A held item must teach this spell. When a fire interrupts practice,
/// save the lost turn but award neither class nor exercise.
#[test]
fn book_practice_requires_the_right_book_and_stops_on_damage() {
    let (mut initial, manual) = student(Some(4880), 100);
    let mut w = initial.clone();
    let pack = w
        .instances()
        .find(|i| w.item_id(i.kind) == "backpack")
        .unwrap()
        .id;
    for id in [0, pack, u64::MAX] {
        assert!(w
            .practice_from_book(id, SUBJECT, Duration::UntilLevel)
            .is_err());
        assert_eq!(bytes(&w), bytes(&initial));
    }
    initial
        .enable_environment(crt_core::Calendar::default(), 42)
        .unwrap();
    initial
        .add_field(initial.player(), FieldKind::Fire, 2)
        .unwrap();
    let mut w = initial.clone();
    assert!(!w
        .practice_from_book(manual, SUBJECT, Duration::UntilLevel)
        .unwrap());
    let w = reload(&initial, &w);
    assert_eq!(w.elapsed_moves(), 100);
    assert_eq!(w.spell_progress(SUBJECT).unwrap().xp, 4880);
    assert_eq!(w.training().unwrap().experience, 0);
}

/// Recompute the XP and reject a substituted book, a changed duration,
/// extra turns and a forged award before changing the live world.
#[test]
fn book_practice_replays_the_journal_before_accepting_a_save() {
    let (initial, manual) = student(Some(4880), 100);
    let mut played = initial.clone();
    assert!(played
        .practice_from_book(manual, SUBJECT, Duration::UntilLevel)
        .unwrap());
    let snapshot: Value = serde_json::from_slice(&bytes(&played)).unwrap();
    let mut copy = initial.clone();
    for (key, value) in [
        ("at", json!(1)),
        ("previous", json!(4881)),
        ("manual", json!("backpack")),
        ("spell", json!("phase_door")),
        ("duration", json!("eight_hours")),
        ("record/periods/0/units", json!(1)),
        ("record/skill", json!(2)),
        ("record/exercise", json!(15)),
        ("record/end", json!("Dark")),
        ("record/elapsed", json!(u64::MAX)),
        ("xp", json!(4882)),
    ] {
        let mut bad = snapshot.clone();
        let path = if key == "xp" {
            format!("/magic/progression/xp/{SUBJECT}")
        } else {
            format!("/community/events/spell_training/books/sessions/0/{key}")
        };
        *bad.pointer_mut(&path).unwrap_or_else(|| panic!("{key}")) = value;
        assert!(
            copy.restore_snapshot(&serde_json::from_value(bad).unwrap(), |_| unreachable!())
                .is_err(),
            "{key}"
        );
        assert_eq!(bytes(&copy), bytes(&initial));
    }
    assert_eq!(bytes(&reload(&initial, &played)), bytes(&played));
}
