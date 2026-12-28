use super::Key;
use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, shelter, Table},
        Button, Command, Input,
    },
    controls::{step_key, Mode, Session},
    view::{panels::current, Language, View},
};
use crt_core::{Direction, Point, Survivor};
use unicode_width::UnicodeWidthStr;

fn action(id: &str) -> Command {
    Command::Action { id: id.into() }
}

fn click(at: Point) -> Command {
    Command::Click {
        x: at.x,
        y: at.y,
        button: Button::Primary,
    }
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    let copy = checkpoint::decode_with_maps(&encode(game), data, maps).unwrap();
    assert_same(game, &copy, "saved interaction");
    copy
}

/// Choosing a direction must need one key, not a second confirmation. Check
/// the real key path, the saved prompt and the cost of a peek against a click.
#[test]
fn directional_prompts_cancel_and_peek_once() {
    let mut game = shelter();
    let mut desk = Table::new(&game);
    let world = &game.mission.world;
    let here = world.player();
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(200));
    let (key, at) = [
        (Input::Right, Direction::East),
        (Input::Left, Direction::West),
        (Input::Up, Direction::North),
        (Input::Down, Direction::South),
    ]
    .into_iter()
    .find_map(|(key, d)| {
        let at = here.neighbor(d)?;
        world.peek_block(at).is_none().then_some((key, at))
    })
    .expect("free neighbor at shelter start");
    for id in ["examine", "pickup", "peek", "jump"] {
        let request = if id == "peek" {
            action(id)
        } else {
            action(&format!("{id}_manual"))
        };
        desk.done(request, &mut game);
        assert!(game.choosing_adjacent());
        assert_eq!(game.panel().unwrap().id, id);
        assert!(game
            .move_cursor(
                here.neighbor(Direction::East)
                    .unwrap()
                    .neighbor(Direction::East)
                    .unwrap()
            )
            .is_err());
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            for (cols, rows) in [(56, 21), (80, 24)] {
                let frame = view.frame(&game, cols, rows);
                assert!(
                    frame.lines().all(|s| s.width() <= usize::from(cols)),
                    "{frame}"
                );
                assert!(frame.contains("Esc"));
            }
        }
        desk.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.elapsed_moves(), before);
    }
    desk.done(action("peek"), &mut game);
    let mut clicked = reload(&game);
    desk.press(key, &mut game);
    desk.done(click(at), &mut clicked);
    assert_same(&game, &clicked, "arrow and click");
    assert_eq!(game.mission.world.player(), here);
    assert_eq!(game.mission.world.peeked(), Some(at));
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(game.map_cursor().unwrap().at, at);
    assert!(game
        .commands()
        .ends_with(&format!("{{look:{}:e}}", Key::Square(at).id())));
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.peeked(), None);
    assert_eq!(game.mission.world.gaze().from(), here);
    assert_same(
        &game,
        &super::super::panels::tests::replayed(&game),
        "closed corner peek",
    );
}

/// Put the same object at the avatar and next door. Filtering and reloading
/// must never let a one-square pickup take the other physical copy.
#[test]
fn pickup_keeps_the_square_across_search_and_reload() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let (dir, at) = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = here.neighbor(dir)?;
            (world.can_drop_at(at)
                && world.map().standing_cost(at).is_some()
                && world.items_at(at).is_empty())
            .then_some((dir, at))
        })
        .unwrap();
    let id = world.place_single_by_id(at, "rock").unwrap();
    // Map generation forbids placing anything on the avatar. Drop a real
    // carried rock to set up the second copy at the survivor's feet.
    let other = world
        .give_starting_item(world.map().catalog().item_kind("rock").unwrap())
        .unwrap();
    game.replay(&format!(";{other}.")).unwrap();
    assert_eq!(
        game.mission.world.instance(other).unwrap().position,
        Some(here)
    );
    let mut desk = Table::new(&game);
    desk.done(action("pickup"), &mut game);
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.menu.pickup_at, Some(here));
    assert!(game
        .menu
        .rows(&game.mission.world, game.mode)
        .iter()
        .all(|it| it.position == Some(here)));
    desk.press(Input::Esc, &mut game);
    desk.done(action("pickup"), &mut game);
    desk.done(Command::Key { key: step_key(dir) }, &mut game);
    assert_eq!(game.mode, Mode::Nearby);
    desk.press(Input::Char('/'), &mut game);
    desk.press(Input::Char('o'), &mut game);
    desk.press(Input::Enter, &mut game);
    let mut copy = reload(&game);
    assert_eq!(copy.menu.pickup_at, Some(at));
    let rows = copy.menu.rows(&copy.mission.world, copy.mode);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    desk.press(Input::Right, &mut copy);
    desk.press(Input::Enter, &mut copy);
    assert_eq!(copy.mission.world.instance(id).unwrap().position, None);
    assert!(copy.mission.world.items_at(at).is_empty());
    assert!(!copy.mission.world.items_at(here).is_empty());
    desk.done(action("pickup_all"), &mut copy);
    assert!(copy.menu.pickup_at.is_none());
    assert!(copy
        .menu
        .rows(&copy.mission.world, copy.mode)
        .iter()
        .any(|it| it.position == Some(here)));
}

