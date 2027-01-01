//! Messages are written down by play and read through the commands and the
//! data that every client uses.
use crt_core::{BodyPart, Direction, FieldKind, InjuryKind, SpecialAttack, Survivor};
use serde_json::{json, Value};
use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{
    checkpoint,
    client::{
        status::Status,
        tests::{assert_same, campaign, checkout, encode, Table},
        Command, Input, Refused, Reply,
    },
    controls::{panels::tests::game, Notice},
    mission::{CampaignRules, Start},
    view::{snapshot::Snapshot, View},
};

const ID: &str = "messages";
const TURN: u64 = MOVES_PER_TURN as u64;

fn note(text: &str) -> Message {
    Message::new(Tone::Plain, text, text)
}

/// Texts and counts, newest first.
fn texts(game: &Session, language: Language) -> Vec<(String, u32)> {
    let rows = game.history.rows();
    rows.map(|(_, entry)| (entry.message.text(language).to_owned(), entry.count))
        .collect()
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

/// The save after an edit of its game, or nothing when it is refused.
fn edited(game: &Session, change: impl Fn(&mut Value)) -> Option<Session<'static>> {
    let (data, maps) = checkout();
    let mut file: Value = serde_json::from_slice(&encode(game)).unwrap();
    change(&mut file["game"]);
    let bytes = checkpoint::signed(file).ok()?;
    checkpoint::decode_with_maps(&bytes, data, maps).ok()
}

/// All frames in both languages at both supported sizes, which must fit.
fn frames(game: &Session) -> [String; 4] {
    let sizes = [(56, 21), (80, 24)];
    let [ko, en] = [Language::Ko, Language::En].map(|language| {
        sizes.map(|(cols, rows)| {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            frame
        })
    });
    let ([a, b], [c, d]) = (ko, en);
    [a, b, c, d]
}

fn open() -> Command {
    Command::Panel { id: ID.into() }
}

fn erase() -> Command {
    Command::Choose {
        panel: ID.into(),
        row: 0,
        action: 'e',
    }
}

/// The list that exists only in the tests. Its action `e` waits and `t` takes
/// no time, and both write a message with `tell`.
fn sample_list() -> Command {
    Command::Panel {
        id: "test-list".into(),
    }
}

fn sample(action: char) -> Command {
    Command::Choose {
        panel: "test-list".into(),
        row: 0,
        action,
    }
}

