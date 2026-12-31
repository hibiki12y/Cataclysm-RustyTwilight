mod priority;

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
    // Each "Never mind." went to the message log, and a replay does not know
    // of keys that cost nothing. Compare the peek alone in a new game.
    let mut game = shelter();
    let mut desk = Table::new(&game);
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
    assert_eq!(copy.item_action(), Some("compare"));
    desk.press(Input::Right, &mut copy);
    desk.press(Input::Down, &mut copy);
    desk.press(Input::Right, &mut copy);
    assert!(copy.compared_pair().is_some());
    for _ in 0..2 {
        desk.press(Input::Esc, &mut copy);
    }
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.elapsed_moves(), before);
    assert!(copy.commands().is_empty());
}

/// V compares an M70 with a rock on the same square. Each page has a
/// different search. Save on the result, then visit LOOK from Places to
/// check both return paths restore the exact filtered rows and actions.
#[test]
fn nearby_filters_survive_comparison_and_look_from_places() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let ground = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    let gun = world.place_single_by_id(ground, "win70").unwrap();
    let rock = world.place_single_by_id(ground, "rock").unwrap();
    let before = world.elapsed_moves();
    let mut table = Table::new(&game);
    let shown = |game: &Session| current(game, Language::En).unwrap();
    let pick = |game: &Session, key| {
        shown(game)
            .actions
            .into_iter()
            .find(|a| a.key == Some(key))
            .unwrap()
            .pick
    };
    table.done(action("listitems"), &mut game);
    table.done(pick(&game, 'o'), &mut game);
    table.type_keys("/M70", &mut game);
    table.press(Input::Enter, &mut game);
    let items = shown(&game);
    assert_eq!(items.filter, "M70");
    assert!(items
        .rows
        .iter()
        .any(|r| r.id == Key::Item(gun).id() && r.selected));
    // Web I chooses the comparison offered for this specific row.
    table.done(pick(&game, 'c'), &mut game);
    assert!(shown(&game).filter.is_empty());
    table.type_keys("/rock", &mut game);
    table.press(Input::Enter, &mut game);
    let candidates = shown(&game);
    assert!(candidates
        .rows
        .iter()
        .any(|r| r.id == Key::Compare(rock).id()));
    table.press(Input::Enter, &mut game);
    assert!(shown(&game).title.starts_with("A: "));
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), candidates);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), items);
    table.done(pick(&game, 'n'), &mut game);
    table.type_keys("/win70", &mut game);
    table.press(Input::Enter, &mut game);
    let places = shown(&game);
    assert_eq!(places.filter, "win70");
    table.done(pick(&game, 'm'), &mut game);
    assert_eq!(game.look_cursor().unwrap().at, ground);
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), places);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), items);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// Search V for two different hammers. Both list ends wrap, cancel after
/// reloading a draft restores the selection, and reset works even on no hits.
#[test]
fn nearby_item_search_cancels_after_reload_and_resets_an_empty_filter() {
    use crate::client::keys::translate;

    let mut game = shelter();
    let world = &mut game.mission.world;
    let ground = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    for item in ["hammer", "hammer_sledge", "rock"] {
        world.place_single_by_id(ground, item).unwrap();
    }
    let before = world.elapsed_moves();
    let shown = |game: &Session| current(game, Language::En).unwrap();
    let mut table = Table::new(&game);
    table.done(action("listitems"), &mut game);
    let all = shown(&game);
    assert!(all.rows.len() >= 3);
    assert_eq!(translate(Input::Char('r'), &game), None);
    table.type_keys("Fhammer", &mut game);
    table.press(Input::Enter, &mut game);
    let matches = shown(&game);
    assert_eq!(matches.filter, "hammer");
    assert_eq!(matches.rows.len(), 2);
    assert!(matches.rows[0].selected);
    table.press(Input::Up, &mut game);
    let last = shown(&game);
    assert!(last.rows[1].selected);
    table.type_keys("frR", &mut game);
    assert_eq!(shown(&game).filter, "hammerrR");
    game = reload(&game);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game), last);
    table.press(Input::Down, &mut game);
    assert_eq!(shown(&game), matches);

    table.type_keys("/no_hits", &mut game);
    table.press(Input::Enter, &mut game);
    let empty = shown(&game);
    assert!(empty.rows.is_empty());
    let reset = Command::Choose {
        panel: "listitems".into(),
        row: 0,
        action: 'r',
    };
    assert!(empty.actions.iter().any(|a| a.pick == reset));
    for key in ['r', 'R'] {
        assert_eq!(translate(Input::Char(key), &game), Some(reset.clone()));
    }
    table.press(Input::Char('R'), &mut game);
    assert_eq!(shown(&game), all);
    table.press(Input::Char('t'), &mut game);
    assert_eq!(shown(&game).title, "Nearby creatures");
    for key in ['r', 'R', 'F'] {
        assert_eq!(translate(Input::Char(key), &game), None);
    }
    assert!(game.pick("listitems", 0, 'r').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// A V page from an older save has no search stack. A new stack must fit
/// those pages, pass the live editor's bounds and never affect another list.
#[test]
fn nearby_filters_accept_legacy_pages_and_validate_saved_searches() {
    let mut menu: crate::controls::PanelMenu =
        serde_json::from_str(r#"{"id":"listitems","pages":[{"key":9,"row":19}]}"#).unwrap();
    assert!(menu.valid() && menu.nearby_filters.is_empty());
    menu.nearby_filters.push("못".into());
    assert!(menu.valid());
    menu.id = "look".into();
    assert!(!menu.valid());
    menu.id = "listitems".into();
    menu.nearby_filters.push(String::new());
    assert!(!menu.valid());
    menu.nearby_filters = vec!["x".repeat(crate::controls::panels::FILTER_LIMIT + 1)];
    assert!(!menu.valid());
    menu.nearby_filters = vec!["bad\ntext".into()];
    assert!(!menu.valid());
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
