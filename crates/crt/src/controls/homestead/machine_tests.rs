//! The machines, the sign, the switch and the curtains, used with keys: the
//! list of work (`'`), its amount and text fields, and the open and close keys.

use crt_core::{work::Target, Calendar, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

use crate::{
    client::tests::{assert_same, checkout},
    controls::{
        panels::tests::{frames, replayed},
        Session,
    },
    mission::Mission,
};

const HOME: Point = Point { x: 2, y: 2 };
const ATM: Point = Point { x: 1, y: 1 };
const VENDING: Point = Point { x: 2, y: 1 };
const CONSOLE: Point = Point { x: 3, y: 1 };
const SIGN: Point = Point { x: 1, y: 2 };
const SLOTS: Point = Point { x: 1, y: 3 };
const SWITCH: Point = Point { x: 2, y: 3 };
const PUMP: Point = Point { x: 3, y: 3 };

/// The survivor among all of them, with a marker, a can and money in the bank.
fn room() -> Session<'static> {
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".......", ".AVC...", ".P.....", ".KSG.T.", "......."],
        "fill_ter": "t_floor",
        "terrain": {
            "A": "t_atm", "K": "t_slot_machine",
            "G": "t_gas_pump", "T": "t_gas_tank",
        },
        "furniture": {
            "V": "f_vending_c", "C": "f_aut_gas_console", "P": "f_sign",
            "S": "f_light_switch",
        },
        "place_item": [
            {"item": "gasoline", "x": 5, "y": 3, "repeat": 40},
            {"item": "chocolate", "x": 2, "y": 1},
        ],
    }))
    .unwrap();
    let map = spec.build_populated(data, 1).unwrap();
    let mut world = World::from_frontier(map, 1, HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    for id in ["permanent_marker", "jerrycan"] {
        world
            .give_starting_item(data.item_kind(id).unwrap())
            .unwrap();
    }
    world.set_bank_balance(1_000_000).unwrap();
    session(world)
}

fn session(world: World<'static>) -> Session<'static> {
    let (data, _) = checkout();
    let mut mission = Mission::valley(data, 42, None, None, Default::default()).unwrap();
    mission.world = world;
    Session::new(mission)
}

fn keys(game: &mut Session, keys: &str) {
    for key in keys.chars() {
        let result = game.key(key);
        assert!(result.is_ok(), "{key:?} of {keys:?}: {result:?}");
    }
}

/// Open the list, go down to the line of this job and press Enter on it.
fn work(game: &mut Session, job: &str, at: Point, pick: &str) {
    let id = game
        .mission
        .world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == job && o.order.target == Target::Square(at) && o.order.pick == pick)
        .unwrap_or_else(|| panic!("no {job} {pick}"))
        .row();
    keys(game, "'");
    for frame in frames(game) {
        assert!(!frame.is_empty());
    }
    keys(game, &"j".repeat(100));
    for _ in 0..100 {
        if game.panel().unwrap().row == Some(id) {
            keys(game, ".");
            return;
        }
        keys(game, "k");
    }
    panic!("the list has no line for {job} {pick}");
}

/// Replace what the open field offers with this text and confirm it.
fn answer(game: &mut Session, text: &str) {
    let old = game.text_field().expect("a field").text.clone();
    keys(game, &"\u{8}".repeat(old.chars().count()));
    for frame in frames(game) {
        assert!(!frame.is_empty());
    }
    keys(game, text);
    keys(game, "\n");
}

fn close(game: &mut Session) {
    while game.panel().is_some() {
        keys(game, "\u{1b}");
    }
}

fn furniture<'a>(game: &'a Session, at: Point) -> &'a str {
    &game
        .mission
        .world
        .map()
        .at(at)
        .unwrap()
        .furniture
        .unwrap()
        .id
}