/// Drinking the seed-42 shelter mutagen should name the new trait once.
/// Check the log at the drink, after 65 turns, on reload and on replay,
/// and keep the earlier campaign's original history.
#[test]
fn chimera_mutagen_announces_the_actual_gain_once() {
    let (data, maps) = checkout();
    let old = CampaignRules::Wave(crt_core::Wave::of_release("0.276.0").unwrap());
    for rules in [CampaignRules::default(), old] {
        let mut game = Session::new(
            Start {
                campaign: true,
                campaign_rules: rules,
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                shelter_item: Some("mutagen_chimera"),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        );
        let mut desk = Table::new(&game);
        desk.done(Command::Action { id: "eat".into() }, &mut game);
        desk.press(Input::Enter, &mut game);
        assert!(game.mission.world.has_mutation("SLEEPY"));
        let check = |game: &Session| {
            for lang in [crate::translate::Tongue::bundled_korean(), Language::En] {
                let frame = Snapshot::for_web(game, Status::default(), lang);
                let drink = lang.text(
                    "키메라 뮤타젠(을)를 마십니다.",
                    "You drink your chimera mutagen.",
                );
                assert_eq!(frame.messages[0].text, drink);
                if rules == old {
                    assert_eq!(frame.messages.len(), 1);
                    continue;
                }
                let gain = lang.text(
                    "‘피로감’ 변이를 얻었습니다!",
                    "You gain a mutation called Sleepy!",
                );
                assert_eq!(frame.messages.len(), 2, "{:?}", texts(game, lang));
                assert_eq!(frame.messages[1].text, gain);
                assert_eq!(frame.messages[1].tone, Tone::Danger);
                assert_eq!(frame.messages[1].count, 1);
                assert_eq!(frame.messages[1].at, frame.messages[0].at);
                assert!(gain.contains(lang.mutation_name(data, "SLEEPY")));
            }
        };
        check(&game);
        let mut game = reload(&game);
        desk.type_keys(&".".repeat(65), &mut game);
        assert_eq!(game.mission.world.elapsed_moves(), 6750);
        check(&game);
        assert_same(&game, &replayed(&game), rules);
        assert_same(&game, &reload(&game), rules);
    }
}

/// A serum can grant several traits, then upgrade one. Check the order,
/// rating and original trait name through three real alpha injections.
#[test]
fn serum_reports_each_gain_and_upgrade_in_roll_order() {
    let (data, maps) = checkout();
    let mut game = Session::new(
        Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            powers: crate::mission::PowerOptions {
                mutation_kit: true,
                ..Default::default()
            },
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap(),
    );
    game.replay("0d.0d.0d.").unwrap();
    let reports: Vec<_> = game
        .history
        .entries
        .iter()
        .map(|e| (e.message.tone(), e.message.text(Language::En)))
        .filter(|(_, text)| !text.starts_with("Traits after dose "))
        .collect();
    assert_eq!(
        reports,
        [
            (Tone::Danger, "You gain a mutation called Weak Stomach!"),
            (Tone::Good, "You gain a mutation called Quick!"),
            (Tone::Good, "You gain a mutation called Strong!"),
            (Tone::Good, "You gain a mutation called Perceptive!"),
            (Tone::Good, "Your Strong mutation turns into Very Strong!"),
            (Tone::Danger, "You gain a mutation called Fast Metabolism!"),
        ]
    );
    assert_same(&game, &reload(&game), "serum");
    assert_same(&game, &replayed(&game), "serum");
}

/// Write the same message again and again. Like in BN it stays one line with
/// a count while it comes within three turns of the last time. A later one,
/// another text and another kind begin a new line.
#[test]
fn a_repeated_message_raises_the_count() {
    let mut log = History::default();
    for at in [0, 3 * TURN, 6 * TURN, 9 * TURN + 1] {
        log.add(at, note("a"));
    }
    log.add(9 * TURN + 1, note("b"));
    log.add(9 * TURN + 1, Message::new(Tone::Warn, "b", "b"));
    log.add(9 * TURN + 1, note("b"));
    let rows: Vec<_> = log
        .rows()
        .map(|(id, e)| (id, e.at / TURN, e.count))
        .collect();
    assert_eq!(
        rows,
        [(5, 9, 1), (4, 9, 1), (3, 9, 1), (2, 9, 1), (1, 6, 3)]
    );
    // Nothing is left to print of this name.
    log.add(9 * TURN + 1, note("\u{1b}\n"));
    assert_eq!(log.rows().count(), 5);
}

/// Fill the history past its limit. The oldest messages go, the others keep
/// their row ids, and erasing does not give an id to a second message. The
/// largest history of the longest messages must still be small enough to save.
#[test]
fn a_full_history_drops_the_oldest_messages() {
    let mut log = History::default();
    let total = HISTORY as u64 + 20;
    for i in 1..=total {
        log.add(i, note(&format!("{i} {}", "x".repeat(LIMIT))));
    }
    let ids: Vec<_> = log.rows().map(|(id, _)| id).collect();
    assert_eq!(ids, (21..=total).rev().collect::<Vec<_>>());
    assert!(log.rows().all(|(id, entry)| id == entry.at));
    let bytes = serde_json::to_vec(&log).unwrap();
    assert!(bytes.len() < 320 * 1024, "{}", bytes.len());
    assert_eq!(log.restore(total).unwrap().rows().count(), HISTORY);
    log.clear();
    assert!(!log.is_empty() && log.rows().next().is_none());
    log.add(total, note("next"));
    assert_eq!(log.rows().next().unwrap().0, total + 1);
}

/// Look for past messages on the screen: they come with the clock, the
/// arrow key reaches the oldest one, and the search finds a word of either
/// language, the kind and the time. Reading never changes the saved game.
#[test]
fn past_messages_are_read_and_searched() {
    let mut game = game();
    let mut table = Table::new(&game);
    for i in 0..40 {
        table.type_keys(".", &mut game);
        let at = game.mission.world.elapsed_moves();
        let (ko, en) = (format!("소식 {i}번"), format!("News {i}!"));
        game.history.add(at, Message::new(Tone::Plain, &ko, &en));
    }
    let at = game.mission.world.elapsed_moves();
    game.history.add(
        at,
        Message::new(Tone::Danger, "천장이 무너집니다.", "The roof falls."),
    );
    let before = encode(&game);
    table.type_keys("\\", &mut game);
    assert_eq!(game.panel().unwrap().id, ID);
    let exact = game.mission.world.shows_exact_time();
    let clock = game.mission.clock().unwrap();
    let titles = ["메시지 기록", "메시지 기록", "Message log", "Message log"];
    let newest = ["천장이", "천장이", "The roof", "The roof"];
    for (i, (frame, (title, text))) in frames(&game)
        .iter()
        .zip(titles.into_iter().zip(newest))
        .enumerate()
    {
        let ko = i < 2;
        let time = if exact {
            format!("{:02}:{:02}", clock.hour, clock.minute)
        } else {
            crt_core::World::approx_time_label(clock, ko).to_owned()
        };
        assert!(frame.contains(title), "{frame}");
        let row = frame.lines().find(|line| line.contains(text)).unwrap();
        assert!(row.contains(&time), "{row}");
        if !exact {
            assert!(!row.contains("08:00"), "{row}");
        }
        assert!(
            !frame.contains(" 0번") && !frame.contains("News 0!"),
            "{frame}"
        );
    }
    let has = |game: &Session, ko: &str, en: &str| {
        let mut shown = frames(game).into_iter().zip([ko, ko, en, en]);
        shown.all(|(frame, text)| frame.contains(text))
    };
    for _ in 0..40 {
        table.press(Input::Down, &mut game);
    }
    assert!(has(&game, "소식 0번", "News 0!") && !has(&game, "천장이", "The roof"));

    let mut searches = vec![
        ("식 17", "소식 17번", "News 17!"),
        ("NEWS 23", "소식 23번", "News 23!"),
        ("부정적", "천장이", "The roof"),
        // The word from before the log used those of BN still finds the kind.
        ("위험", "천장이", "The roof"),
        ("bad", "천장이", "The roof"),
    ];
    if exact {
        searches.push(("08:00:17", "소식 16번", "News 16!"));
    }
    for (word, ko, en) in searches {
        table.type_keys("/", &mut game);
        table.done(Command::Text { text: word.into() }, &mut game);
        table.press(Input::Enter, &mut game);
        assert!(has(&game, ko, en), "{word}: {:?}", frames(&game));
        let list =
            serde_json::to_value(Snapshot::new(&game, Status::default(), Language::En)).unwrap();
        assert_eq!(list["list"]["rows"].as_array().unwrap().len(), 1, "{word}");
        assert!(!list["list"]["rows"].to_string().contains("위험"), "{word}");
        // The search ends with the list.
        table.press(Input::Esc, &mut game);
        table.type_keys("\\", &mut game);
        assert!(has(&game, "천장이", "The roof"));
    }
    table.press(Input::Esc, &mut game);
    assert!(game.panel().is_none());
    assert!(encode(&game) == before);
}

/// A client that knows only commands and data finds the list, its rows with
/// the count and the button that erases them. The latest notice stays in the
/// screen of the map, so this client keeps no copy of its own.
#[test]
fn a_client_reads_the_history_as_data() {
    let mut game = game();
    let mut table = Table::new(&game);
    // Dropping an item leaves a line on the map.
    let loose = {
        let mut items = game.mission.world.instances();
        items.find(|item| item.position.is_none() && !item.equipped)
    };
    let drop = Command::Choose {
        panel: "test-list".into(),
        row: loose.unwrap().id,
        action: 'd',
    };
    table.done(sample_list(), &mut game);
    table.done(drop, &mut game);
    table.done(Command::Back {}, &mut game);
    let data = |game: &Session| {
        serde_json::to_value(Snapshot::new(game, Status::default(), Language::En)).unwrap()
    };
    let start = data(&game);
    let text = game.history.rows().next().unwrap().1.message.en.clone();
    assert!(start["screen"].to_string().contains(&text), "{text}");
    let now = game.mission.world.elapsed_moves();
    game.history.add(now, note("Twice."));
    game.history.add(now, note("Twice."));
    let buttons = start["actions"].as_array().unwrap();
    let button = buttons.iter().find(|b| b["label"] == "Message log");
    assert_eq!(button.unwrap()["key"], "\\");
    let command = serde_json::from_value(button.unwrap()["pick"].clone()).unwrap();
    table.done(command, &mut game);
    let shown = data(&game);
    let row = shown["list"]["rows"][0].to_string();
    assert!(row.contains("Twice.") && row.contains("×2"), "{row}");
    let buttons = shown["actions"].as_array().unwrap();
    let button = buttons.iter().find(|b| b["label"] == "Erase all").unwrap();
    let command: Command = serde_json::from_value(button["pick"].clone()).unwrap();
    assert!(matches!(command, Command::Choose { action: 'e', .. }));
    table.done(command, &mut game);
    table.done(Command::Text { text: "y".into() }, &mut game);
    table.press(Input::Enter, &mut game);
    let rows = data(&game)["list"]["rows"].clone();
    assert!(rows.as_array().map_or(true, Vec::is_empty), "{rows}");
}

/// A feature writes its text with one call of `tell` and adds no variant and
/// no drawing code. The text must then be in the history in both languages,
/// with its kind, once for the action and not again while nothing happens.
#[test]
fn one_call_tells_and_remembers() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(sample_list(), &mut game);
    table.done(sample('e'), &mut game);
    assert_eq!(texts(&game, Language::Ko), [("기다렸습니다.".into(), 1)]);
    assert_eq!(texts(&game, Language::En), [("You wait.".into(), 1)]);
    assert_eq!(game.history.entries[0].message.tone, Tone::Good);
    assert_eq!(game.history.entries[0].at, TURN);
    // A free choice, a refused one and a look elsewhere say nothing new.
    table.done(sample('.'), &mut game);
    table.refused(sample('f'), &mut game, Refused::NotNow);
    table.done(Command::Back {}, &mut game);
    table.type_keys("ii", &mut game);
    assert_eq!(texts(&game, Language::En), [("You wait.".into(), 1)]);
    // Plain steps and waits say nothing either.
    table.type_keys("..", &mut game);
    assert_eq!(texts(&game, Language::En), [("You wait.".into(), 1)]);
    table.done(sample_list(), &mut game);
    table.done(sample('e'), &mut game);
    assert_eq!(texts(&game, Language::En), [("You wait.".into(), 2)]);
}

