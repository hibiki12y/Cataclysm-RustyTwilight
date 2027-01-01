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

fn press(table: &mut Table, game: &mut Session<'static>, key: Input) {
    let command = local_command(Command::Press { key }, game, false);
    table.done(command, game);
}

/// Exercise the same web inputs across an active seam, the outer boundary
/// and a reload. Fast scrolling must never scale a click or move the avatar.
#[test]
fn scenario_look_fast_scroll_and_recenter_survive_a_save_only_while_open() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let original = position(&game);
    let scene = frame(&game).scene;
    let here = scene.player.at;
    let window = scene.window.unwrap();
    let old = serde_json::to_value(game.panel().unwrap()).unwrap();
    assert!(old.get("return_look").is_none() && old["cursor"].get("fast").is_none());
    assert!(!reload(&game).look_cursor().unwrap().fast);
    press(&mut table, &mut game, Input::Char('f'));
    assert!(frame(&game).list.unwrap().title.ends_with("×5"));
    press(&mut table, &mut game, Input::Char('9'));
    assert_eq!(
        frame(&game).scene.focus,
        Some(Point {
            x: here.x + 5,
            y: here.y - 5
        })
    );
    let edge = Point {
        x: window.padding + 1,
        y: here.y,
    };
    table.done(local_command(click(edge), &game, false), &mut game);
    assert_eq!(frame(&game).scene.focus, Some(edge));
    press(&mut table, &mut game, Input::Left);
    game = reload(&game);
    assert_eq!(game.look_cursor().unwrap().edge.unwrap()[0], -4);
    press(&mut table, &mut game, Input::Char('0'));
    assert_eq!(frame(&game).scene.focus, Some(here));
    assert!(game.look_cursor().unwrap().edge.is_none());
    assert!(game.look_cursor().unwrap().fast);
    let far = Point {
        x: scene.width - 3,
        y: here.y,
    };
    table.done(local_command(click(far), &game, false), &mut game);
    for _ in 0..2 {
        press(&mut table, &mut game, Input::Right);
        assert_eq!(frame(&game).scene.focus.unwrap().x, scene.width - 1);
    }
    press(&mut table, &mut game, Input::Char('f'));
    press(&mut table, &mut game, Input::Left);
    assert_eq!(frame(&game).scene.focus.unwrap().x, scene.width - 2);
    press(&mut table, &mut game, Input::Char('f'));
    table.press(Input::Esc, &mut game);
    open(&mut table, &mut game);
    assert!(!game.look_cursor().unwrap().fast);
    press(&mut table, &mut game, Input::Right);
    assert_eq!(frame(&game).scene.focus, here.neighbor(Direction::East));
    assert_eq!(position(&game), original);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// The same V panel opened from LOOK returns to the saved extended cursor,
/// while the direct V command returns to movement. Reject forged return targets.
#[test]
fn scenario_look_nearby_list_keeps_its_caller_across_filters_and_saves() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    press(&mut table, &mut game, Input::Char('f'));
    let target = Point { x: 2, y: 12 };
    table.done(local_command(click(target), &game, false), &mut game);
    let cursor = game.look_cursor().unwrap();
    press(&mut table, &mut game, Input::Char('v'));
    let list = frame(&game).list.unwrap();
    assert_eq!(list.id, "listitems");
    assert_eq!(game.panel().unwrap().return_look, Some(cursor));
    let mut bad = game.panel().unwrap().clone();
    bad.return_look.as_mut().unwrap().edge = Some([i16::MIN, 0]);
    assert!(game.restore_panel(bad.clone()).is_err());
    bad.id = "examine".into();
    assert!(!bad.valid());
    table.type_keys("/f", &mut game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.panel().unwrap().id, "listitems");
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor(), Some(cursor));
    assert_eq!(frame(&game).scene.focus, Some(target));
    table.press(Input::Esc, &mut game);
    table.done(
        Command::Action {
            id: "listitems".into(),
        },
        &mut game,
    );
    assert_eq!(frame(&game).list.unwrap().title, list.title);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// LOOK → V cannot start another LOOK or target the resident. Direct V
