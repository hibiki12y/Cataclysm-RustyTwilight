//! R asks before it restarts. The question lives in the shared layer, so
//! these tests need neither a terminal nor a window.
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use super::{
    status::Status,
    tests::{assert_same, campaign, checkout, encode, Table, MODES},
    Button, Command, Input, Question, Refused, Reply,
};
use crate::{
    checkpoint,
    controls::{Mode, Notice, Session},
    mission::{CampaignRules, Phase},
    view::{snapshot::Snapshot, Language, View},
};

const LANGUAGES: [Language; 2] = [Language::Ko, Language::En];
const YES: Command = Command::Answer { yes: true };
const NO: Command = Command::Answer { yes: false };

/// Two recorded steps and an open item list.
fn started() -> (Session<'static>, Table) {
    let mut game = campaign(CampaignRules::default(), None);
    let mut table = Table::new(&game);
    table.type_keys("a5;", &mut game);
    (game, table)
}

/// Send a command as the JSON text that another process would send.
fn send(table: &mut Table, game: &mut Session<'static>, cmd: Value) -> Reply {
    table.send(serde_json::from_value(cmd).unwrap(), game)
}

/// A late browser form must not count as a No to an unrelated question
/// or cancel a pending save overwrite. Use the real command dispatcher.
#[test]
fn a_delayed_editor_cannot_answer_a_new_prompt() {
    let (mut game, mut table) = started();
    let stale = Command::SubmitEdit {
        editor: "crafting".into(),
        previous: String::new(),
        text: "filter".into(),
    };
    table.done(Command::Restart {}, &mut game);
    assert!(matches!(
        table.send(stale.clone(), &mut game),
        Reply::Ignored
    ));
    assert_eq!(game.question, Some(Question::Restart));
    table.done(NO, &mut game);
    table.done(Command::Slot { index: Some(1) }, &mut game);
    table.done(Command::Save {}, &mut game);
    table.done(Command::Slot { index: Some(1) }, &mut game);
    assert!(matches!(
        table.send(Command::Save {}, &mut game),
        Reply::Confirm
    ));
    assert!(matches!(table.send(stale, &mut game), Reply::Ignored));
    table.done(Command::Save {}, &mut game);
}

/// Open the question, cancel it and confirm it with JSON alone. The snapshot
/// holds the words and the command of each answer. An answer without a
/// question is refused, so a late or repeated yes can never restart.
#[test]
fn json_commands_open_cancel_and_confirm_the_question() {
    let (mut game, mut table) = started();
    let before = encode(&game);
    let view = |game: &Session, l| {
        serde_json::to_value(Snapshot::new(game, Status::default(), l)).unwrap()
    };
    let plain = LANGUAGES.map(|l| view(&game, l));
    assert!(plain.iter().all(|shown| shown.get("question").is_none()));
    table.refused(YES, &mut game, Refused::NotNow);
    table.refused(NO, &mut game, Refused::NotNow);
    for no in [
        json!({"cmd": "answer", "yes": false}),
        json!({"cmd": "restart"}),
    ] {
        let _ = send(&mut table, &mut game, json!({"cmd": "restart"}));
        for ((language, plain), words) in LANGUAGES.into_iter().zip(&plain).zip([
            ["저장한 뒤의 진행은 사라집니다", "다시 시작", "계속하기"],
            [
                "Progress since the last save will be lost",
                "Restart",
                "Keep playing",
            ],
        ]) {
            let mut shown = view(&game, language);
            let question = shown.as_object_mut().unwrap().remove("question").unwrap();
            assert_eq!(question["id"], "restart");
            assert!(question["detail"].as_str().unwrap().contains(words[0]));
            for (i, (key, yes)) in [("y", true), ("n", false)].into_iter().enumerate() {
                let pick = json!({"cmd": "answer", "yes": yes});
                let answer = json!({"key": key, "label": words[i + 1], "pick": pick});
                assert_eq!(question["answers"][i], answer);
            }
            // The game below the question is still described as it was.
            assert_eq!(&shown, plain);
        }
        let _ = send(&mut table, &mut game, no);
        assert_eq!(game.question, None);
        assert!(encode(&game) == before);
    }
    let _ = send(&mut table, &mut game, json!({"cmd": "restart"}));
    let _ = send(&mut table, &mut game, json!({"cmd": "answer", "yes": true}));
    assert!(encode(&game) == encode(&Session::new(game.initial.clone())));
    table.type_keys("5", &mut game);
    table.refused(YES, &mut game, Refused::NotNow);
    assert_eq!(game.commands(), "5");
}