/// The item list cycles through visible categories and compare opens on the
/// first item choice. Neither browsing nor changing a tab costs a move.
#[test]
fn nearby_tabs_and_compare_are_free() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let here = world.player();
    let ground = Direction::ALL
        .into_iter()
        .filter_map(|dir| here.neighbor(dir))
        .find(|&at| {
            world.can_see(at) && world.can_drop_at(at) && world.map().standing_cost(at).is_some()
        })
        .unwrap();
    world.place_item_by_id(ground, "hammer", 1).unwrap();
    world.place_item_by_id(ground, "rock", 1).unwrap();
    // The shelter already has an adjacent resident. A mapgen-only monster
    // inserted after creation would have no birth record on checkpoint load.
    let resident = world
        .npcs()
        .find(|n| n.template == "scenario_starting_npc")
        .expect("the shelter's starting resident");
    assert!(world.gaze().sees(resident.position));
    let creature = Key::Npc(resident.id).id();
    let before = world.elapsed_moves();
    let mut desk = Table::new(&game);
    desk.done(action("listitems"), &mut game);
    let shown = |game: &Session| current(game, Language::En).unwrap();
    assert_eq!(shown(&game).title, "Nearby items");
    let items = shown(&game);
    assert_eq!(items.tabs.as_ref().unwrap().active, 0);
    assert!(!items.actions.iter().any(|a| a.key == Some('e')));
    let detail = items.actions.iter().find(|a| a.key == Some('.')).unwrap();
    desk.done(detail.pick.clone(), &mut game);
    assert_ne!(shown(&game).title, "Nearby items");
    desk.press(Input::Esc, &mut game);
    let sort = items.actions.iter().find(|a| a.key == Some('o')).unwrap();
    assert_eq!(sort.label, "Sort by category");
    desk.done(sort.pick.clone(), &mut game);
    let grouped = shown(&game);
    let ko = current(&game, Language::Ko).unwrap();
    assert!(grouped.rows.iter().all(|r| r.cells[0] != "Item"));
    assert!(grouped
        .rows
        .iter()
        .map(|r| r.id)
        .eq(ko.rows.iter().map(|r| r.id)));
    assert!(grouped
        .actions
        .iter()
        .any(|a| a.label == "Sort by distance"));
    desk.press(Input::Char('t'), &mut game);
    assert_eq!(shown(&game).title, "Nearby creatures");
    assert_eq!(shown(&game).tabs.unwrap().active, 1);
    assert!(!shown(&game).actions.iter().any(|a| a.key == Some('o')));
    assert!(shown(&game).rows.iter().any(|row| row.id == creature));
    let mut copy = reload(&game);
    assert_eq!(shown(&copy).title, "Nearby creatures");
    assert!(shown(&copy).rows.iter().any(|row| row.id == creature));
    desk.press(Input::Char('b'), &mut copy);
    assert_eq!(shown(&copy).title, "Nearby items");
    assert_eq!(shown(&copy), grouped);
    desk.done(sort.pick.clone(), &mut copy);
    assert_eq!(shown(&copy), items);
    desk.press(Input::Esc, &mut copy);
    desk.done(action("compare"), &mut copy);
    assert_eq!(shown(&copy).title, "Choose an item to compare");
    desk.press(Input::Enter, &mut copy);
    desk.press(Input::Enter, &mut copy);
    assert!(shown(&copy).title.starts_with("A: "));
    for _ in 0..3 {
        desk.press(Input::Esc, &mut copy);
    }
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy.commands().is_empty());
}

/// A window, a curtain and a low sandbag exercise the same direction prompt.
/// An unanswered crash warning is free; the door and the leap use their
/// ordinary recorded commands rather than a second cost for the shortcut.
#[test]
fn examining_curtains_is_distinct_from_opening_or_jumping() {
    use crt_core::{Calendar, MapSpec, Wave, World};
    use serde_json::json;

    let (data, _) = checkout();
    let mut game = shelter();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", "..w..", ".c.b.", ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": {"c": "t_curtains", "w": "t_window"},
        "furniture": {"b": "f_sandbag_half"}
    }))
    .unwrap();
    let here = Point { x: 2, y: 2 };
    let mut world = World::new(spec.build(data).unwrap(), here).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
        .set_survivor(Survivor {
            strength: 12,
            ..Survivor::new(data)
        })
        .unwrap();
    world.enable_injuries().unwrap();
    world
        .enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    game.mission.world = world;

    game.scenario_action("jump_manual").unwrap();
    game.key('8').unwrap();
    let warning = current(&game, Language::En).unwrap();
    assert!(warning
        .rows
        .iter()
        .any(|r| r.cells.join(" ").contains("window")));
    assert!(!warning.actions.iter().any(|a| a.key == Some('.')));
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);

    game.scenario_action("examine_manual").unwrap();
    game.key('4').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.title, "Do what with the curtains?");
    assert_eq!(list.rows.len(), 2);
    assert_eq!(list.rows[0].cells[0], "Peek through the closed curtains.");
    assert!(list.actions.iter().any(|a| a.key == Some('p')));
    assert!(list.actions.iter().any(|a| a.key == Some('t')));
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.key('o').unwrap();
    game.key('4').unwrap();
    assert_eq!(game.commands(), "o4");
    let west = here.neighbor(Direction::West).unwrap();
    assert_eq!(
        game.mission.world.map().at(west).unwrap().terrain.id,
        "t_window_domestic"
    );

    let before = game.mission.world.elapsed_moves();
    game.scenario_action("jump_manual").unwrap();
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player(), Point { x: 4, y: 2 });
    assert!(game.mission.world.elapsed_moves() > before);
    assert!(game.commands().starts_with("o4{work:"));
    assert_eq!(game.mode, Mode::Move);
}
