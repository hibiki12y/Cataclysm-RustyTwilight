//! Exercise room input through the projected web window. Looking never
//! changes the map the avatar stands on, including during a saved subpage.
use super::*;
use crate::{
    client::{tests::Table, Command, Input, Refused, Reply},
    controls::Mode,
    view::{scene::Cell, snapshot::Snapshot, Language, View},
    web::{delta::SceneEncoder, window::local_command},
};

fn frame(game: &Session) -> Snapshot {
    Snapshot::for_web(game, Default::default(), Language::En)
}

fn open(table: &mut Table, game: &mut Session<'static>) {
    table.done(Command::Panel { id: "look".into() }, game);
}

fn pointed(game: &Session, at: Point, key: char) -> Command {
    let scene = frame(game).scene;
    let [x, y] = scene.window.unwrap().origin;
    Command::LookAt {
        origin: [x, y, i32::from(scene.floor)],
        at: [at.x, at.y],
        key,
    }
}

/// Open LOOK from a panned camera. Stale coordinates and duplicate opens
/// cannot replace another prompt. Viewing an outer tile never visits it.
#[test]
fn a_panned_camera_opens_look_at_its_center_once() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    let here = frame(&game).scene.player.at;
    let east = here.neighbor(Direction::East).unwrap();
    let [x, y] = frame(&game).scene.window.unwrap().origin;
    let request = |at: Point| Command::StartLook {
        origin: [x, y, 0],
        at: [at.x, at.y],
        action: 0,
    };
    let previous = game.mission.world.player();
    for case in 0..4 {
        let mut bad = request(east);
        let Command::StartLook { origin, at, action } = &mut bad else {
            unreachable!()
        };
        match case {
            0 => origin[0] -= 120,
            1 => origin[2] += 1,
            2 => *action += 1,
            _ => at[0] = frame(&game).scene.width,
        }
        assert!(matches!(table.send(bad, &mut game), Reply::Ignored));
        assert_eq!(game.mode, Mode::Move);
    }
    table.done(request(east), &mut game);
    assert_eq!(frame(&game).scene.focus, Some(east));
    assert!(matches!(
        table.send(request(here), &mut game),
        Reply::Ignored
    ));
    table.press(Input::Char('e'), &mut game);
    assert_eq!(
        game.panel().unwrap().return_look.unwrap().at,
        previous.neighbor(Direction::East).unwrap()
    );
    assert!(matches!(
        table.send(request(here), &mut game),
        Reply::Ignored
    ));
    table.press(Input::Esc, &mut game);
    assert_eq!(frame(&game).scene.focus, Some(east));
    table.press(Input::Esc, &mut game);
    let edge = Point { x: 0, y: here.y };
    table.done(request(edge), &mut game);
    let mut resumed = reload(&game);
    assert_eq!(frame(&resumed).scene.focus, Some(edge));
    table.press(Input::Char('0'), &mut resumed);
    assert_eq!(frame(&resumed).scene.focus, Some(here));
    assert_eq!(resumed.mission.world.player(), previous);
    assert!(resumed.commands().is_empty());
    assert_eq!(resumed.mission.world.elapsed_moves(), 0);
}

