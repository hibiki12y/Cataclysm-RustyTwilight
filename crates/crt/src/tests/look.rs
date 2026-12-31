//! The look screen through the commands of a client.
use crt_core::{Calendar, Direction, FieldKind, Item, MapSpec, Point, Survivor, Wave, World};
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
    assert!(words(&shown(&game, Language::Ko)).contains("이동력 소모: 100"));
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

    // Closing the cursor-opened square page returns straight to the map.
    // The peek stays until the next action ends it.
    let mut table = Table::new(&copy);
    press(&mut table, json!("esc"), &mut copy);
    assert_eq!(copy.mode, crate::controls::Mode::Move);
    assert_eq!(copy.mission.world.peeked(), Some(corner));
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
    assert_eq!(game.mode, crate::controls::Mode::Move);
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
    // Closing a cursor-opened square page returns to the map.
    let here = game.mission.world.player();
    look_at(&mut table, here, &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    assert_eq!(game.mode, crate::controls::Mode::Move);
    // Reopening and pressing `v` opens the surroundings list, which offers `i`.
    open(&mut table, &mut game);
    press(&mut table, json!({"char": "v"}), &mut game);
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
        .spawn_vehicle("bicycle", parked, Direction::East, 0)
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
    for part in ["[Bicycle]", "Engine: off", "wheels", "Status:"] {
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
    // The text is the `description` of the furniture in the data.
    let cell = game.mission.world.map().at(at).unwrap();
    let id = cell.furniture.unwrap().id.as_str();
    let text = written_description(id).expect("a described furniture");
    assert!(row.detail.contains(&text), "{id}: {}", words(&list));
}

/// The `description` of a furniture, read from the JSON of the checkout
/// and not through the catalog that the page uses.
fn written_description(id: &str) -> Option<String> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/json/furniture_and_terrain");
    std::fs::read_dir(folder).ok()?.find_map(|file| {
        let text = std::fs::read_to_string(file.ok()?.path()).ok()?;
        let rows: Vec<serde_json::Value> = serde_json::from_str(&text).ok()?;
        let row = rows.iter().find(|row| row["id"] == id)?;
        row["description"].as_str().map(str::to_owned)
    })
}

/// BN writes nothing about a fire in a pit that is no fire container.
#[test]
fn a_fire_in_a_pit_has_no_line() {
    let square = at(6, 4);
    for (ground, shown) in [("t_pavement", true), ("t_pit", false)] {
        let mut rows = HALL;
        if ground == "t_pit" {
            rows[4] = "......p..";
        }
        let game = room(&rows, at(2, 4), |world| {
            world.enable_injuries().unwrap();
            world.enable_combat().unwrap();
            world.enable_ranged().unwrap();
            world
                .enable_environment(Calendar::new(0, 12, 30).unwrap(), 7)
                .unwrap();
            world.add_field(square, FieldKind::Fire, 1).unwrap();
        });
        let list = square_page(&game, square, 0);
        let fire = list.rows.iter().any(|row| row.cells[0] == "Field");
        assert_eq!(fire, shown, "{}", words(&list));
    }
}

/// A campaign in a built room, so that a test chooses every square.
fn room(rows: &[&str], start: Point, setup: impl FnOnce(&mut World<'static>)) -> Session<'static> {
    let mut mission = campaign(Default::default(), None).mission.clone();
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({"rows":rows,"fill_ter":"t_pavement",
        "terrain":{"#":"t_wall","o":"t_open_air","p":"t_pit"},"furniture":{"C":"f_crate_c","R":"f_smoking_rack"}}))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), start).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
        .enable_senses(Calendar::new(0, 12, 30).unwrap())
        .unwrap();
    setup(&mut world);
    mission.world = world;
    Session::new(mission)
}

const HALL: [&str; 9] = ["........."; 9];

fn at(x: u16, y: u16) -> Point {
    Point { x, y }
}

/// A square page without the map cursor, with the cursor of the list on `row`.
fn square_page(game: &Session, square: Point, row: u64) -> ListPanel {
    let menu = crate::controls::PanelMenu {
        row: Some(row).filter(|&row| row != 0),
        id: "look".into(),
        pages: vec![crate::controls::panels::Page {
            key: Key::Square(square).id(),
            row: 0,
        }],
        ..Default::default()
    };
    crate::view::look::list(game, &menu, Language::En)
}

