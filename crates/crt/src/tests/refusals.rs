//! A refused command answers on the drawn screen.
use crate::{
    client::{
        tests::{campaign, encode, Table},
        Command, Refused, Reply,
    },
    controls::Session,
    mission::CampaignRules,
    view::{Language, View, MIN_COLS, MIN_ROWS},
};
use unicode_width::UnicodeWidthStr;

const NOT_NOW: [&str; 2] = ["지금은 할 수 없습니다.", "You cannot do that now."];

fn lines(game: &Session, language: Language) -> Vec<String> {
    let view = View {
        language,
        color: false,
    };
    let frame = view.frame(game, MIN_COLS, MIN_ROWS);
    frame.lines().map(str::to_owned).collect()
}

fn languages() -> [(Language, usize); 2] {
    [(Language::Ko, 0), (Language::En, 1)]
}

/// The refusal stands in the notice row, the third one, in both languages.
fn assert_answer(game: &Session, label: &str) {
    for (language, at) in languages() {
        let lines = lines(game, language);
        assert_eq!(lines[2].trim(), NOT_NOW[at], "{label}: {lines:#?}");
        assert!(
            lines
                .iter()
                .all(|line| line.width() <= usize::from(MIN_COLS)),
            "{label}: {lines:#?}"
        );
    }
}

fn silent(game: &Session) -> bool {
    languages().into_iter().all(|(language, at)| {
        lines(game, language)
            .iter()
            .all(|l| !l.contains(NOT_NOW[at]))
    })
}

fn key(key: char) -> Command {
    Command::Key { key }
}

/// Checks that a refused key on the map and in several panels puts one line in
/// the same row, without the message of the action before it, and that the next
/// accepted command removes it. A player saw an unchanged screen before. Sends
/// the commands through the client and reads the drawn frames at 56x21.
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
        let saved = lines(&game, Language::En)[2].clone();
        assert!(saved.contains("Game saved."), "{open:?}: {saved}");
        let before = encode(&game);
        // The map takes every letter, but restart has its own command.
        let refused = key(if open.is_none() { 'r' } else { '~' });
        let reply = table.send(refused, &mut game);
        assert!(matches!(reply, Reply::Refused(_)), "{open:?}: {reply:?}");
        assert_answer(&game, &format!("{open:?}"));
        assert!(encode(&game) == before, "{open:?}");
        // A key without a meaning changes nothing on the screen.
        let reply = table.send(
            Command::Press {
                key: crate::client::Input::Home,
            },
            &mut game,
        );
        if matches!(reply, Reply::Ignored) {
            assert_answer(&game, &format!("{open:?} ignored"));
        }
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
    let report = lines(&game, Language::En)[2].clone();
    assert!(report.contains("Moved"), "{report}");
    table.refused(key('~'), &mut game, Refused::NotNow);
    assert_answer(&game, "list");
    let shown = lines(&game, Language::En).join("\n");
    assert!(!shown.contains("Moved"), "{shown}");

    let mut game = campaign(CampaignRules::default(), None);
    table = Table::new(&game);
    table.done(key('.'), &mut game);
    let outcome = lines(&game, Language::En);
    table.refused(key('r'), &mut game, Refused::NotNow);
    assert_answer(&game, "map");
    let shown = lines(&game, Language::En);
    assert!(
        outcome.iter().any(|line| line.contains("Waited.")),
        "{outcome:#?}"
    );
    assert!(
        !shown.iter().any(|line| line.contains("Waited.")),
        "{shown:#?}"
    );
}

/// Checks that a menu which draws its own reason gets no second line, and that
/// a menu which keeps a reason without drawing it does. Why: some screens of the
/// homestead menu set the flag and show nothing. Uses the movement menu without
/// a direction and the build screen with nothing to build.
#[test]
fn a_reason_of_the_menu_is_not_said_twice() {
    let mut game = campaign(CampaignRules::default(), None);
    let mut table = Table::new(&game);
    table.done(key('_'), &mut game);
    table.refused(key('g'), &mut game, Refused::NotNow);
    assert!(game.mobility.blocked);
    let shown = lines(&game, Language::En).join("\n");
    assert!(shown.contains("Cannot do that from here"), "{shown}");
    assert!(silent(&game), "{shown}");

    let mut game = campaign(CampaignRules::default(), None);
    table = Table::new(&game);
    table.done(key('|'), &mut game);
    table.done(key('b'), &mut game);
    table.refused(key('.'), &mut game, Refused::NotNow);
    assert!(game.homestead.blocked);
    assert_answer(&game, "build");
}