/// The preview and the next key must identify the same square on both sides
/// of a seam. Bad coordinates, unsupported keys and late events do nothing.
#[test]
fn a_mouse_preview_commits_the_point_and_action_together_in_look() {
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let here = frame(&game).scene.player.at;
    let there = here.neighbor(Direction::East).unwrap();
    let command = pointed(&game, there, 'e');
    for case in 0..4 {
        let mut bad = command.clone();
        let Command::LookAt { origin, at, key } = &mut bad else {
            unreachable!()
        };
        match case {
            0 => origin[0] += 120,
            1 => origin[2] -= 1,
            2 => at[0] = 240,
            _ => *key = 'Q',
        }
        assert!(matches!(table.send(bad, &mut game), Reply::Ignored));
        assert_eq!(frame(&game).scene.focus, Some(here));
    }
    let selected = local_command(command.clone(), &game, false);
    table.done(selected, &mut game);
    let actual = game.panel().unwrap().return_look.unwrap().at;
    assert_eq!(
        Some(actual),
        game.mission.world.player().neighbor(Direction::East)
    );
    table.press(Input::Esc, &mut game);
    assert_eq!(frame(&game).scene.focus, Some(there));
    let margin = Point { x: 179, y: here.y };
    table.done(pointed(&game, margin, '6'), &mut game);
    let across = game.look_cursor().unwrap().edge.unwrap();
    assert_eq!(across[0], 120);
    table.done(pointed(&game, margin, ' '), &mut game);
    assert_eq!(frame(&game).scene.focus, Some(margin));
    table.done(pointed(&game, here, '.'), &mut game);
    assert_eq!(frame(&game).list.unwrap().title, "Your square");
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(matches!(table.send(command, &mut game), Reply::Ignored));
    assert_eq!(game.mode, Mode::Move);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Unvisited floors are dark. Cursor movement, details and reconnects must
/// never generate a floor, reuse a local cell, or replace a spectator's view.
#[test]
fn looking_at_another_floor_is_private_and_never_discovers_a_place() {
    let mut game = shelter(42);
    let (data, _) = checkout();
    let world_before = checkpoint::encode(data, &game).unwrap();
    let mut table = Table::new(&game);
    let mut spectator = SceneEncoder::new();
    let view = View {
        language: Language::En,
        color: false,
    };
    let active = frame(&game);
    let here = active.scene.player.at;
    let original = view.inspect_web(&game.mission, &active.scene, here);
    assert_ne!(original, "Out of sight");
    let _ = spectator.encode_for_role(&active, true);
    open(&mut table, &mut game);
    table.press(Input::PageDown, &mut game);
    for key in ['e', '.'] {
        let snap = frame(&game);
        assert_eq!(snap.scene.floor, -1);
        assert_eq!(snap.scene.window.unwrap().look_dz, -1);
        assert!(snap.scene.cells.is_empty());
        assert_eq!(
            view.inspect_web(&game.mission, &snap.scene, here),
            "Out of sight"
        );
        assert_eq!(
            view.inspect_web(&game.mission, snap.web_scene(true), here),
            original
        );
        let watch = serde_json::to_value(spectator.encode_for_role(&snap, true)).unwrap();
        assert_eq!(watch["scene"]["floor"], 0);
        assert!(watch["scene"]["window"].get("look_dz").is_none());
        assert!(watch["scene"].get("focus").is_none());
        assert!(watch.get("list").is_none());
        assert_eq!(watch["mode"], "move");
        assert!(watch["map"].as_bool().unwrap());
        table.refused(Command::Key { key: 'T' }, &mut game, Refused::Unreachable);
        assert!(table.walk.is_none());
        table.done(pointed(&game, here, key), &mut game);
        game = reload(&game);
        let details = frame(&game);
        let row = details
            .list
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .find(|row| row.selected)
            .unwrap();
        assert_eq!(row.shortcut, Some('t'));
        assert_eq!(row.detail, "You can't see the terrain here.");
        let watch = serde_json::to_value(spectator.encode_for_role(&details, true)).unwrap();
        assert_eq!(watch["scene"]["floor"], 0);
        assert!(watch.get("list").is_none());
        assert!(watch["screen"]["body"].as_array().unwrap().is_empty());
        table.press(Input::Esc, &mut game);
        assert_eq!(game.look_cursor().unwrap().dz, -1);
    }
    let mut invalid = game.panel().unwrap().clone();
    for dz in [i8::MIN, -11, 11, i8::MAX] {
        invalid.cursor.as_mut().unwrap().dz = dz;
        assert!(game.restore_panel(invalid.clone()).is_err());
    }
    table.press(Input::Char('v'), &mut game);
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor().unwrap().dz, -1);
    for _ in 0..13 {
        table.press(Input::Char('>'), &mut game);
    }
    assert_eq!(game.look_cursor().unwrap().dz, -10);
    for _ in 0..22 {
        table.press(Input::PageUp, &mut game);
    }
    assert_eq!(game.look_cursor().unwrap().dz, 10);
    table.press(Input::Char('0'), &mut game);
    assert_eq!(game.look_cursor().unwrap().dz, 0);
    assert_eq!(frame(&game).scene.focus, Some(here));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(world_before == checkpoint::encode(data, &game).unwrap());
}

/// Revisit the surface from the actual shelter roof. Previously observed
/// terrain is memory, and only a genuine opening can show a living occupant.
#[test]
fn a_remembered_floor_uses_only_the_correct_trace_and_visible_openings() {
    let mut game = shelter(42);
    let world = &game.mission.world;
    let stair = (48..72)
        .flat_map(|y| (48..72).map(move |x| Point { x, y }))
        .filter(|&p| Vertical::Up.available(world.map().at(p).unwrap()))
        .find(|&p| world.walking_route(p).is_some())
        .unwrap();
    walk_to(&mut game, stair);
    let ground = frame(&game).scene;
    game.key('<').unwrap();
    let roof = frame(&game).scene;
    assert_eq!(roof.floor, 1);
    let at = position(&game);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    table.press(Input::Char('>'), &mut game);
    game = reload(&game);
    let inspected = frame(&game).scene;
    assert_eq!(inspected.floor, 0);
    assert_eq!(
        inspected.window.unwrap().origin,
        ground.window.unwrap().origin
    );
    assert_eq!(
        inspected
            .cells
            .iter()
            .filter(|cell| matches!(cell, Cell::Shown { .. }))
            .count(),
        roof.below.iter().filter(|tile| tile.depth == 1).count()
    );
    let remembered = inspected
        .cells
        .iter()
        .find(|cell| matches!(cell, Cell::Memory { .. }) && ground.cell(cell.at()).is_some())
        .expect("at least one of the original surface cells is remembered");
    let view = View {
        language: Language::En,
        color: false,
    };
    assert!(view
        .inspect_web(&game.mission, &inspected, remembered.at())
        .starts_with("Remembered terrain"));
    assert_eq!(position(&game), at);
    assert_eq!(game.mission.world.visited_zones().count(), 2);
}
