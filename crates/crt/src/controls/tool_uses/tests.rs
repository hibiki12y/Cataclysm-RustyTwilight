//! Tools applied through the real keys of the web client's new game.

use super::*;
use crate::{
    client::{
        tests::{assert_same, shelter, shelter_of, shelter_rules, shelter_with_rules, Table},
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

/// What: every action of the core has a job here or acts at once, with BN's
/// English name.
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
        let job = crt_core::work::Job::named(tool.job).is_some();
        let own = matches!(tool.aim, Aim::Device | Aim::Screen(_));
        assert_eq!(job, !own, "{action}");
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
    // Fell the tree north along the aisle, clear of the stairs to the east.
    table.press(Input::Up, &mut loaded);
    table.press(Input::Up, &mut game);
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

/// The new game of a seed with a device in the bag and a full cell beside.
fn device_game(mut game: Session<'static>, item: &str) -> (Session<'static>, u64) {
    let world = &mut game.mission.world;
    let mut give = |id: &str| {
        let kind = world.map().catalog().item_kind(id).unwrap();
        world.give_starting_item(kind).unwrap()
    };
    let (device, cell) = (give(item), give("light_battery_cell"));
    world.set_initial_charge(cell, 100).unwrap();
    (game, device)
}

/// The texts of the message log, newest first.
fn told(game: &Session, language: Language) -> Vec<String> {
    let rows = game.visible_messages();
    rows.map(|(_, row)| row.message.text(language).to_owned())
        .collect()
}

fn kind_of<'a>(game: &'a Session, item: u64) -> &'a str {
    let world = &game.mission.world;
    world.item_id(world.instance(item).unwrap().kind)
}

/// What: a radio switches on at once, hisses until it is tuned, takes the
/// next station by "Scan" and tells its message in pieces, also after a save.
/// Then the antenna points at the station and "Turn off" ends the noise.
/// Why: BN `radio_off`, `radio_on` and `directional_antenna`. How: play it in
/// the world of seed 3, which has one radio tower to the south-east, and
/// compare a reloaded and a replayed game.
#[test]
fn a_radio_finds_the_station_and_the_antenna_its_direction() {
    let start = || {
        // Seed 3 has a broadcasting station on the original shelter map.
        let (mut game, radio) = device_game(shelter_with_rules(3, shelter_rules()), "radio");
        let world = &mut game.mission.world;
        let kind = world.map().catalog().item_kind("directional_antenna");
        let antenna = world.give_starting_item(kind.unwrap()).unwrap();
        (game, radio, antenna)
    };
    let (mut game, radio, antenna) = start();
    let mut table = Table::new(&game);
    assert_eq!(game.mission.world.radio_stations().len(), 1);
    apply(&mut game, antenna, "DIRECTIONAL_ANTENNA");
    assert_said(
        &game,
        "사용 가능한 라디오가 있어야 신호 방향을 확인할 수 있다.",
        "Must have an active radio to check for signal direction.",
    );
    apply(&mut game, radio, "RADIO_OFF");
    assert_eq!(kind_of(&game, radio), "radio_on");
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(told(&game, Language::En), ["You turn the radio on."]);
    table.press(Input::Char('.'), &mut game);
    assert_eq!(
        told(&game, Language::En)[0],
        "From your position you hear Radio: Kssssssssssssh."
    );
    assert_eq!(
        told(&game, Language::Ko)[0],
        "라디오: 치이이이이이익. 소리가 주변에서 들렸습니다."
    );
    apply(&mut game, antenna, "DIRECTIONAL_ANTENNA");
    assert_said(
        &game,
        "라디오 주파수를 조정하지 않으면 방향을 찾을 수 없습니다.",
        "You can't find the direction if your radio isn't tuned.",
    );
    apply(&mut game, radio, "RADIO_ON");
    assert_eq!(title(&game), "Radio:");
    for frame in frames(&game) {
        assert!(frame.contains("스캔") || frame.contains("Scan"), "{frame}");
    }
    let scan = page_row(radio, "RADIO_ON", 1).unwrap();
    game.begin(PANEL.id, scan, Deed::Act('.')).unwrap();
    assert_eq!(kind_of(&game, radio), "radio_on");
    let mut loaded = reload(&game);
    for game in [&mut game, &mut loaded] {
        table.press(Input::Char('.'), game);
    }
    assert_same(&loaded, &game, "a running radio");
    let line = &told(&game, Language::En)[0];
    let piece = line.strip_prefix("From your position you hear radio: ");
    assert!(piece.is_some_and(|text| !text.contains("Ksss")), "{line}");
    apply(&mut game, antenna, "DIRECTIONAL_ANTENNA");
    for (language, text) in [
        (
            Language::Ko,
            "신호가 남동쪽 방향에서 가장 강한 것 같습니다.",
        ),
        (Language::En, "The signal seems strongest to the southeast."),
    ] {
        assert_eq!(told(&game, language)[0], text);
    }
    apply(&mut game, radio, "RADIO_ON");
    let off = page_row(radio, "RADIO_ON", 2).unwrap();
    game.begin(PANEL.id, off, Deed::Act('.')).unwrap();
    assert_eq!(kind_of(&game, radio), "radio");
    let lines = told(&game, Language::En).len();
    table.press(Input::Char('.'), &mut game);
    assert_eq!(told(&game, Language::En).len(), lines);
    let (mut again, ..) = start();
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replayed");
}

