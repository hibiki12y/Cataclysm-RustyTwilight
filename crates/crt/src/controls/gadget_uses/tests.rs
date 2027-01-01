//! The tool uses through the real keys and commands of a client, with a save
//! in the middle and a replay of the history.

use crt_core::{Direction, FieldKind, Point, Survivor, World};
use serde_json::json;
use unicode_width::UnicodeWidthStr;

use crate::{
    checkpoint,
    client::{
        tests::{assert_same, checkout, encode, Table},
        Command,
    },
    controls::{panels::SELECT, uses::PANEL, Session},
    mission::{CampaignRules, Start},
    view::{panels::current, Language, View},
};

/// A new campaign with these items in the bag.
fn game(items: &[&str]) -> (Session<'static>, Vec<u64>) {
    game_at(None, items)
}

fn game_at(hour: Option<u8>, items: &[&str]) -> (Session<'static>, Vec<u64>) {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
        clock: crate::mission::ClockStart {
            hour,
            ..Default::default()
        },
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let ids = items.iter().map(|id| give(&mut game, id)).collect();
    (game, ids)
}

fn give(game: &mut Session, id: &str) -> u64 {
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind(id).unwrap();
    world.give_starting_item(kind).unwrap()
}

/// A cell with `charges` in the bag.
fn cell(game: &mut Session, id: &str, charges: u32) -> u64 {
    let cell = give(game, id);
    game.mission
        .world
        .set_initial_charge(cell, charges)
        .unwrap();
    cell
}

fn row_of(game: &Session, item: u64, action: &str) -> u64 {
    let uses = game.mission.world.item_uses();
    let found = uses
        .iter()
        .find(|it| it.item == item && it.action.action == action);
    super::super::uses::row(found.unwrap_or_else(|| panic!("no {action} row"))).unwrap()
}

fn send(table: &mut Table, command: serde_json::Value, game: &mut Session<'static>) {
    let command: Command = serde_json::from_value(command).unwrap();
    table.done(command, game);
}

fn open(table: &mut Table, game: &mut Session<'static>) {
    game.open_panel(PANEL.id).unwrap();
    *table = Table::new(game);
}

fn act(table: &mut Table, game: &mut Session<'static>, row: u64, action: char) {
    send(
        table,
        json!({"cmd": "choose", "panel": "use-item", "row": row, "action": action.to_string()}),
        game,
    );
}

fn keys(table: &mut Table, game: &mut Session<'static>, keys: &str) {
    for key in keys.chars() {
        send(table, json!({"cmd": "key", "key": key.to_string()}), game);
    }
}

/// Type `text` into the open field and confirm it.
fn type_text(table: &mut Table, game: &mut Session<'static>, text: &str) {
    send(table, json!({"cmd": "text", "text": text}), game);
    keys(table, game, "\n");
}

/// The first row of the page that is open.
fn first_row(game: &Session) -> u64 {
    current(game, Language::En).unwrap().rows[0].id
}

