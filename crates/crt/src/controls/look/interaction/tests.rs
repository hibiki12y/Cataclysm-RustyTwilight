mod fireplace;
mod forage;
mod ledge;
mod liquid;
mod portal;

use super::*;
use crate::{
    client::{
        status::Status,
        tests::{assert_same, checkout, shelter, window_shelter, Table},
        Command, Input, Reply,
    },
    controls::{
        panels::tests::{frames, reload, replayed},
        Mode,
    },
    tests::traps::imported,
    view::{panels::current, scene::Cell, snapshot::Snapshot},
};
use crt_core::{Calendar, MapSpec, Survivor, Wave};
use serde_json::json;

fn examine(game: &mut Session, key: char) {
    game.scenario_action("examine_manual").unwrap();
    game.key(key).unwrap();
}

fn message<'a>(game: &'a Session, language: Language) -> &'a str {
    let Some(Notice::Kept(message)) = &game.notice else {
        panic!("no examine message");
    };
    message.text(language)
}

/// A hostile monster has no pet menu. BN announces it before the floor and
/// still lets the player pick up an item on its square without paying to look.
#[test]
fn examine_monster_announces_the_zombie_before_the_floor_and_pickup() {
    let mut game = shelter();
    game.mission.world = crate::tests::traps::with_tools("", 42, "t_floor", &[])
        .mission
        .world;
    let world = &mut game.mission.world;
    let at = world.player().neighbor(Direction::East).unwrap();
    world.spawn_monster(at, "mon_zombie").unwrap();
    game.scenario_action("examine").unwrap();
    assert_eq!(game.mode, Mode::Move);
    {
        let mut log = game.visible_messages();
        let (_, floor) = log.next().unwrap();
        let (_, zombie) = log.next().unwrap();
        assert!(floor.message.text(Language::En).starts_with("That is a "));
        assert_eq!(zombie.message.text(Language::En), "There is a zombie.");
        assert!(zombie.message.text(Language::Ko).contains("좀비"));
    }
    game.mission.world.place_single_by_id(at, "rock").unwrap();
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(game.menu.pickup_at, Some(at));
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Esc first leaves the filter. Cancelling the actual curtain menu reports
/// the decision without changing the window, the clock or the command log.
#[test]
fn shelter_curtain_cancel_reports_never_mind_without_peeking() {
    let mut game = window_shelter();
    let world = &game.mission.world;
    let at = world.player().neighbor(Direction::East).unwrap();
    let before = world.elapsed_moves();
    examine(&mut game, '6');
    let mut table = Table::new(&game);
    game.key('/').unwrap();
    assert!(game.text_field().is_some());
    table.press(Input::Esc, &mut game);
    assert!(game.examine_peek_available());
    assert!(game.notice.is_none());
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), "Never mind.");
    assert_eq!(message(&game, Language::Ko), "아무것도 하지 않습니다.");
    let (_, last) = game.visible_messages().next().unwrap();
    assert_eq!(last.message.text(Language::En), "Never mind.");
    assert_eq!(last.count, 1);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.peeked(), None);
    assert_eq!(
        game.mission.world.map().at(at).unwrap().terrain.id,
        "t_curtains"
    );
}

/// BN charges 200 moves for looking through curtains. Reload both the prompt
/// and the view at the real starting window, then compare Enter with p.
#[test]
fn shelter_window_peek_is_paid_once_and_reloads() {
    let mut game = window_shelter();
    let here = game.mission.world.player();
    let east = here.neighbor(Direction::East).unwrap();
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(200));
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: "examine_manual".into(),
        },
        &mut game,
    );
    table.press(Input::Right, &mut game);
    let mut other = reload(&game);
    assert_same(&game, &other, "curtain menu");
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    for language in [Language::En, Language::Ko] {
        let list = current(&game, language).unwrap();
        assert_eq!(list.rows.len(), 2);
        assert!(list.rows[0].selected && list.rows[0].enabled);
        assert!(list.actions.iter().any(|a| a.key == Some('p')));
        assert!(list.actions.iter().any(|a| a.key == Some('t')));
    }
    frames(&game);
    table.press(Input::Char('p'), &mut game);
    table.press(Input::Enter, &mut other);
    assert_same(&game, &other, "p and Enter");
    assert_eq!(game.map_cursor().unwrap().at, east);
    assert_eq!(game.mission.world.peeked(), Some(east));
    assert_eq!(game.mission.world.player(), here);
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
    assert!(game.commands().starts_with("{work:"));
    assert_same(&game, &reload(&game), "view through the curtain");
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.peeked(), None);
    assert_eq!(game.mission.world.gaze().from(), here);
    assert_same(&game, &reload(&game), "closed curtain peek");
    assert_same(&game, &replayed(&game), "recorded curtain peek");
}