/// What: a device without power is a grey row that says what it needs, and
/// does nothing. Why: BN refuses in `invoke_item`. How: give a noise emitter
/// no cell at all.
#[test]
fn a_device_without_power_names_the_charge() {
    let (mut game, ids) = yard(&[], &["noise_emitter"]);
    for (language, text) in [
        (Language::Ko, "충전량이 1 이상 필요합니다."),
        (Language::En, "Needs at least 1 charge."),
    ] {
        let rows = rows(&game.mission.world, language);
        assert_eq!((rows[0].enabled, &*rows[0].detail), (false, text));
    }
    apply(&mut game, ids[0], "NOISE_EMITTER_OFF");
    assert_eq!(kind_of(&game, ids[0]), "noise_emitter");
}

/// What: a noise emitter that is on is heard each time that time passes, and
/// it stops when it is switched off. Why: BN `noise_emitter_on`. How: switch
/// it on, wait, read the log in both languages, switch it off and wait.
#[test]
fn a_noise_emitter_screams_until_it_is_off() {
    let (mut game, emitter) = device_game(shelter_of(42), "noise_emitter");
    let mut table = Table::new(&game);
    apply(&mut game, emitter, "NOISE_EMITTER_OFF");
    assert_eq!(kind_of(&game, emitter), "noise_emitter_on");
    table.press(Input::Char('.'), &mut game);
    assert_eq!(
        told(&game, Language::En)[0],
        "From your position you hear KXSHHHHRRCRKLKKK!"
    );
    assert_eq!(
        told(&game, Language::Ko)[0],
        "삐삐삐이이이삐이이이익! 소리가 주변에서 들렸습니다."
    );
    let mut loaded = reload(&game);
    apply(&mut game, emitter, "NOISE_EMITTER_ON");
    apply(&mut loaded, emitter, "NOISE_EMITTER_ON");
    assert_same(&loaded, &game, "off again");
    assert_eq!(kind_of(&game, emitter), "noise_emitter");
    let lines = told(&game, Language::En).len();
    table.press(Input::Char('.'), &mut game);
    assert_eq!(told(&game, Language::En).len(), lines);
}