/// The results and notices from before `tell` reach the history without any
/// change of their own. A notice of an earlier action, which a click on a
/// list can still find on the screen, and a save are no news of this action.
#[test]
fn older_notices_are_written_down_too() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.type_keys("&", &mut game);
    let shouted = ("크게 소리쳤습니다.", "You shouted.");
    assert_eq!(texts(&game, Language::Ko), [(shouted.0.into(), 1)]);
    assert_eq!(texts(&game, Language::En), [(shouted.1.into(), 1)]);

    let whistle = Notice::DogWhistle { responded: 0 };
    for notice in [Notice::Saved, whistle.clone()] {
        table.done(sample_list(), &mut game);
        game.notice = Some(notice);
        table.done(sample('t'), &mut game);
        table.done(Command::Back {}, &mut game);
    }
    let all = texts(&game, Language::En);
    assert_eq!(all, [("Told.".into(), 2), (shouted.1.into(), 1)]);

    game.mission.last = None;
    for notice in [Notice::Saved, whistle] {
        game.notice = Some(notice);
        game.report = None;
        game.history.expect(Told::Result);
        game.remember();
    }
    let newest = |language| texts(&game, language)[0].clone();
    assert_eq!(texts(&game, Language::En).len(), 3);
    assert!(newest(Language::Ko).0.contains("호루라기"));
    assert!(newest(Language::En).0.contains("whistle"));
}

/// Stand between zombies. Each blow is written down with its damage once,
/// and the sum of the lines is the health that was lost. A choice without
/// time leaves the old wounds on the screen, but they are no news.
#[test]
fn a_blow_is_written_down_once() {
    let mut game = game();
    let mut table = Table::new(&game);
    let at = game.mission.world.player();
    let world = &mut game.mission.world;
    for beside in Direction::ALL.iter().filter_map(|&dir| at.neighbor(dir)) {
        if world.map().standing_cost(beside).is_some() {
            // Somebody of the shelter already stands on one of them.
            let _ = world.spawn_monster(beside, "mon_zombie");
        }
    }
    let lost = |game: &Session| -> u32 {
        let lines = texts(game, Language::En).into_iter();
        lines
            .filter_map(|(text, count)| {
                let (_, rest) = text.split_once("  -")?;
                let hp: u32 = rest.split_once(" HP")?.0.parse().ok()?;
                Some(hp * count)
            })
            .sum()
    };
    let mut taken = 0;
    while taken == 0 {
        table.type_keys(".", &mut game);
        taken += u32::from(game.mission.world.damage_taken());
    }
    assert_eq!(lost(&game), taken, "{:?}", texts(&game, Language::En));
    let blows = |game: &Session| {
        let entries = game.history.entries.iter();
        entries.filter(|e| e.message.tone == Tone::Danger).count()
    };
    let before = blows(&game);
    assert!(texts(&game, Language::Ko)
        .iter()
        .any(|(text, _)| text.contains("좀비")));
    table.done(sample_list(), &mut game);
    table.done(sample('t'), &mut game);
    assert_eq!(texts(&game, Language::En)[0], ("Told.".into(), 1));
    assert_eq!(blows(&game), before);
}

/// Stand in a fire of one's own. No enemy strikes, so only the lost health
/// itself can tell about it. It must be there in both languages, after an
/// ordinary wait and after an action that writes its own message.
#[test]
fn a_wound_without_an_enemy_is_written_down() {
    for report in [false, true] {
        let mut game = game();
        let mut table = Table::new(&game);
        let at = game.mission.world.player();
        let world = &mut game.mission.world;
        world.add_field(at, FieldKind::Fire, 3).unwrap();
        if report {
            table.done(sample_list(), &mut game);
        }
        let mut turns = 0;
        while game.mission.world.damage_taken() == 0 {
            if report {
                table.done(sample('e'), &mut game);
            } else {
                table.type_keys(".", &mut game);
            }
            turns += 1;
            assert!(turns < 20, "the fire does not burn");
        }
        let hp = game.mission.world.damage_taken();
        for (language, word) in [(Language::Ko, "피격"), (Language::En, "You")] {
            let all = texts(&game, language);
            let wound = format!("{word} -{hp} HP");
            let lines = all.iter().filter(|(text, _)| text.contains(&wound));
            assert_eq!(lines.count(), 1, "{report}: {all:?}");
        }
    }
}

/// A collapse can kill before the time of the blow passes. The lost health is
/// still news of that last action.
#[test]
fn a_death_without_time_is_written_down() {
    let mut game = game();
    game.remember();
    let now = game.mission.world.elapsed_moves();
    let lost = game
        .mission
        .world
        .injure(crt_core::BodyPart::Head, 1_000)
        .unwrap();
    assert_eq!(game.mission.world.hp(), 0);
    assert_eq!(game.mission.world.elapsed_moves(), now);
    game.mission.last = None;
    game.history.expect(Told::Result);
    game.remember();
    let all = texts(&game, Language::En);
    let wound = format!("You -{lost} HP");
    assert!(all.iter().any(|(text, _)| *text == wound), "{all:?}");
}

/// Bleeding costs health without a blow. The log must call it by that name
/// and give the loss once, not also in the line of the wait.
#[test]
fn bleeding_is_named_and_counted_once() {
    let mut game = game();
    let mut table = Table::new(&game);
    let part = |game: &Session| {
        let injuries = game.mission.world.injuries().unwrap();
        injuries.parts().any(|(_, part)| part.bleeding > 0)
    };
    for limb in [
        BodyPart::LegL,
        BodyPart::LegR,
        BodyPart::ArmL,
        BodyPart::ArmR,
    ] {
        if !part(&game) {
            let world = &mut game.mission.world;
            world.injure_with(limb, 20, InjuryKind::Cut).unwrap();
        }
    }
    // The cuts themselves are not the loss that the wait is about.
    game.mission.world.clear_action_feedback();
    assert!(part(&game), "no cut bleeds");
    let mut turns = 0;
    while game.mission.world.damage_taken() == 0 {
        table.type_keys(".", &mut game);
        turns += 1;
        assert!(turns < 200, "the cut does not cost health");
    }
    let hp = game.mission.world.damage_taken();
    for (language, word, other) in [
        (Language::Ko, "출혈", "피격"),
        (Language::En, "Bleeding", "You"),
    ] {
        let all = texts(&game, language);
        assert_eq!(all[0].0, format!("{word} -{hp} HP"), "{all:?}");
        assert!(all.iter().all(|(text, _)| !text.contains(other)), "{all:?}");
    }
    // Under falling debris the same loss is not blamed on the old cut.
    let mut state = serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap();
    state["feedback"]["collapse"] = json!({"buried": true});
    let mut buried = self::game();
    let state = serde_json::from_value(state).unwrap();
    let world = &mut buried.mission.world;
    world.restore_snapshot(&state, |_| unreachable!()).unwrap();
    let news = crate::view::messages::news(&buried, true, false);
    let texts: Vec<_> = news.iter().map(|it| it.text(Language::En)).collect();
    assert!(texts.contains(&&*format!("You -{hp} HP")), "{texts:?}");
    assert!(texts.iter().all(|text| !text.contains("Bleeding")));
}

