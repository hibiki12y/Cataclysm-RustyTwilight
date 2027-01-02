use super::*;
use crt_core::Point;

use crate::{
    client::{
        tests::{assert_same, campaign, shelter, Table},
        Command, Input,
    },
    controls::{
        gear_testing::surrounded,
        panels::tests::{frames, reload, replayed},
        Mode,
    },
    view::panels::current,
};

fn open(table: &mut Table, game: &mut Session<'static>) {
    table.done(Command::Panel { id: WAIT.id.into() }, game);
}

fn keys(game: &Session) -> String {
    current(game, Language::En)
        .unwrap()
        .rows
        .iter()
        .map(|row| row.cells[0].chars().next().unwrap())
        .collect()
}

fn pick(table: &mut Table, game: &mut Session<'static>, key: char) {
    let row = current(game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.cells[0] == key.to_string())
        .unwrap_or_else(|| panic!("missing {key} in {}", keys(game)));
    table.done(
        Command::Choose {
            panel: WAIT.id.into(),
            row: row.id,
            action: '.',
        },
        game,
    );
}

fn wait(table: &mut Table, game: &mut Session<'static>) {
    open(table, game);
    if keys(game) == "wa" {
        pick(table, game, 'w');
    }
}

/// Verify all six BN durations in a fresh evac shelter, then compare a
/// five-minute choice with the old one-minute recording and replay both.
#[test]
fn scenario_wait_durations_do_not_reinterpret_raw_rest_history() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    wait(&mut table, &mut game);
    assert_eq!(keys(&game), "123456cdnkmW");
    let now = game.mission.clock().unwrap();
    let from_midnight = u32::from(now.hour) * HOUR + u32::from(now.minute) * MINUTE;
    let waits: Vec<_> = entries(&game, WAIT_TIMES, Language::En)
        .into_iter()
        .filter_map(|entry| {
            if let Choice::Wait(key, moves) = entry.choice {
                (key != WEATHER).then_some((key, moves))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        waits,
        [
            ('1', 5 * MINUTE),
            ('2', 30 * MINUTE),
            ('3', HOUR),
            ('4', 2 * HOUR),
            ('5', 3 * HOUR),
            ('6', 6 * HOUR),
            (
                'd',
                DAY + (u32::from(now.sunrise_minutes) + 15) * MINUTE - from_midnight
            ),
            ('n', 12 * HOUR - from_midnight),
            (
                'k',
                (u32::from(now.sunset_minutes) + 60) * MINUTE - from_midnight
            ),
            ('m', DAY - from_midnight),
        ]
    );
    assert_eq!(frames(&game).len(), 4);
    assert!(game.commands().is_empty());
    let mut game = reload(&game);
    pick(&mut table, &mut game, '1');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), u64::from(5 * MINUTE));
    assert_same(&game, &replayed(&game), "five minutes");
    game.replay("~1").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), u64::from(6 * MINUTE));
    assert_same(&game, &replayed(&game), "mixed history");
    let mut old = campaign(Default::default(), None);
    assert!(old.open_panel(WAIT.id).is_err());
    old.replay("~1").unwrap();
    assert_eq!(old.commands(), "~1");
    assert_eq!(old.mission.world.elapsed_moves(), u64::from(MINUTE));
}

/// A typed duration remains editable across a save. An invalid suffix or
/// empty confirmation cannot spend a turn or become a replay command.
#[test]
fn custom_wait_is_saved_replayed_and_rejects_bad_text() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    wait(&mut table, &mut game);
    pick(&mut table, &mut game, 'c');
    table.done(
        Command::Text {
            text: " 10 S ".into(),
        },
        &mut game,
    );
    let mut copy = reload(&game);
    assert_same(&game, &copy, "editable duration");
    table.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(
        copy.mission.world.elapsed_moves(),
        u64::from(10 * MOVES_PER_TURN)
    );
    assert_same(&copy, &replayed(&copy), "ten seconds");
    wait(&mut table, &mut copy);
    pick(&mut table, &mut copy, 'c');
    let commands = copy.commands().to_owned();
    table.done(
        Command::Text {
            text: "1hour".into(),
        },
        &mut copy,
    );
    assert!(copy.key('\n').is_err());
    assert_eq!(copy.commands(), commands);
    assert_eq!(
        copy.mission.world.elapsed_moves(),
        u64::from(10 * MOVES_PER_TURN)
    );
    assert!(copy.editing());
    table.press(Input::Esc, &mut copy);
    pick(&mut table, &mut copy, 'c');
    table.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.commands(), commands);
}