fn page_row(game: &Session, shown: &str) -> u64 {
    let list = current(game, Language::En).unwrap();
    let found = list
        .rows
        .iter()
        .find(|r| r.cells.iter().any(|c| c == shown));
    found
        .unwrap_or_else(|| panic!("no row {shown}: {:?}", list.rows))
        .id
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

fn replayed(game: &Session, mut start: Session<'static>) {
    start.replay(game.commands()).unwrap();
    assert_eq!(
        serde_json::to_value(start.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
}

/// Every frame in both languages at both sizes fits and holds `shown`.
fn check_frames(game: &Session, shown: impl Fn(Language) -> Vec<String>) {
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
            let packed = |text: &str| text.split_whitespace().collect::<String>();
            for text in shown(language) {
                assert!(packed(&frame).contains(&packed(&text)), "{text}\n{frame}");
            }
        }
    }
}

fn said(ko: &'static str, en: &'static str) -> impl Fn(Language) -> Vec<String> {
    move |language| vec![language.text(ko, en).to_owned()]
}

/// A free square next to the survivor, and the key that points to it.
fn beside(world: &World) -> (Point, char) {
    let player = world.player();
    [
        (Direction::East, '6'),
        (Direction::West, '4'),
        (Direction::North, '8'),
        (Direction::South, '2'),
    ]
    .into_iter()
    .find_map(|(way, key)| {
        let at = player.neighbor(way)?;
        let cell = world.map().at(at)?;
        (cell.furniture.is_none() && cell.move_cost().is_some() && world.vehicle_at(at).is_none())
            .then_some((at, key))
    })
    .expect("a free square")
}

/// The key and the square of a neighbour where `fits` succeeds.
fn neighbour(game: &Session, fits: impl Fn(&mut World, Point) -> bool) -> (Point, char) {
    let player = game.mission.world.player();
    [
        (Direction::East, '6'),
        (Direction::West, '4'),
        (Direction::North, '8'),
        (Direction::South, '2'),
    ]
    .into_iter()
    .find_map(|(way, key)| {
        let at = player.neighbor(way)?;
        fits(&mut game.mission.world.clone(), at).then_some((at, key))
    })
    .expect("a fitting square")
}

/// What: no page of this file has the row number of a page of `tool_uses`,
/// and each row reads back as its page. Why: both share one panel, and a row
/// that `tool_uses` owns never comes here, so the card page could not be used.
/// How: make a row of every page and ask both files.
#[test]
fn page_rows_belong_to_this_file_alone() {
    for (number, page) in super::PAGES {
        let row = super::Key::new(page, 77, 5).unwrap().row();
        assert_eq!(row >> super::PAGE_SHIFT, number);
        assert!(!super::super::tool_uses::owns(row), "{page:?}");
        let key = super::Key::read(row).unwrap();
        assert_eq!((key.page, key.tool, key.payload), (page, 77, 5));
    }
}

/// The mop takes the blood on the floor and refuses a clean floor with BN's
/// words, without a change. Both survive a save, and the history replays.
#[test]
fn a_mop_cleans_the_floor_from_the_use_menu() {
    let start = || {
        let (mut game, ids) = game(&["mop"]);
        let here = game.mission.world.player();
        let world = &mut game.mission.world;
        world.place_field(here, FieldKind::Blood.id(), 1).unwrap();
        (game, ids[0])
    };
    let (mut game, mop) = start();
    let here = game.mission.world.player();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, mop, "MOP");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("걸레질", "Mop up the spills"));
    act(&mut table, &mut game, row, '.');
    assert_eq!(game.mission.world.field_at(here, FieldKind::Blood), 0);
    check_frames(&game, said("액체를 닦아냅니다", "You mop up the spill."));
    assert_same(&game, &reload(&game), "mopped");
    let before = encode(&game);
    assert!(game.pick(PANEL.id, row, '.').is_err());
    assert_eq!(game.mission.world.field_at(here, FieldKind::Blood), 0);
    check_frames(&game, said("닦을 것이 없습니다", "nothing to mop"));
    assert!(reload(&game).commands() == game.commands() && !before.is_empty());
    replayed(&game, start().0);
}

