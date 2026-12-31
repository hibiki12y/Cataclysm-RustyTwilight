use super::*;
use crate::{
    client::{
        tests::{shelter, Table},
        Input, Reply,
    },
    controls::{look::Key, panels::SELECT, step_key},
    view::{panels::ListPanel, snapshot::Snapshot},
};
use crt_core::{Direction, Point};

/// The shelter's east exit has a clear approach. Leave a rifle on the old
/// side so it can be selected both as a local item and across a real seam.
fn rifle_at_exit() -> (Session<'static>, Point, u64) {
    let mut game = shelter();
    let world = &game.mission.world;
    let (border, _) = world.native_exit(Direction::East).unwrap();
    for step in world.walking_route(border).unwrap().steps {
        game.key(step_key(step)).unwrap();
    }
    assert_eq!(game.mission.world.player(), border);
    let at = Point {
        x: border.x - 3,
        y: border.y,
    };
    let id = game.mission.world.place_single_by_id(at, "win70").unwrap();
    (game, at, Key::Item(id).id())
}

fn shown(game: &Session) -> ListPanel {
    Snapshot::for_web(game, Default::default(), Language::En)
        .list
        .unwrap()
}

fn choice(row: u64, action: char) -> Command {
    Command::Choose {
        panel: LIST_ITEMS.id.into(),
        row,
        action,
    }
}

fn open(table: &mut Table, game: &mut Session<'static>, row: u64) -> Command {
    table.done(
        Command::Action {
            id: LIST_ITEMS.id.into(),
        },
        game,
    );
    table.done(choice(row, SELECT), game);
    let list = shown(game);
    assert!(list.rows.iter().any(|r| r.id == row && r.selected));
    let pick = list
        .actions
        .into_iter()
        .find(|a| a.key == Some('T'))
        .unwrap()
        .pick;
    assert_eq!(pick, choice(row, 'T'));
    pick
}

fn finish(table: &mut Table, game: &mut Session<'static>) {
    let walk = table.walk.as_ref().unwrap();
    assert!(walk.due.is_some());
    assert!(!walk.steps.is_empty());
    for _ in 0..walk.steps.len() {
        table.done(Command::Stride {}, game);
    }
    assert!(table.walk.is_none());
}