/// The same number means hours for the alarm and minutes for a wait.
/// A half-hour alarm stops an hour's wait and can also be cancelled for free.
#[test]
fn clock_offers_wait_set_change_and_cancel_before_choosing_a_duration() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    assert_eq!(keys(&game), "wa");
    pick(&mut table, &mut game, 'a');
    assert_eq!(keys(&game), "0123456789dnkm");
    pick(&mut table, &mut game, '1');
    assert_eq!(game.mission.world.until_alarm(), Some(u64::from(HOUR)));
    open(&mut table, &mut game);
    pick(&mut table, &mut game, 'a');
    assert_eq!(keys(&game), "0123456789dnkmx");
    pick(&mut table, &mut game, 'x');
    assert_eq!(game.mission.world.alarm_at(), None);
    open(&mut table, &mut game);
    pick(&mut table, &mut game, 'a');
    pick(&mut table, &mut game, '0');
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(
        game.mission.world.until_alarm(),
        Some(u64::from(30 * MINUTE))
    );
    let mut numbered = reload(&game);
    for key in "~3".chars() {
        numbered.key(key).unwrap();
    }
    assert_eq!(keys(&numbered), "YNMI");
    table.press(Input::Char('N'), &mut numbered);
    assert_eq!(numbered.mission.world.elapsed_moves(), u64::from(HOUR));
    assert_same(
        &numbered,
        &replayed(&numbered),
        "numbered wait in a scenario",
    );
    let mut copy = reload(&game);
    wait(&mut table, &mut copy);
    pick(&mut table, &mut copy, '3');
    assert_eq!(copy.mission.world.elapsed_moves(), u64::from(30 * MINUTE));
    assert_eq!(copy.mission.world.alarm_at(), None);
    table.press(Input::Char('Y'), &mut copy);
    assert_same(&copy, &replayed(&copy), "alarm and wait");
}

/// Ring five minutes before the end of a scenario wait. Both language
/// versions must offer BN's four answers, including after a save.
#[test]
fn a_half_hour_alarm_leaves_five_minutes_to_finish() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    pick(&mut table, &mut game, 'a');
    pick(&mut table, &mut game, '0');
    for choice in ['1', '2'] {
        wait(&mut table, &mut game);
        pick(&mut table, &mut game, choice);
    }
    let due = u64::from(30 * MINUTE);
    assert_eq!(game.mission.world.elapsed_moves(), due);
    assert_eq!(game.mission.world.alarm_at(), None);
    let list = current(&game, Language::En).expect("ask before ending the wait");
    assert_eq!(list.title, "Your alarm is going off. Stop waiting?");
    assert_eq!(keys(&game), "YNMI");
    let saved = reload(&game);
    assert_same(&saved, &game, "saved question");
    assert!(current(&saved, Language::Ko)
        .unwrap()
        .title
        .contains("알람이 울립니다."));
    for key in ['y', 'N', 'i', 'M'] {
        let mut copy = reload(&game);
        table.press(Input::Char(key), &mut copy);
        let minutes = if matches!(key, 'N' | 'i') { 35 } else { 30 };
        assert_eq!(
            copy.mission.world.elapsed_moves(),
            u64::from(minutes * MINUTE),
            "{key}"
        );
        assert!(copy.scenario_controls.interrupted.is_none());
        if key == 'M' {
            assert_eq!(copy.panel().unwrap().id, "distractions");
            table.press(Input::Esc, &mut copy);
        }
        assert_eq!(copy.mode, Mode::Move);
        assert_same(&copy, &replayed(&copy), key);
    }
}

/// At the exact deadline the activity is complete. An older wait without
/// an answer must also end at the alarm, even when more keys follow it.
#[test]
fn a_completed_wait_and_an_old_alarm_record_leave_no_question() {
    let mut exact = shelter();
    let mut table = Table::new(&exact);
    open(&mut table, &mut exact);
    pick(&mut table, &mut exact, 'a');
    pick(&mut table, &mut exact, '0');
    wait(&mut table, &mut exact);
    pick(&mut table, &mut exact, '2');
    assert_eq!(exact.mode, Mode::Move);
    assert_eq!(exact.mission.world.elapsed_moves(), u64::from(30 * MINUTE));
    assert!(exact.scenario_controls.interrupted.is_none());
    assert_same(&replayed(&exact), &exact, "ended at the bell");

    let mut older = shelter();
    older
        .replay("{wait:560:.}{wait:305:.}{wait:306:.}")
        .unwrap();
    assert_eq!(older.mission.world.elapsed_moves(), u64::from(30 * MINUTE));
    assert_eq!(older.mode, Mode::Move);
    assert!(older.scenario_controls.interrupted.is_none());
    older.replay("{wait:305:.}").unwrap();
    assert_eq!(older.mission.world.elapsed_moves(), u64::from(35 * MINUTE));
    assert_same(&older, &replayed(&older), "a new wait after the old alarm");
}