/// can inspect that same filtered resident on the map. Save on another
/// floor and return to the identical list without spending a turn.
#[test]
fn scenario_nearby_look_restores_the_filtered_list_and_its_original_cursor() {
    use crate::client::Refused;

    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    press(&mut table, &mut game, Input::Right);
    let initial = game.look_cursor().unwrap();
    press(&mut table, &mut game, Input::Char('v'));
    if frame(&game).list.unwrap().title == "Nearby items" {
        table.press(Input::Char('t'), &mut game);
    }
    let resident = frame(&game)
        .list
        .unwrap()
        .rows
        .into_iter()
        .find(|row| matches!(Key::read(row.id), Some(Key::Npc(_))))
        .expect("visible shelter resident");
    let name = &resident.cells[1];
    assert!(!name.is_empty());
    table.type_keys(&format!("/{name}"), &mut game);
    table.press(Input::Enter, &mut game);
    let shown = frame(&game).list.unwrap();
    assert_eq!(shown.title, "Nearby creatures");
    let selected = shown.rows.iter().find(|r| r.selected).unwrap();
    assert_eq!(selected.id, resident.id);
    assert_eq!(&shown.filter, name);
    for fact in ["Wielding:", "Wearing:", "Is neutral."] {
        assert!(selected.detail.contains(fact), "{}", selected.detail);
    }
    let row = selected.id;
    let at = crate::controls::look::place(&game.mission.world, Key::read(row).unwrap()).unwrap();
    let choose = |action| Command::Choose {
        panel: "listitems".into(),
        row,
        action,
    };
    for key in ['x', 'm', 'f'] {
        assert!(!shown.actions.iter().any(|a| a.key == Some(key)));
        table.refused(choose(key), &mut game, Refused::NotNow);
    }
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor(), Some(initial));
    table.press(Input::Esc, &mut game);
    table.done(
        Command::Action {
            id: "listitems".into(),
        },
        &mut game,
    );
    if frame(&game).list.unwrap().title == "Nearby items" {
        table.press(Input::Char('t'), &mut game);
    }
    table.type_keys(&format!("/{name}"), &mut game);
    table.press(Input::Enter, &mut game);
    let shown = frame(&game).list.unwrap();
    let show = shown
        .actions
        .iter()
        .find(|a| a.key == Some('x'))
        .unwrap()
        .pick
        .clone();
    assert_eq!(show, choose('x'));
    assert!(!shown.actions.iter().any(|a| a.key == Some('f')));
    table.done(show.clone(), &mut game);
    assert_eq!(game.look_cursor().unwrap().at, at);
    press(&mut table, &mut game, Input::Char('e'));
    let details = frame(&game).list.unwrap();
    assert_eq!(
        details.rows.iter().find(|r| r.selected).unwrap().detail,
        selected.detail
    );
    table.press(Input::Esc, &mut game);
    press(&mut table, &mut game, Input::PageUp);
    press(&mut table, &mut game, Input::Char('e'));
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor().unwrap().dz, 1);
    press(&mut table, &mut game, Input::Char('0'));
    assert_eq!(game.look_cursor().unwrap().at, game.mission.world.player());
    table.press(Input::Esc, &mut game);
    assert_eq!(frame(&game).list.unwrap(), shown);
    table.done(show, &mut game);
    press(&mut table, &mut game, Input::Char('v'));
    assert_eq!(frame(&game).list.unwrap(), shown);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// T must keep LOOK on an unknown or adjacent target, then begin ordinary
/// strides and stop one square short of a known target across either seam.
#[test]
fn scenario_look_travel_uses_known_routes_and_stops_next_to_the_target() {
    use crate::client::Refused;
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let mut table = Table::new(&game);
    for dx in [3_i16, -4, -3] {
        open(&mut table, &mut game);
        let start = position(&game);
        let time = game.mission.world.elapsed_moves();
        let here = frame(&game).scene.player.at;
        for bad in [
            Point { x: 0, y: 0 },
            here.neighbor(Direction::East).unwrap(),
        ] {
            table.done(local_command(click(bad), &game, false), &mut game);
            table.refused(
                Command::Press {
                    key: Input::Char('T'),
                },
                &mut game,
                Refused::Unreachable,
            );
            assert_eq!(frame(&game).scene.focus, Some(bad));
            assert!(table.walk.is_none());
        }
        let target = Point {
            x: here.x.checked_add_signed(dx).unwrap(),
            y: here.y,
        };
        table.done(local_command(click(target), &game, false), &mut game);
        press(&mut table, &mut game, Input::Char('T'));
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), time);
        let walk = table.walk.as_ref().unwrap();
        assert!(walk.due.is_some());
        for _ in 0..walk.steps.len() {
            table.done(Command::Stride {}, &mut game);
        }
        assert!(table.walk.is_none());
        let [x, y, z] = start;
        let goal = x + i32::from(dx);
        let [tx, ty, tz] = position(&game);
        assert_eq!(goal.abs_diff(tx).max(y.abs_diff(ty)), 1);
        assert_eq!(tz, z);
        assert!(game.mission.world.elapsed_moves() > time);
        game = reload(&game);
    }
}

/// Use e on the avatar and on an unseen edge. Switching description targets
/// is free and must neither expose hidden terrain nor lose the LOOK cursor.
#[test]
fn scenario_look_extended_description_is_read_only_and_returns_to_look() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let selected = |game: &Session| {
        frame(game)
            .list
            .unwrap()
            .rows
            .into_iter()
            .find(|r| r.selected)
            .unwrap()
    };
    press(&mut table, &mut game, Input::Char('f'));
    let here = game.look_cursor();
    press(&mut table, &mut game, Input::Char('e'));
    assert_eq!(selected(&game).shortcut, Some('c'));
    assert_eq!(selected(&game).cells[1], "Lee");
    assert!(selected(&game).detail.contains("Wielding:"));
    for key in ['t', 'f', 'c'] {
        press(&mut table, &mut game, Input::Char(key));
        assert_eq!(selected(&game).shortcut, Some(key));
    }
    table.press(Input::Enter, &mut game);
    assert_eq!(game.look_cursor(), here);
    let dark = Point { x: 0, y: 0 };
    table.done(local_command(click(dark), &game, false), &mut game);
    let cursor = game.look_cursor();
    press(&mut table, &mut game, Input::Char('e'));
    assert_eq!(selected(&game).shortcut, Some('t'));
    assert_eq!(selected(&game).detail, "You can't see the terrain here.");
    press(&mut table, &mut game, Input::Char('f'));
    game = reload(&game);
    assert_eq!(selected(&game).shortcut, Some('f'));
    assert_eq!(selected(&game).detail, "You do not see any furniture here.");
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor(), cursor);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}
