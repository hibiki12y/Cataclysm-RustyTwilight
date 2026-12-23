//! The look screen through the commands of a client.
use crt_core::{FieldKind, Point, Wave};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

use crate::{
    checkpoint,
    client::{
        tests::{assert_same, campaign, checkout, encode, Table},
        Command,
    },
    controls::{look::Key, Session},
    mission::CampaignRules,
    view::{panels::current, panels::ListPanel, Language, View},
};

fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
    let command: Command = serde_json::from_value(command).unwrap();
    table.done(command, game);
}

fn press(table: &mut Table, key: serde_json::Value, game: &mut Session<'static>) {
    send(table, json!({"cmd": "press", "key": key}), game);
}

fn open(table: &mut Table, game: &mut Session<'static>) {
    send(table, json!({"cmd": "panel", "id": "look"}), game);
}

/// Move the map cursor from the survivor to `to` and choose the square.
fn look_at(table: &mut Table, to: Point, game: &mut Session<'static>) {
    let from = game.map_cursor().expect("a cursor on the map").at;
    for _ in 0..from.x.abs_diff(to.x) {
        let key = if to.x > from.x { 'd' } else { 'a' };
        press(table, json!({ "char": key }), game);
    }
    for _ in 0..from.y.abs_diff(to.y) {
        let key = if to.y > from.y { 's' } else { 'w' };
        press(table, json!({ "char": key }), game);
    }
    press(table, json!("enter"), game);
}

fn choose(table: &mut Table, row: u64, action: char, game: &mut Session<'static>) {
    let command = json!({"cmd": "choose", "panel": "look", "row": row,
        "action": action.to_string()});
    send(table, command, game);
}

fn shown(game: &Session, language: Language) -> ListPanel {
    current(game, language).expect("an open list")
}

/// All words of the list and of its rows.
fn words(list: &ListPanel) -> String {
    let mut text = list.title.clone();
    for row in &list.rows {
        text += " | ";
        text += &row.cells.join(" ");
        text += " ";
        text += &row.detail;
    }
    text
}

/// Every frame at both sizes and languages stays inside the screen.
fn frames(game: &Session) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(56, 21), (80, 24)] {
            let view = View {
                language,
                color: false,
            };
            let frame = view.frame(game, cols, rows);
            assert!(frame.lines().count() <= usize::from(rows), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(cols), "{line:?}\n{frame}");
            }
        }
    }
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

/// A passable square without anything on it, two or more steps away.
fn free_square(game: &Session, seen: bool) -> Point {
    let world = &game.mission.world;
    let from = world.player();
    let mut found: Vec<Point> = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&at| {
            let cell = world.map().at(at).unwrap();
            cell.move_cost().is_some()
                && cell.furniture.is_none()
                && world.can_see(at) == seen
                && world.items_at(at).is_empty()
                && world.monsters().iter().all(|m| m.position != at)
                && world.vehicle_at(at).is_none()
                && crt_core::look_distance(from, at) >= 2
        })
        .collect();
    found.sort_by_key(|&at| (crt_core::look_distance(from, at), at.y, at.x));
    found[0]
}

fn put(game: &mut Session, at: Point, item: &str, count: u32) {
    let world = &mut game.mission.world;
    world.place_item_by_id(at, item, count).unwrap();
}

/// Acceptance 1. The cursor goes to a distant square with a monster, an item
/// and a field. The list names each, Enter shows the whole description, and
/// looking takes no time and records nothing.
#[test]
fn a_distant_square_is_described_without_time() {
    let mut game = campaign(Default::default(), None);
    let at = free_square(&game, true);
    put(&mut game, at, "hammer", 1);
    let world = &mut game.mission.world;
    world.add_field(at, FieldKind::Blood, 1).unwrap();
    world.spawn_monster(at, "mon_zombie").unwrap();
    let moves = world.elapsed_moves();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    look_at(&mut table, at, &mut game);
    let list = shown(&game, Language::En);
    let text = words(&list);
    for part in ["Terrain", "Move cost: 100", "zombie", "hammer", "Field"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(words(&shown(&game, Language::Ko)).contains("이동 비용 100"));
    let ids: Vec<u64> = list.rows.iter().map(|row| row.id).collect();
    let korean: Vec<u64> = shown(&game, Language::Ko)
        .rows
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, korean, "rows do not depend on the language");
    frames(&game);

    let mut read = 0;
    for row in list.rows.iter().filter(|row| !row.detail.is_empty()) {
        choose(&mut table, row.id, '.', &mut game);
        let page = shown(&game, Language::En);
        let whole: Vec<String> = page.rows.iter().map(|r| r.cells.join(" ")).collect();
        let pack = |s: &str| s.split_whitespace().collect::<String>();
        assert!(
            pack(&whole.join(" ")).contains(&pack(&row.detail)),
            "{}",
            words(&page)
        );
        frames(&game);
        press(&mut table, json!("esc"), &mut game);
        assert_eq!(shown(&game, Language::En).rows.len(), ids.len());
        read += 1;
    }
    assert!(read >= 3, "terrain, monster and item have a description");
    assert_eq!(game.mission.world.elapsed_moves(), moves);
    assert_eq!(game.commands(), "");
}

