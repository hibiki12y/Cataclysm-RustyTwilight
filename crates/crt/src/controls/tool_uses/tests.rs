//! Tools applied through the real keys of the web client's new game.

use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, Table},
        Input,
    },
    controls::{
        panels::tests::{frames, reload},
        Mode, Notice,
    },
    view::panels::current,
};

/// The new game with these terrains around the survivor and items in the bag.
fn yard(around: &[(Direction, &str)], items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let (zone, here) = (world.active_zone().to_owned(), world.player());
    for way in WAYS {
        let id = around.iter().find(|(to, _)| *to == way);
        let id = id.map_or("t_dirt", |(_, id)| id);
        let at = here.neighbor(way).unwrap();
        world.place_test_terrain(&zone, at, id).unwrap();
    }
    world.place_test_terrain(&zone, here, "t_dirt").unwrap();
    let ids = items
        .iter()
        .map(|id| {
            let kind = world.map().catalog().item_kind(id).unwrap();
            world.give_starting_item(kind).unwrap()
        })
        .collect();
    (game, ids)
}

fn apply(game: &mut Session, item: u64, action: &str) {
    let row = row_for(item, action).unwrap();
    let result = game.begin(PANEL.id, row, Deed::Act('.'));
    if let Err(error) = result {
        assert!(error.is::<Said>(), "{error:#}");
    }
}

fn terrain<'a>(game: &'a Session<'a>, way: Direction) -> &'a str {
    let world = &game.mission.world;
    let at = world.player().neighbor(way).unwrap();
    &world.map().at(at).unwrap().terrain.id
}

fn title(game: &Session) -> String {
    current(game, Language::En).unwrap().title
}

fn assert_said(game: &Session, ko: &str, en: &str) {
    let Some(Notice::Kept(news)) = &game.notice else {
        panic!("no message: {en}");
    };
    assert_eq!((news.text(Language::Ko), news.text(Language::En)), (ko, en));
}

/// What: every action of the core has a job here, with BN's English name.
/// Why: a tool without one would have a row that does nothing. How: compare
/// both tables and read `item_actions.json`.
#[test]
fn every_tool_action_has_its_job_and_the_name_of_bn() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/json/item_actions.json"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let native: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    for (place, &action) in TOOL_ACTIONS.iter().enumerate() {
        let tool = tool(action).unwrap_or_else(|| panic!("{action} does nothing"));
        assert!(crt_core::work::Job::named(tool.job).is_some(), "{action}");
        let entry = native.iter().find(|it| it["id"] == action).unwrap();
        let name = entry["name"].get("str").unwrap_or(&entry["name"]);
        assert_eq!(name, tool.name.1, "{action}");
        let row = row_for(60, action).unwrap();
        assert_eq!(read(row), Some((60, action)));
        assert_eq!(row >> ACTION_SHIFT & 0xff, place as u64);
        assert!(!crate::controls::gear::owns(row));
        assert!(row < 1 << 50 && read_page(row).is_none());
        let page = page_row(77, action, 5).unwrap();
        assert_eq!(read_page(page), Some((77, action, 5)));
        assert_eq!(read(page), None);
    }
}

/// What: an axe beside one tree cuts it without a question, then asks for the
/// fall. Why: BN takes the only fitting square and asks for the direction at
/// the end of the work. How: apply the axe, save while the question is open,
/// answer with a direction key and compare a replay.
#[test]
fn an_axe_cuts_the_only_tree_and_asks_where_it_falls() {
    let start = || yard(&[(Direction::East, "t_tree")], &["ax"]);
    let (mut game, ids) = start();
    let mut table = Table::new(&game);
    apply(&mut game, ids[0], "CHOP_TREE");
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_eq!(terrain(&game, Direction::East), "t_tree");
    assert_eq!(title(&game), "Select a direction for the tree to fall in.");
    assert!(game.choosing_adjacent());
    assert!(frames(&game).iter().all(|frame| frame.contains("Esc")));
    let mut loaded = reload(&game);
    assert_same(&loaded, &game, "saved question");
    table.press(Input::Right, &mut loaded);
    table.press(Input::Right, &mut game);
    assert_same(&loaded, &game, "felled");
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(terrain(&game, Direction::East), "t_stump");
    let (mut again, _) = start();
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replayed");
}

