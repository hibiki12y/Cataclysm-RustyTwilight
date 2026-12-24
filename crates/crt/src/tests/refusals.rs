//! A refused command answers on the drawn screen.
use crate::{
    client::{
        tests::{campaign, encode, Table},
        Command, Input, Refused, Reply,
    },
    controls::{Notice, Session},
    mission::CampaignRules,
    view::{Language, View, MIN_COLS, MIN_ROWS},
};
use unicode_width::UnicodeWidthStr;

const NOT_NOW: [&str; 2] = ["지금은 할 수 없습니다.", "You cannot do that now."];
const SIZES: [(u16, u16); 2] = [(MIN_COLS, MIN_ROWS), (80, 24)];

fn lines(game: &Session, language: Language, (cols, rows): (u16, u16)) -> Vec<String> {
    let view = View {
        language,
        color: false,
    };
    let frame = view.frame(game, cols, rows);
    frame.lines().map(str::to_owned).collect()
}

fn languages() -> [(Language, usize); 2] {
    [(Language::Ko, 0), (Language::En, 1)]
}

/// The refusal stands in the notice row, the third one, in both languages and sizes.
fn assert_answer(game: &Session, label: &str) {
    for size in SIZES {
        for (language, at) in languages() {
            let lines = lines(game, language, size);
            assert_eq!(lines[2].trim(), NOT_NOW[at], "{label} {size:?}: {lines:#?}");
            assert!(
                lines.iter().all(|line| line.width() <= usize::from(size.0)),
                "{label} {size:?}: {lines:#?}"
            );
            assert!(
                lines.len() <= usize::from(size.1),
                "{label} {size:?}: {lines:#?}"
            );
        }
    }
}

fn silent(game: &Session) -> bool {
    SIZES.into_iter().all(|size| {
        languages().into_iter().all(|(language, at)| {
            lines(game, language, size)
                .iter()
                .all(|l| !l.contains(NOT_NOW[at]))
        })
    })
}

fn key(key: char) -> Command {
    Command::Key { key }
}

/// Checks that a refused key on the map and in several panels puts one line in
/// the same row, without the message of the action before it, and that the next
/// accepted command removes it. A player saw an unchanged screen before. Sends
/// the commands through the client and reads the drawn frames at 56x21 and 80x24.
#[test]
fn a_refused_key_answers_on_every_screen() {
    // The map, the inventory, two text menus and a list.
    for open in [None, Some('i'), Some('|'), Some('0'), Some('(')] {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        if let Some(open) = open {
            table.done(key(open), &mut game);
        }
        table.done(Command::Save {}, &mut game);
        let saved = lines(&game, Language::En, (MIN_COLS, MIN_ROWS))[2].clone();
        assert!(saved.contains("Game saved."), "{open:?}: {saved}");
        let before = encode(&game);
        // The map takes every letter, but restart has its own command.
        let refused = key(if open.is_none() { 'r' } else { '~' });
        let reply = table.send(refused, &mut game);
        assert!(matches!(reply, Reply::Refused(_)), "{open:?}: {reply:?}");
        assert_answer(&game, &format!("{open:?}"));
        assert!(encode(&game) == before, "{open:?}");
        // A key without a meaning changes nothing on the screen.
        let ignored = if open == Some('(') {
            Input::Backspace
        } else {
            Input::Home
        };
        let reply = table.send(Command::Press { key: ignored }, &mut game);
        assert!(matches!(reply, Reply::Ignored), "{open:?}: {reply:?}");
        assert_answer(&game, &format!("{open:?} ignored"));
        // Back would quit on the map, so wait there.
        let next = open.map_or(key('.'), |_| Command::Back {});
        table.done(next, &mut game);
        assert!(silent(&game), "{open:?}");
    }
}