/// Acceptance 2. Nothing on an unseen square gives itself away, in either
/// language: not by name, by id or by a row.
#[test]
fn an_unseen_square_shows_nothing() {
    let mut game = campaign(Default::default(), None);
    let at = free_square(&game, false);
    put(&mut game, at, "tuba", 1);
    game.mission.world.spawn_monster(at, "mon_zombie").unwrap();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let list = words(&shown_list(&game));
    assert!(!list.contains("tuba"), "{list}");
    look_at(&mut table, at, &mut game);
    let page = shown(&game, Language::En);
    assert_eq!(page.rows.len(), 1, "{}", words(&page));
    let text = words(&page);
    assert!(text.contains("This square is out of sight."), "{text}");
    for part in ["tuba", "zombie"] {
        assert!(!text.contains(part), "{text}");
    }
    assert!(words(&shown(&game, Language::Ko)).contains("보이지 않는 칸입니다."));
    frames(&game);
}

/// The whole list while the map cursor is shown: ask the list data directly.
fn shown_list(game: &Session) -> ListPanel {
    let menu = crate::controls::PanelMenu {
        id: "look".into(),
        ..Default::default()
    };
    crate::view::look::list(game, &menu, Language::En)
}

/// Acceptance 3. A peek costs 200 moves once, the survivor stays, the eyes are
/// at the corner, and a save keeps that picture. Its record replays.
#[test]
fn a_peek_is_paid_once_saved_and_replayed() {
    let start = || campaign(Default::default(), None);
    let mut game = start();
    let world = &game.mission.world;
    let here = world.player();
    let corner = (here.y - 1..=here.y + 1)
        .flat_map(|y| (here.x - 1..=here.x + 1).map(move |x| Point { x, y }))
        .find(|&at| world.peek_block(at).is_none())
        .expect("a square to peek at");
    let cost = u64::from(world.elapsed_cost(200));
    let before = world.elapsed_moves();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    look_at(&mut table, corner, &mut game);
    let row = shown(&game, Language::En).rows[0].id;
    choose(&mut table, row, 'e', &mut game);

    let world = &game.mission.world;
    assert_eq!(world.player(), here);
    assert_eq!(world.peeked(), Some(corner));
    assert_eq!(world.elapsed_moves() - before, cost);
    assert_eq!(world.gaze().from(), corner);
    assert_eq!(game.map_cursor().map(|c| c.at), Some(corner));
    assert_eq!(game.commands(), format!("{{look:{row}:e}}"));
    frames(&game);

    let mut copy = reload(&game);
    assert_same(&game, &copy, "after a peek");
    assert_eq!(copy.mission.world.peeked(), Some(corner));
    let view = View {
        language: Language::En,
        color: false,
    };
    assert_eq!(view.frame(&game, 80, 24), view.frame(&copy, 80, 24));
    let mut replayed = start();
    replayed.replay(game.commands()).unwrap();
    assert_eq!(replayed.mission.world.peeked(), Some(corner));
    assert_eq!(replayed.mission.world.elapsed_moves(), before + cost);

    // Closing the cursor keeps the corner. The next action ends it.
    let mut table = Table::new(&copy);
    press(&mut table, json!("esc"), &mut copy);
    assert_eq!(copy.mission.world.peeked(), Some(corner));
    press(&mut table, json!("esc"), &mut copy);
    press(&mut table, json!({ "char": "." }), &mut copy);
    assert_eq!(copy.mission.world.peeked(), None);
}

/// A campaign of an older release looks around, but cannot peek, and a
/// recorded peek is refused without a change.
#[test]
fn an_older_campaign_looks_but_does_not_peek() {
    let older = CampaignRules::Wave(Wave::of_release("0.209.0").unwrap());
    let mut game = campaign(older, None);
    let here = game.mission.world.player();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let beside = Point {
        x: here.x + 1,
        y: here.y,
    };
    look_at(&mut table, beside, &mut game);
    let list = shown(&game, Language::En);
    let row = list.rows[0].id;
    let named = crate::controls::PanelMenu {
        row: Some(row),
        id: "look".into(),
        pages: vec![crate::controls::panels::Page {
            key: Key::Square(beside).id(),
            row: 0,
        }],
        ..Default::default()
    };
    let actions = crate::view::look::list(&game, &named, Language::En).actions;
    assert!(actions.iter().all(|a| a.key != Some('e')));
    press(&mut table, json!("esc"), &mut game);
    press(&mut table, json!("esc"), &mut game);
    let saved = encode(&game);
    assert!(game.replay(&format!("{{look:{row}:e}}")).is_err());
    assert_eq!(encode(&game), saved);
    let text = String::from_utf8_lossy(&saved);
    assert!(!text.contains("peeked") && !text.contains("\"pages\""));
}

