//! Kilns, furnaces, smelters, vats and slot machines from the examine key.
use super::question::{beside, give, tile, title};
use super::*;
use crt_core::{TransferPlace, TransferWhat};

fn put(game: &mut Session, at: Point, item: &str, count: u16) {
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind(item).unwrap();
    world.place_item(at, kind, count).unwrap();
}

fn said(game: &Session, text: &str) -> bool {
    game.visible_messages()
        .any(|(_, m)| m.message.text(Language::En).contains(text))
}

/// What: a kiln tells its state, asks before it burns and gives charcoal after
/// six hours. Why: BN `kiln_empty` and `kiln_full`; CRT showed two bare rows
/// and spent a second on each look. How: examine it empty, with a stone, with
/// logs and a lighter, while it burns and when it is done.
#[test]
fn a_kiln_says_what_it_lacks_and_then_asks() {
    let (mut game, at) = beside("f_kiln_empty");
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "This kiln is empty.  Fill it with wood"));

    put(&mut game, at, "rock", 1);
    examine(&mut game, '6');
    assert!(said(&game, "which can't be made into charcoal!"));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());

    let (mut game, at) = beside("f_kiln_empty");
    put(&mut game, at, "log", 2);
    give(&mut game, "lighter");
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert!(said(&game, "L of material, and is ready to be fired."));
    assert_eq!(title(&game, Language::En), "Fire the kiln?");
    assert_eq!(title(&game, Language::Ko), "가마에 불을 지핍니까?");
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_kiln_full"));
    assert_eq!(game.mission.world.elapsed_moves(), 0);

    let commands = game.commands().len();
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "It will finish burning in about 6 hours."));
    assert_eq!(game.commands().len(), commands, "a look is free");
    assert_eq!(
        tile(&replayed(&game), at).1.as_deref(),
        Some("f_kiln_full"),
        "the answer was recorded"
    );

    game.mission.world.advance_wait(6 * 3600 * 100).unwrap();
    examine(&mut game, '6');
    assert!(said(&game, "It has finished burning, yielding"));
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_kiln_empty"));
    game.cancel();
    examine(&mut game, '6');
    assert!(said(&game, "This kiln already contains charcoal."));
}

/// What: an arc furnace needs 1250 charges of a UPS. Why: BN `arcfurnace_empty`
/// refuses without them; CRT ran it for free. How: fill it and look at it
/// without any power.
#[test]
fn an_arc_furnace_needs_power() {
    let (mut game, at) = beside("f_arcfurnace_empty");
    put(&mut game, at, "cac2powder", 400);
    examine(&mut game, '6');
    assert!(said(&game, "you lack a UPS with sufficient power."));
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_arcfurnace_empty"));
}

/// What: the smelter names the ores and the charcoal in its question. Why: BN
/// `iuse/ore_smelter.lua`. How: look at it empty, then with two ores and
/// enough charcoal, and accept.
#[test]
fn a_smelter_asks_for_its_charcoal() {
    let (mut game, at) = beside("f_ore_smelter_empty");
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "does not have suitable metal to smelt."));
    put(&mut game, at, "iron_ore", 2);
    let west = game.mission.world.player().neighbor(Direction::West);
    put(&mut game, west.unwrap(), "charcoal", 40);
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "Smelting 2 ores will require 32 charcoal.  Continue?"
    );
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_ore_smelter_full"));
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "Smelting will be finished in about 4 hours."));
}

/// What: a slot machine asks for the next game after each game. Why: BN
/// `slot_machine` plays in a loop. How: play twice and stop, then replay.
#[test]
fn a_slot_machine_asks_for_the_next_game() {
    let (mut game, _) = beside("t_slot_machine");
    game.mission.world.set_bank_balance(0).unwrap();
    examine(&mut game, '6');
    assert!(said(&game, "You need $10 to play."));
    game.mission.world.set_bank_balance(100_000).unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(title(&game, Language::En), "Insert $10?");
    game.key('y').unwrap();
    assert_eq!(title(&game, Language::En), "Play again for $10?");
    assert_eq!(title(&game, Language::Ko), "$10에 다시 시작합니까?");
    game.key('y').unwrap();
    game.key('n').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.commands().matches("{work:").count(), 2);
    assert_eq!(
        replayed(&game).mission.world.bank_balance(),
        game.mission.world.bank_balance()
    );
}

/// What: pouring a brew into the open vat leads to the question about the lid.
/// Why: BN `fvat_empty` asks it at once. How: carried moonshine wash,
/// yes to both questions, then look at the closed vat.
#[test]
fn a_vat_asks_to_start_after_the_brew_went_in() {
    let (mut game, at) = beside("f_fvat_empty");
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "This keg is empty."));
    assert!(said(&game, "You have no brew to ferment."));
    let world = &mut game.mission.world;
    let west = world.player().neighbor(Direction::West).unwrap();
    let jug = world.place_single_by_id(west, "jug_plastic").unwrap();
    let wash = world.map().catalog().item_kind("brew_moonshine").unwrap();
    world.place_liquid(jug, wash, 5).unwrap();
    let (from, all) = (TransferPlace::Ground(west), TransferWhat::Everything);
    world.transfer(from, all, TransferPlace::Bag).unwrap();
    examine(&mut game, '6');
    assert!(title(&game, Language::En).starts_with("Set "));
    game.key('y').unwrap();
    assert_eq!(title(&game, Language::En), "Start fermenting cycle?");
    let copy = reload(&game);
    assert_eq!(title(&copy, Language::En), "Start fermenting cycle?");
    game.key('y').unwrap();
    assert_eq!(tile(&game, at).1.as_deref(), Some("f_fvat_full"));
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert!(said(&game, "set to ferment there."));
    assert!(said(&game, "It will finish brewing in about"));
}

/// What: a kiln names what does not belong into it in Korean. Why: the log
/// keeps its Korean text, and it had the English name. How: put scissors into
/// a kiln, look at it and read the Korean line.
#[test]
fn a_kiln_names_a_foreign_item_in_korean() {
    let (mut game, at) = beside("f_kiln_empty");
    put(&mut game, at, "scissors", 1);
    examine(&mut game, '6');
    let mut lines = game.visible_messages().map(|(_, m)| &m.message);
    let line = lines.find(|m| m.text(Language::En).contains("can't be made into"));
    let line = line.expect("the answer of the kiln").text(Language::Ko);
    assert!(line.contains("가마에 담긴 가위"), "{line}");
}
