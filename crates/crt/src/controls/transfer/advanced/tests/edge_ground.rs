//! Walk across a real map seam before using the advanced inventory.
use super::*;
use crt_core::Direction;

fn departure() -> (Session<'static>, Point) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    // Crossing either way must leave the test items on their own square.
    world.set_auto_pickup_enabled(false).unwrap();
    let (edge, _) = world.native_exit(Direction::East).unwrap();
    (game, edge)
}

fn supplies() -> (Session<'static>, Point, u64, u64) {
    let (mut game, edge) = departure();
    let world = &mut game.mission.world;
    let nails = world.place_single_by_id(edge, "nail").unwrap();
    let rag = world.place_single_by_id(edge, "rag").unwrap();
    (game, edge, nails, rag)
}

fn drop_after_crossing(game: &mut Session<'_>, edge: Point) -> u64 {
    let local = give(game, "rag");
    cross_east(game, edge);
    game.replay(&format!("{{transfer:{}:f}}", item_row(local).unwrap()))
        .unwrap();
    local
}

/// The surrounding area and west pane must address the same parked stack.
/// Resume a quantity prompt, take two charges and check both sides after replay.
#[test]
fn west_and_surroundings_share_the_original_stack_across_a_boundary() {
    let (mut game, edge, nails, rag) = supplies();
    let units = game.mission.world.item_units(nails);
    assert!(units > 2);
    cross_east(&mut game, edge);
    let here = game.mission.world.player();
    let before = game.mission.world.elapsed_moves();
    let history = game.commands().to_owned();
    let mut table = open(&mut game);
    for key in ['a', '4'] {
        press(&mut game, &mut table, key);
        let list = screen(&game);
        assert_eq!(list.transfer.unwrap().locations[0], key.to_string());
        assert!(list.rows.iter().any(|r| r.id == 2 * rag));
        let row = list.rows.iter().find(|r| r.id == 2 * nails).unwrap();
        assert_eq!(row.cells[1], format!("×{units}"));
        table.done(row.command.clone(), &mut game);
    }
    filter(&mut game, &mut table, "nail");
    for language in [Language::Ko, Language::En] {
        let list = current(&game, language).unwrap();
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].id, 2 * nails);
        assert!(list.rows[0].selected);
    }
    assert!(game.pick(PANEL.id, 2 * rag, '.').is_err());
    press(&mut game, &mut table, 'm');
    table.type_keys("2", &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), history);
    let mut game = reload(&game);
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(AMOUNT));
    table.press(Input::Enter, &mut game);
    let world = &game.mission.world;
    assert_eq!(world.player(), here);
    assert!(world.elapsed_moves() > before);
    assert!(game.commands().contains("nearby_move"));
    let (west, at) = world.neighbor_transfer_view(Direction::West).unwrap();
    assert_eq!(at, edge);
    assert_eq!(west.instance(nails).unwrap().position, Some(edge));
    assert_eq!(west.item_units(nails), units - 2);
    assert_eq!(west.instance(rag).unwrap().position, Some(edge));
    assert_eq!(
        world
            .instances()
            .filter(|it| it.position.is_none() && world.item_id(it.kind) == "nail")
            .map(|it| world.item_units(it.id))
            .sum::<u32>(),
        2
    );
    table.press(Input::Esc, &mut game);
    let (mut replay, ..) = supplies();
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "partial pickup from the previous map");
    let mut back = reload(&game);
    back.key('4').unwrap();
    let world = &back.mission.world;
    assert_eq!(world.player(), edge);
    assert_eq!(world.instance(nails).unwrap().position, Some(edge));
    assert_eq!(world.item_units(nails), units - 2);
    assert_eq!(world.instance(rag).unwrap().position, Some(edge));
}

/// An empty parked square has no pickup stack but is a valid destination.
/// Drop one identified rag there and walk back to it after saving the game.
#[test]
fn a_bag_item_can_be_dropped_on_empty_ground_across_a_boundary() {
    let start = || {
        let (mut game, edge) = departure();
        let rag = give(&mut game, "rag");
        (game, edge, rag)
    };
    let (mut game, edge, rag) = start();
    cross_east(&mut game, edge);
    let here = game.mission.world.player();
    let before = game.mission.world.elapsed_moves();
    let mut table = open(&mut game);
    press(&mut game, &mut table, '4');
    assert!(screen(&game).rows.is_empty());
    press(&mut game, &mut table, 'l');
    let list = screen(&game);
    assert_eq!(list.transfer.unwrap().locations, ["4", "i"]);
    let row = list.rows.into_iter().find(|r| r.id == 2 * rag).unwrap();
    table.done(row.command, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.instance(rag).unwrap().position, None);
    press(&mut game, &mut table, '.');
    let world = &game.mission.world;
    assert!(world.elapsed_moves() > before);
    assert_eq!(world.player(), here);
    assert!(!world.place_items(Place::Bag).contains(&rag));
    let (west, at) = world.neighbor_transfer_view(Direction::West).unwrap();
    assert_eq!(at, edge);
    assert_eq!(west.instance(rag).unwrap().position, Some(edge));
    press(&mut game, &mut table, 'h');
    assert!(screen(&game).rows.iter().any(|r| r.id == 2 * rag));
    table.press(Input::Esc, &mut game);
    let (mut replay, ..) = start();
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "drop on an empty neighboring square");
    let mut back = reload(&game);
    back.key('4').unwrap();
    let world = &back.mission.world;
    assert_eq!(world.player(), edge);
    assert_eq!(world.instance(rag).unwrap().position, Some(edge));
}