/// The newest line of a dead survivor's log tells of the death. Stand in a
/// fire until it kills, then read the list, which stays open to the dead.
#[test]
fn a_death_is_the_last_message() {
    let mut game = game();
    let mut table = Table::new(&game);
    let at = game.mission.world.player();
    game.mission
        .world
        .add_field(at, FieldKind::Fire, 3)
        .unwrap();
    let mut turns = 0;
    while game.mission.world.hp() > 0 {
        table.type_keys(".", &mut game);
        turns += 1;
        assert!(turns < 2000, "the fire does not kill");
    }
    assert_eq!(texts(&game, Language::En)[0], ("You died.".into(), 1));
    assert_eq!(texts(&game, Language::Ko)[0].0, "당신은 죽었습니다.");
    for (frame, hint) in frames(&game).iter().zip(["기록", "기록", "Log", "Log"]) {
        assert!(frame.contains(&format!("[\\] {hint}")), "{frame}");
    }
    table.type_keys("\\", &mut game);
    assert!(frames(&game)[3].contains("You died."));
    assert_same(&game, &reload(&game), "dead");
}

/// PageDown, PageUp, Home and End move the cursor of a long list far. They
/// only move it: nothing is recorded and no time passes.
#[test]
fn page_keys_cross_a_long_list() {
    let mut game = game();
    let mut table = Table::new(&game);
    for i in 0..40 {
        game.history.add(0, note(&format!("News {i}!")));
    }
    table.type_keys("\\", &mut game);
    let before = game.commands().to_owned();
    for (key, row) in [
        (Input::End, 1),
        (Input::PageUp, 11),
        (Input::Home, 40),
        (Input::PageDown, 30),
    ] {
        table.press(key, &mut game);
        assert_eq!(crate::view::panels::selected(&game), Some(row), "{key:?}");
    }
    assert_eq!(game.commands(), before);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Erasing is a recorded action without time. A replay of the same keys ends
/// with the same save. There is nothing to erase twice.
#[test]
fn erasing_is_recorded_and_replayed() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(sample_list(), &mut game);
    table.done(sample('e'), &mut game);
    let now = game.mission.world.elapsed_moves();
    table.done(Command::Back {}, &mut game);
    table.done(open(), &mut game);
    // Only a confirmed question erases, and the list asks each time.
    let kept = texts(&game, Language::En);
    let played = game.commands().to_owned();
    for answer in ["", "n"] {
        table.done(erase(), &mut game);
        table.done(
            Command::Text {
                text: answer.into(),
            },
            &mut game,
        );
        table.press(Input::Enter, &mut game);
        assert_eq!(
            (texts(&game, Language::En), game.commands()),
            (kept.clone(), &*played)
        );
    }
    table.done(erase(), &mut game);
    table.done(Command::Text { text: "y".into() }, &mut game);
    table.press(Input::Enter, &mut game);
    assert!(texts(&game, Language::En).is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), now);
    // The answer is kept as the bytes of its letter.
    assert!(game.commands().ends_with("{messages:0:erase=79}"));
    let empty = ["비었습니다", "비었습니다", "is empty", "is empty"];
    for (frame, text) in frames(&game).iter().zip(empty) {
        assert!(frame.contains(text), "{frame}");
    }
    let refused = table.send(erase(), &mut game);
    assert!(matches!(refused, Reply::Refused(_)), "{refused:?}");
    assert_same(&game, &reload(&game), "erased");
    table.done(Command::Back {}, &mut game);
    table.done(sample_list(), &mut game);
    table.done(sample('e'), &mut game);
    table.done(Command::Back {}, &mut game);
    let ids: Vec<_> = game.history.rows().map(|(id, _)| id).collect();
    assert_eq!(ids, [2]);
    let mut again = Session::new(game.initial.clone());
    again.replay(game.commands()).unwrap();
    assert_same(&game, &again, "replayed");
    // A new game begins with an empty history.
    game.key('r').unwrap();
    assert_eq!(game.commands(), "");
    assert!(game.history.is_empty());
}

/// Save after the first of two equal messages and with the list open. The
/// loaded game shows the same page, counts the second message on the same
/// line and stays equal to the game that was never saved.
#[test]
fn the_history_goes_on_after_a_load() {
    let mut game = game();
    let mut table = Table::new(&game);
    table.done(sample_list(), &mut game);
    table.done(sample('e'), &mut game);
    table.done(Command::Back {}, &mut game);
    table.done(open(), &mut game);
    table.type_keys("/wait", &mut game);
    let mut loaded = reload(&game);
    assert_same(&game, &loaded, "with the list");
    assert_eq!(frames(&game), frames(&loaded));
    assert_eq!(game.history, loaded.history);
    for game in [&mut game, &mut loaded] {
        table.press(Input::Enter, game);
        table.press(Input::Esc, game);
        table.done(sample_list(), game);
        table.done(sample('e'), game);
        assert_eq!(texts(game, Language::En), [("You wait.".into(), 2)]);
    }
    assert_same(&game, &loaded, "later");
    // An action without time must not tell old events of the save again.
    let mut loaded = reload(&game);
    for game in [&mut game, &mut loaded] {
        table.done(sample('t'), game);
    }
    assert_same(&game, &loaded, "without time");
}