/// The number of an item group counts the charges of medicine as BN does, and
/// the items of one square stand by their name and not by their id.
#[test]
fn a_group_counts_charges_and_a_square_sorts_by_name() {
    let square = at(6, 4);
    let game = room(&HALL, at(4, 4), |world| {
        for id in ["aspirin", "hammer", "boots_hiking"] {
            world.place_item_by_id(square, id, 1).unwrap();
        }
    });
    let list = shown_list(&game);
    let row = list
        .rows
        .iter()
        .find(|r| r.cells[1].contains("aspirin"))
        .unwrap();
    assert_eq!(row.cells[2], "×20", "{}", words(&list));
    let page = square_page(&game, square, 0);
    let names: Vec<String> = page
        .rows
        .iter()
        .filter(|r| r.cells[0] == "Item")
        .map(|r| r.cells[1].clone())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
}

/// Vehicles stand by distance, whichever was parked first.
#[test]
fn vehicles_stand_by_distance() {
    let game = room(&["................"; 16], at(1, 1), |world| {
        world
            .enable_vehicles(
                checkout().0.vehicle_catalog().unwrap(),
                Calendar::new(0, 12, 30).unwrap(),
            )
            .unwrap();
        for square in [at(11, 1), at(4, 1)] {
            world
                .spawn_vehicle("bicycle", square, Direction::South, 0)
                .unwrap();
        }
    });
    let list = shown_list(&game);
    let far: Vec<u16> = list
        .rows
        .iter()
        .filter(|r| r.cells[0] == "Vehicle")
        .map(|r| {
            r.cells[3]
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    assert_eq!(far, [3, 10], "{}", words(&list));
}

/// BN sees and lists no vehicle beyond its view distance of 60, measured in
/// circles. Put a bicycle on the diagonal: 42 squares away, then 69.
#[test]
fn a_far_vehicle_is_not_listed() {
    for (square, listed) in [(at(31, 31), true), (at(50, 50), false)] {
        let game = room(
            &["........................................................"; 56],
            at(1, 1),
            |world| {
                world
                    .enable_vehicles(
                        checkout().0.vehicle_catalog().unwrap(),
                        Calendar::new(0, 12, 30).unwrap(),
                    )
                    .unwrap();
                world
                    .spawn_vehicle("bicycle", square, Direction::South, 0)
                    .unwrap();
            },
        );
        assert_eq!(game.mission.world.can_see(square), listed, "{square:?}");
        let list = shown_list(&game);
        let found = list.rows.iter().any(|r| r.cells[0] == "Vehicle");
        assert_eq!(found, listed, "{}", words(&list));
    }
}

/// BN shows a vehicle by its nearest part in view, and 'Show on map' goes
/// there and not to a nearer part behind a wall.
#[test]
fn a_vehicle_row_leads_to_the_part_in_view() {
    let rows = [
        "............",
        "............",
        "....########",
        "............",
        "............",
        "............",
        "............",
        "............",
    ];
    let start = at(1, 1);
    let found = (3..6)
        .flat_map(|y| (4..11).map(move |x| at(x, y)))
        .flat_map(|origin| {
            [Direction::North, Direction::South, Direction::East].map(|facing| (origin, facing))
        })
        .find_map(|(origin, facing)| {
            let mut ok = false;
            let game = room(&rows, start, |world| {
                world
                    .enable_vehicles(
                        checkout().0.vehicle_catalog().unwrap(),
                        Calendar::new(0, 12, 30).unwrap(),
                    )
                    .unwrap();
                ok = world.spawn_vehicle("car", origin, facing, 0).is_ok();
            });
            let world = &game.mission.world;
            let car = world.vehicles().next().filter(|_| ok)?;
            let nearest = car
                .parts
                .iter()
                .filter_map(|p| car.position(p.offset))
                .min_by_key(|&p| (crt_core::look_distance(start, p), p.y, p.x))?;
            let seen = world.vehicles_in_view(&world.gaze()).first()?.at;
            (!world.can_see(nearest)).then_some((game, seen, nearest))
        });
    let (mut game, seen, hidden) = found.expect("a car half behind the wall");
    let row = shown_list(&game).rows[0].id;
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    press(&mut table, json!("enter"), &mut game);
    send(&mut table, json!({"cmd": "back"}), &mut game);
    assert_eq!(game.mode, crate::controls::Mode::Move);
    open(&mut table, &mut game);
    press(&mut table, json!({"char": "v"}), &mut game);
    choose(&mut table, row, 'm', &mut game);
    let cursor = game.map_cursor().map(|c| c.at);
    assert_eq!(cursor, Some(seen));
    assert_ne!(cursor, Some(hidden));
}

/// A resident who is no ally is neutral and stands before a friend. A row of
/// a square page that cannot be chosen offers no action.
#[test]
fn a_stranger_is_neutral_and_a_disabled_row_offers_nothing() {
    let square = at(6, 4);
    let mut id = 0;
    let game = room(&HALL, at(4, 4), |world| {
        world
            .enable_community(checkout().0.community_catalog().unwrap())
            .unwrap();
        id = world.spawn_npc("survivor_camper", square).unwrap();
    });
    let world = &game.mission.world;
    let gaze = world.gaze();
    let seen = world.creatures_in_view(&gaze);
    assert_eq!(seen[0].rank, Some(crt_core::Rank::Neutral));
    let row = Key::Npc(id).id();
    let page = square_page(&game, square, row);
    assert!(page.rows.iter().any(|r| r.id == row && !r.enabled));
    let keys: Vec<_> = page.actions.iter().filter_map(|a| a.key).collect();
    assert!(
        !keys.iter().any(|k| ['.', 'l', 'm', 'e'].contains(k)),
        "{keys:?}"
    );
}

/// BN shows an inattentive survivor no health of a creature.
#[test]
fn an_inattentive_hint_shows_no_health() {
    let square = at(6, 4);
    for (traits, shown) in [(&[][..], true), (&["INATTENTIVE"][..], false)] {
        let game = room(&HALL, at(4, 4), |world| {
            world.enable_mutations(traits).unwrap();
            world.spawn_monster(square, "mon_zombie").unwrap();
        });
        let view = View {
            language: Language::En,
            color: false,
        };
        let hint = view.inspect(&game.mission, square);
        assert_eq!(hint.contains("HP"), shown, "{hint}");
    }
}

/// The battery that a mission asks for shows in a closed crate, and does not
/// tell that more lies there.
#[test]
fn a_crate_shows_only_the_battery() {
    let square = at(6, 4);
    let mut rows = HALL;
    rows[4] = "......C..";
    let mut mission = room(&rows, at(2, 4), |world| {
        world.place_item(square, Item::Battery, 1).unwrap();
        world.place_item_by_id(square, "hammer", 1).unwrap();
    })
    .mission
    .clone();
    mission.sector_battery = Some(square);
    let game = Session::new(mission);
    let scene = scene_value(&game);
    let cell = named(&scene, square);
    assert!(cell["contents"]["item"].is_number(), "{cell}");
    // The scene leaves a false mark out.
    assert!(cell["contents"].get("more_items").is_none(), "{cell}");
}

fn scene_value(game: &Session) -> serde_json::Value {
    let snapshot = crate::view::snapshot::Snapshot::new(game, Default::default(), Language::En);
    serde_json::to_value(snapshot.scene).unwrap()
}

/// The first part of the scene that names this square.
fn named(scene: &serde_json::Value, at: Point) -> serde_json::Value {
    fn find(value: &serde_json::Value, at: &serde_json::Value) -> Option<serde_json::Value> {
        match value {
            serde_json::Value::Array(list) => list.iter().find_map(|v| find(v, at)),
            serde_json::Value::Object(map) => {
                if map.get("at") == Some(at) && map.contains_key("contents") {
                    return Some(value.clone());
                }
                map.values().find_map(|v| find(v, at))
            }
            _ => None,
        }
    }
    let at = serde_json::to_value(at).unwrap();
    find(scene, &at).expect("the square in the scene")
}

/// Acceptance 3. After a peek the frame, the scene and the list show what only
/// the corner sees, and hide what only the real square sees. A ledge that
/// needs sight keeps its danger mark.
#[test]
fn a_peek_draws_the_view_from_the_corner() {
    let rows = [
        "#######", "##.#..#", "##.#..#", "##.#..#", "#..#..#", "#.....#", "#######",
    ];
    let (start, corner) = (at(2, 4), at(3, 5));
    let squares = || (0..7).flat_map(|y| (0..7).map(move |x| at(x, y)));
    let probe = room(&rows, start, |world| world.peek(corner).unwrap());
    let world = &probe.mission.world;
    let gaze = world.gaze();
    let floor = |p: Point| world.map().at(p).unwrap().move_cost().is_some();
    let gained = squares()
        .find(|&p| floor(p) && gaze.sees(p) && !world.can_see(p))
        .expect("a square that only the corner sees");
    let lost = squares()
        .find(|&p| floor(p) && !gaze.sees(p) && world.can_see(p) && p != start)
        .expect("a square that only the survivor sees");
    let build = |item: Option<(Point, &str)>| {
        let mut game = room(&rows, start, |world| {
            if let Some((square, id)) = item {
                world.place_item_by_id(square, id, 1).unwrap();
            }
        });
        game.mission.world.peek(corner).unwrap();
        game
    };
    let empty = build(None);
    let seen = build(Some((gained, "hammer")));
    let hidden = build(Some((lost, "tuba")));
    assert!(words(&shown_list(&seen)).contains("hammer"));
    assert!(!words(&shown_list(&hidden)).contains("tuba"));
    let view = View {
        language: Language::En,
        color: false,
    };
    let frame = |game: &Session| view.frame(game, 80, 24);
    assert_ne!(frame(&empty), frame(&seen));
    assert_eq!(frame(&empty), frame(&hidden));
    assert_eq!(scene_value(&empty), scene_value(&hidden));
    let scene = scene_value(&seen);
    assert!(
        named(&scene, gained)["contents"]["item"].is_number(),
        "{scene}"
    );
}

/// In BN a corpse is an item, so a closed container hides it. The scene of the
/// graphical client must not name it, as the list and the map do not.
#[test]
fn a_corpse_in_a_container_stays_out_of_the_scene() {
    let square = at(6, 4);
    for (crated, bodies) in [(false, 1), (true, 0)] {
        let mut rows = HALL;
        if crated {
            rows[4] = "......R..";
        }
        let mut game = room(&rows, at(5, 4), |world| {
            world.enable_injuries().unwrap();
            world.enable_combat().unwrap();
            world.enable_lifecycle(51).unwrap();
            world.spawn_monster(square, "mon_zombie").unwrap();
        });
        for _ in 0..60 {
            if game.mission.world.corpses().count() == 0 {
                game.key('d').unwrap();
            }
        }
        assert_eq!(game.mission.world.corpses().count(), 1);
        let scene = scene_value(&game);
        let shown = scene["bodies"].as_array().map_or(0, Vec::len);
        assert_eq!(shown, bodies, "{scene}");
    }
}

/// A ledge needs sight to be known. Seen only from the corner, the client
/// still draws it as a danger.
#[test]
fn a_ledge_seen_from_the_corner_is_dangerous() {
    let rows = [
        "#######", "##.#..#", "##.#..#", "##.#..#", "#..#..#", "#.....#", "#######",
    ];
    let (start, corner) = (at(2, 4), at(3, 5));
    let squares = || (1..6).flat_map(|y| (1..6).map(move |x| at(x, y)));
    let probe = room(&rows, start, |world| world.peek(corner).unwrap());
    let world = &probe.mission.world;
    let gaze = world.gaze();
    let ledge = squares()
        .find(|&p| {
            world.map().at(p).unwrap().move_cost().is_some() && gaze.sees(p) && !world.can_see(p)
        })
        .expect("a square that only the corner sees");
    let mut drawn = rows.map(str::to_owned);
    drawn[usize::from(ledge.y)].replace_range(usize::from(ledge.x)..=usize::from(ledge.x), "o");
    let drawn: Vec<&str> = drawn.iter().map(String::as_str).collect();
    let mut game = room(&drawn, start, |world| {
        world.enable_injuries().unwrap();
        world.enable_combat().unwrap();
        world.enable_ranged().unwrap();
        world.enable_traps(7).unwrap();
    });
    game.mission.world.peek(corner).unwrap();
    let world = &game.mission.world;
    assert!(world.gaze().known_trap(ledge).is_some(), "a known ledge");
    assert!(!world.dangerous_trap(ledge));
    let scene = scene_value(&game);
    assert_eq!(named(&scene, ledge)["contents"]["trap"]["dangerous"], true);
}

/// `Seen` restricts LOS sweeps to `max_sight_range` when senses are active and
/// serves active-zone vehicle tiles from its single-pass index matching
/// `World::vehicle_at`.
#[test]
fn seen_bounds_sight_to_max_range_and_keeps_vehicle_tiles_exact() {
    let rows = ["............."; 9];
    let game = room(&rows, at(2, 6), |world| {
        world.enable_mutations(&["MYOPIC"]).unwrap();
        world.place_item_by_id(at(6, 6), "hammer", 1).unwrap();
        world.place_item_by_id(at(8, 6), "tuba", 1).unwrap();
        world
            .enable_vehicles(
                checkout().0.vehicle_catalog().unwrap(),
                Calendar::new(0, 12, 30).unwrap(),
            )
            .unwrap();
        world
            .spawn_vehicle("car", at(6, 3), Direction::East, 0)
            .unwrap();
    });
    let world = &game.mission.world;
    assert_eq!(world.gaze().max_sight_range(), 4);
    assert!(world.can_see(at(6, 6)));
    assert!(!world.can_see(at(8, 6)));
    let scene = scene_value(&game);
    assert!(named(&scene, at(6, 6))["contents"]["item"].is_number());
    fn has_contents(value: &serde_json::Value, at: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Array(list) => list.iter().any(|v| has_contents(v, at)),
            serde_json::Value::Object(map) => {
                (map.get("at") == Some(at) && map.contains_key("contents"))
                    || map.values().any(|v| has_contents(v, at))
            }
            _ => false,
        }
    }
    assert!(!has_contents(
        &scene,
        &serde_json::to_value(at(8, 6)).unwrap()
    ));
    for y in 0..9 {
        for x in 0..13 {
            let p = at(x, y);
            if world.can_see(p) {
                let cell = named(&scene, p);
                let expected = world.vehicle_at(p);
                let shown = cell["contents"]["vehicle"].is_object();
                assert_eq!(shown, expected.is_some(), "vehicle mismatch at {p:?}");
                if let Some(v) = expected {
                    let part = cell["contents"]["vehicle"]["part"].as_u64().unwrap();
                    assert_eq!(
                        scene["ids"][part as usize],
                        world.displayed_part(v, p, false).unwrap().part,
                        "displayed part at {p:?}"
                    );
                }
            } else {
                assert!(
                    !has_contents(&scene, &serde_json::to_value(p).unwrap()),
                    "unexpected contents at hidden {p:?}"
                );
            }
        }
    }
}

/// What: enabling debug clairvoyance must let `Seen` scan the entire map even
/// when a sight-limiting mutation (`MYOPIC` / `PER_SLIME`) caps
/// `gaze().max_sight_range()`.
/// Why: reproduces #452 (creatures rendered across the map while terrain and
/// items outside `max_sight_range()` stayed pitch black).
/// How: apply `MYOPIC` (limit 4), place `tuba` at `at(8, 6)` (distance 6),
/// assert `tuba` is hidden before clairvoyance and visible in `scene_value`
/// once `debug_toggle_clairvoyance()` is enabled.
#[test]
fn clairvoyance_overrides_sight_limit_in_seen() {
    let rows = ["............."; 9];
    let game = room(&rows, at(2, 6), |world| {
        world.enable_mutations(&["MYOPIC"]).unwrap();
        world.place_item_by_id(at(8, 6), "tuba", 1).unwrap();
    });
    assert_eq!(game.mission.world.gaze().max_sight_range(), 4);
    assert!(!game.mission.world.can_see(at(8, 6)));

    let mut game = game;
    assert!(game.mission.world.unlock_debug_menu());
    assert!(game.mission.world.debug_toggle_clairvoyance().unwrap());
    assert!(game.mission.world.can_see(at(8, 6)));
    let scene = scene_value(&game);
    assert!(named(&scene, at(8, 6))["contents"]["item"].is_number());
}