/// What: the strange devices do what BN says and use up their charge: the
/// teleporter moves the survivor, the portal generator leaves a portal, the
/// vortex stone becomes a spiral stone beside a tame vortex and the canister
/// becomes empty. Why: BN `teleport`, `portal`, `vortex` and `can_goo`. How:
/// use each in its own yard, reload and replay it.
#[test]
fn strange_devices_change_the_world_once() {
    let start = |item: &str| {
        let (mut game, ids) = yard(&[], &[item]);
        let world = &mut game.mission.world;
        let full = world.tool_capacity(ids[0]);
        world.set_initial_charge(ids[0], full).unwrap();
        (game, ids[0])
    };
    for (item, action, after) in [
        ("teleporter", "TELEPORT", "teleporter"),
        ("portal", "PORTAL", "portal"),
        ("vortex_stone", "VORTEX", "spiral_stone"),
        ("canister_goo", "CAN_GOO", "canister_empty"),
    ] {
        let (mut game, id) = start(item);
        let world = &game.mission.world;
        let (from, charge) = (world.player(), world.tool_charges(id).unwrap());
        apply(&mut game, id, action);
        let world = &game.mission.world;
        assert_eq!(kind_of(&game, id), after);
        match action {
            "TELEPORT" => {
                assert_ne!(world.player(), from);
                assert_eq!(world.tool_charges(id), Some(charge - 1));
            }
            "PORTAL" => assert_eq!(world.tool_charges(id), Some(charge - 5)),
            "VORTEX" => {
                let mut all = world.monsters().iter();
                assert!(all.any(|m| m.kind.id() == "mon_vortex" && m.bn_friendly()));
            }
            _ => assert!(told(&game, Language::En)[0].contains("goo")),
        }
        assert_same(&reload(&game), &game, action);
        let (mut again, _) = start(item);
        again.replay(game.commands()).unwrap();
        assert_same(&again, &game, action);
    }
}

/// What: the charger says that it needs a cell, that the cell is full, and
/// else fills it. Why: BN `hand_crank_actor`. How: apply it with no cell, a
/// full one and one that misses three charges.
#[test]
fn a_hand_crank_charger_fills_the_cell() {
    let (mut game, ids) = yard(&[], &["hand_crank_charger"]);
    apply(&mut game, ids[0], "HAND_CRANK");
    assert_said(
        &game,
        "재충전 가능한 배터리가 필요합니다.",
        "You need a rechargeable battery cell to charge.",
    );
    let charge = |charge: u32| {
        let (mut game, ids) = yard(&[], &["hand_crank_charger", "light_battery_cell"]);
        let world = &mut game.mission.world;
        let full = world.battery(ids[1]).unwrap().capacity;
        world.set_initial_charge(ids[1], full - charge).unwrap();
        apply(&mut game, ids[0], "HAND_CRANK");
        let level = game.mission.world.battery(ids[1]).unwrap().charges;
        assert_eq!(level, full);
        game
    };
    let game = charge(0);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    let Some(Notice::Kept(news)) = &game.notice else {
        panic!("no message");
    };
    let text = news.text(Language::En);
    assert!(text.ends_with("but it's already charged."), "{text}");
    let game = charge(3);
    assert!(game.mission.world.elapsed_moves() >= 28_800);
    let log = told(&game, Language::En);
    assert_eq!(log[0], "You've charged the battery completely.  4m 48s");
}