/// Edit a saved history: more messages than the limit, times in the future or
/// out of order, a count of zero, texts that cannot be printed and unknown
/// fields must be refused.
#[test]
fn an_edited_history_is_refused() {
    let mut game = game();
    game.key('.').unwrap();
    let now = game.mission.world.elapsed_moves();
    game.history.add(0, note("first"));
    game.history.add(now, note("second"));
    let entry = json!({"at": 0, "message": {"tone": "plain", "ko": "a", "en": "a"}});
    assert!(edited(&game, |_| {}).is_some());
    let set = |path: &'static str, value: Value| {
        edited(&game, |file| {
            *file.pointer_mut(path).unwrap() = value.clone();
        })
    };
    assert!(set(
        "/state/messages",
        json!({"entries": vec![entry.clone(); HISTORY]})
    )
    .is_some());
    for (path, value) in [
        (
            "/state/messages",
            json!({"entries": vec![entry; HISTORY + 1]}),
        ),
        ("/state/messages", json!({"entries": [], "other": 1})),
        ("/state/messages", json!({"gone": LAST_ROW})),
        ("/state/messages/entries/0/at", json!(now + 1)),
        ("/state/messages/entries/1/at", json!(now + 1)),
        ("/state/messages/entries/0/message/ko", json!("")),
        ("/state/messages/entries/0/message/en", json!("a\u{1b}[31m")),
        (
            "/state/messages/entries/0/message/en",
            json!("x".repeat(LIMIT + 1)),
        ),
    ] {
        assert!(set(path, value.clone()).is_none(), "{path}: {value}");
    }
    for source in [
        json!({"item":"baton","action":""}),
        json!({"item":"x".repeat(LIMIT + 1),"action":"transform"}),
        json!({"item":"baton","action":"transform\u{1b}"}),
        json!({"item":"baton","action":"transform","extra":1}),
    ] {
        assert!(edited(&game, |file| {
            file["state"]["messages"]["entries"][0]["message"]["transform"] = source.clone();
        })
        .is_none());
    }
    let zero = edited(&game, |file| {
        file["state"]["messages"]["entries"][0]["count"] = json!(0);
    });
    assert!(zero.is_none());
}

/// A campaign of an earlier release has no history in its save. It loads
/// with an empty one, and from there the world runs exactly as in the game
/// that has a history: messages are never a rule of the world.
#[test]
fn an_earlier_campaign_starts_an_empty_history() {
    let mut whole = campaign(CampaignRules::DeathBlasts, None);
    whole.replay("..").unwrap();
    whole.history.add(200, note("before"));
    let mut old = edited(&whole, |file| {
        file["version"] = json!("0.206.0");
        file["state"].as_object_mut().unwrap().remove("messages");
    })
    .unwrap();
    assert!(old.history.is_empty());
    // A save without messages has no new field.
    let saved: Value = serde_json::from_slice(&encode(&old)).unwrap();
    assert!(saved["game"]["state"].get("messages").is_none());
    for game in [&mut whole, &mut old] {
        game.replay("ss..dd5").unwrap();
    }
    whole.history = Default::default();
    old.history = Default::default();
    assert_same(&whole, &old, "later");
}

/// A campaign with a rifle that has several fire modes.
fn armed(seed: u64) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        seed: Some(seed),
        survivor: Some(Survivor::new(data)),
        ranged_kit: Some("m4a1"),
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

