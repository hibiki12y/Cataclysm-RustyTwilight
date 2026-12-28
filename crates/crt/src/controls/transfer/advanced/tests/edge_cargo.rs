//! A cart and the loose item beneath it share the same parked square.
use super::*;
use crate::controls::step_key;
use crt_core::Direction;

/// Cross once to generate the landing, then step back diagonally. This leaves
/// the original edge free for the cart without boarding it on the way out.
fn parked_cart() -> (Session<'static>, Point, u64, u64) {
    let mut game = shelter();
    let cargo = give(&mut game, "rag");
    let (edge, _) = game.mission.world.native_exit(Direction::East).unwrap();
    cross_east(&mut game, edge);
    let landing = game.mission.world.player();
    let (back, out) = [
        (Direction::NorthWest, Direction::SouthEast),
        (Direction::SouthWest, Direction::NorthEast),
    ]
    .into_iter()
    .find(|&(dir, _)| game.mission.world.native_exit(dir).is_some())
    .expect("open square beside the shelter crossing");
    game.key(step_key(back)).unwrap();
    let world = &mut game.mission.world;
    assert_eq!(world.player().x, edge.x);
    world
        .spawn_vehicle("shopping_cart", edge, Direction::East, 0)
        .unwrap();
    let ground = world.place_single_by_id(edge, "glockmag").unwrap();
    game.replay(&format!("{{transfer:{}:v}}", item_row(cargo).unwrap()))
        .unwrap();
    assert!(game.mission.world.cargo_item(cargo).is_some());
    game.key(step_key(out)).unwrap();
    assert_eq!(game.mission.world.player(), landing);
    (game, edge, cargo, ground)
}

/// The west pane must open the loaded cart, and v must only swap its view.
/// Move the rag out and back after reloading, tracking both original item
/// ids and the clock without ever moving the survivor or the loose magazine.
#[test]
fn advanced_inventory_keeps_parked_cargo_separate_from_its_ground() {
    let (mut game, edge, cargo, ground) = parked_cart();
    let here = game.mission.world.player();
    let before = game.mission.world.elapsed_moves();
    let mut replay = reload(&game);
    let start = game.commands().len();
    let check_cart = |game: &Session, loaded: bool| {
        let world = &game.mission.world;
        assert_eq!(world.player(), here);
        let (west, at) = world.neighbor_transfer_view(Direction::West).unwrap();
        assert_eq!(at, edge);
        let hold = hold_at(&west, at).expect("cart on the previous map");
        assert_eq!(west.place_items(hold).contains(&cargo), loaded);
        assert_eq!(west.cargo_item(cargo).is_some(), loaded);
        assert_eq!(world.place_items(Place::Bag).contains(&cargo), !loaded);
        assert_eq!(west.instance(ground).unwrap().position, Some(edge));
        assert!(!world.place_items(Place::Bag).contains(&ground));
    };
    let check_pane = |game: &Session, location: &str, shown, hidden| {
        let list = screen(game);
        assert_eq!(list.transfer.unwrap().locations, [location, "i"]);
        assert!(list.rows.iter().any(|r| r.id == item_row(shown).unwrap()));
        assert!(!list.rows.iter().any(|r| r.id == item_row(hidden).unwrap()));
    };
    let mut table = open(&mut game);
    press(&mut game, &mut table, '4');
    check_pane(&game, "v4", cargo, ground);
    press(&mut game, &mut table, 'v');
    check_pane(&game, "4", ground, cargo);
    press(&mut game, &mut table, 'v');
    game = reload(&game);
    check_pane(&game, "v4", cargo, ground);
    check_cart(&game, true);
    assert_eq!(game.commands(), replay.commands());
    assert_eq!(game.mission.world.elapsed_moves(), before);

    press(&mut game, &mut table, '.');
    let picked = game.mission.world.elapsed_moves();
    assert!(picked > before);
    assert!(game.commands()[start..].contains("nearby_move"));
    game = reload(&game);
    check_cart(&game, false);
    press(&mut game, &mut table, 'l');
    let row = screen(&game)
        .rows
        .into_iter()
        .find(|r| r.id == item_row(cargo).unwrap())
        .unwrap();
    table.done(row.command, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), picked);
    press(&mut game, &mut table, '.');
    assert!(game.mission.world.elapsed_moves() > picked);
    check_cart(&game, true);
    assert_same(&game, &reload(&game), "returned the rag to parked cargo");
    table.press(Input::Esc, &mut game);
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "replayed both moves across the edge");
}