/// What: the laptop opens its menu, spends a charge on a search without
/// robots, takes over a mech, sends it into passive mode and saves it.
/// Why: BN `iuse::robotcontrol`. How: the survivor hacks an idle mech until a
/// roll makes it a friend, then the world goes through a save.
#[test]
fn a_control_laptop_overrides_a_robot() {
    let start = |robot: Option<&str>| {
        let (mut game, ids) = yard(&[], &["control_laptop"]);
        let world = &mut game.mission.world;
        world.set_initial_charge(ids[0], 500).unwrap();
        if let Some(kind) = robot {
            let at = world.player().neighbor(Direction::East).unwrap();
            world.spawn_monster(at, kind).unwrap();
        }
        (game, ids[0])
    };
    let pick = |game: &mut Session, item: u64, target: u64| {
        let row = page_row(item, "ROBOTCONTROL", target).unwrap();
        game.begin(PANEL.id, row, Deed::Act('.')).unwrap();
    };
    let (mut game, laptop) = start(None);
    apply(&mut game, laptop, "ROBOTCONTROL");
    assert_eq!(title(&game), "Welcome to hackPRO!:");
    pick(&mut game, laptop, 1);
    assert_eq!(told(&game, Language::En)[0], "No enemy robots in range.");
    assert_eq!(game.mission.world.tool_charges(laptop), Some(498));
    apply(&mut game, laptop, "ROBOTCONTROL");
    pick(&mut game, laptop, 2);
    assert_eq!(told(&game, Language::Ko)[0], "조종 중인 로봇이 없습니다.");
    assert_eq!(game.mission.world.tool_charges(laptop), Some(498));

    let (mut game, laptop) = start(Some("mon_mech_lifter"));
    let ally = |game: &Session| {
        let mut all = game.mission.world.monsters().iter();
        all.any(|m| m.kind.id() == "mon_mech_lifter" && m.bn_friendly())
    };
    for _ in 0..40 {
        if ally(&game) {
            break;
        }
        apply(&mut game, laptop, "ROBOTCONTROL");
        pick(&mut game, laptop, 1);
        let page = current(&game, Language::En);
        let Some(row) = page.and_then(|list| list.rows.first().cloned()) else {
            // A friend for some turns is no target.
            game.begin(PANEL.id, 0, Deed::Act('.')).ok();
            continue;
        };
        assert_eq!(row.cells[1], "east");
        let before = game.mission.world.elapsed_moves();
        game.begin(PANEL.id, row.id, Deed::Act('.')).unwrap();
        assert!(game.mission.world.elapsed_moves() - before >= 900);
        let said = told(&game, Language::En)[0].clone();
        assert!(said.starts_with("You start reprogramming the "), "{said}");
        assert!(said.contains("You unleash your override attack on"));
    }
    assert!(ally(&game), "{:?}", told(&game, Language::En));
    apply(&mut game, laptop, "ROBOTCONTROL");
    pick(&mut game, laptop, 2);
    assert!(told(&game, Language::En)[0].ends_with("goes into passive mode."));
    let (mut again, _) = start(Some("mon_mech_lifter"));
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replayed");
}

/// Open the menu of a tool and choose rows of its pages by their numbers.
fn choose_rows(game: &mut Session, item: u64, action: &str, rows: &[u64]) {
    apply(game, item, action);
    for &target in rows {
        let row = page_row(item, action, target).unwrap();
        game.begin(PANEL.id, row, Deed::Act('.')).unwrap();
    }
}

#[track_caller]
fn shows(game: &Session, text: &str) {
    let list = current(game, Language::En).unwrap();
    let passage = list.passage.iter().flat_map(|p| &p.paragraphs);
    let rows = list.rows.iter().flat_map(|row| &row.cells);
    let all: Vec<_> = passage.chain(rows).collect();
    assert!(all.iter().any(|line| line.contains(text)), "{all:?}");
}