/// CENTER returns to the square the survivor is looking from. Move the
/// cursor and change floors during a saved peek without moving the body.
#[test]
fn center_returns_to_the_curtain_while_peeking() {
    let mut game = window_shelter();
    let here = game.mission.world.player();
    let window = here.neighbor(Direction::East).unwrap();
    examine(&mut game, '6');
    let mut table = Table::new(&game);
    table.press(Input::Char('p'), &mut game);
    let paid = game.mission.world.elapsed_moves();
    table.press(Input::Right, &mut game);
    table.press(Input::Char('<'), &mut game);
    let mut game = reload(&game);
    assert_ne!(game.look_cursor().unwrap().at, window);
    assert_eq!(game.look_cursor().unwrap().dz, 1);
    table.press(Input::Char('0'), &mut game);
    let cursor = game.look_cursor().unwrap();
    assert_eq!(cursor.at, window);
    assert_eq!(cursor.dz, 0);
    assert_eq!(game.mission.world.gaze().from(), window);
    assert_eq!(game.mission.world.player(), here);
    assert_eq!(game.mission.world.elapsed_moves(), paid);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mission.world.gaze().from(), here);
}

/// A closed curtain must hide live objects again as soon as LOOK ends.
/// Follow a visible item through V, its saved cursor and a fresh V and x.
#[test]
fn shelter_peek_ends_with_look_even_after_browsing_nearby() {
    let mut game = window_shelter();
    let here = game.mission.world.player();
    let window = here.neighbor(Direction::East).unwrap();
    let outside = window.neighbor(Direction::East).unwrap();
    let id = game
        .mission
        .world
        .place_single_by_id(outside, "hammer")
        .unwrap();
    let item_shown = |game: &Session| {
        current(game, Language::En)
            .unwrap()
            .rows
            .iter()
            .any(|row| row.id == Key::Item(id).id())
    };
    let live_square = |game: &Session| {
        let scene = Snapshot::for_web(game, Status::default(), Language::En).scene;
        let mut at = outside;
        scene.window.unwrap().translate(&mut at);
        matches!(
            scene.cell(at),
            Some(Cell::Shown {
                contents: Some(_),
                ..
            })
        )
    };
    assert!(!live_square(&game));
    examine(&mut game, '6');
    let mut table = Table::new(&game);
    table.press(Input::Char('p'), &mut game);
    let paid = game.mission.world.elapsed_moves();
    assert!(live_square(&game));
    table.press(Input::Char('v'), &mut game);
    assert!(item_shown(&game));
    let mut game = reload(&game);
    assert!(item_shown(&game));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.look_cursor().unwrap().at, window);
    table.press(Input::Char('e'), &mut game);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mission.world.gaze().from(), window);
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(!live_square(&game));
    game.scenario_action("listitems").unwrap();
    assert!(!item_shown(&game));
    table.press(Input::Esc, &mut game);
    game.open_panel(PANEL.id).unwrap();
    assert_eq!(game.mission.world.gaze().from(), here);
    assert!(!item_shown(&game));
    assert_eq!(game.mission.world.elapsed_moves(), paid);
}

