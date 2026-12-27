use super::*;
use crate::{
    client::{tests::Table, Button, Command, Input, Reply},
    controls::{look::Key, Mode},
    view::{snapshot::Snapshot, Language, View},
    web::window::local_command,
};

fn frame(game: &Session) -> Snapshot {
    Snapshot::for_web(game, Default::default(), Language::En)
}

fn click(at: Point) -> Command {
    Command::Click {
        x: at.x,
        y: at.y,
        button: Button::Primary,
    }
}

fn open(table: &mut Table, game: &mut Session<'static>) {
    table.done(Command::Panel { id: "look".into() }, game);
    assert!(game.look_cursor().is_some());
}

/// Start on either side of a real boundary. The cursor, its marker, the
/// hover name and the selected page must agree across a save and reload.
#[test]
fn scenario_look_can_cross_both_edges_without_moving_the_player() {
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let mut table = Table::new(&game);
    let view = View {
        language: Language::En,
        color: false,
    };
    for (dir, key, back) in [
        (Direction::East, Input::Right, 'h'),
        (Direction::West, Input::Left, 'l'),
    ] {
        let before = (
            position(&game),
            game.mission.world.elapsed_moves(),
            game.commands().to_owned(),
        );
        open(&mut table, &mut game);
        let here = frame(&game).scene.player.at;
        let there = here.neighbor(dir).unwrap();
        let across = local_command(Command::Press { key }, &game, false);
        assert_eq!(across, Command::WindowClick { at: there });
        table.done(across, &mut game);
        game = reload(&game);
        let seen = frame(&game);
        let scene = &seen.scene;
        assert_eq!(scene.focus, Some(there));
        assert_eq!(scene.marks.last().unwrap().at, there);
        let edge = scene.window.unwrap().relative(there).unwrap();
        assert_eq!(game.look_cursor().unwrap().edge, Some(edge));
        let name = view.inspect_web(&game.mission, scene, there);
        assert!(!name.is_empty() && name != "Out of sight");
        let back = local_command(
            Command::Press {
                key: Input::Char(back),
            },
            &game,
            false,
        );
        table.done(back, &mut game);
        assert_eq!(frame(&game).scene.focus, Some(here));
        assert!(game.look_cursor().unwrap().edge.is_none());
        table.done(local_command(click(there), &game, false), &mut game);
        assert_eq!(frame(&game).scene.focus, Some(there));
        if dir == Direction::East {
            table.press(Input::Enter, &mut game);
        } else {
            table.done(local_command(click(there), &game, false), &mut game);
        }
        game = reload(&game);
        let pages = &game.panel().unwrap().pages;
        assert_eq!(pages.len(), 1);
        assert_eq!(Key::read(pages[0].key), Some(Key::EdgeSquare(edge)));
        let list = frame(&game).list.unwrap();
        assert!(!list.rows.is_empty());
        assert!(list.rows.iter().all(|r| !r.enabled));
        assert!(
            list.rows
                .iter()
                .any(|r| r.cells.iter().any(|c| c.contains(&name))),
            "{name}: {:?}",
            list.rows
        );
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(
            before,
            (
                position(&game),
                game.mission.world.elapsed_moves(),
                game.commands().to_owned()
            )
        );
        assert!(table.walk.is_none());
        game.key(step_key(dir)).unwrap();
    }
}

/// A dark corner may be selected but never exposes a map tile. Reject
/// impossible cursor locations and keep adjacent action prompts local.
#[test]
fn scenario_look_stops_at_the_window_and_never_reveals_unseen_tiles() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let corner = Point { x: 0, y: 0 };
    let off = Point { x: 240, y: 240 };
    assert!(frame(&game).scene.cell(corner).is_none());
    table.done(local_command(click(corner), &game, false), &mut game);
    table.done(
        local_command(Command::Key { key: '7' }, &game, false),
        &mut game,
    );
    assert_eq!(frame(&game).scene.focus, Some(corner));
    assert!(matches!(
        table.send(local_command(click(off), &game, false), &mut game),
        Reply::Ignored
    ));
    assert_eq!(frame(&game).scene.focus, Some(corner));
    let mut bad = game.panel().unwrap().clone();
    for invalid in [[0, 0], [-61, 0], [180, 0], [0, 180], [0, i16::MIN]] {
        bad.cursor.as_mut().unwrap().edge = Some(invalid);
        assert!(game.restore_panel(bad.clone()).is_err());
    }
    bad.cursor.as_mut().unwrap().edge = Some([-1, 0]);
    bad.id = "examine".into();
    assert!(!bad.valid());
    table.press(Input::Enter, &mut game);
    let list = frame(&game).list.unwrap();
    assert!(list.rows.iter().all(|r| !r.enabled));
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].cells, ["This square is out of sight.", ""]);
    assert!(list.rows[0].detail.is_empty());
    table.press(Input::Esc, &mut game);
    for panel in ["examine", "peek", "pickup", "jump"] {
        table.done(Command::Panel { id: panel.into() }, &mut game);
        assert!(game.look_cursor().is_none());
        assert!(matches!(
            table.send(local_command(click(corner), &game, false), &mut game),
            Reply::Ignored
        ));
        table.press(Input::Esc, &mut game);
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}