/// What: the voltmeter reads the grid, asks, lists the six directions, names
/// what a connection takes, makes it and removes it again, also after a save.
/// Why: BN `voltmeter.lua`. How: once without and once with the materials.
#[test]
fn a_voltmeter_connects_and_disconnects_the_grid() {
    let start = |items: &[&str]| {
        let (game, ids) = yard(&[], items);
        (game, ids[0])
    };
    let (mut game, meter) = start(&["voltmeter"]);
    apply(&mut game, meter, "VOLTMETER");
    assert_eq!(title(&game), "Do you want to modify grid connections?");
    shows(&game, "This electric grid stores 0 kJ of electric power.");
    shows(&game, "This electric grid has no connections.");
    choose_rows(&mut game, meter, "VOLTMETER", &[1]);
    assert_eq!(title(&game), "Modify Grid Connections");
    shows(&game, "Add connection in direction: north");
    choose_rows(&mut game, meter, "VOLTMETER", &[1, 11]);
    assert_eq!(title(&game), "You can't connect the grids.");
    shows(&game, "You are extending a grid with 1 elements.");

    let kit = |game: &mut Session<'static>| {
        let world = &mut game.mission.world;
        for _ in 0..4 {
            let cable = world.map().catalog().item_kind("cable").unwrap();
            world.give_starting_item(cable).unwrap();
        }
        let iron = world.map().catalog().item_kind("soldering_iron").unwrap();
        world.give_starting_item(iron).unwrap();
        let cell = world.map().catalog().item_kind("light_battery_cell");
        let cell = world.give_starting_item(cell.unwrap()).unwrap();
        world.set_initial_charge(cell, 100).unwrap();
    };
    let (mut game, meter) = start(&["voltmeter"]);
    kit(&mut game);
    choose_rows(&mut game, meter, "VOLTMETER", &[1, 11]);
    assert_eq!(title(&game), "Are you sure?");
    // BN's Lua script asks this one, so it starts on Yes.
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows[0].selected && list.escape.is_none());
    choose_rows(&mut game, meter, "VOLTMETER", &[1, 11, 41]);
    assert_eq!(told(&game, Language::En)[0], "Grid connection established.");
    apply(&mut game, meter, "VOLTMETER");
    shows(&game, "This electric grid has connections: east.");
    assert_same(&reload(&game), &game, "connected");
    choose_rows(&mut game, meter, "VOLTMETER", &[1, 11]);
    assert_eq!(
        told(&game, Language::Ko)[0],
        "전력망 연결이 제거되었습니다."
    );
    let (mut again, _) = start(&["voltmeter"]);
    kit(&mut again);
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replayed");
}

/// What: the toolkit reports the plumbing of the tile and opens the list of
/// the directions. Why: BN `report_fluid_grid_connections` and
/// `modify_fluid_grid_connections`. How: a tile without tanks or pipes. The
/// tests of the plumbing job cover the connection itself.
#[test]
fn a_toolkit_reports_the_plumbing() {
    let (mut game, ids) = yard(&[], &["plumber_toolkit"]);
    apply(&mut game, ids[0], "REPORT_FLUID_GRID_CONNECTIONS");
    assert_eq!(
        told(&game, Language::En)[0],
        "This fluid grid has no connections. Fluid stored: 0.00/0.00 L. Fluids: empty."
    );
    apply(&mut game, ids[0], "MODIFY_FLUID_GRID_CONNECTIONS");
    shows(&game, "Add fluid grid connection in direction: below");
    choose_rows(&mut game, ids[0], "MODIFY_FLUID_GRID_CONNECTIONS", &[10]);
    assert_eq!(title(&game), "You can't connect the grids.");
    shows(&game, "You lack materials or tools.");
}

/// What: a repair kit names the missing skill, lists the carried firearms and
/// says that a clean one needs nothing. Why: BN `gun_clean` and `gun_repair`,
/// which had no entry in the use menu. How: an unskilled survivor with a new
/// pistol. The tests of the gun workshop cover the work itself.
#[test]
fn a_gun_kit_lists_the_guns_and_says_why_not() {
    let (mut game, ids) = yard(&[], &["small_repairkit", "glock_19"]);
    apply(&mut game, ids[0], "GUN_REPAIR");
    assert_said(
        &game,
        "이 수리 키트를 사용하려면 기계공학 기술이 2 이상 필요합니다.",
        "You need a mechanics skill of 2 to use this repair kit.",
    );
    apply(&mut game, ids[0], "GUN_CLEAN");
    assert_eq!(title(&game), "Select the firearm to clean or mend");
    let row = page_row(ids[0], "GUN_CLEAN", ids[1]).unwrap();
    let error = game.begin(PANEL.id, row, Deed::Act('.')).unwrap_err();
    assert!(error.is::<Said>(), "{error:#}");
}