/// The answer following a second wait is for its own danger. Ignore on
/// an alarm must not hide a zombie while the rest of the first wait runs.
#[test]
fn an_alarm_cannot_take_a_later_danger_answer() {
    use crate::controls::interrupt::Distraction;
    let mut game = shelter();
    zombie_in_sight(&mut game);
    game.mission
        .world
        .set_alarm_in(u64::from(MOVES_PER_TURN))
        .unwrap();
    let mut game = Session::new(game.mission.clone());
    let mut table = Table::new(&game);
    wait(&mut table, &mut game);
    pick(&mut table, &mut game, '1');
    let asked = game.scenario_controls.interrupted.as_ref().unwrap();
    assert_eq!(asked.kind, Distraction::Alert);
    table.press(Input::Char('I'), &mut game);
    let danger = game.scenario_controls.interrupted.as_ref().unwrap();
    assert_ne!(danger.kind, Distraction::Alert);
    assert!(danger.ignored.iter().eq([&Distraction::Alert]));
    table.press(Input::Char('Y'), &mut game);
    assert_same(&game, &replayed(&game), "alarm then danger");

    let mut older = Session::new(game.initial.clone());
    older
        .replay("{wait:305:.}{wait:305:.}{interrupted:1:.}")
        .unwrap();
    assert!(older.mission.world.elapsed_moves() > u64::from(MOVES_PER_TURN));
    assert!(older.scenario_controls.interrupted.is_none());
    assert_eq!(
        older.commands(),
        "{wait:305:.}{wait:305:.}{interrupted:1:.}"
    );
}

/// The BN parser treats a bare count as minutes. Mixed units, embedded
/// commands, negatives and overflow are rejected instead of being truncated.
#[test]
fn custom_duration_matches_bn_units_and_clock_rollover() {
    for (text, expected) in [
        ("15", 15 * MINUTE),
        (" 10s ", 10 * MOVES_PER_TURN),
        ("2 M", 2 * MINUTE),
        ("1H", HOUR),
        (" 2 d ", 2 * DAY),
        ("0000", 0),
    ] {
        assert_eq!(custom_moves(text), Some(expected), "{text}");
    }
    for text in [
        "",
        " ",
        "+2",
        "-2",
        "h",
        "1m30s",
        "1.5h",
        "2m~1",
        "99999999999999d",
        "42949673s",
        "7분",
    ] {
        assert_eq!(custom_moves(text), None, "{text}");
    }
    let noon = crt_core::Calendar::new(0, 12, 30).unwrap().at(0);
    assert_eq!(diurnal(noon, 0, 720), DAY);
    assert_eq!(diurnal(noon, 1, 720), DAY - 1);
    assert_eq!(diurnal(noon, 10, 0), 12 * HOUR - 10);
}

/// A zombie as far away as the light of the shelter lets the survivor see.
fn zombie_in_sight(game: &mut Session) {
    let world = &mut game.mission.world;
    let here = world.player();
    let far = |p: &Point| p.x.abs_diff(here.x).max(p.y.abs_diff(here.y));
    let around = (0..=10).flat_map(|y| (0..=10).map(move |x| [x, y]));
    let around = around.map(|[x, y]| Point {
        x: here.x - 5 + x,
        y: here.y - 5 + y,
    });
    let seen = around.filter(|p| far(p) > 1 && world.can_see(*p));
    let mut seen: Vec<_> = seen.collect();
    seen.sort_by_key(|p| std::cmp::Reverse(far(p)));
    let spawned = seen
        .iter()
        .any(|&at| world.spawn_monster(at, "mon_zombie").is_ok());
    assert!(spawned, "no room in sight: {seen:?}");
}

/// SDL translates letters before dispatch. Check both cases against the
/// terminal, including a second answer when the zombie disturbs the wait again.
#[test]
fn window_shortcuts_answer_the_current_interruption() {
    let mut game = shelter();
    zombie_in_sight(&mut game);
    let mut game = Session::new(game.mission.clone());
    let mut table = Table::new(&game);
    wait(&mut table, &mut game);
    pick(&mut table, &mut game, '1');
    let again = || {
        let mut copy = replayed(&game);
        copy.ask_interrupted();
        copy
    };
    for key in "nNyYmMiI".chars() {
        let mut terminal = again();
        let mut window = again();
        let input = Input::Char(key);
        table.press(input, &mut terminal);
        let cmd = crate::client::keys::translate(input, &window).unwrap();
        table.done(cmd, &mut window);
        assert_same(&window, &terminal, key);
        if key.eq_ignore_ascii_case(&'n') {
            assert!(window.mission.world.elapsed_moves() > game.mission.world.elapsed_moves());
            assert_eq!(keys(&window), "YNMI");
            table.done(Command::Key { key: 'Y' }, &mut window);
            assert!(window
                .commands()
                .ends_with("{interrupted:2:.}{interrupted:1:.}"));
            assert_same(&window, &replayed(&window), "continue then stop");
        }
    }
}