/// A marker writes on a chosen square and puts a label and a note on an item.
/// The look screen shows the writing, the lists show the label.
#[test]
fn a_marker_writes_on_the_floor_and_on_an_item() {
    let start = || {
        let (game, ids) = game(&["permanent_marker", "crowbar"]);
        (game, ids[0], ids[1])
    };
    let (mut game, marker, crowbar) = start();
    let (at, way) = beside(&game.mission.world);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, marker, "inscribe");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("i 물건에", "i on an item"));
    act(&mut table, &mut game, row, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    assert!(game.panel().unwrap().cursor.is_none());
    check_frames(&game, said("바닥에 쓰기", "Write on the floor"));
    let ink = first_row(&game);
    act(&mut table, &mut game, ink, '.');
    type_text(&mut table, &mut game, "SAFE");
    let mark = game.mission.world.tile_mark(at).unwrap();
    assert_eq!(mark.text.as_deref(), Some("SAFE"));
    check_frames(
        &game,
        said("바닥에 글을 썼습니다", "You write on the floor."),
    );
    let mut game = reload(&game);
    keys(&mut table, &mut game, &format!("`{way}."));
    check_frames(&game, said("SAFE", "SAFE"));
    keys(&mut table, &mut game, "\u{1b}");

    open(&mut table, &mut game);
    act(&mut table, &mut game, row, 'i');
    let target = page_row(&game, "crowbar");
    act(&mut table, &mut game, target, '.');
    type_text(&mut table, &mut game, "Mine");
    assert_eq!(game.mission.world.item_inscription(crowbar), Some("Mine"));
    act(&mut table, &mut game, target, 'n');
    type_text(&mut table, &mut game, "for doors");
    assert_eq!(
        game.mission.world.item_state(crowbar).unwrap().note(),
        Some("for doors")
    );
    check_frames(&game, said("for doors", "for doors"));
    assert_same(&game, &reload(&game), "inscribed");
    replayed(&game, start().0);
}

/// A spray can paints a chosen square in the chosen colour.
#[test]
fn a_spray_can_paints_a_chosen_square() {
    let start = || game(&["spray_can"]);
    let (mut game, ids) = start();
    let (at, way) = beside(&game.mission.world);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, ids[0], "paint_stuff");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("칠하기", "Paint"));
    act(&mut table, &mut game, row, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    check_frames(&game, said("빨간색", "red"));
    let red = page_row(&game, "red");
    act(&mut table, &mut game, red, '.');
    let mark = game.mission.world.tile_mark(at).unwrap();
    assert_eq!(mark.paint.as_deref(), Some("red"));
    check_frames(&game, said("바닥을 칠했습니다", "You paint the floor."));
    assert_same(&game, &reload(&game), "painted");
    replayed(&game, start().0);
}

/// A stepladder is set down on the chosen empty square and leaves the bag.
#[test]
fn a_ladder_is_set_down_from_the_use_menu() {
    let start = || game(&["stepladder"]);
    let (mut game, ids) = start();
    let (at, way) = neighbour(&game, |world, at| world.place_ladder(ids[0], at).is_ok());
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, ids[0], "LADDER");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("사다리 놓기", "Set down"));
    act(&mut table, &mut game, row, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    assert!(game.mission.world.instance(ids[0]).is_none());
    let furniture = game
        .mission
        .world
        .map()
        .at(at)
        .unwrap()
        .furniture
        .unwrap()
        .id
        .clone();
    assert_eq!(furniture, "f_ladder");
    check_frames(
        &game,
        said("사다리를 설치했습니다", "You set down the ladder."),
    );
    assert_same(&game, &reload(&game), "set down");
    replayed(&game, start().0);
}

/// A smoke bomb is armed from the menu. Its pin burns for five seconds, also
/// across a save, and then the smoke comes out.
#[test]
fn a_smoke_bomb_is_armed_and_goes_off() {
    let start = || game(&["smokebomb"]);
    let (mut game, ids) = start();
    let here = game.mission.world.player();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, ids[0], "countdown");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("안전핀 뽑기", "Arm grenade"));
    act(&mut table, &mut game, row, '.');
    check_frames(&game, said("핀을 뽑았다.", "You pull the pin"));
    keys(&mut table, &mut game, "\u{1b}..");
    assert_eq!(
        game.mission
            .world
            .item_id(game.mission.world.instance(ids[0]).unwrap().kind),
        "smokebomb"
    );
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    keys(&mut table, &mut game, "........");
    let world = &game.mission.world;
    assert_eq!(
        world.item_id(world.instance(ids[0]).unwrap().kind),
        "smokebomb_act"
    );
    assert!(world.field_at(here, FieldKind::Smoke) > 0);
    replayed(&game, start().0);
}

