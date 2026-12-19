use super::*;

/// Keep the real import and nearby teacher in the same world. Speech has
/// a recovery bonus, while zero-level mechanics has no saved exercise.
fn disabled_lesson() -> BnSave {
    let mut save = lesson(2);
    let imported = student(json!({
        "speech":{"level":1,"highestlevel":2,"exercise":73,"istraining":false},
        "mechanics":{"level":0,"istraining":false},
        "cooking":{"level":0,"istraining":true},
        "firstaid":1
    }))
    .unwrap();
    save.profile = imported.profile;
    save.actors = imported.actors;
    save.validate().unwrap();
    save
}

/// Compare BN's numeric, missing and enabled switches with the older
/// checkpoint format. Only a literal false needs extra state.
#[test]
fn disabled_training_defaults_to_enabled_in_legacy_saves() {
    let mut baseline = None;
    for skill in [
        json!(1),
        json!({"level":1}),
        json!({"level":1,"istraining":true}),
    ] {
        let save = student(json!({"speech":skill})).unwrap();
        assert!(!save.has_disabled_training());
        let bytes = serde_json::to_vec(&save).unwrap();
        assert_eq!(&bytes, baseline.get_or_insert_with(|| bytes.clone()));
    }
    let save = lesson(1);
    let mut world = opening(&save);
    let snapshot = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    assert!(snapshot["training"].get("disabled_training").is_none());
    world
        .restore_snapshot(
            &serde_json::from_value(snapshot).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
    assert!(world.training().unwrap().is_training("speech"));
    assert_eq!(world.practice("speech", 5, 1), 5);
}

/// Reject malformed BN switches and edited checkpoint lists, even for
/// level-zero skills whose id does not appear in the survivor profile.
#[test]
fn disabled_training_rejects_invalid_flags_and_lists() {
    for flag in [json!(0), json!(1), json!("false"), Value::Null, json!([])] {
        assert!(student(json!({"speech":{"level":0,"istraining":flag}})).is_err());
    }
    let save = disabled_lesson();
    assert!(save.has_disabled_training());
    let mut raw = serde_json::to_value(&save).unwrap();
    assert_eq!(
        raw["actors"]["disabled_training"],
        json!(["mechanics", "speech"])
    );
    for value in [
        Value::Null,
        json!(false),
        json!([]),
        json!(["speech", "speech"]),
        json!(["speech", "mechanics"]),
        json!([" "]),
        json!(["broken\nid"]),
        json!(["x".repeat(129)]),
    ] {
        raw["actors"]["disabled_training"] = value;
        if let Ok(changed) = serde_json::from_value::<BnSave>(raw.clone()) {
            assert!(changed.validate().is_err());
        }
    }
}

/// A disabled skill gets no exercise or focus drain, even while recovering.
/// Confirm that practice with an enabled skill still works after reloading.
#[test]
fn disabled_training_preserves_focus_exercise_and_switches_on_reload() {
    let bytes = serde_json::to_vec(&disabled_lesson()).unwrap();
    let save: BnSave = serde_json::from_slice(&bytes).unwrap();
    save.validate().unwrap();
    let mut world = opening(&save);
    let before = world.training().unwrap().clone();
    for skill in ["speech", "mechanics"] {
        assert!(!before.is_training(skill));
        assert_eq!(world.practice(skill, 1000, 10), 0);
    }
    assert_eq!(world.training().unwrap(), &before);
    assert_eq!(world.practice("firstaid", 5, 1), 5);
    let saved = serde_json::to_value(world.snapshot().unwrap()).unwrap();
    let mut copy = opening(&save);
    copy.restore_snapshot(
        &serde_json::from_value(saved.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(copy.training(), world.training());
    assert_eq!(copy.practice("mechanics", 120, 0), 0);
    assert!(copy.training().unwrap().is_training("cooking"));
    assert!(copy.practice("cooking", 30, 0) > 0);
    for wrong in [
        None,
        Some(json!(["speech"])),
        Some(json!(["cooking", "mechanics", "speech"])),
    ] {
        let mut changed = saved.clone();
        if let Some(value) = wrong {
            changed["training"]["disabled_training"] = value;
        } else {
            changed["training"]
                .as_object_mut()
                .unwrap()
                .remove("disabled_training");
        }
        assert!(opening(&save)
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
    }
}

/// BN's train_finish bypasses the practice switch. Finish a real lesson,
/// check the doubled award and verify that the promoted skill stays off.
#[test]
fn disabled_training_allows_direct_teacher_awards() {
    let save = disabled_lesson();
    let mut world = opening(&save);
    world.interact_npc(2, NpcAction::ResumeLesson).unwrap();
    assert_eq!(world.mission_lessons().unwrap()[&2].xp, 400);
    let training = world.training().unwrap();
    assert_eq!(
        (
            training.experience,
            training.focus,
            training.level("speech")
        ),
        (473, 100, 2)
    );
    assert_eq!(training.practice["speech"], 0);
    assert!(!training.is_training("speech"));
    let mut copy = opening(&save);
    copy.restore_snapshot(&world.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(copy.practice("speech", 10, 2), 0);
    assert_eq!(copy.training(), world.training());
}