/// The same letters must stay in an active filter and leave an unrelated
/// menu alone even when they arrive as translated keys.
#[test]
fn window_shortcuts_leave_filters_and_other_lists_alone() {
    let mut game = shelter();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    for key in "yYnNmMiI".chars() {
        let cmd = Command::Key { key };
        assert_eq!(
            crate::controls::interrupt::answering(&game, cmd.clone()),
            cmd
        );
    }
    pick(&mut table, &mut game, 'a');
    pick(&mut table, &mut game, '0');
    wait(&mut table, &mut game);
    pick(&mut table, &mut game, '3');
    assert_eq!(keys(&game), "YNMI");
    table.press(Input::Char('/'), &mut game);
    for key in "yYnNmMiI".chars() {
        table.done(Command::Key { key }, &mut game);
    }
    assert_eq!(game.panel().unwrap().filter, "yYnNmMiI");
    table.press(Input::Esc, &mut game);
    assert_eq!(keys(&game), "YNMI");
    table.done(Command::Key { key: 'm' }, &mut game);
    assert_eq!(game.panel().unwrap().id, "distractions");
}

/// BN asks whether to stop a disturbed wait. Put a zombie in sight of
/// the survivor and give each answer: No waits on and asks again, Ignore
/// drops this reason until the wait ends, Yes keeps the time that passed, and
/// what the manager turns off no longer asks at all. A save must hold the
/// open question, and the recorded answers must play back to the same world.
#[test]
fn a_disturbed_wait_asks_whether_to_stop() {
    use crate::controls::interrupt::{Distraction, Task};
    let title = |game: &Session| current(game, Language::En).map(|list| list.title);
    let choose = |table: &mut Table, game: &mut Session<'static>, panel: &str, row| {
        let panel = panel.into();
        let action = '.';
        table.done(Command::Choose { panel, row, action }, game);
    };
    let mut game = shelter();
    zombie_in_sight(&mut game);
    // The world of a save may not hold more monsters than its start, so the
    // answers are tried on copies that play the record again.
    let mut game = Session::new(game.mission.clone());
    let began = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    wait(&mut table, &mut game);
    pick(&mut table, &mut game, '2');
    let close = "The zombie is dangerously close! Stop waiting?";
    assert_eq!(title(&game).as_deref(), Some(close));
    let first = game.mission.world.elapsed_moves();
    assert!((began + 1..began + u64::from(MINUTE)).contains(&first));
    let saved = serde_json::to_string(&game.scenario_controls).unwrap();
    let saved: crate::controls::bn::ScenarioControls = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved, game.scenario_controls);
    assert!(saved
        .interrupted
        .is_some_and(|asked| asked.valid(&game.mission.world)));

    let again = |game: &Session<'static>| {
        let mut copy = replayed(game);
        copy.ask_interrupted();
        copy
    };
    let mut stopped = again(&game);
    choose(&mut Table::new(&stopped), &mut stopped, "interrupted", 1);
    assert_eq!(stopped.mode, Mode::Move);
    assert_eq!(stopped.mission.world.elapsed_moves(), first);
    assert_eq!(stopped.scenario_controls.interrupted, None);

    let mut managed = again(&game);
    choose(&mut Table::new(&managed), &mut managed, "interrupted", 3);
    assert_eq!(title(&managed).as_deref(), Some("Distractions manager"));
    choose(&mut Table::new(&managed), &mut managed, "distractions", 5);
    let off = &managed.scenario_controls.ignored_distractions;
    assert!(off.iter().eq([&Distraction::HostileNear]));
    managed.cancel();
    assert_same(&replayed(&managed), &managed, "played back");

    // Esc and the button beside it are No, never a wait that stays stopped.
    let mut pressed = again(&game);
    Table::new(&pressed).press(Input::Esc, &mut pressed);
    table.done(Command::Back {}, &mut game);
    assert_same(&pressed, &game, "Esc and the button");
    let asked = game.scenario_controls.interrupted.clone().expect("again");
    assert!(asked.at > first && asked.ignored.is_empty(), "{asked:?}");
    let ignored = asked.kind;
    choose(&mut table, &mut game, "interrupted", 4);
    let asked = game.scenario_controls.interrupted.clone().expect("a blow");
    assert_ne!(asked.kind, ignored, "{asked:?}");
    assert!(asked.ignored.iter().eq([&ignored]));
    let waited = game.mission.world.elapsed_moves() - began;
    let left = match asked.task {
        Task::Wait { left, .. } => u64::from(left),
        other => panic!("{other:?}"),
    };
    assert_eq!(waited + left, u64::from(30 * MINUTE));
    game.cancel();
    assert_same(&replayed(&game), &game, "played back");
}

/// What: an enemy in sight is the reason for a disturbed job that brought no
/// news. Why: a zombie behind a post comes back into sight; the job stops, but
/// the number of enemies is that of the start, and without a question the web
/// client had no way to go on. How: compare a yard without and with a zombie.
#[test]
fn an_enemy_that_comes_back_into_sight_is_a_reason() {
    use crate::controls::{interrupt::Distraction, rest::Look};
    let mut game = shelter();
    assert_eq!(Look::seen_again(&game.mission.world), None);
    zombie_in_sight(&mut game);
    let (kind, reason) = Look::seen_again(&game.mission.world).unwrap();
    assert_eq!(kind, Distraction::HostileFar);
    assert!(reason.text(Language::En).contains("zombie"));
}