/// An older scenario save can have a paid peek left on the map. Restore
/// that state without a LOOK panel and check that x cannot revive the view.
#[test]
fn shelter_restore_discards_a_closed_peek() {
    let mut game = window_shelter();
    examine(&mut game, '6');
    game.key('p').unwrap();
    assert!(game.mission.world.peeked().is_some());
    game.mode = Mode::Move;
    let mut copy = reload(&game);
    assert_eq!(copy.mission.world.peeked(), None);
    assert_same(&copy, &replayed(&copy), "old closed peek");
    copy.open_panel(PANEL.id).unwrap();
    assert_eq!(
        copy.mission.world.gaze().from(),
        copy.mission.world.player()
    );
}

/// Shift+T must never tear down a curtain. Check the raw key before case
/// folding, then navigate to the same row and cancel without spending moves.
#[test]
fn examine_curtain_rejects_unbound_uppercase_before_navigation() {
    let mut game = window_shelter();
    let east = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, '6');
    assert!(game.key('T').is_err());
    game.key('j').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert!(list
        .rows
        .iter()
        .any(|r| r.selected && r.shortcut == Some('t')));
    assert!(game.key('T').is_err());
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
    assert!(game.commands().is_empty());
}

/// Filter out curtain removal, restore the prompt and try both a delayed
/// click and its letter. Only the visible peek may spend time or change history.
#[test]
fn examine_curtain_filter_rejects_hidden_shortcuts_and_stale_clicks() {
    let mut game = window_shelter();
    let east = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, '6');
    let list = current(&game, Language::En).unwrap();
    let tear = list
        .rows
        .iter()
        .find(|r| r.shortcut == Some('t'))
        .unwrap()
        .id;
    game.key('/').unwrap();
    game.type_text("PeEk").unwrap();
    game.key('\n').unwrap();
    let mut game = reload(&game);
    for language in [Language::En, Language::Ko] {
        let list = current(&game, language).unwrap();
        assert_eq!(list.rows.len(), 1);
        assert_eq!(list.rows[0].shortcut, Some('p'));
        assert!(list.actions.iter().any(|a| a.key == Some('p')));
        assert!(!list.actions.iter().any(|a| a.key == Some('t')));
    }
    assert!(game.key('t').is_err());
    assert!(game.pick(EXAMINE.id, 0, 't').is_err());
    assert!(game.pick(EXAMINE.id, tear, '.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
    assert!(game.commands().is_empty());
    let cost = u64::from(game.mission.world.elapsed_cost(200));
    game.pick(EXAMINE.id, 0, 'p').unwrap();
    assert_eq!(game.mission.world.peeked(), Some(east));
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
}

/// An empty filter result can be widened without a round trip. A fresh
/// editor supplies both action names, without any executable preview.
#[test]
fn examine_web_filter_can_preview_every_action_after_an_empty_result() {
    let mut game = window_shelter();
    examine(&mut game, '6');
    let shown = |game: &Session| {
        let list = Snapshot::for_web(game, Status::default(), Language::Ko)
            .list
            .unwrap();
        serde_json::to_value(list).unwrap()
    };
    assert!(shown(&game).get("filter_choices").is_none());
    game.key('/').unwrap();
    game.type_text("missing choice").unwrap();
    game.key('\n').unwrap();
    let empty = shown(&game);
    assert_eq!(empty["rows"], json!([]));
    assert!(empty.get("filter_choices").is_none());
    game.key('/').unwrap();
    let editing = shown(&reload(&game));
    let choices = editing["filter_choices"].as_array().unwrap();
    assert_eq!(choices.len(), 2);
    assert!(choices.iter().all(|row| row.get("command").is_none()));
    assert_eq!(choices[0]["shortcut"], "p");
    assert_eq!(choices[1]["shortcut"], "t");
    let labels = choices[0]["labels"].as_array().unwrap();
    assert!(labels.contains(&json!("Peek through the closed curtains.")));
    assert!(labels.contains(&json!("닫힌 커튼 사이로 엿보기")));
    assert!(choices[1]["labels"]
        .as_array()
        .unwrap()
        .iter()
        .all(|label| !label.as_str().unwrap().contains("closed")));
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// The location column on both rows mentions closed curtains. Filtering
/// after moving to Tear down must select only the action whose name matches.
#[test]
fn shelter_filter_searches_the_action_and_keeps_the_curtain() {
    let mut game = window_shelter();
    let here = game.mission.world.player();
    let east = here.neighbor(Direction::East).unwrap();
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(200));
    let mut table = Table::new(&game);
    examine(&mut game, '6');
    table.press(Input::Down, &mut game);
    let menu = current(&game, Language::En).unwrap();
    let tear = menu.rows.iter().find(|r| r.selected).unwrap();
    assert_eq!(tear.shortcut, Some('t'));
    table.press(Input::Char('/'), &mut game);
    table.type_keys("closed", &mut game);
    table.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    for lang in [Language::Ko, Language::En] {
        let result = current(&game, lang).unwrap();
        assert_eq!(result.rows.len(), 1);
        assert_eq!(result.rows[0].shortcut, Some('p'));
        assert!(result.rows[0].selected);
    }
    assert!(game.pick(EXAMINE.id, tear.id, '.').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    table.press(Input::Enter, &mut game);
    assert_eq!(game.mission.world.peeked(), Some(east));
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
}

/// Home and End have no movement in BN's curtain menu. Check both rows
/// before pressing Enter so an unwanted jump cannot tear down the curtain.
#[test]
fn shelter_curtain_ignores_home_and_end_before_enter() {
    let mut game = window_shelter();
    let east = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    let mut table = Table::new(&game);
    examine(&mut game, '6');
    for (key, choice) in [(Input::End, 'p'), (Input::Home, 't')] {
        assert!(matches!(
            table.send(Command::Press { key }, &mut game),
            Reply::Ignored
        ));
        let list = current(&game, Language::En).unwrap();
        assert_eq!(
            list.rows.iter().find(|r| r.selected).unwrap().shortcut,
            Some(choice)
        );
        table.press(Input::Down, &mut game);
    }
    assert!(game.commands().is_empty());
    table.press(Input::Enter, &mut game);
    assert_eq!(game.mission.world.peeked(), Some(east));
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
}

/// Two downward steps on a closed curtain must wrap back to the free
/// menu's first choice. Confirming it peeks, without tearing down the window.
#[test]
fn shelter_examine_wraps_back_to_peek_before_enter() {
    let mut game = window_shelter();
    let east = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    let mut table = Table::new(&game);
    examine(&mut game, '6');
    for (key, choice) in [
        (Input::Up, 't'),
        (Input::Down, 'p'),
        (Input::Down, 't'),
        (Input::Down, 'p'),
        (Input::PageUp, 't'),
        (Input::PageUp, 'p'),
        (Input::PageDown, 't'),
        (Input::PageDown, 'p'),
    ] {
        table.press(key, &mut game);
        let list = current(&game, Language::Ko).unwrap();
        assert_eq!(
            list.rows.iter().find(|r| r.selected).unwrap().shortcut,
            Some(choice)
        );
        assert!(game.commands().is_empty());
    }
    let mut restored = reload(&game);
    table.press(Input::Enter, &mut restored);
    assert_eq!(restored.mission.world.peeked(), Some(east));
    assert_eq!(
        restored.mission.world.map().at(east).unwrap().terrain.id,
        "t_curtains"
    );
}

/// Opening the curtain disables peeking, and taking it down leaves the
/// domestic window and exactly one set of materials at the survivor’s feet.
#[test]
fn shelter_window_removal_is_permanent_and_has_no_second_reward() {
    let mut game = window_shelter();
    let here = game.mission.world.player();
    let east = here.neighbor(Direction::East).unwrap();
    game.key('o').unwrap();
    game.key('6').unwrap();
    examine(&mut game, '6');
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.len(), 2);
    assert!(!list.rows[0].enabled);
    assert!(list.rows[1].selected);
    assert_eq!(list.rows[0].shortcut, Some('p'));
    assert!(!list.actions.iter().any(|a| a.key == Some('p')));
    let mut table = Table::new(&game);
    for direction in [Input::Down, Input::Up] {
        table.press(direction, &mut game);
        assert!(current(&game, Language::En).unwrap().rows[1].selected);
    }
    assert!(!game.examine_peek_available());
    assert!(game.pick("examine", 0, 'p').is_err());
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(1000));
    let count = |game: &Session, item: &str| {
        let w = &game.mission.world;
        w.ground_instances_at(here)
            .filter(|it| w.item_id(it.kind) == item)
            .map(|it| w.item_units(it.id))
            .sum::<u32>()
    };
    let materials = [("nail", 4), ("sheet", 2), ("stick", 1), ("string_36", 1)];
    let initial = materials.map(|(id, _)| count(&game, id));
    game.pick("examine", 0, 't').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    assert_eq!(
        game.mission.world.map().at(east).unwrap().terrain.id,
        "t_window_no_curtains"
    );
    let mut copy = reload(&game);
    assert_same(&game, &copy, "removed curtain");
    assert_same(&game, &replayed(&game), "recorded removal");
    examine(&mut copy, '6');
    assert!(copy.pick("examine", 0, 't').is_err());
    for ((id, gain), start) in materials.into_iter().zip(initial) {
        assert_eq!(count(&copy, id), start + gain, "{id}");
    }
}

