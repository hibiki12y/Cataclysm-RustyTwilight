mod disabled;
use super::*;
use crate::{community::NpcAction, Point};

fn student(skills: Value) -> Result<BnSave> {
    let (data, _) = imported();
    let source = json!({"turn":17, "player":{
        "id":1,"name":"Student","abs_pos":[-7,-7,0],"stamina":8000,
        "str_max":8,"dex_max":8,"int_max":8,"per_max":8,"skills":skills}});
    BnSave::parse(&format!("# version 30\n{source}"), data)
}

pub(super) fn opening(save: &BnSave) -> World<'static> {
    let data = &imported().0;
    let mut world = save.build_nearby(data).unwrap();
    world.import_bn_save(save).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), save.calendar())
        .unwrap();
    save.populate_nearby(&mut world).unwrap();
    world.enable_mission_events(Some(save)).unwrap();
    world
        .enable_martial_arts(world.skill("unarmed"), &[])
        .unwrap();
    world.enable_mission_rewards().unwrap();
    world.enable_mission_payments(42).unwrap();
    world.enable_mission_standing(42).unwrap();
    world.enable_teacher_skills(42).unwrap();
    world.enable_mission_training().unwrap();
    world.enable_style_training().unwrap();
    world.enable_native_training(save).unwrap();
    world
}

/// Join a BN survivor with a nearby instructor. The remaining 21 moves
/// finish in one tick, making it easy to isolate the original exercise.
fn lesson(peak: u8) -> BnSave {
    let mut save = imported().1.clone();
    let student = student(json!({"speech":{"level":1,"exercise":73,"highestlevel":peak}})).unwrap();
    save.profile = student.profile;
    save.actors = student.actors;
    save.nearby.as_mut().unwrap().actors.residents[1].position = Point { x: 66, y: 65 };
    save.native_lesson.as_mut().unwrap().remaining = 21;
    save.validate().unwrap();
    save
}

/// Older numeric skills and stale peaks should preserve the legacy encoding.
/// A zero-level skill may still be recovering, even without any exercise.
#[test]
fn skill_recovery_reads_only_unrecovered_native_peaks() {
    let old = student(json!({"speech":1,"melee":{"level":2,"highestlevel":2},
        "cooking":{"level":1,"highestlevel":0}}))
    .unwrap();
    assert!(!old.has_skill_recovery());
    assert!(serde_json::to_value(old).unwrap()["actors"]
        .get("recovery")
        .is_none());
    let save = student(json!({"speech":{"level":0,"highestlevel":2}})).unwrap();
    assert!(save.has_skill_recovery());
    let mut raw = serde_json::to_value(&save).unwrap();
    assert_eq!(raw["actors"]["recovery"], json!({"speech":2}));
    for value in [json!(11), json!("2"), Value::Null] {
        assert!(student(json!({"speech":{"level":0,"highestlevel":value}})).is_err());
    }
    for value in [json!({"speech":0}), json!({"speech":11}), json!({"":3})] {
        raw["actors"]["recovery"] = value;
        assert!(serde_json::from_value::<BnSave>(raw.clone())
            .unwrap()
            .validate()
            .is_err());
    }
}

/// Practice doubles only the final award. It uses the same focus roll as a
/// normal skill, never bypasses a cap and stops at the previous maximum.
#[test]
fn skill_recovery_scales_practice_once_and_expires_at_the_peak() {
    let mut world = opening(&lesson(2));
    let mut normal = opening(&lesson(1));
    assert_eq!(world.practice("speech", 10, 0), 0);
    assert_eq!(world.practice("speech", 3, 1), 6);
    assert_eq!(normal.practice("speech", 3, 1), 3);
    assert_eq!(
        world.training().unwrap().focus,
        normal.training().unwrap().focus
    );
    assert_eq!(world.training().unwrap().practice["speech"], 79);
    assert_eq!(world.practice("speech", 1000, 1), 1980);
    let trained = world.training().unwrap();
    assert_eq!(trained.level("speech"), 2);
    assert_eq!(trained.practice["speech"], 0);
    assert!(trained.recovery.is_empty());
    assert_eq!(world.finish_skill_lesson("speech", 2).unwrap(), 300);
    assert_eq!(world.training().unwrap().practice["speech"], 300);
}

/// Replay the final lesson tick with the imported peak. Reaching it clears
/// the live bonus but cannot make the earlier double award disappear.
#[test]
fn skill_recovery_replays_lesson_xp_after_promotion() {
    for peak in [2, 3] {
        let save = lesson(peak);
        let mut world = opening(&save);
        let before = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
        let mut copy = opening(&save);
        copy.restore_snapshot(
            &serde_json::from_slice(&before).unwrap(),
            |_| unreachable!(),
        )
        .unwrap();
        for game in [&mut world, &mut copy] {
            let report = game.interact_npc(2, NpcAction::ResumeLesson).unwrap();
            assert_eq!(report.elapsed, 100);
            assert_eq!(game.mission_lessons().unwrap()[&2].xp, 400);
            let t = game.training().unwrap();
            assert_eq!(
                (
                    t.level("speech"),
                    t.practice["speech"],
                    t.experience,
                    t.focus
                ),
                (2, 0, 473, 100)
            );
            assert_eq!(
                t.recovery.get("speech").copied(),
                (peak > 2).then_some(peak)
            );
        }
        let after = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
        assert_eq!(
            serde_json::to_vec(&copy.snapshot().unwrap()).unwrap(),
            after
        );
        let mut restored = opening(&save);
        restored
            .restore_snapshot(&serde_json::from_slice(&after).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
            after
        );
        for (path, value) in [
            ("/community/events/lessons/2/xp", json!(200)),
            ("/training/experience", json!(400)),
        ] {
            let mut changed: Value = serde_json::from_slice(&after).unwrap();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(
                opening(&save)
                    .restore_snapshot(
                        &serde_json::from_value(changed).unwrap(),
                        |_| unreachable!()
                    )
                    .is_err(),
                "{path}"
            );
        }
        for wrong in [
            json!({"speech":2}),
            json!({"speech":4}),
            json!({"other":3}),
            json!({}),
        ] {
            if peak == 2 && wrong == json!({}) {
                continue;
            }
            let mut changed: Value = serde_json::from_slice(&after).unwrap();
            changed["training"]["recovery"] = wrong;
            assert!(opening(&save)
                .restore_snapshot(
                    &serde_json::from_value(changed).unwrap(),
                    |_| unreachable!()
                )
                .is_err());
        }
    }
}
