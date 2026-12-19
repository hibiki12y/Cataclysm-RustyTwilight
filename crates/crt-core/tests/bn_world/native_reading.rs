//! Resume an actual active study and a separate paused class in one save.
//! The book itself is absent, as is the case for some native activities.
use super::*;

fn source(speed: u32, remaining: u32, turn: u32) -> BnSave {
    let files = lesson(None, 1, 21, true);
    edit_native(&files, "test.sav", |s| {
        s["turn"] = json!(turn);
        let player = &mut s["player"];
        player["speed"] = json!(speed);
        player["activity"] = json!({
            "type":"ACT_STUDY_SPELL","index":-1,"actor":null,"name":SUBJECT,
            "moves_total":360000,"moves_left":remaining,
            "values":[0,0,0,(360000 - remaining)/speed],"str_values":["","learn"]
        });
    });
    let save = read(&files).unwrap();
    assert_eq!(save.spell_study().unwrap().remaining, remaining);
    assert!(save.native_lesson().unwrap().paused);
    drop(files);
    serde_json::from_slice(&serde_json::to_vec(&save).unwrap()).unwrap()
}

pub(super) fn configured(save: &BnSave) -> World<'static> {
    let mut world = start(save);
    world.enable_spellbook_classes().unwrap();
    world.enable_native_spell_study(save).unwrap();
    world
}

pub(super) fn reopen(save: &BnSave, world: &World<'_>) -> World<'static> {
    let stored = bytes(world);
    let mut resumed = configured(save);
    resumed
        .restore_snapshot(
            &serde_json::from_slice(&stored).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert_eq!(bytes(&resumed), stored);
    resumed
}

/// At speed 83 the captured BN activity has 29 work units left on
/// turn 4337. Also test the two boundaries on either side of a whole tick.
#[test]
fn native_reading_resolves_exact_and_partial_final_turns_without_a_book() {
    for (remaining, elapsed) in [(29, 100), (83, 100), (84, 200), (166, 200), (167, 300)] {
        let save = source(83, remaining, 43_200);
        let mut world = configured(&save);
        assert_eq!(world.speed(), 83);
        assert_eq!(
            world.pending_spell_study().unwrap(),
            crt_core::PendingSpellStudy {
                spell: SUBJECT,
                required: 360_000,
                remaining,
                practice: None,
                moves: elapsed
            }
        );
        let initial = bytes(&world);
        assert!(world.enable_native_spell_study(&save).is_err());
        assert_eq!(bytes(&world), initial);
        let mut world = reopen(&save, &world);
        assert!(world.resume_spell_study().unwrap());
        let mut world = reopen(&save, &world);
        assert_eq!(world.elapsed_moves(), u64::from(elapsed));
        assert_eq!(world.spell_progress(SUBJECT).unwrap().xp, 0);
        assert!(world.has_mutation("MAGUS"));
        assert!(world.is_class_bonus_spell("create_rune_magus"));
        assert!(world.is_class_bonus_spell("crystallize_mana"));
        assert!(!world.is_class_bonus_spell(SUBJECT));
        assert_eq!(world.known_spells().count(), 3);
        assert!(world.pending_spell_study().is_none());
        let before = bytes(&world);
        assert!(world.resume_spell_study().is_err());
        assert_eq!(bytes(&world), before);
        assert_eq!(world.pending_lesson(1).unwrap().remaining(), 21);
        assert_eq!(world.npc(1).unwrap().credit, 5000);
    }
}

/// BN will not put this activity on the backlog. Even a fractional wait
/// forfeits it. Confirm the distinct, paid teacher's course can still finish.
#[test]
fn native_reading_expires_on_other_work_and_preserves_the_teacher() {
    let save = source(100, 100, 43_200);
    for resume in [false, true] {
        let mut world = configured(&save);
        if resume {
            assert!(world.resume_spell_study().unwrap());
        } else {
            world.advance_time(1).unwrap();
        }
        let mut world = reopen(&save, &world);
        assert!(world.pending_spell_study().is_none());
        assert_eq!(world.has_mutation("MAGUS"), resume);
        assert!(world.resume_spell_study().is_err());
        let price = if resume { 500 } else { 1000 };
        assert_eq!(world.teachable_spells(1).unwrap()[0].price(false), price);
        world.interact_npc(1, buy()).unwrap();
        let world = reopen(&save, &world);
        let result = &world.mission_lessons().unwrap()[&1];
        assert_eq!(world.npc(1).unwrap().credit, 5000 - price);
        assert_eq!(result.learned_new_spell(), !resume);
        assert_eq!(world.spell_progress(SUBJECT).unwrap().xp, result.xp);
        assert_eq!(result.xp > 0, resume);
        assert_eq!(world.known_spells().count(), 3);
    }
}

/// The initial work comes from the BN import. The work per turn, final
/// turn and the new spell's zero XP must also match the restored world.
#[test]
fn native_reading_rejects_edited_history_progress_and_grants_atomically() {
    let save = source(83, 166, 43_200);
    let mut world = configured(&save);
    assert!(world.resume_spell_study().unwrap());
    let snapshot: Value = serde_json::from_slice(&bytes(&world)).unwrap();
    for (field, value) in [
        ("source/spell", json!("phase_door")),
        ("source/turns", json!(0)),
        ("source/remaining", json!(83)),
        ("source/required", json!(719_999)),
        ("completed", json!([])),
        ("completed/0/turns", json!(0)),
        ("completed/0/turns", json!(1)),
        ("completed/0/turns", json!(3)),
        ("completed/0/units", json!(0)),
        ("completed/0/units", json!(82)),
        ("completed/0/units", json!(u32::MAX)),
        (
            "completed",
            json!([{"turns":1,"units":83},{"turns":1,"units":83}]),
        ),
        (
            "completed",
            json!([{"turns":1,"units":83},{"turns":1,"units":82},{"turns":1,"units":81}]),
        ),
        ("xp", json!(1)),
    ] {
        let mut edited = snapshot.clone();
        let pointer = if field == "xp" {
            format!("/magic/progression/xp/{SUBJECT}")
        } else {
            format!("/community/events/spell_training/books/native/{field}")
        };
        *edited
            .pointer_mut(&pointer)
            .unwrap_or_else(|| panic!("{field}")) = value;
        let mut fresh = configured(&save);
        let initial = bytes(&fresh);
        let result =
            fresh.restore_snapshot(&serde_json::from_value(edited).unwrap(), |_| unreachable!());
        assert!(result.is_err(), "{field}");
        assert_eq!(bytes(&fresh), initial);
    }
    let mut prior = start(&save);
    prior.enable_spellbook_classes().unwrap();
    let before = bytes(&prior);
    assert!(prior
        .restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .is_err());
    assert_eq!(bytes(&prior), before);
}