/// `start` begins a kind of work beside the zombie behind the window. Check the
/// question with this verb, that No goes on with the work and that Yes leaves
/// it as it was. `done` tells how far the work is, or none after its end.
fn check_question<T: PartialEq + std::fmt::Debug>(
    verb: [&str; 2],
    prepare: impl FnOnce(&mut Session<'static>),
    start: impl FnOnce(&mut Table, &mut Session<'static>),
    done: impl Fn(&crt_core::World) -> Option<T>,
) {
    let mut game = shelter();
    prepare(&mut game);
    zombie_in_sight(&mut game);
    let mut game = Session::new(game.mission.clone());
    let mut table = Table::new(&game);
    if !game.mission.world.light_on() {
        table.press(Input::Char('^'), &mut game);
    }
    start(&mut table, &mut game);
    let began = done(&game.mission.world).expect("paused work");
    let [en, ko] = [Language::En, Language::Ko]
        .map(|language| current(&game, language).expect("a question").title);
    let asked = format!("The zombie is dangerously close! Stop {}?", verb[0]);
    assert_eq!(en, asked);
    assert!(
        ko.ends_with(&format!("{}(을)를 멈춥니까?", verb[1])),
        "{ko}"
    );

    let mut stopped = replayed(&game);
    stopped.ask_interrupted();
    let now = stopped.mission.world.elapsed_moves();
    Table::new(&stopped).press(Input::Char('y'), &mut stopped);
    let world = &stopped.mission.world;
    assert_eq!((stopped.mode, world.elapsed_moves()), (Mode::Move, now));
    assert!(
        done(world).is_some_and(|left| left == began),
        "still paused"
    );
    assert_eq!(stopped.scenario_controls.interrupted, None);

    table.press(Input::Char('n'), &mut game);
    let world = &game.mission.world;
    assert!(world.elapsed_moves() > now, "No goes on");
    assert!(done(world).map_or(true, |left| left != began));
    if done(world).is_some() {
        assert_eq!(
            current(&game, Language::En).expect("asked again").title,
            asked
        );
    }
    // The recorded keys do not open the question again. The client does.
    let mut back = replayed(&game);
    back.ask_interrupted();
    assert_same(&back, &game, "played back");
}

/// What: a disturbed reader is asked. Why: reading keeps its place on another
/// path than crafting (`Task::Item`). How: open a book from the reading list
/// while a zombie stands behind the window, then give both answers.
#[test]
fn disturbed_reading_asks_whether_to_stop() {
    use crate::controls::gear_testing::give;
    check_question(
        ["reading", "읽기"],
        |game| {
            give(game, "manual_pistol");
        },
        |table, game| {
            table.done(Command::Action { id: "read".into() }, game);
            table.press(Input::Enter, game);
        },
        |world| world.pending_item_work().map(|(_, _, left)| left),
    );
}

/// What: a disturbed builder is asked. Why: a building site is paused work of
/// the world and goes on with `Task::Build`. How: set up a battery charger, which
/// takes ten seconds and neither tools nor skill.
#[test]
fn disturbed_construction_asks_whether_to_stop() {
    use crate::controls::gear_testing::give;
    check_question(
        ["constructing", "건설하기"],
        |game| {
            give(game, "battery_charger");
        },
        |table, game| {
            table.done(
                Command::Action {
                    id: "construct".into(),
                },
                game,
            );
            table.press(Input::Char('/'), game);
            table.done(
                Command::Text {
                    text: "constr_charger".into(),
                },
                game,
            );
            table.press(Input::Enter, game);
            table.press(Input::Enter, game);
            // The first free square beside the survivor takes it.
            for dir in crt_core::Direction::ALL {
                let key = crate::controls::step_key(dir);
                if game.mission.world.current_build().is_none() {
                    let _ = table.send(Command::Key { key }, game);
                }
            }
        },
        |world| world.current_build().map(|job| job.remaining()),
    );
}

/// What: a disturbed butcher is asked. Why: butchery is a job of the work list
/// (`Task::Job`) and starts from its own window. How: kill a zombie beside the
/// survivor, take a knife and begin to cut while the other one looks on.
#[test]
fn disturbed_butchery_asks_whether_to_stop() {
    use crate::controls::gear_testing::give;
    check_question(
        ["butchering", "도축"],
        |game| {
            give(game, "knife_butcher");
            let world = &mut game.mission.world;
            let here = world.player();
            let beside = crt_core::Direction::ALL
                .into_iter()
                .filter_map(|dir| here.neighbor(dir))
                .find(|&at| world.spawn_monster(at, "mon_zombie").is_ok())
                .expect("a free square");
            assert!(world.kill_test_monster(beside));
        },
        |table, game| {
            let id = "butchery".into();
            table.done(Command::Panel { id }, game);
            table.press(Input::Enter, game);
        },
        |world| world.current_work().map(|job| format!("{job:?}")),
    );
}

/// BN asks the same question for other work, with the verb of the activity.
/// Start to carve a stick while a zombie stands behind the window: the craft
/// pauses at once. No goes on with it and asks again, Ignore carries it to its
/// end, and Yes leaves the paused craft. The recorded answers must play back.
#[test]
fn disturbed_work_asks_whether_to_stop() {
    use crate::controls::gear_testing::give;
    let title = |game: &Session| {
        [Language::En, Language::Ko].map(|language| current(game, language).map(|list| list.title))
    };
    let mut game = shelter();
    for id in ["stick", "knife_folding"] {
        give(&mut game, id);
    }
    zombie_in_sight(&mut game);
    let mut game = Session::new(game.mission.clone());
    let mut table = Table::new(&game);
    if !game.mission.world.light_on() {
        table.press(Input::Char('^'), &mut game);
    }
    table.done(Command::Action { id: "craft".into() }, &mut game);
    table.press(Input::Char('/'), &mut game);
    let text = "pointy_stick".into();
    table.done(Command::Text { text }, &mut game);
    table.press(Input::Enter, &mut game);
    table.press(Input::Enter, &mut game);
    let worked = |game: &Session| game.mission.world.current_craft().map(|job| job.worked);
    let began = worked(&game).expect("a paused craft");
    let [en, ko] = title(&game).map(|title| title.expect("a question"));
    assert_eq!(en, "The zombie is dangerously close! Stop crafting?");
    assert!(ko.ends_with("제작(을)를 멈춥니까?"), "{ko}");

    let mut stopped = replayed(&game);
    stopped.ask_interrupted();
    Table::new(&stopped).press(Input::Char('y'), &mut stopped);
    assert_eq!((stopped.mode, worked(&stopped)), (Mode::Move, Some(began)));
    assert_eq!(stopped.scenario_controls.interrupted, None);

    table.press(Input::Esc, &mut game);
    assert!(worked(&game).expect("still paused") > began);
    assert_eq!(title(&game)[0].as_deref(), Some(&*en));
    table.press(Input::Char('i'), &mut game);
    // Behind the glass the zombie gives no other reason to ask.
    assert_eq!((game.mode, worked(&game)), (Mode::Move, None));
    assert_eq!(game.scenario_controls.interrupted, None);
    let world = &game.mission.world;
    let mut items = world.instances();
    let made = items.any(|it| world.item_id(it.kind) == "pointy_stick");
    assert!(made, "the stick is done");
    drop(items);
    assert_same(&replayed(&game), &game, "played back");
}

/// What: a disturbed craft survives a reload with its question open, after No
/// and after Yes, and goes on to the same end. Why: the other tests put items
/// and zombies into the start itself, which no save can rebuild, so they never
/// opened a save of a paused craft. How: carve a stick in the open while the
/// zombies of the scenario close in, and reload the game after each answer.
#[test]
fn a_disturbed_craft_reopens_from_a_save() {
    use crate::controls::gear_testing::give;
    let mut game = surrounded(Default::default());
    for id in ["stick", "knife_folding"] {
        give(&mut game, id);
    }
    let mut table = Table::new(&game);
    table.done(Command::Action { id: "craft".into() }, &mut game);
    table.press(Input::Char('/'), &mut game);
    let text = "pointy_stick".into();
    table.done(Command::Text { text }, &mut game);
    table.press(Input::Enter, &mut game);
    table.press(Input::Enter, &mut game);
    let title = |game: &Session| current(game, Language::En).map(|list| list.title);
    let worked = |game: &Session| game.mission.world.current_craft().map(|job| job.worked);
    let asked = title(&game).expect("a question");
    assert!(asked.ends_with("Stop crafting?"), "{asked}");
    let began = worked(&game).expect("a paused craft");
    let mut game = reload(&game);
    assert_eq!((title(&game), worked(&game)), (Some(asked), Some(began)));

    Table::new(&game).press(Input::Char('n'), &mut game);
    let paused = worked(&game).expect("still paused");
    assert!(paused > began, "No goes on");
    let mut game = reload(&game);
    assert_eq!(
        (title(&game).is_some(), worked(&game)),
        (true, Some(paused))
    );

    Table::new(&game).press(Input::Char('y'), &mut game);
    let mut back = reload(&game);
    assert_same(&back, &game, "the paused craft");
    assert_eq!(worked(&back), Some(paused));
    for game in [&mut game, &mut back] {
        let mut table = Table::new(game);
        table.done(Command::Action { id: "craft".into() }, game);
        table.press(Input::Char('>'), game);
        assert_ne!(worked(game), Some(paused), "it goes on");
    }
    assert_same(&back, &game, "resumed");
}

/// What: wait and alarm menu rows expose `row.shortcut` and accept their
/// displayed hotkeys directly via `Input::Char`, case-sensitively, while
/// keeping `Input::Up`/`Input::Down` as cursor movement.
/// Why: #574 reported that every displayed hotkey in `wait` was dead (`w`/`k`
/// captured by cursor-up, `a`/`1`/`c`/`d`/`n`/`m` rejected, `W` folded to `w`).
/// How: exercise the clock, wait (including breath `'w'` and weather `'W'`),
/// and alarm pages through `Table::press` in EN and KO, plus filter and
/// editor isolation.
#[test]
fn wait_and_alarm_hotkeys_dispatch_shortcuts_and_preserve_arrows() {
    let assert_shortcuts = |game: &Session, expected: &str| {
        for lang in [Language::En, Language::Ko] {
            let list = current(game, lang).unwrap();
            let got: String = list.rows.iter().filter_map(|row| row.shortcut).collect();
            assert_eq!(got, expected, "{lang:?}");
            for row in &list.rows {
                assert_eq!(
                    row.shortcut.map(|ch| ch.to_string()).as_deref(),
                    Some(row.cells[0].as_str()),
                    "{lang:?} row {}",
                    row.id
                );
            }
        }
    };

    let mut game = shelter();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    assert_shortcuts(&game, "wa");

    // Uppercase `W` must not fold to `w` on the alarm-clock prompt.
    let _ = table.send(
        Command::Press {
            key: Input::Char('W'),
        },
        &mut game,
    );
    assert_eq!(keys(&game), "wa");
    assert_eq!(game.mission.world.elapsed_moves(), 0);

    // Lowercase `w` opens the wait durations page instead of moving cursor up.
    table.press(Input::Char('w'), &mut game);
    assert_shortcuts(&game, "123456cdnkmW");

    // Physical Up/Down must move the highlight without triggering `k`.
    let rows = current(&game, Language::En).unwrap().rows;
    let first_id = rows[0].id;
    let second_id = rows[1].id;
    assert_eq!(
        rows.iter().find(|r| r.selected).map(|r| r.id),
        Some(first_id)
    );
    table.press(Input::Down, &mut game);
    assert_eq!(game.panel().unwrap().row, Some(second_id));
    table.press(Input::Up, &mut game);
    assert_eq!(game.panel().unwrap().row, Some(first_id));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.panel().unwrap().id, WAIT.id);

    // Verify `panel_shortcut` maps every displayed shortcut to its exact row ID,
    // and dispatch representative hotkeys (`1`, `2`, `k`, `W`) via `Table::press`.
    let expected_waits: Vec<_> = entries(&game, WAIT_TIMES, Language::En)
        .into_iter()
        .filter_map(|entry| {
            let key = entry.row.shortcut?;
            assert_eq!(game.panel_shortcut(key).map(|r| r.id), Some(entry.row.id));
            if let Choice::Wait(_, moves) = entry.choice {
                Some((key, moves))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        expected_waits.iter().map(|&(k, _)| k).collect::<String>(),
        "123456dnkmW"
    );
    for key in ['1', '2', 'k', 'W'] {
        let (row_id, moves) = expected_waits
            .iter()
            .find_map(|&(k, m)| (k == key).then_some(((WAIT_TIMES << 8) | u64::from(k), m)))
            .unwrap();
        let mut copy = reload(&game);
        let mut copy_table = Table::new(&copy);
        copy_table.press(Input::Char(key), &mut copy);
        assert_eq!(copy.mode, Mode::Move, "hotkey {key:?}");
        assert_eq!(
            copy.commands(),
            format!("{{wait:{row_id}:.}}"),
            "hotkey {key:?}"
        );
        if key == 'W' {
            assert!(copy.mission.world.elapsed_moves() > 0, "hotkey {key:?}");
        } else {
            assert_eq!(
                copy.mission.world.elapsed_moves(),
                u64::from(moves),
                "hotkey {key:?}"
            );
            assert_same(&copy, &replayed(&copy), key);
        }
    }

    // `c` opens custom input and all shortcut letters remain literal text.
    let mut custom = reload(&game);
    let mut custom_table = Table::new(&custom);
    custom_table.press(Input::Char('c'), &mut custom);
    assert!(custom.editing());
    for ch in "wak1W".chars() {
        custom_table.press(Input::Char(ch), &mut custom);
    }
    assert_eq!(custom.text_field().unwrap().text, "wak1W");
    custom_table.press(Input::Esc, &mut custom);
    assert!(!custom.editing());
    assert_eq!(keys(&custom), "123456cdnkmW");

    // Alarm clock `a`, digits `0`-`9`, diurnal hotkeys, and cancel `x`.
    let mut alarm_game = shelter();
    let mut alarm_table = Table::new(&alarm_game);
    open(&mut alarm_table, &mut alarm_game);
    alarm_table.press(Input::Char('a'), &mut alarm_game);
    assert_shortcuts(&alarm_game, "0123456789dnkm");
    for key in "0123456789dnkm".chars() {
        let mut copy = reload(&alarm_game);
        Table::new(&copy).press(Input::Char(key), &mut copy);
        assert_eq!(copy.mode, Mode::Move, "alarm {key:?}");
        assert!(copy.mission.world.alarm_at().is_some(), "alarm {key:?}");
        assert_eq!(copy.mission.world.elapsed_moves(), 0, "alarm {key:?}");
    }
    alarm_table.press(Input::Char('0'), &mut alarm_game);
    assert_eq!(alarm_game.mode, Mode::Move);
    assert_eq!(
        alarm_game.mission.world.until_alarm(),
        Some(u64::from(30 * MINUTE))
    );
    open(&mut alarm_table, &mut alarm_game);
    alarm_table.press(Input::Char('a'), &mut alarm_game);
    assert_shortcuts(&alarm_game, "0123456789dnkmx");
    let mut dusk_alarm = reload(&alarm_game);
    Table::new(&dusk_alarm).press(Input::Char('k'), &mut dusk_alarm);
    assert_eq!(dusk_alarm.mode, Mode::Move);
    assert!(dusk_alarm.mission.world.alarm_at().is_some());
    assert_same(&dusk_alarm, &replayed(&dusk_alarm), "alarm k");
    alarm_table.press(Input::Char('x'), &mut alarm_game);
    assert_eq!(alarm_game.mode, Mode::Move);
    assert_eq!(alarm_game.mission.world.alarm_at(), None);
    assert_same(&alarm_game, &replayed(&alarm_game), "alarm x");

    // Hidden rows under an active filter cannot fire; visible rows still do.
    let mut filtered = reload(&game);
    let mut filtered_table = Table::new(&filtered);
    filtered_table.press(Input::Char('/'), &mut filtered);
    for ch in "wak1W".chars() {
        filtered_table.press(Input::Char(ch), &mut filtered);
    }
    assert_eq!(filtered.panel().unwrap().filter, "wak1W");
    filtered_table.press(Input::Esc, &mut filtered);
    filtered_table.press(Input::Char('/'), &mut filtered);
    for ch in "5 min".chars() {
        filtered_table.press(Input::Char(ch), &mut filtered);
    }
    filtered_table.press(Input::Enter, &mut filtered);
    assert_eq!(keys(&filtered), "1");
    let _ = filtered_table.send(
        Command::Press {
            key: Input::Char('2'),
        },
        &mut filtered,
    );
    filtered_table.press(Input::Char('k'), &mut filtered);
    let _ = filtered_table.send(
        Command::Press {
            key: Input::Char('W'),
        },
        &mut filtered,
    );
    assert_eq!(filtered.mission.world.elapsed_moves(), 0);
    filtered_table.press(Input::Char('1'), &mut filtered);
    assert_eq!(filtered.mode, Mode::Move);
    assert_eq!(
        filtered.mission.world.elapsed_moves(),
        u64::from(5 * MINUTE)
    );

    // Filtered-empty list leaves Up harmless.
    let mut empty = reload(&game);
    let mut empty_table = Table::new(&empty);
    empty_table.press(Input::Char('/'), &mut empty);
    for ch in "zzzz".chars() {
        empty_table.press(Input::Char(ch), &mut empty);
    }
    empty_table.press(Input::Enter, &mut empty);
    assert!(keys(&empty).is_empty());
    let _ = empty_table.send(Command::Press { key: Input::Up }, &mut empty);
    assert_eq!(empty.mission.world.elapsed_moves(), 0);

    // Breath wait `w` triggers on WAIT_TIMES when stamina is below max.
    let mut tired = shelter();
    tired.open_panel("movement-mode").unwrap();
    tired.pick("movement-mode", 1, '.').unwrap();
    let mut tired_table = Table::new(&tired);
    let start = tired.mission.world.player();
    for _ in 0..8 {
        if tired.wait_moves(BREATH).is_some() {
            break;
        }
        let here = tired.mission.world.player();
        let next = if here == start { '6' } else { '4' };
        let _ = tired_table.send(
            Command::Press {
                key: Input::Char(next),
            },
            &mut tired,
        );
    }
    assert!(tired.wait_moves(BREATH).is_some(), "expected spent stamina");
    let before = tired.mission.world.elapsed_moves();
    wait(&mut tired_table, &mut tired);
    assert_shortcuts(&tired, "w123456cdnkmW");
    tired_table.press(Input::Char('w'), &mut tired);
    assert_eq!(tired.mode, Mode::Move);
    assert!(tired.mission.world.elapsed_moves() > before);
    assert_same(&tired, &replayed(&tired), "breath w");
}