/// A radio mod goes onto a lantern from the menu, and the green button of the
/// remote control then switches the lantern on. A carried bomb of a channel
/// stops the button of that channel.
#[test]
fn a_radio_mod_and_a_button_of_the_remote_control() {
    let start = || {
        let (mut game, ids) = game(&[
            "radio_mod",
            "electric_lantern",
            "radiocontrol",
            "radio_mod",
            "smokebomb",
        ]);
        cell(&mut game, "light_battery_cell", 50);
        (game, ids)
    };
    let (mut game, ids) = start();
    let [first, lantern, remote, second, bomb] = ids[..] else {
        unreachable!()
    };
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, first, "RADIO_MOD");
    act(&mut table, &mut game, row, '.');
    check_frames(&game, said("개조할 물건", "Modify which item?"));
    let target = page_row(&game, "electric lantern (off)");
    act(&mut table, &mut game, target, '3');
    check_frames(&game, said("무선 장치를 달았습니다", "radio mod"));
    open(&mut table, &mut game);
    let row = row_of(&game, second, "RADIO_MOD");
    act(&mut table, &mut game, row, '.');
    let target = page_row(&game, "smoke bomb");
    act(&mut table, &mut game, target, '1');

    let mut game = reload(&game);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, remote, "RADIOCONTROL");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("1·2·3 신호", "1-3 send a signal"));
    let before = game.mission.world.elapsed_moves();
    assert!(game.pick(PANEL.id, row, '1').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    check_frames(&game, said("폭탄이 터집니다", "Your bomb would explode."));
    act(&mut table, &mut game, row, '3');
    let world = &game.mission.world;
    assert_eq!(
        world.item_id(world.instance(lantern).unwrap().kind),
        "electric_lantern_on"
    );
    assert!(world.elapsed_moves() >= before + 200);
    assert_eq!(
        world.item_id(world.instance(bomb).unwrap().kind),
        "smokebomb"
    );
    check_frames(&game, said("찰칵", "Click."));
    assert_same(&game, &reload(&game), "signalled");
    replayed(&game, start().0);
}

/// The artificial womb of the cloning vat takes a radio mod, so a signal of
/// the remote control releases what grows in it.
#[test]
fn a_signal_releases_the_creature_of_a_womb_with_a_radio_mod() {
    let start = || {
        let (data, maps) = checkout();
        // `ROBOT_DEPLOY` runs in native-imported campaigns with nearby map
        // data, where `mission.rs` enables `native_robot_items`.
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "crt-womb-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
        let raw = json!({"turn": 43200, "player": {
            "name": "Tester", "abs_pos": [5, 5, 0],
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8,
            "stamina": 8000, "worn": [{"typeid": "backpack"}]
        }});
        let path = dir.join("test.sav");
        std::fs::write(&path, format!("# version 30\n{raw}")).unwrap();
        let overmap = json!({"layers": vec![json!([["field", 32400]]); 21]});
        std::fs::write(dir.join("o.0.0"), format!("# version 30\n{overmap}")).unwrap();
        let map = json!([{"version": 30, "coordinates": [0, 0, 0], "terrain": [["t_floor", 144]]}]);
        std::fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
        let save = crt_core::BnSave::load_world(&path, data);
        std::fs::remove_dir_all(dir).unwrap();
        let save = save.unwrap();
        let start = Start {
            campaign: true,
            campaign_rules: CampaignRules::default(),
            seed: Some(42),
            bn_import: Some(&save),
            ..Default::default()
        };
        let mut mission = start.prepare(data, Some(maps)).unwrap();
        let setup = crate::compat::Options::default()
            .setup(data, None, Some(save))
            .unwrap();
        crate::compat::activate(&mut mission, data, setup, &[]).unwrap();
        mission.activate_start().unwrap();
        let mut session = Session::new(mission);
        let ids: Vec<u64> = ["radio_mod", "embryo", "radiocontrol"]
            .into_iter()
            .map(|id| give(&mut session, id))
            .collect();
        cell(&mut session, "light_battery_cell", 50);
        session
            .mission
            .world
            .update_item_state(ids[1], |state| {
                state
                    .vars
                    .insert("place_monster_override".into(), "mon_dog".into());
            })
            .unwrap();
        (session, ids)
    };
    let (mut game, ids) = start();
    let [radio, womb, remote] = ids[..] else {
        unreachable!()
    };
    let before = game.mission.world.zombies().len();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, radio, "RADIO_MOD");
    act(&mut table, &mut game, row, '.');
    let target = page_row(&game, "artificial womb");
    act(&mut table, &mut game, target, '2');
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, remote, "RADIOCONTROL");
    act(&mut table, &mut game, row, SELECT);
    act(&mut table, &mut game, row, '2');
    assert!(game.mission.world.instance(womb).is_none());
    assert_eq!(game.mission.world.zombies().len(), before + 1);
    assert_same(&game, &reload(&game), "released");
    replayed(&game, start().0);
}