/// Every key except Y cancels in every mode, and so does every command of a
/// button. None of them acts in the game: P does not save, Q does not quit,
/// 5 does not wait, and the letter y of another prompt is no yes.
#[test]
fn everything_but_a_yes_only_cancels() {
    let (mut game, mut table) = started();
    let keys = (' '..='~')
        .chain(['ㅛ', 'é'])
        .filter(|key| !matches!(key, 'y' | 'Y'))
        .map(Input::Char)
        .chain([
            Input::Up,
            Input::Down,
            Input::Left,
            Input::Right,
            Input::Enter,
            Input::Esc,
            Input::Backspace,
        ]);
    let mut cancels: Vec<_> = keys.map(|key| Command::Press { key }).collect();
    let me = game.mission.world.player();
    cancels.extend([Button::Primary, Button::Secondary].map(|button| {
        let (x, y) = (me.x, me.y);
        Command::Click { x, y, button }
    }));
    cancels.extend([
        Command::Key { key: 'y' },
        Command::Key { key: 'r' },
        Command::Open { key: 'y' },
        Command::Text { text: "y".into() },
        Command::Scroll { rows: 1 },
        Command::Walk {},
        Command::Stride {},
        Command::Stop {},
        Command::Back {},
        Command::Restart {},
        Command::Panel { id: "none".into() },
        Command::Choose {
            panel: "none".into(),
            row: 1,
            action: 'y',
        },
        NO,
    ]);
    let fresh = encode(&Session::new(game.initial.clone()));
    for mode in MODES {
        game.mode = mode;
        game.notice = Some(Notice::Saved);
        for cmd in &cancels {
            table.done(Command::Restart {}, &mut game);
            table.done(cmd.clone(), &mut game);
            assert_eq!(game.question, None, "{cmd:?}");
            assert_eq!((game.mode, game.commands()), (mode, "a5"), "{cmd:?}");
            assert_eq!(game.notice, Some(Notice::Saved), "{cmd:?}");
        }
        assert!(!table.slots.paths[0].exists());
        for key in ['y', 'Y'] {
            let mut run = Session::new(game.initial.clone());
            run.replay("a5").unwrap();
            run.mode = mode;
            table.press(Input::Char('r'), &mut run);
            table.press(Input::Char(key), &mut run);
            assert!(encode(&run) == fresh, "{mode:?}");
        }
    }
    assert_eq!(game.mission.world.elapsed_moves(), 200);
}

/// A terminal reports a held key as many presses. However many arrive, the
/// question only opens and closes, and the game stays as it was.
#[test]
fn a_held_r_never_restarts() {
    let (mut game, mut table) = started();
    let before = encode(&game);
    for count in 1..=25 {
        let key = if count % 3 == 0 { 'R' } else { 'r' };
        table.press(Input::Char(key), &mut game);
        assert_eq!(game.question.is_some(), count % 2 == 1);
        assert!(encode(&game) == before);
    }
}

/// The key behaves the same in play, after a victory and after a death.
/// Each frame fits both sizes and names the loss and both keys.
#[test]
fn it_asks_in_every_phase_and_fits_both_sizes() {
    for phase in [Phase::Transmitted, Phase::Dead] {
        let (mut game, mut table) = started();
        game.cancel();
        let fresh = encode(&Session::new(game.initial.clone()));
        for phase in [game.mission.phase, phase] {
            game.mission.phase = phase;
            table.press(Input::Char('r'), &mut game);
            for (cols, rows) in [(56, 21), (80, 24)] {
                for language in LANGUAGES {
                    let color = false;
                    let frame = View { language, color }.frame(&game, cols, rows);
                    assert!(frame.lines().count() <= usize::from(rows));
                    let widest = frame.lines().map(UnicodeWidthStr::width).max();
                    assert!(widest <= Some(cols.into()), "{frame}");
                    for words in [
                        language.text(
                            "마지막으로 저장한 뒤의 진행은 사라집니다.",
                            "Progress since the last save will be lost.",
                        ),
                        language.text("Y   다시 시작", "Y   Restart"),
                        language.text("N   계속하기", "N   Keep playing"),
                    ] {
                        assert!(frame.contains(words), "{words}\n{frame}");
                    }
                }
            }
            table.press(Input::Char('n'), &mut game);
            assert_eq!((game.mission.phase, game.commands()), (phase, "a5"));
        }
        table.press(Input::Char('r'), &mut game);
        table.press(Input::Char('y'), &mut game);
        assert!(encode(&game) == fresh);
    }
}

