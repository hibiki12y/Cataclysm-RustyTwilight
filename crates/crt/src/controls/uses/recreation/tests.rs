//! Play from the use menu, by JSON commands as a player sends them.
use super::super::{row, PANEL};
use crate::{
    checkpoint,
    client::{
        status::Status,
        tests::{assert_same, checkout, encode, Table},
        Command,
    },
    controls::Session,
    mission::{CampaignRules, Start},
    view::{snapshot::Snapshot, Language, View},
};
use crt_core::Survivor;
use serde_json::json;
use unicode_width::UnicodeWidthStr;

/// A new campaign with these items in the bag. A save compares the start, so
/// the items come after it.
fn game(items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let ids = items
        .iter()
        .map(|id| {
            let world = &mut game.mission.world;
            let kind = world.map().catalog().item_kind(id).unwrap();
            world.give_starting_item(kind).unwrap()
        })
        .collect();
    (game, ids)
}

/// The row of the use of `item` with this `use_action`.
fn row_of(game: &Session, item: u64, action: &str) -> u64 {
    let uses = game.mission.world.item_uses();
    let found = uses
        .iter()
        .find(|it| it.item == item && it.action.action == action);
    row(found.unwrap_or_else(|| panic!("no {action} row"))).unwrap()
}

fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
    let command: Command = serde_json::from_value(command).unwrap();
    table.done(command, game);
}

fn choose(table: &mut Table, row: u64, game: &mut Session<'static>) {
    let command = json!({"cmd": "choose", "panel": PANEL.id, "row": row, "action": "."});
    send(table, command, game);
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

fn morale(game: &Session, kind: &str) -> i32 {
    let training = game.mission.world.training().unwrap();
    let sources = training.morale_sources().into_iter();
    sources
        .filter(|source| source.kind == kind)
        .map(|source| source.points)
        .sum()
}

/// The news is whole in both languages at both sizes, and nothing is cut.
fn check_news(game: &Session, shown: impl Fn(Language) -> String) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
            let packed = |text: &str| text.split_whitespace().collect::<String>();
            let text = shown(language);
            assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
        }
    }
}

/// A deck of cards takes half an hour and gives morale. The history replays to
/// the same game.
#[test]
fn a_game_is_played_from_the_use_menu() {
    let (mut game, ids) = game(&["deck_of_cards"]);
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": PANEL.id}),
        &mut game,
    );
    let before = game.mission.world.elapsed_moves();
    let play = row_of(&game, ids[0], "PLAY_GAME");
    choose(&mut table, play, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before + 30 * 6000);
    assert_eq!(morale(&game, "morale_game"), 20);
    check_news(&game, |language| {
        language
            .text("게임을 마쳤습니다.", "You finish playing.")
            .into()
    });
    let copy = reload(&game);
    assert_same(&game, &copy, "after the game");
    let (mut again, _) = self::game(&["deck_of_cards"]);
    again.replay(game.commands()).unwrap();
    assert_eq!(again.mission.world.elapsed_moves(), before + 30 * 6000);
    assert_eq!(morale(&again, "morale_game"), 20);
}

/// The music player is switched on from the menu, gives morale as time passes,
/// is saved while it plays and is switched off by its own row.
#[test]
fn a_music_player_plays_until_it_is_switched_off() {
    let (mut game, ids) = game(&["mp3"]);
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": PANEL.id}),
        &mut game,
    );
    let on = row_of(&game, ids[0], "transform");
    choose(&mut table, on, &mut game);
    assert!(game.mission.world.tool_running(ids[0]));
    send(&mut table, json!({"cmd": "back"}), &mut game);
    send(&mut table, json!({"cmd": "key", "key": "."}), &mut game);
    assert!(morale(&game, "morale_music") > 0);

    let mut game = {
        let copy = reload(&game);
        assert_same(&game, &copy, "while it plays");
        copy
    };
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": PANEL.id}),
        &mut game,
    );
    let off = row_of(&game, ids[0], "MP3_ON");
    choose(&mut table, off, &mut game);
    assert!(!game.mission.world.tool_running(ids[0]));
    check_news(&game, |language| {
        language
            .text("껐습니다.", "mp3 player (on) turns off.")
            .into()
    });
}

/// An instrument starts and stops from the menu. One that is neither held nor
/// worn says why and changes nothing.
#[test]
fn an_instrument_is_played_from_the_use_menu() {
    let (mut busy, ids) = game(&["ukulele", "bat"]);
    busy.mission.world.wield_starting_item(ids[1]).unwrap();
    busy.open_panel(PANEL.id).unwrap();
    let play = row_of(&busy, ids[0], "musical_instrument");
    let before = encode(&busy);
    assert!(busy.pick(PANEL.id, play, '.').is_err());
    assert_eq!(encode(&busy), before);

    let (mut game, ids) = game(&["ukulele"]);
    let mut table = Table::new(&game);
    send(
        &mut table,
        json!({"cmd": "panel", "id": PANEL.id}),
        &mut game,
    );
    let play = row_of(&game, ids[0], "musical_instrument");
    choose(&mut table, play, &mut game);
    assert!(game.mission.world.playing_instrument(ids[0]));
    check_news(&game, |language| {
        language
            .text(
                "ukulele 연주를 시작합니다.",
                "You start playing your ukulele.",
            )
            .into()
    });
    let copy = reload(&game);
    assert_same(&game, &copy, "while it plays");
    choose(&mut table, play, &mut game);
    assert!(!game.mission.world.playing_instrument(ids[0]));
    let list = Snapshot::new(&game, Status::default(), Language::En);
    assert!(list.list.is_some(), "the menu stays open");
}