/// What: the cooker lists the known dishes with their charges, asks for the
/// batches, cooks, asks before a stop and gives the dish; also after a reload
/// and a replay. Why: BN `multicooker_iuse`. How: cook raw meat, wait, take.
#[test]
fn a_portable_cooker_cooks_from_its_menus() {
    let start = || {
        let items = ["multi_cooker", "meat", "meat", "medium_battery_cell"];
        let (mut game, ids) = yard(&[], &items);
        let world = &mut game.mission.world;
        world.set_initial_charge(ids[3], 100).unwrap();
        (game, ids[0])
    };
    let choose_in = |game: &mut Session, panel: &str, text: &str| {
        let list = current(game, Language::En).unwrap();
        let mut rows = list.rows.iter();
        let row = rows.find(|row| row.cells.iter().any(|cell| cell.starts_with(text)));
        let row = row.unwrap_or_else(|| panic!("{text}: {:?}", list.rows)).id;
        game.begin(panel, row, Deed::Act('.')).unwrap();
    };
    let choose = |game: &mut Session, text: &str| choose_in(game, PANEL.id, text);
    let (mut game, cooker) = start();
    apply(&mut game, cooker, "multicooker");
    choose(&mut game, "Start crafting");
    assert_eq!(title(&game), "Choose desired recipe:");
    choose(&mut game, "cooked meat (65 charges)");
    assert_eq!(title(&game), "Choose batch count:");
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.iter().filter(|row| row.enabled).count(), 2);
    choose(&mut game, "1 batches");
    let hums = "The multi cooker begins to hum.";
    assert_eq!(told(&game, Language::En)[0], hums);
    let hums = "멀티쿠커이(가) 웅웅거리기 시작합니다.";
    assert_eq!(told(&game, Language::Ko)[0], hums);

    apply(&mut game, cooker, "multicooker");
    shows(&game, "cooked meat: 15 min left");
    choose(&mut game, "Stop crafting");
    assert_eq!(title(&game), "Really stop?");
    // Like every `query_yn` it starts on No, and Y or a click answers at once.
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows[1].selected);
    assert_eq!(list.escape, Some("No"));
    for no in [Input::Enter, Input::Esc, Input::Char('n')] {
        let mut copy = reload(&game);
        Table::new(&copy).press(no, &mut copy);
        assert!(copy.panel().is_none(), "{no:?}");
        apply(&mut copy, cooker, "multicooker");
        shows(&copy, "cooked meat: 15 min left");
    }
    let mut key = reload(&game);
    Table::new(&key).press(Input::Char('y'), &mut key);
    let mut click = reload(&game);
    let yes = list.rows[0].command.clone();
    Table::new(&click).done(yes, &mut click);
    assert_same(&key, &click, "stopped by a key and by a click");
    apply(&mut key, cooker, "multicooker");
    let list = current(&key, Language::En).unwrap();
    let left = |row: &crate::view::panels::PanelRow| row.cells[0].contains("Stop crafting");
    assert!(!list.rows.iter().any(left));
    game.open_panel("wait").unwrap();
    if current(&game, Language::En).unwrap().rows.len() == 2 {
        choose_in(&mut game, "wait", "w");
    }
    choose_in(&mut game, "wait", "1 hour");
    assert_same(&reload(&game), &game, "cooked");
    apply(&mut game, cooker, "multicooker");
    choose(&mut game, "Remove Product");
    let got = "You got the cooked meat from the multi cooker.";
    assert_eq!(told(&game, Language::En)[0], got);
    let (mut again, _) = start();
    again.replay(game.commands()).unwrap();
    assert_same(&again, &game, "replayed");
}

