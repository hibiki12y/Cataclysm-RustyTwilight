//! An imported BN map has a sleep question and a separate numbered rest menu.

use super::{
    mobility::leash::{pen_with, reload},
    *,
};
use crate::{
    client::{
        tests::{assert_same, Table},
        Command, Input,
    },
    controls::{
        interrupt::{Distraction, Task},
        panels::tests::replayed,
        Mode,
    },
    view::panels::current,
};
use serde_json::json;

/// A turret with a broken gun stays in reach without hurting the survivor.
fn by_turret(name: &str) -> Session<'static> {
    pen_with(name, Start::default(), |raw| {
        raw["player"]["worn"] = json!([{"typeid": "wristwatch"}]);
        raw["active_monsters"] = json!([{
            "typeid": "mon_turret_light", "pos_abs": [3, 2, 0], "hp": 15,
            "special_attacks": {"gun": {"enabled": false, "cooldown": 0}}
        }]);
    })
}

/// The sleep key used to open a wait. Restore both pages of the sleep
/// question, cancel for free and compare a real attempt with its replay.
#[test]
fn imported_sleep_asks_before_setting_an_alarm() {
    let mut game = by_turret("sleep-alarm");
    let mut table = Table::new(&game);
    let choose = |row| Command::Choose {
        panel: "sleep".into(),
        row,
        action: '.',
    };
    table.done(Command::Panel { id: "sleep".into() }, &mut game);
    let mut prompt = reload(&game);
    let list = current(&prompt, Language::En).unwrap();
    assert_eq!(list.id, "sleep");
    assert!(list.title.contains("Are you sure you want to sleep?"));
    assert!(current(&prompt, Language::Ko)
        .unwrap()
        .title
        .contains("주무시겠습니까"));
    table.done(choose(11), &mut prompt);
    assert_eq!(prompt.mode, Mode::Move);
    assert!(prompt.commands().is_empty());
    assert_eq!(prompt.mission.world.elapsed_moves(), 0);

    table.done(choose(10), &mut game);
    let mut alarm = reload(&game);
    assert!(current(&alarm, Language::En)
        .unwrap()
        .title
        .contains("Set an alarm?"));
    assert!(alarm.commands().is_empty());
    assert_eq!(alarm.mission.world.elapsed_moves(), 0);
    table.done(choose(3), &mut alarm);
    assert_eq!(alarm.commands(), "{sleep:3:.}");
    assert_eq!(alarm.mission.world.alarm_at(), Some(1_080_000));
    assert_same(&alarm, &replayed(&alarm), "sleep with an alarm");

    table.done(choose(1), &mut game);
    assert_eq!(game.commands(), "{sleep:1:.}");
    assert_eq!(game.mission.world.alarm_at(), None);
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_same(&game, &replayed(&game), "sleep without an alarm");
}

/// A prior rest menu can be saved before the duration is chosen. Resume
/// it and check that Z still selects a five-minute sleep, not a wait.
#[test]
fn imported_sleep_keeps_numbered_rest_records() {
    let mut game = by_turret("sleep-numbered");
    let mut table = Table::new(&game);
    table.type_keys("~z", &mut game);
    let mut saved = reload(&game);
    assert_eq!(saved.mode, Mode::Rest);
    assert!(saved.sleeping);
    assert_eq!(saved.wait_moves('2'), Some(30_000));
    table.press(Input::Char('2'), &mut saved);
    assert_eq!(saved.commands(), "~z2");
    assert_same(&saved, &replayed(&saved), "numbered sleep");
    table.type_keys("a3", &mut game);
    assert_eq!(game.commands(), "~za3");
    assert_same(&game, &replayed(&game), "numbered alarm");
}