/// What: with two trees the axe asks which one, and a click on a direction
/// starts at once. Why: BN's `choose_adjacent_highlight`. How: apply, look at
/// the marked squares, then refuse a wrong square and choose the west one.
#[test]
fn an_axe_between_two_trees_asks_which_one() {
    let trees = [(Direction::East, "t_tree"), (Direction::West, "t_tree")];
    let (mut game, ids) = yard(&trees, &["ax"]);
    let mut table = Table::new(&game);
    apply(&mut game, ids[0], "CHOP_TREE");
    assert_eq!(title(&game), "Chop down which tree?");
    assert_eq!(game.adjacent_targets().len(), 2);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    table.press(Input::Up, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_said(
        &game,
        "그건 베어낼 수 없습니다.",
        "You can't chop down that.",
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    apply(&mut game, ids[0], "CHOP_TREE");
    table.press(Input::Left, &mut game);
    assert!(game.mission.world.elapsed_moves() > 0);
    assert_eq!(title(&game), "Select a direction for the tree to fall in.");
}

/// What: tools without a fitting square say BN's line and take no time. Why:
/// before, the use menu had no answer for them at all. How: apply each beside
/// bare earth and read the notice in both languages.
#[test]
fn a_tool_without_a_target_says_why() {
    let (mut game, ids) = yard(&[], &["crowbar", "ax", "hacksaw", "shovel"]);
    for (item, action, ko, en) in [
        (
            0,
            "CROWBAR",
            "비틀어 열 것이 없습니다.",
            "There is nothing to pry nearby.",
        ),
        (
            1,
            "CHOP_LOGS",
            "베어낼 나무 줄기가 없습니다.",
            "There is no tree trunk to chop nearby.",
        ),
        (
            1,
            "LUMBER",
            "그 물품을 갖고 있지 않습니다!",
            "You do not have that item!",
        ),
        (
            2,
            "HACKSAW",
            "잘라낼 금속이 없습니다.",
            "There is no metal to cut up nearby.",
        ),
        (
            3,
            "CLEAR_RUBBLE",
            "근처에 치울만한 돌무더기가 없습니다.",
            "There is no rubble to clear nearby.",
        ),
    ] {
        apply(&mut game, ids[item], action);
        assert_said(&game, ko, en);
    }
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// What: a shovel digs the own square and asks where the spoil goes, also the
/// own square. Why: BN's `iuse::dig`. How: dig with the spoil to the west and
/// find it there, then refuse a second pit in the first.
#[test]
fn a_shovel_digs_a_pit_and_asks_for_the_spoil() {
    let (mut game, ids) = yard(&[(Direction::East, "t_wall")], &["shovel"]);
    let mut table = Table::new(&game);
    apply(&mut game, ids[0], "DIG");
    assert_eq!(title(&game), "Deposit excavated materials where?");
    // The wall takes no spoil. The own square does.
    assert_eq!(game.adjacent_targets().len(), 8);
    table.press(Input::Left, &mut game);
    let world = &game.mission.world;
    let west = world.player().neighbor(Direction::West).unwrap();
    assert!(world.instances().any(|it| it.position == Some(west)));
    assert_eq!(
        world.map().at(world.player()).unwrap().terrain.id,
        "t_pit_shallow"
    );
    // The own square takes the spoil of the deeper pit, and that ends it.
    apply(&mut game, ids[0], "DIG");
    table.press(Input::Char('5'), &mut game);
    let world = &game.mission.world;
    let here = world.player();
    assert!(world.instances().any(|it| it.position == Some(here)));
    assert_eq!(world.map().at(here).unwrap().terrain.id, "t_pit");
    apply(&mut game, ids[0], "DIG");
    assert_said(
        &game,
        "이곳에 구덩이를 팔 수 없습니다. 물건이나 장애물이 남아있지 않은지, 팔 수 있는 지형인지 확인하세요.",
        "You can't dig a pit in this location.  Ensure it is clear diggable ground with no items or obstacles.",
    );
}

/// What: an axe lists the carried logs and cuts the chosen one. Why: BN opens
/// an inventory menu when no log lies underfoot. How: choose the row of the
/// page and look for the planks.
#[test]
fn an_axe_cuts_a_carried_log_into_planks() {
    let (mut game, ids) = yard(&[], &["ax", "log"]);
    apply(&mut game, ids[0], "LUMBER");
    assert_eq!(title(&game), "Cut up what?");
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.len(), 1);
    game.pick(PANEL.id, list.rows[0].id, '.').unwrap();
    let world = &game.mission.world;
    assert!(world.instance(ids[1]).is_none());
    assert!(world.instances().any(|it| world.item_id(it.kind) == "2x4"));
    assert_eq!(game.mode, Mode::Move);
}

/// What: activating a tool in the inventory works like the use menu. Why: BN
/// has one `a` for both, and a tool with one action needs no menu. How:
/// activate a pickaxe, which always asks, and hit bare earth.
#[test]
fn a_tool_with_one_action_starts_from_the_inventory() {
    let (mut game, ids) = yard(&[(Direction::East, "t_rock")], &["pickaxe"]);
    let mut table = Table::new(&game);
    let only: Vec<_> = game.mission.world.tool_uses();
    let own = only.iter().filter(|it| it.item == ids[0]).count();
    game.activate_item(ids[0]).unwrap();
    if own > 1 {
        assert!(game.panel().unwrap().cursor.is_none());
        apply(&mut game, ids[0], "PICKAXE");
    }
    assert_eq!(title(&game), "Mine where?");
    table.press(Input::Left, &mut game);
    assert_said(
        &game,
        "해당 지점을 파낼 수 없습니다.",
        "You can't mine there.",
    );
    apply(&mut game, ids[0], "PICKAXE");
    table.press(Input::Right, &mut game);
    assert_ne!(terrain(&game, Direction::East), "t_rock");
}
