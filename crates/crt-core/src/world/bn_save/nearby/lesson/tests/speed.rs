use super::{recovery::opening, *};
use crate::{community::NpcAction, Load, Point};

fn survivor(speed: Option<Value>, bonus: i32) -> Result<BnSave> {
    let mut player = json!({"id":1,"name":"Student","abs_pos":[-7,-7,0],"stamina":8000,
        "str_max":8,"dex_max":8,"int_max":6,"per_max":8,"speed_bonus":bonus,
        "focus_pool":31,"skills":{"speech":{"level":1,"exercise":73},"melee":{"level":3}}});
    if let Some(speed) = speed {
        player["speed"] = speed;
    }
    let row = json!({"turn":17,"player":player});
    BnSave::parse(&format!("# version 30\n{row}"), &imported().0)
}

fn resumed(speed: u16) -> BnSave {
    let mut save = imported().1.clone();
    let student = survivor(Some(json!(speed)), 0).unwrap();
    save.profile = student.profile;
    save.actors = student.actors;
    save.base_speed = student.base_speed;
    save.nearby.as_mut().unwrap().actors.residents[1].position = Point { x: 66, y: 65 };
    save.validate().unwrap();
    save
}

/// Default and omitted speed must preserve the old checkpoint bytes. The
/// native bonus is a cached sum, so changing only that sum has no effect.
#[test]
fn native_speed_preserves_legacy_saves_and_rejects_invalid_bases() {
    let legacy = survivor(None, 0).unwrap();
    let bytes = serde_json::to_vec(&legacy).unwrap();
    assert_eq!(legacy.base_speed(), None);
    assert_eq!(
        serde_json::to_vec(&survivor(Some(json!(100)), -25).unwrap()).unwrap(),
        bytes
    );
    let world = opening(&resumed(100));
    assert_eq!((world.base_speed(), world.speed()), (100, 100));
    assert!(serde_json::to_value(world.snapshot().unwrap())
        .unwrap()
        .get("base_speed")
        .is_none());
    for invalid in [json!(0), json!(-1), json!(65536), json!("80"), Value::Null] {
        assert!(survivor(Some(invalid), 0).is_err());
    }
    let slow = survivor(Some(json!(80)), -25).unwrap();
    assert_eq!(slow.base_speed(), Some(80));
    assert_eq!(
        serde_json::to_vec(&slow).unwrap(),
        serde_json::to_vec(&survivor(Some(json!(80)), 12).unwrap()).unwrap()
    );
    for bad in [0, 100] {
        let mut value = serde_json::to_value(&slow).unwrap();
        value["base_speed"] = json!(bad);
        assert!(serde_json::from_value::<BnSave>(value)
            .unwrap()
            .validate()
            .is_err());
    }
}

/// BN's restored speech lesson has 6681 units left. Speed 80, INT 6 and
/// melee 3 give 90 units a second, including a final partial second.
#[test]
fn native_speed_replays_the_75_second_lesson() {
    let save = resumed(80);
    let initial = opening(&save);
    let mut world = initial.clone();
    assert_eq!((world.speed(), world.elapsed_cost(100)), (80, 125));
    assert_eq!(
        world.lesson_duration(world.pending_lesson(2).unwrap()),
        7500
    );
    for (elapsed, remaining) in [(3000, 3981), (3000, 1281), (1500, 0)] {
        let result = world.interact_npc(2, NpcAction::ResumeLesson).unwrap();
        assert_eq!(result.elapsed, elapsed);
        let lesson = &world.mission_lessons().unwrap()[&2];
        assert_eq!(
            (lesson.last_rate, lesson.remaining()),
            (Some(90), remaining)
        );
        assert_eq!(lesson.xp, if remaining == 0 { 200 } else { 0 });
        let bytes = serde_json::to_vec(&world.snapshot().unwrap()).unwrap();
        let mut restored = initial.clone();
        restored
            .restore_snapshot(&serde_json::from_slice(&bytes).unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(
            serde_json::to_vec(&restored.snapshot().unwrap()).unwrap(),
            bytes
        );
        world = restored;
    }
    assert_eq!(world.elapsed_moves(), 7500);
    assert_eq!(world.training().unwrap().practice["speech"], 273);
    // A minute passes during the lesson. Focus must recover just as it
    // would while waiting, with no extra charge from direct instruction.
    let mut waiting = initial;
    waiting.advance_time(7500).unwrap();
    assert_eq!(
        world.training().unwrap().focus,
        waiting.training().unwrap().focus
    );
    assert_eq!(world.npc(2).unwrap().credit, 5000);
}

/// The saved base fixes the speed floor, while a cold body and extra weight
/// still change current speed. Reopening must not apply a second penalty.
#[test]
fn native_speed_keeps_live_load_and_temperature_separate() {
    let save = resumed(80);
    let mut initial = opening(&save);
    initial.enable_environment(save.calendar(), 42).unwrap();
    let load = Load {
        weight_mg: 2,
        capacity_mg: 1,
        ..Load::default()
    };
    assert_eq!(initial.speed_with_load(load), 55);
    let extreme = Load {
        weight_mg: 5,
        ..load
    };
    assert_eq!(initial.speed_with_load(extreme), 20);
    assert_eq!(opening(&resumed(83)).speed_with_load(extreme), 21);
    let mut raw = serde_json::to_value(initial.snapshot().unwrap()).unwrap();
    assert_eq!(raw["base_speed"], json!(80));
    raw["environment"]["exposure"]["body_temp_centi_c"] = json!(3500);
    let mut cold = initial.clone();
    cold.restore_snapshot(
        &serde_json::from_value(raw.clone()).unwrap(),
        |_| unreachable!(),
    )
    .unwrap();
    assert_eq!(
        (cold.base_speed(), cold.speed(), cold.speed_with_load(load)),
        (80, 70, 45)
    );
    let mut again = initial.clone();
    again
        .restore_snapshot(&cold.snapshot().unwrap(), |_| unreachable!())
        .unwrap();
    assert_eq!(again.speed(), 70);
    for bad in [Some(90), None] {
        let mut changed = raw.clone();
        if let Some(speed) = bad {
            changed["base_speed"] = json!(speed);
        } else {
            changed.as_object_mut().unwrap().remove("base_speed");
        }
        assert!(initial
            .clone()
            .restore_snapshot(
                &serde_json::from_value(changed).unwrap(),
                |_| unreachable!()
            )
            .is_err());
    }
}