/// The four rifles occupy three squares. Follow a filtered V row with an
/// arrow and a button, then reopen details to check the actual selected copy.
#[test]
fn nearby_item_locations_move_the_reticle_and_keep_the_filtered_group() {
    use crate::client::{
        keys,
        tests::{checkout, encode},
    };

    let (mut game, far, last) = rifle_at_exit();
    let middle = far.neighbor(Direction::East).unwrap();
    let near = middle.neighbor(Direction::East).unwrap();
    let world = &mut game.mission.world;
    let first = Key::Item(world.place_single_by_id(near, "win70").unwrap()).id();
    let second = Key::Item(world.place_single_by_id(middle, "win70").unwrap()).id();
    let spare = world.place_single_by_id(middle, "win70").unwrap();
    let before = world.elapsed_moves();
    let commands = game.commands().to_owned();
    let window = MapWindow::for_mission(&game.mission).unwrap();
    let mut table = Table::new(&game);
    let travel = open(&mut table, &mut game, first);
    // The search names a quantity that is not displayed at the second stop.
    table.type_keys("/[1/3] ×1/4", &mut game);
    table.press(Input::Enter, &mut game);
    let check = |game: &Session, id, mut at: Point, index, count| {
        window.translate(&mut at);
        for (language, west) in [(Language::En, "W"), (Language::Ko, "서")] {
            let list = Snapshot::for_web(game, Default::default(), language)
                .list
                .unwrap();
            assert_eq!(list.filter, "[1/3] ×1/4");
            let row = list.rows.iter().find(|r| r.selected).unwrap();
            assert_eq!(row.id, id);
            assert_eq!(row.cells[2], format!("[{index}/3] ×{count}/4"));
            assert_eq!(row.cells[3], format!("{index}  {west}"));
            assert_eq!(list.nearby.unwrap().at, Some(at));
            let offered = |key| list.actions.iter().any(|a| a.pick == choice(id, key));
            assert_eq!(offered('<'), index > 1);
            assert_eq!(offered('>'), index < 3);
            assert!(offered('T'));
        }
    };
    check(&game, first, near, 1, 1);
    assert_eq!(keys::translate(Input::Left, &game), None);
    let next = keys::translate(Input::Right, &game).unwrap();
    assert_eq!(next, choice(first, '>'));
    table.press(Input::Right, &mut game);
    check(&game, second, middle, 2, 2);
    table.type_keys("+M70", &mut game);
    table.press(Input::Enter, &mut game);
    check(&game, second, middle, 2, 2);
    let group = shown(&game);
    assert!(group
        .rows
        .iter()
        .any(|r| r.id == second && r.priority == Some(crate::controls::look::Priority::High)));
    table.refused(next, &mut game, Refused::Gone);
    table.refused(travel, &mut game, Refused::Gone);
    assert_eq!(shown(&game), group);
    table.done(choice(second, '.'), &mut game);
    assert_eq!(game.panel().unwrap().pages[0].key, second);
    let (data, maps) = checkout();
    game = crate::checkpoint::decode_with_maps(&encode(&game), data, maps).unwrap();
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), group);
    table.done(choice(second, 'c'), &mut game);
    assert!(shown(&game)
        .rows
        .iter()
        .any(|r| r.id == Key::Compare(spare).id()));
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), group);
    table.done(choice(second, '>'), &mut game);
    check(&game, last, far, 3, 1);
    assert_eq!(keys::translate(Input::Right, &game), None);
    table.press(Input::Left, &mut game);
    assert_eq!(shown(&game), group);
    assert!(table.walk.is_none());
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// A filtered button and a physical T both plan a free, interruptible walk.
/// Cancel the button's route and finish the key's route one square short.
#[test]
fn nearby_item_walk_can_stop_or_finish_without_picking_up() {
    let (mut game, at, row) = rifle_at_exit();
    let before = game.mission.world.elapsed_moves();
    let keys = game.commands().to_owned();
    let mut table = Table::new(&game);
    let button = open(&mut table, &mut game, row);
    table.type_keys("/win70", &mut game);
    table.press(Input::Enter, &mut game);
    let filtered = shown(&game);
    assert_eq!(filtered.filter, "win70");
    assert!(filtered.actions.iter().any(|a| a.pick == button));
    table.done(button.clone(), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(matches!(table.send(button, &mut game), Reply::Ignored));
    // A second button press can still be in flight when the browser sees
    // the route. The old filter, tab and row must not cancel that route.
    for delayed in [choice(0, 'r'), choice(0, 't'), choice(row, SELECT)] {
        assert!(matches!(table.send(delayed, &mut game), Reply::Ignored));
    }
    assert!(table.walk.as_ref().unwrap().due.is_some());
    table.press(Input::Esc, &mut game);
    assert!(table.walk.is_none());
    table.refused(Command::Stride {}, &mut game, Refused::NotNow);
    assert_eq!(game.commands(), keys);
    assert_eq!(game.mission.world.elapsed_moves(), before);

    open(&mut table, &mut game, row);
    table.press(Input::Char('T'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    finish(&mut table, &mut game);
    let world = &game.mission.world;
    let here = world.player();
    assert_eq!(at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)), 1);
    assert!(world
        .ground_instances_at(at)
        .any(|it| Key::Item(it.id).id() == row));
    assert!(world.elapsed_moves() > before);

    let adjacent = open(&mut table, &mut game, row);
    let list = shown(&game);
    let time = game.mission.world.elapsed_moves();
    table.refused(adjacent, &mut game, Refused::Unreachable);
    assert_eq!(shown(&game), list);
    assert!(table.walk.is_none());
    assert_eq!(game.mission.world.elapsed_moves(), time);
}

/// A button does not address the current item by index. Change the selection,
/// page, slot overlay and filter, then resubmit the original physical row.
#[test]
fn nearby_item_walk_rejects_stale_rows_and_covered_lists() {
    let (mut game, at, row) = rifle_at_exit();
    game.mission.world.place_single_by_id(at, "hammer").unwrap();
    let before = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    let button = open(&mut table, &mut game, row);
    let other = shown(&game)
        .rows
        .into_iter()
        .find(|r| r.id != row)
        .unwrap()
        .id;
    table.done(choice(other, SELECT), &mut game);
    table.refused(button.clone(), &mut game, Refused::Gone);
    assert!(shown(&game)
        .rows
        .iter()
        .any(|r| r.id == other && r.selected));
    table.done(choice(row, SELECT), &mut game);
    table.refused(choice(0, 'T'), &mut game, Refused::Gone);
    table.press(Input::Enter, &mut game);
    assert!(!shown(&game).actions.iter().any(|a| a.key == Some('T')));
    table.refused(button.clone(), &mut game, Refused::Gone);
    table.press(Input::Esc, &mut game);
    table.done(Command::Slot { index: Some(0) }, &mut game);
    assert!(matches!(
        table.send(button.clone(), &mut game),
        Reply::Ignored
    ));
    table.press(Input::Esc, &mut game);
    table.press(Input::Char('/'), &mut game);
    assert!(!shown(&game).actions.iter().any(|a| a.key == Some('T')));
    table.refused(button.clone(), &mut game, Refused::Gone);
    table.type_keys("no_such_T", &mut game);
    table.press(Input::Enter, &mut game);
    let hidden = shown(&game);
    assert_eq!(hidden.filter, "no_such_T");
    assert!(hidden.rows.is_empty());
    assert!(!hidden.actions.iter().any(|a| a.key == Some('T')));
    table.refused(button.clone(), &mut game, Refused::Gone);
    assert_eq!(shown(&game), hidden);
    table.press(Input::Esc, &mut game);
    assert!(matches!(table.send(button, &mut game), Reply::Ignored));
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(table.walk.is_none());
}

/// A hostile sighting must stop the walk before leaving V. Also check that
/// uppercase T on a creature cannot become the internal next-tab command.
#[test]
fn nearby_item_walk_keeps_the_list_when_safe_mode_blocks_the_first_step() {
    let (mut game, at, row) = rifle_at_exit();
    if !game.safe_mode.enabled {
        game.scenario_action("safemode").unwrap();
    }
    let mut table = Table::new(&game);
    let button = open(&mut table, &mut game, row);
    game.mission
        .world
        .spawn_tutorial_zombie(Point {
            x: at.x - 2,
            y: at.y,
        })
        .unwrap();
    assert!(game.safe_mode.threat(&game.mission).is_some());
    let before = game.mission.world.elapsed_moves();
    let items = shown(&game);
    table.refused(button.clone(), &mut game, Refused::WalkStopped);
    assert_eq!(shown(&game), items);
    table.press(Input::Char('t'), &mut game);
    let creatures = shown(&game);
    assert_eq!(creatures.title, "Nearby creatures");
    assert!(!creatures.actions.iter().any(|a| a.key == Some('T')));
    table.refused(button, &mut game, Refused::Gone);
    table.refused(Command::Key { key: 'T' }, &mut game, Refused::Gone);
    assert_eq!(shown(&game), creatures);
    assert!(table.walk.is_none());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// On the new map, V supplies a negative x coordinate for the parked rifle.
/// Check the full web pick, the seam crossing and arrival in absolute squares.
#[test]
fn nearby_item_walk_reaches_the_selected_signed_edge_square() {
    let (mut game, at, _) = rifle_at_exit();
    let world = &game.mission.world;
    let [tx, ty, tz] = world.map().absolute_position(at).unwrap();
    let zone = world.active_zone().to_owned();
    if game.safe_mode.enabled {
        game.scenario_action("safemode").unwrap();
    }
    game.key('6').unwrap();
    assert_ne!(game.mission.world.active_zone(), zone);
    let key = Key::EdgeItem([-4, at.y as i16]);
    let mut table = Table::new(&game);
    let button = open(&mut table, &mut game, key.id());
    let window = MapWindow::for_mission(&game.mission).unwrap();
    assert_eq!(
        shown(&game).nearby.unwrap().at,
        window.project([-4, at.y as i16])
    );
    table.refused(
        choice(Key::EdgeItem([i16::MIN, 0]).id(), 'T'),
        &mut game,
        Refused::Gone,
    );
    let before = game.mission.world.elapsed_moves();
    table.done(button, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(table.walk.as_ref().unwrap().window, Some(window));
    finish(&mut table, &mut game);
    let world = &game.mission.world;
    let [x, y, z] = world.map().absolute_position(world.player()).unwrap();
    assert_eq!(world.active_zone(), zone);
    assert_eq!(tz, z);
    assert_eq!(tx.abs_diff(x).max(ty.abs_diff(y)), 1);
    assert!(world.elapsed_moves() > before);
}