/// An RC car is switched on, set down and taken under control. The movement
/// keys then move the car and not the survivor, also after a save, until the
/// control stops.
#[test]
fn the_movement_keys_drive_an_rc_car() {
    let start = || {
        let (mut game, ids) = game(&["radio_car", "radiocontrol"]);
        cell(&mut game, "light_minus_battery_cell", 50);
        cell(&mut game, "light_battery_cell", 50);
        (game, ids[0], ids[1])
    };
    let (mut game, car, remote) = start();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, car, "RADIOCAR");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("l 폭탄 싣기", "l loads a bomb"));
    act(&mut table, &mut game, row, '.');
    check_frames(&game, said("RC카를 켭니다", "You turn on the RC car."));
    keys(&mut table, &mut game, "\u{1b}");
    game.replay(&format!(";{car}*1.")).unwrap();
    open(&mut table, &mut game);
    let row = row_of(&game, remote, "RADIOCONTROL");
    act(&mut table, &mut game, row, '.');
    assert!(game.panel().is_none());
    assert_eq!(game.mission.world.rc_car_controlled(), Some(car));
    check_frames(&game, said("이동키가 자동차를", "Movement keys drive it."));

    let mut game = reload(&game);
    let mut table = Table::new(&game);
    let here = game.mission.world.player();
    let at = |game: &Session| game.mission.world.instance(car).unwrap().position.unwrap();
    let from = at(&game);
    let before = game.mission.world.elapsed_moves();
    for way in ["6", "4", "8", "2"] {
        keys(&mut table, &mut game, way);
        if at(&game) != from {
            break;
        }
    }
    assert_ne!(at(&game), from, "the car moved");
    assert_eq!(game.mission.world.player(), here, "the survivor stayed");
    assert!(game.mission.world.elapsed_moves() > before);

    open(&mut table, &mut game);
    let row = row_of(&game, remote, "RADIOCONTROL");
    act(&mut table, &mut game, row, '.');
    assert_eq!(game.mission.world.rc_controller(), None);
    check_frames(&game, said("조종을 그만둡니다", "You stop controlling"));
    assert_same(&game, &reload(&game), "released");
    replayed(&game, start().0);
}

/// A bomb is put on the car from the menu and taken off again.
#[test]
fn a_bomb_goes_onto_the_rc_car_and_off_again() {
    let start = || game(&["radio_car", "grenade", "radio_mod"]);
    let (mut game, ids) = start();
    let (car, bomb, mods) = (ids[0], ids[1], ids[2]);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, mods, "RADIO_MOD");
    act(&mut table, &mut game, row, '.');
    let target = page_row(&game, "grenade");
    act(&mut table, &mut game, target, '1');
    open(&mut table, &mut game);
    let row = row_of(&game, car, "RADIOCAR");
    act(&mut table, &mut game, row, 'l');
    let target = page_row(&game, "grenade");
    act(&mut table, &mut game, target, '.');
    assert_eq!(game.mission.world.rc_car_payload(car), [bomb]);
    check_frames(&game, said("장착합니다", "You armed your RC car"));
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    act(&mut table, &mut game, row, 'u');
    assert!(game.mission.world.rc_car_payload(car).is_empty());
    assert!(game.mission.world.instance(bomb).is_some());
    check_frames(
        &game,
        said("RC카를 무장해제시킵니다", "You disarmed your RC car."),
    );
    replayed(&game, start().0);
}

