use super::*;
use crate::{
    client::{
        tests::{shelter, Table},
        Command, Input,
    },
    controls::{look::Key, panels::SELECT},
};

/// Cross east, then face a glass door two rows south on the parked map.
/// Compare a click and both T commands before paying one step to open the
/// door and a second to enter it. An opaque door must hide the item behind it.
#[test]
fn window_walk_opens_a_visible_door_before_crossing_the_western_edge() {
    let mut game = shelter();
    let world = &game.mission.world;
    let (border, _) = world.native_exit(Direction::East).unwrap();
    for step in world.walking_route(border).unwrap().steps {
        game.key(step_key(step)).unwrap();
    }
    if game.safe_mode.enabled {
        game.scenario_action("safemode").unwrap();
    }
    let world = &mut game.mission.world;
    assert_eq!(world.player(), border);
    let west = world.active_zone().to_owned();
    let door = Point {
        x: border.x,
        y: border.y + 2,
    };
    let item = door.neighbor(Direction::West).unwrap();
    world
        .place_test_terrain(&west, item, "t_floor_olight")
        .unwrap();
    let rifle = world.place_single_by_id(item, "win70").unwrap();
    for dir in [Direction::North, Direction::South] {
        world
            .place_test_terrain(&west, door.neighbor(dir).unwrap(), "t_wall")
            .unwrap();
    }
    world
        .place_test_terrain(&west, door, "t_door_locked_interior")
        .unwrap();
    game.key('6').unwrap();
    let east = game.mission.world.active_zone().to_owned();
    assert_ne!(west, east);
    for y in border.y + 1..=door.y {
        game.mission
            .world
            .place_test_terrain(&east, Point { x: 0, y }, "t_floor_olight")
            .unwrap();
        game.key('2').unwrap();
    }
    let here = Point { x: 0, y: door.y };
    assert_eq!(game.mission.world.player(), here);
    let window = MapWindow::for_mission(&game.mission).unwrap();
    let entry = window.project([-1, door.y as i16]).unwrap();
    let target = [-2, door.y as i16];
    let at = window.project(target).unwrap();
    assert!(Walk::plan_window(&game, entry).is_none());
    game.mission
        .world
        .place_test_terrain(&west, door, "t_door_c")
        .unwrap();
    assert!(Walk::plan_window(&game, entry).is_some());
    assert!(Walk::plan_window(&game, at).is_none());
    game.mission
        .world
        .place_test_terrain(&west, door, "t_door_glass_c")
        .unwrap();

    let before = game.mission.world.elapsed_moves();
    let keys = game.commands().to_owned();
    let mut table = Table::new(&game);
    table.done(Command::WindowClick { at: entry }, &mut game);
    let steps = table.walk.as_ref().unwrap().steps.clone();
    assert_eq!(steps, [(Direction::West, entry); 2]);
    table.press(Input::Esc, &mut game);
    table.done(Command::Panel { id: "look".into() }, &mut game);
    table.done(Command::WindowClick { at }, &mut game);
    table.press(Input::Char('T'), &mut game);
    assert_eq!(table.walk.as_ref().unwrap().steps, steps);
    table.press(Input::Esc, &mut game);

    table.done(
        Command::Action {
            id: "listitems".into(),
        },
        &mut game,
    );
    table.done(
        Command::Choose {
            panel: "listitems".into(),
            row: Key::EdgeItem(target).id(),
            action: SELECT,
        },
        &mut game,
    );
    table.press(Input::Char('T'), &mut game);
    assert_eq!(table.walk.as_ref().unwrap().steps, steps);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), keys);
    assert_eq!(Walk::steering_stop(&game, Direction::West), None);
    table.done(Command::Stride {}, &mut game);
    assert_eq!(game.mission.last.unwrap().0, Outcome::Opened);
    assert_eq!(game.mission.world.active_zone(), east);
    assert_eq!(game.mission.world.player(), here);
    assert_eq!(table.walk.as_ref().unwrap().steps.len(), 1);
    table.done(Command::Stride {}, &mut game);
    assert!(table.walk.is_none());
    let world = &game.mission.world;
    assert_eq!(world.active_zone(), west);
    assert_eq!(world.player(), door);
    assert!(world.ground_instances_at(item).any(|it| it.id == rifle));
}
