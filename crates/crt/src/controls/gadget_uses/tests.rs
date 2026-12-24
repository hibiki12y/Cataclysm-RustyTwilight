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
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::default(),
        seed: Some(42),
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
    check_frames(&game, said("닦기", "Mop up the spills"));
    act(&mut table, &mut game, row, '.');
    assert_eq!(game.mission.world.field_at(here, FieldKind::Blood), 0);
    check_frames(&game, said("닦아 냈습니다", "You mop up the spill."));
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
    keys(&mut table, &mut game, "\u{1b}\u{1b}");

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
    check_frames(&game, said("빨강", "red"));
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
        said("사다리를 놓았습니다", "You set down the ladder."),
    );
    let resumed = reload(&game);
    assert_eq!(
        resumed
            .mission
            .world
            .map()
            .at(at)
            .unwrap()
            .furniture
            .map(|f| f.id.clone()),
        game.mission
            .world
            .map()
            .at(at)
            .unwrap()
            .furniture
            .map(|f| f.id.clone())
    );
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
    check_frames(&game, said("안전핀을 뽑았습니다", "You pull the pin"));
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
    check_frames(&game, said("딸깍", "Click."));
    assert_same(&game, &reload(&game), "signalled");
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
    check_frames(
        &game,
        said("무선 자동차를 켭니다", "You turn on the RC car."),
    );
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
    check_frames(&game, said("실었습니다", "You armed your RC car"));
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    open(&mut table, &mut game);
    act(&mut table, &mut game, row, 'u');
    assert!(game.mission.world.rc_car_payload(car).is_empty());
    assert!(game.mission.world.instance(bomb).is_some());
    check_frames(&game, said("떼어 냅니다", "You disarmed your RC car."));
    replayed(&game, start().0);
}

/// A riot robot cuffs an unarmed survivor in waited turns. The cuffs cannot be
/// dropped or swapped, shock on a step, say so when used, and survive a save.
#[test]
fn a_riot_robot_puts_on_live_handcuffs() {
    let start = || {
        let (mut game, ids) = game(&["baton"]);
        let (at, _) = neighbour(&game, |world, at| {
            world.spawn_monster(at, "mon_riotbot").is_ok()
        });
        game.mission.world.spawn_monster(at, "mon_riotbot").unwrap();
        (game, ids[0])
    };
    let (mut game, baton) = start();
    let mut table = Table::new(&game);
    for _ in 0..200 {
        if game.mission.world.cuffs_locked().is_some() {
            break;
        }
        keys(&mut table, &mut game, ".");
    }
    let cuffs = game.mission.world.cuffs_locked().expect("cuffed");
    let remaining = game.mission.world.cuffs_state(cuffs).unwrap().remaining;
    assert!(remaining >= 2998, "{remaining}");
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
    check_frames(&game, said("전기가 옵니다", "Ouch, the cuffs"));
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