/// Resisting the order brings tear gas instead of cuffs.
#[test]
fn resisting_a_riot_robot_brings_tear_gas() {
    let (mut game, _) = game(&[]);
    let (at, _) = neighbour(&game, |world, at| {
        world.spawn_monster(at, "mon_riotbot").is_ok()
    });
    game.mission.world.spawn_monster(at, "mon_riotbot").unwrap();
    let mut table = Table::new(&game);
    for _ in 0..200 {
        if game.mission.world.arrest_question().is_some() {
            break;
        }
        keys(&mut table, &mut game, ".");
    }
    assert!(game.mission.world.arrest_question().is_some());
    game.pick("arrest-order", 2, '.').unwrap();
    assert!(game.mission.world.arrest_question().is_none());
    assert!(game.mission.world.cuffs_locked().is_none());
    let here = game.mission.world.player();
    assert!(game.mission.world.field_at(here, FieldKind::TearGas) > 0);
    check_frames(&game, said("최루 가스", "sprays tear gas"));
}

/// A riot robot cuffs an unarmed survivor in waited turns. The cuffs cannot be
/// dropped or swapped, shock on a step, say so when used, and survive a save.
/// It is midnight, because by day a zombie sees the survivor through a window
/// and kills them before the cuffs open.
#[test]
fn a_riot_robot_puts_on_live_handcuffs() {
    let start = || {
        let (mut game, ids) = game_at(Some(0), &["baton"]);
        let (at, _) = neighbour(&game, |world, at| {
            world.spawn_monster(at, "mon_riotbot").is_ok()
        });
        game.mission.world.spawn_monster(at, "mon_riotbot").unwrap();
        (game, ids[0])
    };
    let (mut game, baton) = start();
    let mut table = Table::new(&game);
    for _ in 0..200 {
        if game.mission.world.arrest_question().is_some() {
            break;
        }
        keys(&mut table, &mut game, ".");
    }
    // The order waits over a save, and Enter allows the arrest.
    check_frames(&game, said("수갑을 받으라고", "orders you to be cuffed"));
    let saved = game.mission.world.snapshot().unwrap();
    let mut loaded = start().0;
    loaded
        .mission
        .world
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert!(loaded.mission.world.arrest_question().is_some());
    keys(&mut table, &mut game, ".");
    let cuffs = game.mission.world.cuffs_locked().expect("cuffed");
    let remaining = game.mission.world.cuffs_state(cuffs).unwrap().remaining;
    // Accepting the arrest spends 300 moves (3 s), leaving 2997 of 3000.
    assert!(remaining >= 2997, "{remaining}");
    assert_eq!(
        game.mission.world.gear_change(baton),
        crt_core::Outcome::HandsBusy
    );
    let (mut copy, _) = start();
    copy.replay(game.commands()).unwrap();
    let _ = copy.replay(&format!(";{cuffs}*1."));
    assert_eq!(copy.mission.world.cuffs_locked(), Some(cuffs));

    // A save holds the cuffs. The robot is not of the campaign, so the
    // copy is one that has it too.
    let (mut copy, _) = start();
    let saved = game.mission.world.snapshot().unwrap();
    copy.mission
        .world
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    assert_eq!(copy.mission.world.cuffs_locked(), Some(cuffs));
    assert_eq!(
        copy.mission.world.cuffs_state(cuffs),
        game.mission.world.cuffs_state(cuffs)
    );
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, cuffs, "EHANDCUFFS");
    act(&mut table, &mut game, row, '.');
    check_frames(&game, said("벗을 수 없습니다", "can't take them off"));
    keys(&mut table, &mut game, "\u{1b}");
    let here = game.mission.world.player();
    for way in ["6", "4", "8", "2"] {
        keys(&mut table, &mut game, way);
        if game.mission.world.player() != here {
            break;
        }
    }
    assert_ne!(game.mission.world.player(), here);
    check_frames(&game, said("수갑이 전기충격", "Ouch, the cuffs"));
    assert!(game.mission.world.cuffs_state(cuffs).unwrap().remaining < 2960);
    replayed(&game, start().0);
    // Once the charge is spent the cuffs open and can be taken off.
    game.mission.world.advance_time(3000 * 100).unwrap();
    assert_eq!(game.mission.world.cuffs_locked(), None);
    assert!(matches!(
        game.mission.world.gear_change(cuffs),
        crt_core::Outcome::Stowed(_)
    ));
}