/// Checks that the outcome under the map and the report of a list are gone
/// while a refusal shows. They read like its answer. Moves an item with the
/// transfer list, then asks for a move that cannot happen.
#[test]
fn an_earlier_report_is_not_the_answer() {
    let mut game = campaign(CampaignRules::default(), None);
    let world = &mut game.mission.world;
    let rock = world.map().catalog().item_kind("rock").unwrap();
    world.give_starting_item(rock).unwrap();
    let mut table = Table::new(&game);
    table.done(key('('), &mut game);
    // Row 1 is the bag.
    let drop = Command::Choose {
        panel: "transfer".into(),
        row: 1,
        action: 'f',
    };
    table.done(drop, &mut game);
    let report = lines(&game, Language::En, (MIN_COLS, MIN_ROWS))[2].clone();
    assert!(report.contains("Moved"), "{report}");
    table.refused(key('~'), &mut game, Refused::NotNow);
    assert_answer(&game, "list");
    let shown = lines(&game, Language::En, (MIN_COLS, MIN_ROWS)).join("\n");
    assert!(!shown.contains("Moved"), "{shown}");

    let mut game = campaign(CampaignRules::default(), None);
    table = Table::new(&game);
    table.done(key('.'), &mut game);
    let outcome = lines(&game, Language::En, (MIN_COLS, MIN_ROWS));
    table.refused(key('r'), &mut game, Refused::NotNow);
    assert_answer(&game, "map");
    let shown = lines(&game, Language::En, (MIN_COLS, MIN_ROWS));
    assert!(
        outcome.iter().any(|line| line.contains("Waited.")),
        "{outcome:#?}"
    );
    assert!(
        !shown.iter().any(|line| line.contains("Waited.")),
        "{shown:#?}"
    );
}

/// Checks that a menu which draws its own reason gets no second line, that a
/// menu which keeps a reason without drawing it still answers, and that a stale
/// flag does not mask an unrelated refusal.
#[test]
fn a_reason_of_the_menu_is_not_said_twice() {
    let mut game = campaign(CampaignRules::default(), None);
    let mut table = Table::new(&game);
    table.done(key('_'), &mut game);
    table.refused(key('g'), &mut game, Refused::NotNow);
    assert!(game.mobility.blocked);
    let shown = lines(&game, Language::En, (MIN_COLS, MIN_ROWS)).join("\n");
    assert!(shown.contains("Cannot do that from here"), "{shown}");
    assert!(silent(&game), "{shown}");

    // An unrelated refusal must not keep the earlier menu reason on screen.
    table.refused(key('r'), &mut game, Refused::NotNow);
    assert!(!game.mobility.blocked);
    let shown = lines(&game, Language::En, (MIN_COLS, MIN_ROWS)).join("\n");
    assert!(!shown.contains("Cannot do that from here"), "{shown}");
    assert_answer(&game, "stale mobility flag");

    let mut game = campaign(CampaignRules::default(), None);
    table = Table::new(&game);
    table.done(key('|'), &mut game);
    table.done(key('b'), &mut game);
    table.refused(key('.'), &mut game, Refused::NotNow);
    assert!(game.homestead.blocked);
    assert_answer(&game, "build");
}

/// Checks that a repeated failed `SaveQuit` keeps its save-failed notice
/// instead of falling back to the generic refusal message.
#[test]
fn repeated_save_quit_failure_keeps_save_failed_notice() {
    let mut game = campaign(CampaignRules::default(), None);
    let mut table = Table::new(&game);
    std::fs::create_dir(&table.slots.paths[0]).unwrap();
    for attempt in 1..=2 {
        table.refused(Command::SaveQuit {}, &mut game, Refused::Slot);
        assert_eq!(game.notice, Some(Notice::SaveFailed), "attempt {attempt}");
        assert!(silent(&game), "attempt {attempt}");
        for size in SIZES {
            let notice = &lines(&game, Language::En, size)[2];
            assert!(
                notice.contains("Save failed."),
                "attempt {attempt} {size:?}: {notice}"
            );
        }
    }
    std::fs::remove_dir(&table.slots.paths[0]).unwrap();
}

/// Checks that a stale `Notice::Saved` does not suppress the refusal line while
/// a text field is open. Opens the inventory filter, saves, then sends a
/// command refused while editing.
#[test]
fn stale_saved_notice_while_editing_still_shows_refusal() {
    let mut game = campaign(CampaignRules::default(), None);
    let mut table = Table::new(&game);
    table.done(key(';'), &mut game);
    table.done(key('/'), &mut game);
    assert!(game.editing());
    table.done(Command::Save {}, &mut game);
    assert_eq!(game.notice, Some(Notice::Saved));
    table.refused(Command::Restart {}, &mut game, Refused::NotNow);
    assert_eq!(game.notice, None);
    assert_answer(&game, "editing restart");
    for size in SIZES {
        let shown = lines(&game, Language::En, size).join("\n");
        assert!(!shown.contains("Game saved."), "{size:?}: {shown}");
    }
}