/// A web survivor can search V by the name shown for a salvaged nail.
/// Both spellings must still select that same item after a language change
/// and a save, without recording a command or spending any more moves.
#[test]
fn shelter_nearby_filter_finds_bundled_korean_names_after_reload() {
    let mut languages = crate::translate::Languages::new(std::path::Path::new(""), None);
    languages.enable_survivor_names();
    let (ko, _) = languages.open(Language::Ko.locale());
    let mut game = window_shelter();
    examine(&mut game, '6');
    game.pick(EXAMINE.id, 0, 't').unwrap();
    let paid = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    game.scenario_action("listitems").unwrap();
    let nearby = current(&game, Language::En).unwrap();
    let nail = nearby
        .rows
        .iter()
        .find(|row| row.cells[1] == "nail")
        .unwrap()
        .id;
    let shown = current(&game, ko).unwrap();
    let name = &shown.rows.iter().find(|row| row.id == nail).unwrap().cells[1];
    assert_eq!(name, "못");
    let mut table = Table::new(&game);
    for filter in [name.as_str(), "NaIL"] {
        game.key('/').unwrap();
        game.type_text(filter).unwrap();
        game.key('\n').unwrap();
        let mut copy = reload(&game);
        for language in [ko, Language::En, Language::Ko] {
            let list = current(&copy, language).unwrap();
            assert_eq!(list.filter, filter);
            assert!(list.rows.iter().any(|row| row.id == nail && row.selected));
        }
        copy.key('.').unwrap();
        assert_eq!(current(&copy, ko).unwrap().title, *name);
        assert_eq!(current(&copy, Language::En).unwrap().title, "nail");
        assert_eq!(copy.mission.world.elapsed_moves(), paid);
        assert_eq!(copy.commands(), commands);
        table.press(Input::Char('f'), &mut game);
        table.type_keys("?", &mut game);
        table.press(Input::Esc, &mut game);
        assert_eq!(current(&game, ko).unwrap().filter, filter);
        table.press(Input::Char('r'), &mut game);
        assert_eq!(current(&game, Language::En).unwrap(), nearby);
    }
}