/// The same can paints the things on a square, one charge and 30 moves each,
/// and the inventory tells the colour. It stays over a save and a replay.
#[test]
fn a_spray_can_paints_the_things_on_a_square() {
    let start = || {
        let (mut game, ids) = game(&["spray_can"]);
        let (at, way) = beside(&game.mission.world);
        let world = &mut game.mission.world;
        let crowbar = world.place_single_by_id(at, "crowbar").unwrap();
        (game, ids[0], crowbar, way)
    };
    let (mut game, can, crowbar, way) = start();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, can, "paint_stuff");
    act(&mut table, &mut game, row, SELECT);
    act(&mut table, &mut game, row, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    check_frames(&game, said("물건 칠하기", "Paint items"));
    let listed = current(&game, Language::En).unwrap();
    let blue = listed
        .rows
        .iter()
        .find(|r| r.cells[0] == "Paint items" && r.cells[1] == "blue")
        .unwrap()
        .id;
    act(&mut table, &mut game, blue, '.');
    assert_eq!(game.mission.world.item_tint(crowbar), Some("blue"));
    check_frames(&game, said("물건을 칠했습니다", "You paint the items."));
    assert_same(&game, &reload(&game), "painted things");
    replayed(&game, start().0);
}

/// The genome sampler asks for a square and then for one of two drives, and a
/// flammable arrow is lit from the same menu. Why: neither use had a line in
/// the menu. How: scan a cow, choose the second drive, light the arrow, and
/// compare the result with a save and a replay.
#[test]
fn a_sampler_asks_for_a_drive_and_an_arrow_catches_fire() {
    let start = || {
        let items = ["genome_sampler", "usb_drive", "usb_drive", "flamable_arrow"];
        let (mut game, ids) = game(&items);
        cell(&mut game, "light_battery_cell", 100);
        cell(&mut game, "lighter", 5);
        let (at, way) = neighbour(&game, |world, at| {
            world.spawn_monster(at, "mon_cow").is_ok()
        });
        game.mission.world.spawn_monster(at, "mon_cow").unwrap();
        (game, ids, way)
    };
    let (mut game, ids, way) = start();
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let row = row_of(&game, ids[0], "cloning_syringe");
    act(&mut table, &mut game, row, SELECT);
    check_frames(&game, said("복제 대상 샘플 획득", "Take specimen sample"));
    act(&mut table, &mut game, row, '.');
    let before = game.mission.world.elapsed_moves();
    keys(&mut table, &mut game, &format!("{way}."));
    check_frames(&game, said("어느 장치에", "on which device?"));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let drives = current(&game, Language::En).unwrap().rows;
    assert_eq!(drives.len(), 2);
    act(&mut table, &mut game, drives[1].id, '.');
    assert!(game.mission.world.elapsed_moves() > before);
    // The needle works or it does not; both cost 25 charges and are told.
    let files = |id| game.mission.world.nested(id).count();
    assert_eq!(files(ids[1]), 0);
    let text = if files(ids[2]) == 1 {
        said("샘플을 수집하는데", "gathered a sample")
    } else {
        said("오류음을 내뱉습니다", "emits a loud error beep!")
    };
    check_frames(&game, text);

    open(&mut table, &mut game);
    let row = row_of(&game, ids[3], "ARROW_FLAMABLE");
    act(&mut table, &mut game, row, '.');
    check_frames(&game, said("화살에 불을", "You light the arrow!"));
    assert!(game.mission.world.instance(ids[3]).is_none());
    replayed(&game, start().0);
}