/// The command Save, which a button or another process sends, writes the
/// same bytes as without a question and closes it. The slot screen closes
/// it too, and a loaded game never starts with it.
#[test]
fn saving_and_loading_close_the_question() {
    let (mut game, mut table) = started();
    let before = encode(&game);
    let file = table.slots.paths[0].clone();
    table.done(Command::Restart {}, &mut game);
    assert!(encode(&game) == before);
    table.done(Command::Save {}, &mut game);
    assert_eq!(game.question, None);
    assert_eq!(game.notice, Some(Notice::Saved));
    assert!(std::fs::read(file).unwrap() == before);

    table.done(Command::Restart {}, &mut game);
    table.done(Command::Slot { index: Some(0) }, &mut game);
    assert_eq!((game.question, table.slots.selected), (None, Some(0)));
    assert!(matches!(
        table.send(Command::Load {}, &mut game),
        Reply::Confirm
    ));
    table.done(Command::Load {}, &mut game);
    assert_eq!(game.question, None);
    assert!(encode(&game) == before);

    // The question never lies behind the slot screen.
    table.done(Command::Slot { index: Some(1) }, &mut game);
    table.done(Command::Restart {}, &mut game);
    assert_eq!(table.slots.selected, None);
    assert_eq!(game.question, Some(Question::Restart));
    assert!(matches!(
        table.send(Command::Quit {}, &mut game),
        Reply::Quit
    ));
    assert!(encode(&game) == before);
    let (data, maps) = checkout();
    let copy = checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    assert_eq!(copy.question, None);
}

/// The recorded keys of --replay restart at once, as they always have. Live
/// play that cancels one question and confirms the next one ends with the
/// same history and the same save.
#[test]
fn a_replay_with_a_restart_needs_no_answer() {
    for rules in [CampaignRules::default(), CampaignRules::CombatEffects] {
        let mut game = campaign(rules, None);
        let mut table = Table::new(&game);
        let mut typed = campaign(rules, None);
        typed.replay("a5;ra55").unwrap();
        assert_eq!(typed.question, None);
        table.type_keys("a5;rnrya55", &mut game);
        assert_eq!(game.commands(), "a55");
        assert_same(&game, &typed, rules);
        typed.replay("R").unwrap();
        assert!(encode(&typed) == encode(&Session::new(game.initial.clone())));
    }
}

/// R is still a letter in a filter and in a name. The question does not open
/// there, and the Y that follows is a letter as well.
#[test]
fn text_fields_keep_their_letters() {
    let (mut game, mut table) = started();
    table.type_keys("/rRy", &mut game);
    assert_eq!((game.question, game.menu.filter.as_str()), (None, "rry"));
    table.refused(Command::Restart {}, &mut game, Refused::NotNow);
    game.cancel();
    game.mode = Mode::Mobility;
    game.mobility.pet_name = Some(String::new());
    table.type_keys("Ry", &mut game);
    assert_eq!(game.mobility.pet_name.as_deref(), Some("Ry"));
    assert_eq!(game.question, None);
}

/// Checks `LP-BUG-07`: once the survivor dies, `'m'` cannot open the overmap,
/// `Command::Save` refuses with a localized notice without overwriting the live
/// save file, and `Command::SaveQuit` quits without overwriting it.
#[test]
fn dead_session_blocks_overmap_save_and_save_quit() {
    let (mut game, mut table) = started();
    let live = encode(&game);
    let file = table.slots.paths[0].clone();
    table.done(Command::Save {}, &mut game);
    assert_eq!(std::fs::read(&file).unwrap(), live);

    game.mission.phase = Phase::Dead;
    assert!(game.key('m').is_err());
    assert_ne!(game.mode, Mode::Overmap);

    let reply = table.send(Command::Save {}, &mut game);
    match reply {
        Reply::Refused(refusal) => {
            assert_eq!(refusal.kind, Refused::NotNow);
            let said = refusal
                .detail
                .downcast_ref::<crate::controls::panels::Said>()
                .expect("Said detail for SDL");
            assert_eq!(said.0.text(Language::En), "Cannot save after death.");
        }
        other => panic!("expected refused save, got {other:?}"),
    }
    for lang in LANGUAGES {
        let frame = View {
            language: lang,
            color: false,
        }
        .frame(&game, 56, 21);
        assert!(
            frame.contains(lang.text(
                "사망 후에는 저장할 수 없습니다.",
                "Cannot save after death."
            )),
            "{frame}"
        );
        assert!(frame.contains(lang.text("사망", "Dead")), "{frame}");
        assert!(!frame.contains(lang.text("걷기", "Walking")), "{frame}");
    }
    assert_eq!(std::fs::read(&file).unwrap(), live);

    assert!(matches!(
        table.send(Command::SaveQuit {}, &mut game),
        Reply::Quit
    ));
    assert_eq!(std::fs::read(&file).unwrap(), live);
}