/// M70 is an ASCII model number present only in the translated name.
/// Search for it in Korean, then switch to the English name on the same row.
#[test]
fn shelter_nearby_filter_finds_model_numbers_in_korean_names() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    let id = world.place_single_by_id(at, "win70").unwrap();
    game.scenario_action("listitems").unwrap();
    game.key('/').unwrap();
    game.type_text("M70").unwrap();
    game.key('\n').unwrap();
    for (language, name) in [
        (crate::translate::Tongue::bundled_korean(), "윈체스터 M70"),
        (Language::En, "Winchester Model 70"),
    ] {
        let list = current(&game, language).unwrap();
        assert!(list
            .rows
            .iter()
            .any(|r| r.id == Key::Item(id).id() && r.cells[1] == name));
    }
    assert!(game.commands().is_empty());
}

/// The original campaign uses its original bilingual look list. Search
/// for the same jeans by their English name and by the web-only alias.
#[test]
fn campaign_look_filters_keep_the_original_vocabulary() {
    let mut game = crate::client::tests::campaign(Default::default(), None);
    let world = &mut game.mission.world;
    let at = Direction::ALL
        .into_iter()
        .filter_map(|dir| world.player().neighbor(dir))
        .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
        .unwrap();
    let jeans = Key::Item(world.place_single_by_id(at, "jeans").unwrap()).id();
    game.open_panel(PANEL.id).unwrap();
    game.key('v').unwrap();
    for (filter, found) in [("jeans", true), ("청바지", false)] {
        game.key('/').unwrap();
        game.type_text(filter).unwrap();
        game.key('\n').unwrap();
        let list = current(&game, Language::Ko).unwrap();
        assert_eq!(list.rows.iter().any(|row| row.id == jeans), found);
        game.key('/').unwrap();
        game.key('\u{1b}').unwrap();
    }
}