/// An ordinary can goes straight to the layer choices. Cancel without
/// spending a turn, then tint only the foreground through the real use menu.
#[test]
fn ordinary_spray_selects_only_a_layer_and_can_cancel() {
    let start = || game(&["spray_can"]);
    let (mut game, ids) = start();
    let can = ids[0];
    let before = game.mission.world.elapsed_moves();
    let (at, way) = beside(&game.mission.world);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let configure = row_of(&game, can, "paint_stuff_cfg");
    act(&mut table, &mut game, configure, '.');
    check_frames(&game, said("칠할 부분 선택", "Paint Which Layer"));
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.len(), 3);
    assert_eq!(list.rows[0].cells[2], "*");
    keys(&mut table, &mut game, "\u{1b}");
    assert_eq!(
        game.mission.world.painter_layer(can),
        crt_core::PaintLayer::Both
    );
    act(&mut table, &mut game, configure, '.');
    let fg = page_row(&game, "Foreground");
    act(&mut table, &mut game, fg, '.');
    assert_eq!(
        game.mission.world.painter_layer(can),
        crt_core::PaintLayer::Foreground
    );
    assert_eq!(game.mission.world.elapsed_moves(), before);
    open(&mut table, &mut game);
    let paint = row_of(&game, can, "paint_stuff");
    act(&mut table, &mut game, paint, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    let blue = page_row(&game, "blue");
    act(&mut table, &mut game, blue, '.');
    let mark = game.mission.world.tile_mark(at).unwrap();
    assert_eq!(mark.paint_layers(), (Some("blue"), None));
    assert_same(&game, &reload(&game), "painted foreground");
    replayed(&game, start().0);
}

/// A CMHP-9000 can mix a named color. Reopen the picker after a save and
/// verify that the chosen swatch drives the next stroke and its replay.
#[test]
fn painter_restores_the_swatch_menu_and_uses_the_selected_color() {
    let start = || {
        let (mut game, ids) = game(&["super_spray_can"]);
        cell(&mut game, "light_battery_cell", 4);
        (game, ids[0])
    };
    let (mut game, can) = start();
    let (at, way) = beside(&game.mission.world);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    let configure = row_of(&game, can, "paint_stuff_cfg");
    act(&mut table, &mut game, configure, '.');
    check_frames(&game, said("색 변경", "Change Color"));
    let color = page_row(&game, "Change Color");
    act(&mut table, &mut game, color, '.');
    check_frames(&game, said("색 선택", "Choose Color"));
    let red = page_row(&game, "Cataclysm Red");
    act(&mut table, &mut game, red, SELECT);
    let restored = reload(&game);
    assert_same(&game, &restored, "palette");
    game = restored;
    table = Table::new(&game);
    act(&mut table, &mut game, red, '.');
    assert_eq!(game.mission.world.painter_color(can), Some("#622625ff"));
    open(&mut table, &mut game);
    let paint = row_of(&game, can, "paint_stuff");
    act(&mut table, &mut game, paint, '.');
    keys(&mut table, &mut game, &format!("{way}."));
    let chosen = page_row(&game, "Cataclysm Red");
    act(&mut table, &mut game, chosen, '.');
    let mark = game.mission.world.tile_mark(at).unwrap();
    assert_eq!(mark.paint.as_deref(), Some("#622625ff"));
    assert_same(&game, &reload(&game), "mixed color");
    replayed(&game, start().0);
}