fn cooker_vision(effect: &str, seed: u64, powered: bool, expected: &str) -> Session<'static> {
    let (data, maps) = crate::client::tests::checkout();
    let mut raw = serde_json::json!({"turn":43200,"player":{
        "name":"Sam","str_max":8,"dex_max":8,"per_max":8,"int_max":8,"stamina":8000,
        "effects":{(effect):{"12":{"eff_type":effect,"bp":"num_bp","duration":600,"intensity":1}}},
        "worn":[{"typeid":"rucksack"}],"inv":[{"typeid":"multi_cooker"}]
    }});
    if powered {
        raw["player"]["inv"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "typeid":"medium_battery_cell","charges":100
            }));
    }
    let save = crt_core::BnSave::parse(&format!("# version 30\n{raw}"), data).unwrap();
    let start = crate::mission::Start {
        campaign: true,
        seed: Some(seed),
        bn_import: Some(&save),
        ..Default::default()
    };
    let mut mission = start.prepare(data, Some(maps)).unwrap();
    let setup = crate::compat::Options::default()
        .setup(data, None, Some(save))
        .unwrap();
    crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
    mission.activate_start().unwrap();
    let mut game = Session::new(mission);
    let world = &game.mission.world;
    let item = world
        .instances()
        .find(|i| world.item_id(i.kind) == "multi_cooker")
        .unwrap()
        .id;
    assert!(world.native_modifier_active(effect));
    assert_eq!(
        world.cooker_state(item),
        Some(crt_core::CookerState::Idle { ready: powered })
    );
    let before = game.mission.world.elapsed_moves();
    apply(&mut game, item, "multicooker");
    assert_eq!(game.mission.world.elapsed_moves() - before, 200);
    assert!(!game.commands().is_empty());
    let messages = told(&game, Language::En);
    if powered {
        assert_eq!(title(&game), expected);
    } else {
        assert!(
            messages.iter().any(|m| m.contains(expected)),
            "{item} {seed} {messages:?}"
        );
    }
    assert_same(&reload(&game), &game, "cooker vision");
    if powered {
        let mut menu = reload(&game);
        let mut table = Table::new(&game);
        table.press(Input::Enter, &mut menu);
        assert_eq!(title(&menu), "Choose desired recipe:");
        assert_eq!(menu.mission.world.elapsed_moves() - before, 200);
        // Leave both the cooker page and the list of tools. A replay opens
        // neither, even though the time spent at the screen was committed.
        table.press(Input::Esc, &mut game);
        assert!(game.panel().is_some());
        table.press(Input::Esc, &mut game);
        assert!(game.panel().is_none());
        assert_eq!(game.mission.world.elapsed_moves() - before, 200);
    }
    let mut replay = Session::new(game.initial.clone());
    replay.replay(game.commands()).unwrap();
    assert_same(&replay, &game, "replayed cooker vision");
    game
}

/// The flat cell check follows the two seconds spent looking at the screen.
/// Import a visual effect and try both a message and a clear screen.
#[test]
fn seeing_things_delays_the_cooker_before_the_battery_check() {
    cooker_vision("visuals", 42, false, "gaze long");
    cooker_vision("visuals", 4, false, "Batteries are low.");
}

/// Even a clear screen costs time. Opening the charged cooker and backing
/// out must record that time once, through both a reload and a replay.
#[test]
fn a_clear_cooker_screen_opens_the_menu_after_the_delay() {
    cooker_vision("visuals", 4, true, "Choose option:");
}

/// BN can send a single imaginary cooker running. Check the flight timer
/// and the first step after activating the tool during a trip.
#[test]
fn a_hallucinated_cooker_can_run_away() {
    let game = cooker_vision("hallu", 40, false, "runs away");
    let world = &game.mission.world;
    let phantoms: Vec<_> = world
        .monsters()
        .iter()
        .filter(|m| m.is_hallucination())
        .collect();
    assert_eq!(phantoms.len(), 1);
    assert_eq!(phantoms[0].kind.id(), "mon_hallu_multicooker");
    assert_eq!(phantoms[0].retreat_until(), Some(10_100));
    let (here, there) = (world.player(), phantoms[0].position);
    assert!(here.x.abs_diff(there.x).max(here.y.abs_diff(there.y)) > 1);
}

/// Other cookers surround the survivor. Import seed 2 and verify that
/// the neighbors are phantoms and never inherit the solitary one's flight.
#[test]
fn several_hallucinated_cookers_stand_their_ground() {
    let game = cooker_vision("visuals", 2, false, "surrounded");
    let phantoms: Vec<_> = game
        .mission
        .world
        .monsters()
        .iter()
        .filter(|m| m.kind.id() == "mon_hallu_multicooker")
        .collect();
    assert!(phantoms.len() > 1);
    assert!(phantoms
        .iter()
        .all(|m| m.is_hallucination() && m.retreat_until().is_none()));
}