/// Play the record of a game again from its start.
fn replayed(game: &Session<'static>) -> Session<'static> {
    let mut again = Session::new(game.initial.clone());
    again.replay(game.commands()).unwrap();
    again
}

/// Switch the fire mode and give up a craft after an action with a result.
/// Both are recorded, take no time and leave the old result on the screen,
/// but the log must tell of that result only once.
#[test]
fn a_setting_does_not_repeat_the_last_result() {
    let mut game = armed(42);
    game.replay(":").unwrap();
    let told = texts(&game, Language::En);
    assert_eq!(told, [("Reloaded.".into(), 1)]);
    game.replay("*mm*").unwrap();
    assert!(game.commands().ends_with("*m**m*"));
    assert_eq!(texts(&game, Language::En), told);

    game.replay("+/pointy_stick.*13.&").unwrap();
    let told = texts(&game, Language::En);
    assert_eq!(told[0], ("You shouted.".into(), 1));
    assert!(game.mission.world.current_craft().is_some());
    game.replay("+x*m*").unwrap();
    assert!(game.mission.world.current_craft().is_none());
    // Giving up the work is news of its own. The shout is not told again.
    let told = [vec![("Work abandoned.".into(), 1)], told].concat();
    assert_eq!(texts(&game, Language::En), told);
    // A new shout is news again.
    game.replay("&").unwrap();
    let shout = [("You shouted.".into(), 1)];
    assert_eq!(texts(&game, Language::En), [shout.to_vec(), told].concat());
    assert_eq!(replayed(&game).history, game.history);
}

/// Walk to an exit with one key, which does and records many steps. The log
/// must hold what every step told, exactly like a replay of the single steps.
#[test]
fn a_walk_to_an_exit_tells_of_every_step() {
    let mut early = 0;
    for seed in [1, 2, 42] {
        let mut game = armed(seed);
        game.key('g').unwrap();
        for _ in 0..4 {
            let before = game.mission.world.elapsed_moves();
            game.key('>').unwrap();
            let now = game.mission.world.elapsed_moves();
            let entries = game.history.entries.iter();
            early += entries.filter(|e| e.at > before && e.at < now).count();
        }
        assert_eq!(replayed(&game).history, game.history, "seed {seed}");
    }
    // Otherwise the walks were too quiet to show anything.
    assert!(early > 0);
}

/// A free inspection separates two pace changes in the log even though
/// the action recorder can still compress their keys after a reload.
#[test]
fn a_free_observation_between_pace_changes_stays_in_the_log() {
    let mut game = armed(42);
    game.key('!').unwrap();
    let now = game.mission.world.elapsed_moves();
    game.observe_message(note("That is a wooden floor."));
    assert_eq!(game.commands(), "!");
    let mut copy = reload(&game);
    for session in [&mut game, &mut copy] {
        session.key('!').unwrap();
        session.key('!').unwrap();
        assert_eq!(session.mission.world.elapsed_moves(), now);
        assert_eq!(
            texts(session, Language::En),
            [
                ("Started running.".into(), 1),
                ("That is a wooden floor.".into(), 1),
                ("Started running.".into(), 1),
            ]
        );
    }
    let bad = History {
        observation: true,
        ..History::default()
    };
    assert!(bad.restore(now).is_err());
}

/// Change the pace several times in a row. The record keeps one key for three
/// changes, so the log keeps only the last change of such a row. Eating also
/// ends with the key `!` and must not be mistaken for a change of pace.
#[test]
fn the_pace_is_told_once_until_something_else_happens() {
    let run = ("Started running.".to_owned(), 1);
    let walk = ("Switched to walking.".to_owned(), 1);
    for (keys, record, told) in [
        ("!", "!", vec![&run]),
        ("!!", "!!", vec![&walk]),
        ("!!!", "!", vec![&run]),
        ("!!!!", "!!", vec![&walk]),
        ("!.!!!", "!.!", vec![&walk, &run]),
        ("!.!!", "!.!!", vec![&run, &run]),
        ("!.!!!!", "!.!!", vec![&run, &run]),
    ] {
        let mut game = armed(42);
        game.replay(keys).unwrap();
        assert_eq!(game.commands(), record);
        let all = texts(&game, Language::En);
        assert!(all.iter().eq(told), "{keys}: {all:?}");
        assert_eq!(replayed(&game).history, game.history, "{keys}");
    }

    let mut start = armed(42).initial;
    let at = start.world.player();
    let mut squares = Direction::ALL.iter().filter_map(|&dir| at.neighbor(dir));
    let food = squares.find_map(|p| start.world.place_single_by_id(p, "apple").ok());
    let food = food.unwrap();
    let mut game = Session::new(start);
    game.replay(&format!(",{food}!.")).unwrap();
    let eaten = texts(&game, Language::En);
    assert_eq!(eaten.len(), 1);
    for (record, told) in [("!!", &run), ("!!!", &walk), ("!!", &run)] {
        game.key('!').unwrap();
        assert_eq!(game.commands(), format!(",{food}!.{}", &record[1..]));
        assert_eq!(
            texts(&game, Language::En),
            [told, &eaten[0]].map(Clone::clone)
        );
        assert_eq!(replayed(&game).history, game.history);
    }
}

/// Wait near a monster that shrieks. The attack does not touch the survivor,
/// so only the attack itself can be written down: once for each one, with the
/// name of the monster while it is in sight.
#[test]
fn an_attack_without_a_blow_is_written_down() {
    let mut game = game();
    let world = &mut game.mission.world;
    let at = world.player();
    let near = Direction::ALL.into_iter().find_map(|dir| {
        let beside = at.neighbor(dir)?;
        let far = beside.neighbor(dir)?;
        world.map().standing_cost(beside)?;
        world.map().standing_cost(far)?;
        world.spawn_monster(far, "mon_zombie_shrieker").ok()
    });
    near.expect("a free square");
    let mut shrieks = 0;
    for _ in 0..30 {
        let before = game.history.entries.len();
        game.key('.').unwrap();
        let now = game.mission.world.elapsed_moves();
        let new = game.history.entries.range(before..).filter(|e| e.at == now);
        let told: Vec<_> = new.map(|e| (&e.message.ko, &e.message.en)).collect();
        if game.mission.world.last_special_attack() == Some(SpecialAttack::Shriek) {
            shrieks += 1;
            let line = told.iter().find(|(_, en)| en.starts_with("Shriek  "));
            let (ko, en) = line.unwrap_or_else(|| panic!("{told:?}"));
            assert!(
                ko.starts_with("비명  ") && en.contains("shrieker"),
                "{ko} {en}"
            );
        } else {
            assert!(
                !told.iter().any(|(_, en)| en.contains("Shriek")),
                "{told:?}"
            );
        }
    }
    assert!(shrieks > 0);
}

/// Stop a craft halfway. The screen shows the key that goes on with it. The
/// log is read later, when the key would mislead, so it tells what is left.
#[test]
fn the_log_has_no_keys_to_press() {
    let mut game = game();
    game.replay("+/pointy_stick.*13.").unwrap();
    let [_, ko, _, en] = frames(&game);
    assert!(ko.contains("+> 계속") && en.contains("+> resume"));
    let ko = &texts(&game, Language::Ko)[0].0;
    assert!(
        ko.starts_with("제작 중단  ") && ko.ends_with(" 남음"),
        "{ko}"
    );
    let en = &texts(&game, Language::En)[0].0;
    assert!(
        en.starts_with("Craft paused  ") && en.ends_with(" left"),
        "{en}"
    );
}

/// A message that is too long for its row has all its words in the detail
/// below, which starts with its date. The list writes it out only once, and
/// the empty count of a message that came once leaves no dot behind. The
/// frames of both sizes are compared with the text.
#[test]
fn a_cut_message_is_written_out_once() {
    let mut game = game();
    let text = "Hit taken  Torso  -9 HP  a raider chief with a very long name indeed END";
    let at = game.mission.world.elapsed_moves();
    game.history.add(at, note(text));
    game.key('\\').unwrap();
    for frame in frames(&game) {
        assert!(frame.contains('…'), "{frame}");
        assert_eq!(frame.matches("END").count(), 1, "{frame}");
        assert!(
            !frame.lines().any(|line| line.trim_end().ends_with('·')),
            "{frame}"
        );
    }
}

/// A level that a fight gives is told in both languages, with BN's second
/// note when the lesson was already too simple. Stop melee one point short of
/// its next level, stand a zombie beside the survivor and strike it with the
/// direction key until the news is in the message log.
#[test]
fn a_new_level_from_practice_is_told() {
    let mut game = game();
    let world = &mut game.mission.world;
    let level = world.training().unwrap().level("melee");
    let needed = 100 * u32::from(level + 1).pow(2);
    for _ in 0..100 {
        let has = world.training().unwrap().practice.get("melee").copied();
        world.practice("melee", needed - 1 - has.unwrap_or(0), 10);
    }
    let at = world.player();
    let keys = [
        (Direction::East, "6"),
        (Direction::West, "4"),
        (Direction::North, "8"),
        (Direction::South, "2"),
    ];
    let key = keys
        .into_iter()
        .find(|&(dir, _)| {
            at.neighbor(dir)
                .is_some_and(|p| world.spawn_monster(p, "mon_zombie_brute").is_ok())
        })
        .expect("a free square")
        .1;
    let mut table = Table::new(&game);
    for _ in 0..20 {
        if game.mission.world.training().unwrap().level("melee") > level {
            break;
        }
        table.type_keys(key, &mut game);
    }
    let next = level + 1;
    for (language, wanted) in [
        (
            Language::Ko,
            format!("근접전투 기술 레벨이 {next}(으)로 올랐습니다!"),
        ),
        (
            Language::En,
            format!("Your skill in Melee has increased to {next}!"),
        ),
    ] {
        let told = texts(&game, language);
        assert!(told.iter().any(|(text, _)| *text == wanted), "{told:?}");
    }
    table.type_keys("\\", &mut game);
    assert_eq!(game.panel().unwrap().id, ID);
    let [ko, ko_wide, en, en_wide] = frames(&game);
    for frame in [ko, ko_wide] {
        assert!(frame.contains("근접전투 기술 레벨이"), "{frame}");
    }
    for frame in [en, en_wide] {
        assert!(frame.contains("Your skill in Melee"), "{frame}");
    }
}

/// The news of a level that was already too simple to practise has BN's note.
#[test]
fn a_trivial_lesson_is_told() {
    let mut game = game();
    game.mission.world.clear_action_feedback();
    assert!(game.mission.world.practice("dodge", 1000, 0) > 0);
    let news = crate::view::messages::news(&game, true, false);
    for (language, wanted) in [
        (
            Language::Ko,
            [
                "회피 기술 레벨이 1(으)로 올랐습니다!",
                "이 수준의 회피 연습은 이제 너무 쉽습니다.",
            ],
        ),
        (
            Language::En,
            [
                "Your skill in Dodging has increased to 1!",
                "You feel that Dodging tasks of this level are becoming trivial.",
            ],
        ),
    ] {
        let texts: Vec<_> = news.iter().map(|it| it.text(language)).collect();
        for text in wanted {
            assert!(texts.contains(&text), "{texts:?}");
        }
    }
}

/// What: a meal of a resident in sight is told in Korean and English, and the
/// message list shows it at both supported sizes. Why: BN prints what an NPC
/// eats. How: find the five minutes in which a camper first eats, go back to
/// one second before and wait that second as the player would.
#[test]
fn a_meal_of_a_resident_reaches_the_messages() {
    let tick = 300 * MOVES_PER_TURN;
    let mut game = campaign(CampaignRules::default(), None);
    let world = &mut game.mission.world;
    let near = Direction::ALL.map(|way| world.player().neighbor(way));
    let id = near
        .into_iter()
        .flatten()
        .find_map(|at| world.spawn_npc("survivor_camper", at).ok())
        .expect("a free square beside the player");
    let name = world.npc(id).unwrap().name.clone();
    let mut before = world.clone();
    for _ in 0..600 {
        before = world.clone();
        world.advance_time(tick).unwrap();
        if world.resident_deeds().iter().any(|deed| {
            deed.who == id && matches!(deed.act, crt_core::community::Deed::Eats { .. })
        }) {
            break;
        }
    }
    assert!(
        world.resident_deeds().iter().any(|deed| {
            deed.who == id && matches!(deed.act, crt_core::community::Deed::Eats { .. })
        }),
        "no meal by {name} in two days: {:?}",
        world.resident_deeds()
    );
    let passed = before.elapsed_moves() % u64::from(tick);
    before
        .advance_time(tick - passed as u32 - MOVES_PER_TURN)
        .unwrap();
    game.mission.world = before;
    let mut table = Table::new(&game);
    table.type_keys(".", &mut game);
    let said = |language| {
        let rows = texts(&game, language);
        let meal = rows.into_iter().find(|(text, _)| text.starts_with(&name));
        meal.unwrap_or_else(|| panic!("{:?}", texts(&game, language)))
            .0
    };
    assert!(
        said(Language::En).contains(" eats a "),
        "{}",
        said(Language::En)
    );
    assert!(
        said(Language::Ko).ends_with("먹습니다."),
        "{}",
        said(Language::Ko)
    );
    table.done(open(), &mut game);
    for frame in frames(&game) {
        assert!(frame.contains(&name), "{frame}");
    }
}

/// What: every resident deed variant renders in Korean and English with the
/// expected tone, and the message list fits 56x21 and 80x24. Why: BN prints
/// care, eating, painkillers and pickup lines for nearby residents. How: call
/// the message formatter directly for each variant, including a real pickup
/// with a long item name, and render the message list at both sizes.
#[test]
fn all_resident_deed_messages_render_in_both_languages() {
    use crt_core::community::{Deed, ResidentDeed};
    let mut game = campaign(CampaignRules::default(), None);
    let data = game.mission.world.map().catalog();
    let bandage = data.item_kind("bandages").unwrap();
    let jerky = data.item_kind("jerky").unwrap();
    let aspirin = data.item_kind("aspirin").unwrap();
    let coin = data.item_kind("light_disposable_cell").unwrap();
    let player = game.mission.world.player();
    let mut placed = Direction::ALL
        .into_iter()
        .filter_map(|way| player.neighbor(way))
        .filter_map(|at| game.mission.world.spawn_npc("survivor_camper", at).ok());
    let first = placed.next().expect("a free square beside the player");
    let second = placed
        .next()
        .expect("a second free square beside the player");
    let who = game.mission.world.npc(first).unwrap().name.clone();
    let other = game.mission.world.npc(second).unwrap().name.clone();
    let cases = vec![
        (
            Deed::Treats {
                patient: Some(first),
                item: bandage,
            },
            Tone::Good,
            format!("{who}: "),
            format!("{who} applies a "),
        ),
        (
            Deed::Treats {
                patient: Some(second),
                item: bandage,
            },
            Tone::Good,
            format!("{who}이(가) {other}을(를) 치료합니다."),
            format!("{who} heals {other}."),
        ),
        (
            Deed::Treats {
                patient: None,
                item: bandage,
            },
            Tone::Good,
            format!("{who}이(가) 당신을 치료합니다."),
            format!("{who} heals you."),
        ),
        (
            Deed::Coming {
                patient: Some(second),
            },
            Tone::Good,
            format!("{who}: \"가만히 있어, {other}. 지금 갈게.\""),
            format!("{who}: \"Hold still {other}, I'm coming to help you.\""),
        ),
        (
            Deed::Coming { patient: None },
            Tone::Good,
            format!("{who}: \"가만히 있어, 너. 지금 갈게.\""),
            format!("{who}: \"Hold still you, I'm coming to help you.\""),
        ),
        (
            Deed::Eats { item: jerky },
            Tone::Plain,
            format!("{who}이(가) "),
            format!("{who} eats a "),
        ),
        (
            Deed::Medicates { item: aspirin },
            Tone::Plain,
            format!("{who}이(가) "),
            format!("{who} takes some "),
        ),
        (
            Deed::Wants { item: coin },
            Tone::Plain,
            format!("{who}: \"잠깐, 저 "),
            format!("{who}: \"Hold on, I want to pick up that "),
        ),
        (
            Deed::Takes { items: vec![coin] },
            Tone::Plain,
            format!("{who}이(가) "),
            format!("{who} picks up a "),
        ),
        (
            Deed::Takes {
                items: vec![coin, jerky],
            },
            Tone::Plain,
            "과(와) ".to_string(),
            " and a ".to_string(),
        ),
        (
            Deed::Takes {
                items: vec![coin, jerky, aspirin],
            },
            Tone::Plain,
            format!("{who}이(가) 물품 여러 개를 줍습니다."),
            format!("{who} picks up several items."),
        ),
    ];
    for (act, tone, ko_part, en_part) in cases {
        let view_ko = View {
            language: Language::Ko,
            color: false,
        };
        let view_en = View {
            language: Language::En,
            color: false,
        };
        let deed = ResidentDeed { who: first, act };
        let ko = view_ko.resident_deed(&game.mission, &deed).unwrap();
        let en = view_en.resident_deed(&game.mission, &deed).unwrap();
        assert!(ko.contains(&ko_part), "{ko:?} missing {ko_part:?}");
        assert!(en.contains(&en_part), "{en:?} missing {en_part:?}");
        let msg = Message::new(tone, ko.trim(), en.trim());
        assert_eq!(msg.tone(), tone);
        game.history.push(game.mission.world.elapsed_moves(), msg);
    }
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    for frame in frames(&game) {
        assert!(frame.contains(&who), "{frame}");
    }
}

/// A monster hitting or killing a resident logs a warning (omitting the
/// attacker name when unseen) and a single death line, without repeating on
/// zero-time actions or appearing in earlier waves.
#[test]
fn resident_hit_and_death_logged_once_only_in_current_wave() {
    let make = |wave: Option<crt_core::Wave>| {
        let rows = json!([
            {"type": "terrain", "id": "floor", "name": "floor", "symbol": ".", "move_cost": 2,
                "flags": ["TRANSPARENT"]},
            {"type": "MONSTER_FACTION", "name": "", "by_mood": ""},
            {"type": "MONSTER_FACTION", "name": "hunters", "by_mood": "human"},
            {"type": "MONSTER", "id": "killer", "name": "killer", "default_faction": "hunters",
                "hp": 200, "speed": 100, "attack_cost": 100, "aggression": 100, "morale": 100,
                "vision_day": 40, "vision_night": 40, "melee_skill": 50, "melee_dice": 200,
                "melee_dice_sides": 1, "flags": ["SEES"]},
        ]);
        let data = Box::leak(Box::new(
            crt_core::Catalog::from_json(&rows.to_string()).unwrap(),
        ));
        let comm = crt_core::community::CommunityCatalog::from_json(
            &json!([
                {"type": "faction", "id": "human_fac", "name": "Humans",
                    "likes_u": 0, "respects_u": 0},
                {"type": "npc_class", "id": "guard_class", "name": "Guard",
                    "job_description": "g", "bonus_dex": -8},
                {"type": "npc", "id": "cook", "name_unique": "Cook", "class": "guard_class",
                    "faction": "human_fac"},
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crt_core::MapSpec = serde_json::from_value(json!({
            "rows": ["...................."], "fill_ter": "floor"
        }))
        .unwrap();
        let mut mission = game().mission;
        let mut w = crt_core::World::new(spec.build(data).unwrap(), crt_core::Point { x: 0, y: 0 })
            .unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(42).unwrap();
        w.enable_community(&comm).unwrap();
        w.spawn_monster(crt_core::Point { x: 5, y: 0 }, "killer")
            .unwrap();
        w.spawn_npc("cook", crt_core::Point { x: 6, y: 0 }).unwrap();
        mission.world = w;
        Session::new(mission)
    };

    let mut current = make(Some(crt_core::Wave::CURRENT));
    let mut table = Table::new(&current);
    table.type_keys(".", &mut current);
    let en: Vec<_> = texts(&current, Language::En);
    let ko: Vec<_> = texts(&current, Language::Ko);
    assert!(
        en.iter()
            .any(|(t, c)| t.starts_with("Cook was hit  -") && t.ends_with("killer") && *c == 1),
        "{en:?}"
    );
    assert!(
        ko.iter()
            .any(|(t, c)| t.starts_with("Cook 피격  -") && t.ends_with("killer") && *c == 1),
        "{ko:?}"
    );
    // Keep hitting until Cook dies; death line must appear once.
    for _ in 0..10 {
        if !current.mission.world.npc(1).unwrap().alive() {
            break;
        }
        table.type_keys(".", &mut current);
    }
    if !current.mission.world.npc(1).unwrap().alive() {
        let count = current
            .history
            .rows()
            .filter(|(_, e)| e.message.text(Language::En) == "Cook died")
            .count();
        assert_eq!(count, 1);
        table.type_keys("ii", &mut current);
        let count_after = current
            .history
            .rows()
            .filter(|(_, e)| e.message.text(Language::En) == "Cook died")
            .count();
        assert_eq!(count_after, 1);
    }

    // Earlier wave logs neither hit nor death.
    let mut old = make(Some(crt_core::Wave::of_release("0.209.0").unwrap()));
    let mut old_table = Table::new(&old);
    old_table.type_keys(".", &mut old);
    let old_en = texts(&old, Language::En);
    assert!(
        !old_en
            .iter()
            .any(|(t, _)| t.contains("Cook was hit") || t.contains("Cook died")),
        "{old_en:?}"
    );
}

/// When a monster attacks or kills a resident behind an opaque wall while the
/// monster itself is visible, the message log must not leak the unseen
/// resident's name, damage or death.
#[test]
fn unseen_resident_attack_and_death_are_not_logged() {
    let rows = json!([
        {"type": "terrain", "id": "floor", "name": "floor", "symbol": ".", "move_cost": 2,
            "flags": ["TRANSPARENT"]},
        {"type": "terrain", "id": "wall", "name": "wall", "symbol": "#", "move_cost": 0},
        {"type": "MONSTER_FACTION", "name": "", "by_mood": ""},
        {"type": "MONSTER_FACTION", "name": "hunters", "by_mood": "human"},
        {"type": "MONSTER", "id": "killer", "name": "killer", "default_faction": "hunters",
            "hp": 200, "speed": 100, "attack_cost": 100, "aggression": 100, "morale": 100,
            "vision_day": 40, "vision_night": 40, "melee_skill": 50, "melee_dice": 200,
            "melee_dice_sides": 1, "flags": ["SEES"]},
    ]);
    let data = Box::leak(Box::new(
        crt_core::Catalog::from_json(&rows.to_string()).unwrap(),
    ));
    let comm = crt_core::community::CommunityCatalog::from_json(
        &json!([
            {"type": "faction", "id": "human_fac", "name": "Humans",
                "likes_u": 0, "respects_u": 0},
            {"type": "npc_class", "id": "guard_class", "name": "Guard",
                "job_description": "g", "bonus_dex": -8},
            {"type": "npc", "id": "cook", "name_unique": "Cook", "class": "guard_class",
                "faction": "human_fac"},
        ])
        .to_string(),
    )
    .unwrap();
    let spec: crt_core::MapSpec = serde_json::from_value(json!({
        "rows": [
            ".......",
            "...#...",
            "...#..."
        ],
        "fill_ter": "floor",
        "terrain": {"#": "wall"}
    }))
    .unwrap();
    let mut mission = game().mission;
    let mut w =
        crt_core::World::new(spec.build(data).unwrap(), crt_core::Point { x: 0, y: 1 }).unwrap();
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_lifecycle(42).unwrap();
    w.enable_community(&comm).unwrap();
    w.enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    let monster_at = crt_core::Point { x: 3, y: 0 };
    let npc_at = crt_core::Point { x: 4, y: 1 };
    w.spawn_monster(monster_at, "killer").unwrap();
    let cook_id = w.spawn_npc("cook", npc_at).unwrap();
    assert!(w.can_see(monster_at));
    assert!(!w.can_see(npc_at));
    mission.world = w;
    let mut s = Session::new(mission);
    let mut table = Table::new(&s);
    for _ in 0..5 {
        table.type_keys(".", &mut s);
    }
    assert!(!s.mission.world.npc(cook_id).unwrap().alive());
    let en = texts(&s, Language::En);
    assert!(
        !en.iter()
            .any(|(t, _)| t.contains("Cook was hit") || t.contains("Cook died")),
        "{en:?}"
    );
}

/// BN names the garment when a survivor dresses or undresses. Do both in the
/// world of a scenario and compare the sentences, which were a verb and a name
/// before. The small missions keep their short words.
#[test]
fn clothes_are_named_in_a_sentence() {
    let mut game = crate::client::tests::shelter();
    let world = &mut game.mission.world;
    let mut give = |id: &str| {
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap()
    };
    let hat = give("hat_ball");
    let say = |game: &Session, language, outcome| {
        let view = View {
            language,
            color: false,
        };
        view.gear_sentence(&game.mission, outcome).unwrap()
    };
    for start in ["You put on your ", "You take off your "] {
        let done = game
            .mission
            .world
            .apply(crt_core::Action::ToggleInstance(hat));
        let en = say(&game, Language::En, done);
        assert_eq!(en, format!("{start}baseball cap."), "{done:?}");
        let ko = say(&game, Language::Ko, done);
        assert!(ko.contains("(을)를 ") && !ko.contains('%'), "{ko}");
    }
    let small = Session::new(armed(42).initial.clone());
    let view = View {
        language: Language::En,
        color: false,
    };
    let told = view.gear_sentence(&small.mission, crt_core::Outcome::Reloaded);
    assert_eq!(told.is_some(), small.mission.scenario_world());
}