/// Acceptance 4. Two weapons stand side by side with their numbers and a sign
/// for the better one, and a save in the middle keeps the pages.
#[test]
fn two_items_are_compared_side_by_side() {
    let mut game = campaign(Default::default(), None);
    for id in ["crowbar", "bat"] {
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap();
    }
    let id_of = |game: &Session, id: &str| {
        let world = &game.mission.world;
        let found = world
            .instances()
            .find(|it| it.position.is_none() && world.item_id(it.kind) == id);
        found.unwrap().id
    };
    let (crowbar, bat) = (id_of(&game, "crowbar"), id_of(&game, "bat"));
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    // The list opens on the map. A square opens its page above the list.
    let here = game.mission.world.player();
    look_at(&mut table, here, &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    choose(&mut table, 0, 'i', &mut game);
    choose(&mut table, Key::Compare(crowbar).id(), '.', &mut game);
    choose(&mut table, Key::Compare(bat).id(), '.', &mut game);
    let list = shown(&game, Language::En);
    let line = |name: &str| {
        let row = list.rows.iter().find(|row| row.cells[0] == name);
        row.unwrap_or_else(|| panic!("{name}: {}", words(&list)))
            .cells[1..]
            .to_vec()
    };
    assert_eq!(line("Bash"), ["20", "26", ">"]);
    assert_eq!(line("To-hit bonus"), ["-1", "3", ">"]);
    assert_eq!(line("Volume"), ["0.500 L", "1.750 L", "<"]);
    assert_eq!(line("Weight"), ["1.20 kg", "1.13 kg", "="]);
    frames(&game);

    let copy = reload(&game);
    assert_same(&game, &copy, "in a comparison");
    assert_eq!(words(&shown(&copy, Language::En)), words(&list));
    press(&mut table, json!("esc"), &mut game);
    press(&mut table, json!("esc"), &mut game);
    assert_eq!(game.panel().map(|menu| menu.pages.len()), Some(1));
    assert_eq!(game.commands(), "");
}

/// Acceptance 4 and 5. Monsters come before items, a hostile one is listed by
/// distance, and vehicles have their own rows by distance with a detail page.
#[test]
fn the_list_orders_creatures_vehicles_and_items() {
    let mut game = campaign(Default::default(), None);
    let near = free_square(&game, true);
    game.mission
        .world
        .spawn_monster(near, "mon_zombie")
        .unwrap();
    let item = free_square(&game, true);
    put(&mut game, item, "hammer", 1);
    let parked = free_square(&game, true);
    game.mission
        .world
        .spawn_vehicle("bicycle", parked, crt_core::Direction::East, 0)
        .unwrap();
    let list = shown_list(&game);
    let kinds: Vec<&str> = list.rows.iter().map(|r| r.cells[0].as_str()).collect();
    let mut sorted = kinds.clone();
    sorted.sort_by_key(|k| match *k {
        "Creature" => 0,
        "Vehicle" => 1,
        _ => 2,
    });
    assert_eq!(kinds, sorted);
    let vehicle = list.rows.iter().find(|r| r.cells[0] == "Vehicle").unwrap();
    let distance = crt_core::look_distance(game.mission.world.player(), parked);
    assert!(vehicle.cells[3].starts_with(&distance.to_string()));

    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    look_at(&mut table, parked, &mut game);
    let row = shown(&game, Language::En)
        .rows
        .iter()
        .find(|r| r.cells[0] == "Vehicle")
        .unwrap()
        .id;
    choose(&mut table, row, '.', &mut game);
    let text = words(&shown(&game, Language::En));
    for part in ["[bicycle]", "Engine: off", "wheels", "Status:"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    frames(&game);
}

/// Acceptance 1, furniture. A seen square with furniture names it on its own
/// row and shows the text of the data.
#[test]
fn furniture_on_a_distant_square_is_named() {
    let mut game = campaign(Default::default(), None);
    let world = &game.mission.world;
    let from = world.player();
    let at = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&at| at != from && world.can_see(at))
        .find(|&at| world.map().at(at).unwrap().furniture.is_some())
        .expect("furniture in the shelter");
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    look_at(&mut table, at, &mut game);
    let list = shown(&game, Language::En);
    let row = list.rows.iter().find(|row| row.cells[0] == "Furniture");
    let row = row.unwrap_or_else(|| panic!("{}", words(&list)));
    assert!(!row.detail.is_empty(), "{}", words(&list));
}