/// What: a card is bought and charged at the ATM, pays for a snack and for
/// fuel, and the pump fills the can. Why: each must be reachable with keys
/// alone, with its amount field, and replay to the same game. How: one visit
/// to the whole room.
#[test]
fn money_is_spent_with_keys() {
    let mut game = room();
    let floor = Point { x: 3, y: 2 };
    let world = &mut game.mission.world;
    let glass = world.place_single_by_id(floor, "glass").unwrap();
    game.initial = game.mission.clone();
    work(&mut game, "atm", ATM, "purchase");
    close(&mut game);
    work(&mut game, "atm", ATM, "withdraw_card");
    answer(&mut game, "5000");
    close(&mut game);
    assert_eq!(game.mission.world.cash_card_balance(), 5_000);

    let snack = game
        .mission
        .world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "vending")
        .expect("stock");
    work(&mut game, "vending", VENDING, &snack.order.pick);
    close(&mut game);
    let card = game.mission.world.cash_card_balance();
    assert!(card < 5_000, "{card}");

    work(&mut game, "pay_gas", CONSOLE, "buy/1");
    answer(&mut game, "2");
    close(&mut game);
    assert_eq!(game.mission.world.cash_card_balance(), card - 2_800);

    let can = game
        .mission
        .world
        .nearby_offers()
        .into_iter()
        .find(|o| o.job.id == "gas_pump" && o.order.pick != glass.to_string())
        .expect("a can");
    let fuel = |game: &Session| {
        let world = &game.mission.world;
        world
            .instances()
            .filter(|it| it.position == Some(PUMP))
            .map(|it| u32::from(world.pack_charges(it.id).unwrap_or(it.count)))
            .sum::<u32>()
    };
    let held = fuel(&game);
    assert_eq!(held, 2_000);
    // BN `handle_liquid` with a radius of 1 lists the glass on the floor
    // too, with no lid.
    work(&mut game, "gas_pump", PUMP, &glass.to_string());
    close(&mut game);
    assert!(game.mission.world.contents(glass).is_some());
    let left = fuel(&game);
    assert!(0 < left && left < held);
    work(&mut game, "gas_pump", PUMP, &can.order.pick);
    close(&mut game);
    assert!(fuel(&game) < left);

    work(&mut game, "slot_machine", SLOTS, "");
    close(&mut game);
    assert_same(&replayed(&game), &game, "money");
}

/// A room whose window with curtains is east of the survivor. BN opens it
/// only from inside, away from every square without a roof.
fn parlor() -> Session<'static> {
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["wwww", "w..c", "wwww"],
        "fill_ter": "t_floor",
        "terrain": {"w": "t_wall", "c": "t_curtains"},
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    session(world)
}

/// What: the switch lights its lamp and a typed text stands on the sign. Why:
/// both need only keys, and the text needs its field. How: two lines of the
/// list of work.
#[test]
fn switch_and_sign_answer_to_keys() {
    let mut game = room();
    work(&mut game, "light_switch", SWITCH, "");
    close(&mut game);
    assert_eq!(furniture(&game, SWITCH), "f_light_switch_on");

    work(&mut game, "write_sign", SIGN, "");
    answer(&mut game, "북쪽은 위험");
    close(&mut game);
    assert_eq!(game.mission.world.written_sign(SIGN), Some("북쪽은 위험"));
    assert_same(&replayed(&game), &game, "interior");
}

/// What: curtains open and close with `o` and `c`. Why: BN uses the same
/// commands as for doors, so they need no rule of their own.
#[test]
fn curtains_open_and_close_with_the_door_keys() {
    let mut game = parlor();
    let terrain = |game: &Session| {
        let cell = game.mission.world.map().at(Point { x: 3, y: 1 });
        cell.unwrap().terrain.id.clone()
    };
    keys(&mut game, "o6");
    assert_eq!(terrain(&game), "t_window_domestic");
    keys(&mut game, "c6");
    assert_eq!(terrain(&game), "t_curtains");
    assert_same(&replayed(&game), &game, "curtains");
}
