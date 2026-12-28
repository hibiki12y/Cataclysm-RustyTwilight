//! The edge of a persisted area can run between two adjacent squares.
use super::*;
use crate::{
    client::{
        tests::{assert_same, Table},
        Button, Command, Input,
    },
    controls::Mode,
    view::{snapshot::Snapshot, Language},
    web::window::local_command,
};

fn supplies() -> (Session<'static>, u64, Point) {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    assert!(w.manual_pickup());
    assert!(!w.auto_pickup_enabled());
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let id = w.place_single_by_id(edge, "nail").unwrap();
    (game, id, edge)
}

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

/// Put a pack on the last square of the shelter map. From the first
/// square east of it, compare examine, directional and nearby pickup,
/// then resume a partial selection and account for all charges after replay.
#[test]
fn scenario_pickup_keeps_the_original_floor_and_charges_across_a_boundary() {
    let (mut game, id, edge) = supplies();
    let units = game.mission.world.item_units(id);
    assert!(units > 2);
    walk_to(&mut game, edge);
    assert_eq!(
        game.mission.world.instance(id).unwrap().position,
        Some(edge)
    );
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player().x, 0);
    let (west, at) = game
        .mission
        .world
        .neighbor_pickup_view(Direction::West)
        .expect("previous map still contains the nails");
    assert_eq!(at, edge);
    assert_eq!(west.instance(id).unwrap().position, Some(edge));
    assert_eq!(west.item_units(id), units);
    let here = position(&game);
    let before = game.mission.world.elapsed_moves();
    let mut desk = Table::new(&game);
    let row_id = id.to_string();
    let sheet = |g: &Session| {
        let snap = Snapshot::for_web(g, Default::default(), Language::En);
        let inv = serde_json::to_value(snap.inventory.expect("pickup selection")).unwrap();
        inv["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == row_id)
            .unwrap()
            .clone()
    };
    let mut selected = None;
    for input in ["pickup_all", "pickup_manual", "examine_manual"] {
        desk.done(action(input), &mut game);
        if input != "pickup_all" {
            let snap = Snapshot::for_web(&game, Default::default(), Language::En);
            let at = snap.scene.player.at.neighbor(Direction::West).unwrap();
            let click = local_command(
                Command::Click {
                    x: at.x,
                    y: at.y,
                    button: Button::Primary,
                },
                &game,
                false,
            );
            assert_eq!(click, Command::Key { key: '4' });
            desk.done(click, &mut game);
        }
        assert_eq!(game.mode, Mode::Nearby, "{input}");
        let row = sheet(&game);
        assert_eq!(row["selection"]["units"], units);
        assert!(row["weight_mg"].as_u64().unwrap() > 0);
        assert_eq!(position(&game), here);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        if input == "examine_manual" {
            selected = Some(row);
        } else {
            desk.press(Input::Esc, &mut game);
        }
    }
    desk.done(action("pickup/key/2"), &mut game);
    let click = serde_json::from_value(selected.unwrap()["pick"].clone()).unwrap();
    desk.done(click, &mut game);
    let mut copy = reload(&game);
    assert_eq!(sheet(&copy)["selection"]["marked"], 2);
    desk.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(position(&copy), here);
    assert!(copy.mission.world.elapsed_moves() > before);
    assert!(copy.commands().contains("edge_pickup"));
    let (mut replay, ..) = supplies();
    replay.replay(copy.commands()).unwrap();
    assert_same(&copy, &replay, "replay pickup on a neighboring map");
    let mut back = reload(&copy);
    back.key('4').unwrap();
    let w = &back.mission.world;
    assert_eq!(w.player(), edge);
    assert_eq!(w.item_units(id), units - 2);
    assert_eq!(w.instance(id).unwrap().position, Some(edge));
    assert_eq!(
        w.instances()
            .filter(|item| item.position.is_none() && w.item_id(item.kind) == "nail")
            .map(|item| w.item_units(item.id))
            .sum::<u32>(),
        2
    );
}

/// A visible attacker interrupts the first pickup on the survivor's map.
/// Stacking two items over the border must not hide the interruption, take
/// the second item, or charge for another action after a save and replay.
#[test]
fn a_neighbor_stack_stops_after_the_first_interrupted_pickup() {
    let mut game = shelter(42);
    let w = &mut game.mission.world;
    let (edge, _) = w.native_exit(Direction::East).unwrap();
    let ids = [
        w.place_single_by_id(edge, "rag").unwrap(),
        w.place_single_by_id(edge, "rag").unwrap(),
    ];
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    let w = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| w.player().neighbor(dir))
        .find(|&p| w.map().standing_cost(p).is_some() && w.can_see(p))
        .unwrap();
    w.spawn_tutorial_zombie(at).unwrap();
    let mut replay = reload(&game);
    let before = game.mission.world.elapsed_moves();
    let start = game.commands().len();
    let mut table = Table::new(&game);
    table.done(action("pickup_manual"), &mut game);
    table.done(Command::Key { key: '4' }, &mut game);
    assert_eq!(game.mode, Mode::Nearby);
    table.done(action(&format!("pickup/toggle/{}", ids[0])), &mut game);
    table.press(Input::Enter, &mut game);
    let w = &game.mission.world;
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(w.instance(ids[0]).unwrap().position, None);
    assert!(w.elapsed_moves() > before);
    let (west, _) = w.neighbor_pickup_view(Direction::West).unwrap();
    assert_eq!(west.instance(ids[1]).unwrap().position, Some(edge));
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "interrupted stack after reload");
    reload(&game);
}

/// Compare an ordinary square at the edge from both sides. Examining it
/// should give the same free message without entering the look browser.
#[test]
fn an_ordinary_square_has_the_same_examine_message_across_the_edge() {
    let mut game = shelter(42);
    let (edge, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, edge);
    let mut desk = Table::new(&game);
    let mut check = |game: &mut Session<'static>, key| {
        let before = game.mission.world.elapsed_moves();
        let commands = game.commands().to_owned();
        desk.done(action("examine_manual"), game);
        desk.done(Command::Key { key }, game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.commands(), commands);
        let Some(crate::controls::Notice::Kept(message)) = &game.notice else {
            panic!("missing examine message");
        };
        [Language::En, Language::Ko].map(|lang| message.text(lang).to_owned())
    };
    let local = check(&mut game, '5');
    assert!(local[0].starts_with("That is a "));
    game.key('6').unwrap();
    assert_eq!(check(&mut game, '4'), local);
    reload(&game);
}