/// A nearby enemy must leave the remaining time up to the player. Save the
/// first question, then continue, stop, ignore and change the manager on copies.
#[test]
fn imported_wait_asks_about_the_nearby_turret() {
    let mut game = by_turret("wait-danger");
    let mut table = Table::new(&game);
    let hp = game.mission.world.hp();
    for key in "~2".chars() {
        table.press(Input::Char(key), &mut game);
    }
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    assert_eq!(game.mission.world.hp(), hp);
    let question = current(&game, Language::En).expect("stop waiting?");
    assert_eq!(question.id, "interrupted");
    assert!(
        question
            .title
            .contains("turret is dangerously close! Stop waiting?"),
        "{question:?}"
    );
    let ko = current(&game, Language::Ko).unwrap();
    assert!(ko.title.contains("가깝습니다! 대기(을)를 멈춥니까?"));
    let mut saved = reload(&game);
    let check = |s: &Session, left| {
        let asked = s.scenario_controls.interrupted.as_ref().unwrap();
        assert_eq!(asked.kind, Distraction::HostileNear);
        assert_eq!(asked.task, Task::Wait { key: '2', left });
        assert!(s.visible_messages().all(|(_, entry)| {
            !entry.message.text(Language::En).contains("Wait stopped")
                && !entry.message.text(Language::Ko).contains("대기 중단")
        }));
    };
    check(&saved, 29_900);
    for task in [
        Task::Job,
        Task::Wait {
            key: '9',
            left: 100,
        },
    ] {
        let mut invalid = saved.scenario_controls.clone();
        invalid.interrupted.as_mut().unwrap().task = task;
        assert!(invalid.validate(&saved.mission).is_err());
    }
    table.press(Input::Char('n'), &mut saved);
    check(&saved, 29_800);
    table.press(Input::Char('Y'), &mut saved);
    assert_eq!(saved.mission.world.elapsed_moves(), 200);
    assert_eq!(saved.mode, Mode::Move);
    assert_same(&saved, &replayed(&saved), "continue then stop");

    let mut ignored = reload(&game);
    table.press(Input::Char('I'), &mut ignored);
    assert_eq!(ignored.mission.world.elapsed_moves(), 30_000);
    assert_eq!(ignored.mode, Mode::Move);
    assert_same(&ignored, &replayed(&ignored), "finish this wait");
    for key in "~2".chars() {
        table.press(Input::Char(key), &mut ignored);
    }
    check(&ignored, 29_900);

    table.press(Input::Char('M'), &mut game);
    assert_eq!(game.panel().unwrap().id, "distractions");
    game.pick("distractions", 5, '.').unwrap();
    table.press(Input::Esc, &mut game);
    let mut managed = reload(&game);
    for key in "~2".chars() {
        table.press(Input::Char(key), &mut managed);
    }
    assert_eq!(managed.mission.world.elapsed_moves(), 30_100);
    assert_eq!(managed.mode, Mode::Move);
    assert_same(&managed, &replayed(&managed), "manager setting");
}

/// An old wait stopped immediately. Its missing answer must not consume
/// the next wait's answer, even if whitespace separates the records.
#[test]
fn imported_wait_preserves_an_older_stop() {
    let mut game = by_turret("wait-older");
    game.replay("~2").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    assert_eq!(game.mode, Mode::Move);
    assert!(game.scenario_controls.interrupted.is_none());
    assert!(frame(&game, Language::En).contains("Wait stopped: an enemy is close."));
    assert!(frame(&game, Language::Ko).contains("대기 중단: 적이 가까이 있습니다."));
    let mut saved = reload(&game);
    saved.replay("~2 {interrupted:4:.}").unwrap();
    assert_eq!(saved.mission.world.elapsed_moves(), 30_100);
    assert_same(&saved, &replayed(&saved), "old stop and new answer");
}

/// Ignoring a close enemy must not hide a ringing clock. Resuming after
/// the ring still ignores that enemy until the original wait has finished.
#[test]
fn imported_wait_keeps_the_alarm_separate_from_the_enemy() {
    let mut game = by_turret("wait-clock");
    let mut table = Table::new(&game);
    for key in "~a0~3i".chars() {
        table.press(Input::Char(key), &mut game);
    }
    let mut saved = reload(&game);
    let alarm = saved.scenario_controls.interrupted.as_ref().unwrap();
    assert_eq!(alarm.kind, Distraction::Alert);
    assert!(alarm.ignored.iter().eq([&Distraction::HostileNear]));
    assert_eq!(saved.mission.world.elapsed_moves(), 180_000);
    table.press(Input::Char('N'), &mut saved);
    assert_eq!(saved.mission.world.elapsed_moves(), 360_000);
    assert_eq!(saved.mode, Mode::Move);
    assert_same(&saved, &replayed(&saved), "alarm after ignoring the turret");
}