const HOME: Point = Point { x: 2, y: 2 };

fn room() -> Session<'static> {
    let mut game = shelter();
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".abc.", ".d.e.", ".fgh.", "....."],
        "fill_ter": "t_floor",
        "terrain": {"a": "t_window", "b": "t_door_c", "c": "t_gas_tank"},
        "furniture": {"d": "f_sign", "e": "f_locker", "f": "f_counter", "g": "f_light_switch", "h": "f_oven"}
    })).unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world
        .enable_settlement(Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    game.mission.world = world;
    game
}

/// An ordinary floor needs one line. An empty locker must still identify
/// the furniture first, with its empty status left in the latest notice.
#[test]
fn examine_names_the_floor_and_locker_before_reporting_empty() {
    let mut game = room();
    examine(&mut game, '5');
    assert_eq!(message(&game, Language::En), "That is a wooden floor.");
    assert_eq!(message(&game, Language::Ko), "바닥입니다.");
    examine(&mut game, '6');
    assert_eq!(message(&game, Language::En), "It is empty.");
    assert_eq!(message(&game, Language::Ko), "비어있습니다.");
    let mut log = game.visible_messages();
    for (en, ko) in [
        ("It is empty.", "비어있습니다."),
        ("That is a locker.", "사물함입니다."),
        ("That is a wooden floor.", "바닥입니다."),
    ] {
        let (_, entry) = log.next().unwrap();
        assert_eq!(entry.message.text(Language::En), en);
        assert_eq!(entry.message.text(Language::Ko), ko);
        assert_eq!(entry.count, 1);
    }
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Empty, sealed, and ordinary squares report their own BN outcomes. A
/// reachable counter with an item opens only that square's pickup list.
#[test]
fn ordinary_squares_and_storage_do_not_offer_unrelated_jobs() {
    let mut game = room();
    for (key, expected) in [
        ('5', "That is a "),
        ('7', "That is a "),
        ('8', "That is a "),
        ('9', "firmly sealed"),
        ('6', "It is empty."),
        ('1', "That is a "),
    ] {
        examine(&mut game, key);
        assert_eq!(game.mode, Mode::Move, "{key}");
        assert!(
            message(&game, Language::En).contains(expected),
            "{key}: {}",
            message(&game, Language::En)
        );
        assert!(!message(&game, Language::Ko).is_empty());
    }
    let at = HOME.neighbor(Direction::SouthWest).unwrap();
    assert!(!game.mission.world.can_examine_at(at));
    game.mission.world.place_single_by_id(at, "rock").unwrap();
    assert!(game.mission.world.can_examine_at(at));
    examine(&mut game, '1');
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(game.menu.pickup_at, Some(at));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Reading the sign and flipping the switch are free. Typing on the sign
/// uses the real marker and charges 20 BN moves per encoded byte.
#[test]
fn sign_text_and_light_switch_use_the_actual_furniture() {
    let mut game = room();
    let sign = HOME.neighbor(Direction::West).unwrap();
    let switch = HOME.neighbor(Direction::South).unwrap();
    examine(&mut game, '2');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(
        game.mission
            .world
            .map()
            .at(switch)
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_light_switch_on"
    );
    examine(&mut game, '4');
    let list = current(&game, Language::En).unwrap();
    assert_eq!(
        list.passage.unwrap().paragraphs,
        ["Nothing legible on the sign."]
    );
    assert!(!list.actions.iter().any(|a| a.key == Some('y')));
    game.key('n').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let marker = checkout().0.item_kind("permanent_marker").unwrap();
    game.mission.world.give_starting_item(marker).unwrap();
    examine(&mut game, '4');
    game.key('y').unwrap();
    game.type_text("OK").unwrap();
    game.key('\n').unwrap();
    game.cancel();
    assert_eq!(game.mission.world.written_sign(sign), Some("OK"));
    assert_eq!(game.mission.world.elapsed_moves(), 40);
    examine(&mut game, '4');
    assert_eq!(
        current(&game, Language::En)
            .unwrap()
            .passage
            .unwrap()
            .paragraphs,
        ["OK"]
    );
    assert_eq!(game.mission.world.elapsed_moves(), 40);
}

/// A bare utility light switches off immediately. With loot on top the
/// saved menu must keep both actions, and t must leave the loot untouched.
#[test]
fn examine_utility_light_restores_the_tile_and_the_action_menu() {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let at = world.player().neighbor(Direction::East).unwrap();
    let zone = world.active_zone().to_owned();
    world
        .place_test_terrain(&zone, at, "t_utility_light")
        .unwrap();
    let initial = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(200));
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves() - initial, cost);
    assert!(game.visible_messages().any(|(_, entry)| entry
        .message
        .text(Language::En)
        .starts_with("You flick the utility light off.")));
    let mut game = reload(&game);
    let world = &mut game.mission.world;
    let off = world.map().at(at).unwrap();
    assert_eq!(off.terrain.id, "t_utility_light_off");
    assert_eq!(off.terrain.light_emitted, 0);
    let rock = world.place_single_by_id(at, "rock").unwrap();
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(200));
    let history = game.commands().to_owned();
    examine(&mut game, '6');
    let mut game = reload(&game);
    for (language, label) in [
        (Language::En, "Switch on the utility light"),
        (Language::Ko, "시설 조명 켜기"),
    ] {
        let list = current(&game, language).unwrap();
        assert_eq!(list.rows.len(), 2);
        assert_eq!(list.rows[0].shortcut, Some('g'));
        assert_eq!(list.rows[1].shortcut, Some('t'));
        assert_eq!(list.rows[1].cells[0], label);
    }
    assert_eq!(game.commands(), history);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game.key('t').unwrap();
    let world = &game.mission.world;
    let on = world.map().at(at).unwrap();
    assert_eq!(on.terrain.id, "t_utility_light");
    assert_eq!(on.terrain.light_emitted, 240);
    assert!(on.furniture.is_none());
    assert_eq!(world.instance(rock).unwrap().position, Some(at));
    assert_eq!(world.elapsed_moves() - before, cost);
    assert!(game.visible_messages().any(|(_, entry)| entry
        .message
        .text(Language::Ko)
        .starts_with("시설 조명을 켰습니다.")));
    assert_same(&game, &reload(&game), "utility light switched back on");
}

/// A known trap must ask first. Compare its effect and command with the
/// original homestead command on the same native spiked board.
#[test]
fn examine_asks_before_disarming_a_known_trap() {
    let mut game = shelter();
    game.mission.world = imported("tr_nailboard", 8).mission.world;
    let at = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    assert!(game.mission.world.can_disarm_trap(at));
    examine(&mut game, '6');
    let list = current(&game, Language::En).unwrap();
    assert!(list.title.contains("spiked board"));
    game.key('n').unwrap();
    assert!(game.mission.world.can_disarm_trap(at));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    examine(&mut game, '6');
    game.key('y').unwrap();
    assert_eq!(game.commands(), "|6y.");
    let mut direct = imported("tr_nailboard", 8);
    direct.replay("|6y.").unwrap();
    assert_eq!(
        game.mission.world.elapsed_moves(),
        direct.mission.world.elapsed_moves()
    );
    assert_eq!(
        game.mission.world.items_at(at),
        direct.mission.world.items_at(at)
    );
    assert!(!game.mission.world.can_disarm_trap(at));
}

mod climb;
mod console;
mod locks;
mod question;
mod stations;
mod vessels;