/// A remote view is centered on the west square. Its own west neighbor must
/// never leak into the list or into a filtered move of both reachable rags.
#[test]
fn bulk_pickup_combines_both_floors_but_stops_after_one_square() {
    let (mut game, edge, nails, west) = supplies();
    let beyond = edge.neighbor(Direction::West).unwrap();
    let far = game
        .mission
        .world
        .place_single_by_id(beyond, "rag")
        .unwrap();
    let local = drop_after_crossing(&mut game, edge);
    let here = game.mission.world.player();
    let before = game.mission.world.elapsed_moves();
    let start = game.commands().len();
    let mut replay = reload(&game);
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'a');
    filter(&mut game, &mut table, "rag");
    for language in [Language::Ko, Language::En] {
        let list = current(&game, language).unwrap();
        let row = |id| list.rows.iter().find(|r| r.id == 2 * id);
        assert!(row(far).is_none());
        assert!(row(nails).is_none());
        assert_eq!(row(local).unwrap().cells[2], language.text("발밑", "Floor"));
        assert_eq!(row(west).unwrap().cells[2], language.text("서", "W"));
    }
    let row = screen(&game)
        .rows
        .into_iter()
        .find(|r| r.id == 2 * west)
        .unwrap();
    table.done(row.command, &mut game);
    press(&mut game, &mut table, 'e');
    assert!(screen(&game).passage.is_some());
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.commands().len(), start);
    assert!(game.pick(PANEL.id, 2 * far, 'u').is_err());
    press(&mut game, &mut table, 'u');
    assert!(screen(&game)
        .rows
        .iter()
        .any(|r| r.id == 2 * west && r.cells[0].starts_with('★')));
    press(&mut game, &mut table, 'z');
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(ALL));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game = reload(&game);
    enter_text(&mut game, &mut table, "Y");
    let world = &game.mission.world;
    assert_eq!(world.player(), here);
    assert!(world.elapsed_moves() > before);
    assert!(world.item_favorite(west));
    assert!(!world.item_favorite(local));
    for id in [west, local] {
        assert!(world.place_items(Place::Bag).contains(&id));
    }
    let (other, _) = world.neighbor_transfer_view(Direction::West).unwrap();
    assert_eq!(other.instance(far).unwrap().position, Some(beyond));
    assert_eq!(other.instance(nails).unwrap().position, Some(edge));
    assert!(game.commands()[start..].contains("nearby_batch"));
    press(&mut game, &mut table, 'l');
    filter(&mut game, &mut table, "rag");
    press(&mut game, &mut table, 'z');
    assert_eq!(screen(&game).transfer.unwrap().prompt, Some(DEST_ALL));
    enter_text(&mut game, &mut table, "Y 4");
    let world = &game.mission.world;
    assert!(world.place_items(Place::Bag).contains(&west));
    assert!(!world.place_items(Place::Bag).contains(&local));
    let (other, _) = world.neighbor_transfer_view(Direction::West).unwrap();
    assert_eq!(other.instance(local).unwrap().position, Some(edge));
    table.press(Input::Esc, &mut game);
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "mixed pickup and remote favorite");
}

/// Interrupt the pickup just as the first floor empties. The second rag
/// must stay on its original floor even when the first move left no residue.
#[test]
fn attack_between_sources_stops_a_bulk_pickup_at_the_boundary() {
    let (mut game, edge, _, west) = supplies();
    let local = drop_after_crossing(&mut game, edge);
    let world = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&p| world.map().standing_cost(p).is_some() && world.can_see(p))
        .unwrap();
    world.spawn_tutorial_zombie(at).unwrap();
    let mut replay = reload(&game);
    let start = game.commands().len();
    let mut table = open(&mut game);
    press(&mut game, &mut table, 'a');
    filter(&mut game, &mut table, "rag");
    press(&mut game, &mut table, 'z');
    enter_text(&mut game, &mut table, "Y");
    let asked = current(&game, Language::En).expect("a question").title;
    assert!(asked.ends_with(" Stop picking up?"), "{asked}");
    // No brings the rag from beyond the border too.
    let mut all = reload(&game);
    let mut asks = Table::new(&all);
    for _ in 0..9 {
        if all.panel().is_some_and(|it| it.id == "interrupted") {
            asks.press(Input::Char('n'), &mut all);
        }
    }
    let world = &all.mission.world;
    for id in [local, west] {
        assert!(world.place_items(Place::Bag).contains(&id));
    }
    let mut copy = reload(&replay);
    copy.replay(&all.commands()[start..]).unwrap();
    assert_same(&all, &copy, "no interrupt between floors");
    table.press(Input::Char('y'), &mut game);
    assert!(game.panel().is_none());
    let world = &game.mission.world;
    assert!(world.place_items(Place::Bag).contains(&local));
    let (other, _) = world.neighbor_transfer_view(Direction::West).unwrap();
    assert_eq!(other.instance(west).unwrap().position, Some(edge));
    replay.replay(&game.commands()[start..]).unwrap();
    assert_same(&game, &replay, "interrupt between floors");
}
