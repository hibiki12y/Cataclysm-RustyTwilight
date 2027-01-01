//! The menu of the portal under the Central Lab and the window that follows.
use super::{
    question::{beside, give, tile, title},
    *,
};
use crate::{
    mission::Phase,
    view::{creation::outcome, memorial},
};

const ESC: char = '\u{1b}';

/// The terrain of the Central Lab. A piece of furniture has the same id.
fn beside_portal() -> (Session<'static>, Point) {
    let (mut game, at) = beside("t_floor");
    let world = &mut game.mission.world;
    let zone = world.active_zone().to_owned();
    world
        .place_test_terrain(&zone, at, "t_dimensional_portal")
        .unwrap();
    (game, at)
}

/// The commands lead to the same world. The windows are not part of them.
fn assert_replays(game: &Session<'static>) {
    let world = |game: &Session| serde_json::to_value(game.mission.world.snapshot().unwrap());
    assert_eq!(world(game).unwrap(), world(&replayed(game)).unwrap());
}

/// The names of the rows, their letters and whether they can be chosen.
fn rows(game: &Session, language: Language) -> Vec<(String, Option<char>, bool)> {
    let list = current(game, language).expect("a menu");
    let row = |r: crate::view::panels::PanelRow| (r.cells[0].clone(), r.shortcut, r.enabled);
    list.rows.into_iter().map(row).collect()
}

fn passage(game: &Session, language: Language) -> Vec<String> {
    let list = current(game, language).expect("a window");
    list.passage.expect("a text").paragraphs
}

/// What: a bomb of the player's choice closes the portal, the window of the
/// victory opens and the game goes on after it. Why: this is the whole ending
/// of BN with its words, and Esc in either menu must cost nothing. How: leave
/// both menus, save in the second one, throw the bomb, read the window, the
/// memorial and the lobby state, close the window, take a step and replay it.
#[test]
fn a_bomb_closes_the_portal_and_the_game_goes_on() {
    let (mut game, at) = beside_portal();
    give(&mut game, "mininuke");
    let start = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(title(&game, Language::En), "What to do with the portal:");
    assert_eq!(title(&game, Language::Ko), "포탈에 수행할 행동:");
    assert_eq!(
        rows(&game, Language::En),
        [
            ("Close from here".to_owned(), Some('e'), true),
            ("Sacrifice yourself".to_owned(), Some('Q'), true)
        ]
    );
    game.key(ESC).unwrap();
    assert_eq!(message(&game, Language::En), "Never mind.");
    examine(&mut game, '6');
    game.key('e').unwrap();
    assert_eq!(
        title(&game, Language::En),
        "What to use to close the portal?"
    );
    assert_eq!(rows(&game, Language::Ko)[0].0, "소형핵");
    assert_same(&game, &reload(&game), "the choice of a bomb");
    game.key(ESC).unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert!(game.commands().is_empty() && game.mission.world.victory().is_none());

    examine(&mut game, '6');
    game.key('e').unwrap();
    game.key('.').unwrap();
    assert_eq!(tile(&game, at).0, "t_thconc_floor");
    let window = passage(&game, Language::En);
    assert_eq!(
        window[0],
        "You managed to close the portal and end the invasion!"
    );
    assert_eq!(window[1], "You managed to survive the ordeal.");
    assert_eq!(window[2], "It took you 0.0 days (0 seconds).");
    assert_eq!(
        passage(&game, Language::Ko)[1],
        "당신은 지독한 시련을 이겨냈습니다."
    );
    assert!(game.visible_messages().any(|(_, m)| m
        .message
        .text(Language::En)
        .contains("You throw the armed mininuke into the portal!")));
    let book = memorial::text(&game, Language::En);
    assert!(book.contains("Safely closed the portal."), "{book}");
    assert_eq!(outcome(&game.mission), "victory");
    assert_same(&game, &reload(&game), "the window of the victory");

    game.key(ESC).unwrap();
    assert_eq!(game.mode, Mode::Move);
    game.key('.').unwrap();
    assert!(game.mission.world.elapsed_moves() > 0);
    game.initial = start;
    assert_replays(&game);
}

/// What: without a bomb the first row is grey and says why, and the sacrifice
/// ends the game as a victory. Why: BN greys out `Close from here`, and its
/// window tells the dead that they have won. How: press both letters, then read
/// the window, the line of the state, the memorial and the lobby state.
#[test]
fn a_sacrifice_wins_and_ends_the_game() {
    let (mut game, at) = beside_portal();
    let start = game.mission.clone();
    examine(&mut game, '6');
    let list = current(&game, Language::En).unwrap();
    assert!(!list.rows[0].enabled);
    assert_eq!(list.rows[0].detail, "Requires a nuclear explosive");
    assert_eq!(
        list.rows[1].detail,
        "This will kill you, but close the portal"
    );
    let _ = game.key('e');
    assert!(game.mission.world.victory().is_none());
    game.key('Q').unwrap();
    assert_eq!(game.mission.phase, Phase::Dead);
    assert_eq!(tile(&game, at).0, "t_thconc_floor");
    assert_eq!(
        passage(&game, Language::En)[1],
        "Unfortunately, you had to sacrifice your life to achieve this."
    );
    let shown = frames(&game);
    assert!(
        shown[3].contains("You gave your life to close the portal."),
        "{}",
        shown[3]
    );
    let book = memorial::text(&game, Language::En);
    assert!(book.contains("to close the portal."), "{book}");
    assert_eq!(outcome(&game.mission), "sacrificed");
    assert_same(&game, &reload(&game), "the window after the sacrifice");
    game.initial = start;
    assert_replays(&game);
}

/// Direct examination must warn about the same two fuses as nearby work.
/// Arm two copies in a shelter and reload the one-row choice before Enter.
#[test]
fn portal_examination_previews_both_timers() {
    let (mut game, _) = beside_portal();
    let used = give(&mut game, "mininuke");
    let spare = give(&mut game, "mininuke");
    let world = &mut game.mission.world;
    world.use_item_timed(used, 0, 15).unwrap();
    world.use_item_timed(spare, 0, 2).unwrap();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "examine_manual".into(),
        },
        &mut game,
    );
    table.press(Input::Right, &mut game);
    table.press(Input::Char('e'), &mut game);
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.len(), 1);
    let detail = &list.rows[0].detail;
    assert!(detail.contains(&format!("Use #{used} (16s)")), "{detail}");
    assert!(
        detail.contains(&format!("Next blast #{spare} (3s)")),
        "{detail}"
    );
    let mut copy = reload(&game);
    assert_same(&game, &copy, "armed portal choice");
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mission.world.active_explosives().len(), 2);
    table.press(Input::Enter, &mut copy);
    assert!(copy.mission.world.victory().is_some());
    assert_eq!(copy.mission.world.charge_stats(spare).unwrap().fuse, 3);
    assert!(copy.mission.world.instance(used).is_none());
}
