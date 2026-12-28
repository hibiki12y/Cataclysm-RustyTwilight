use super::*;
use crate::controls::{gear_testing::give, step_key};
use crt_core::{FieldKind, TransferPlace, TransferWhat};

fn brazier(intensity: u8) -> (Session<'static>, Point, char) {
    deploy(shelter(), intensity)
}

fn lighter(game: &Session) -> u64 {
    let world = &game.mission.world;
    world
        .instances()
        .find(|it| it.position.is_none() && world.item_id(it.kind) == "lighter")
        .expect("the evacuee starts with a lighter")
        .id
}

fn deploy(mut game: Session<'static>, intensity: u8) -> (Session<'static>, Point, char) {
    let id = give(&mut game, "brazier");
    let world = &mut game.mission.world;
    let (dir, at) = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = world.player().neighbor(dir)?;
            (world.item_at(at).is_none() && world.clone().deploy_furniture(id, at).is_ok())
                .then_some((dir, at))
        })
        .expect("space for a brazier");
    // The shelter's wooden floor can fuel an ignition by itself. Use
    // nonflammable ground for the empty-container case.
    if intensity == 0 {
        let zone = world.active_zone().to_owned();
        world.place_test_terrain(&zone, at, "t_dirt").unwrap();
    }
    world.deploy_furniture(id, at).unwrap();
    if intensity > 0 {
        world.add_field(at, FieldKind::Fire, intensity).unwrap();
    }
    (game, at, step_key(dir))
}

/// A carried lighter enables f on an empty brazier. Only a real attempt
/// reports missing fuel, without spending time, charges or a recorded key.
#[test]
fn fireplace_examine_checks_fuel_after_selecting_the_lighter() {
    let (mut game, at, key) = brazier(0);
    let tool = lighter(&game);
    let before = game.mission.world.elapsed_moves();
    let charges = game.mission.world.tool_charges(tool);
    assert!(game.mission.world.fire_tool_ready(tool));
    examine(&mut game, key);
    let mut table = Table::new(&game);
    table.press(Input::Char('f'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::Ko), "불을 붙일 것이 없습니다.");
    assert_eq!(
        message(&game, Language::En),
        "There's nothing to light there."
    );
    assert!(game
        .visible_messages()
        .nth(1)
        .unwrap()
        .1
        .message
        .text(Language::En)
        .contains("your lighter"));
    assert_eq!(game.mission.world.field_at(at, FieldKind::Fire), 0);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.tool_charges(tool), charges);
    assert!(game.commands().is_empty());
}

/// A nearby lighter still serves ordinary work. Dropping it next to the
/// survivor must nevertheless disable f in the fireplace menu.
#[test]
fn fireplace_examine_does_not_use_a_lighter_on_the_ground() {
    let (mut game, at, key) = brazier(0);
    let tool = lighter(&game);
    let world = &mut game.mission.world;
    world.place_single_by_id(at, "rag").unwrap();
    let here = world.player();
    let moved = world
        .transfer(
            TransferPlace::Bag,
            TransferWhat::Items {
                ids: &[tool],
                amount: None,
            },
            TransferPlace::Ground(here),
        )
        .unwrap();
    assert_eq!(moved.moved, 1);
    assert!(world
        .examine_offers(at)
        .iter()
        .any(|o| o.job.id == "start_fire" && o.plan.is_ok()));
    examine(&mut game, key);
    let menu = current(&game, Language::En).unwrap();
    let row = menu.rows.iter().find(|r| r.shortcut == Some('f')).unwrap();
    assert!(!row.enabled);
    assert!(row.cells[0].contains("need a fire source"));
    assert!(!menu.actions.iter().any(|a| a.key == Some('f')));
    assert!(game.pick(EXAMINE.id, 0, 'f').is_err());
}

/// BN ranks firestarters by their fast cost, even when the actual fuel
/// burns slowly. Matches cost 40 fast moves and a lighter costs 50.
#[test]
fn fireplace_examine_prefers_the_fastest_carried_actor() {
    let mut game = shelter();
    let matches = give(&mut game, "matches");
    let (mut game, at, key) = deploy(game, 0);
    game.mission.world.place_single_by_id(at, "rag").unwrap();
    let offer = game.mission.world.fireplace_ignition(at).unwrap();
    assert_eq!(offer.order.tool, Some(matches));
    examine(&mut game, key);
    let menu = current(&game, Language::En).unwrap();
    let choices = menu
        .rows
        .iter()
        .filter(|r| r.shortcut == Some('f'))
        .collect::<Vec<_>>();
    assert_eq!(choices.len(), 1);
    assert_eq!(choices[0].id, offer.row());
    assert!(choices[0].enabled);
}

/// Two identical lighters share a work-list row. An empty first copy
/// must not hide the charged second one during examination or replay.
#[test]
fn fireplace_examine_uses_the_charged_copy_and_replays() {
    let start = || {
        let mut game = shelter();
        let empty = lighter(&game);
        game.mission.world.set_initial_charge(empty, 0).unwrap();
        let full = give(&mut game, "lighter");
        game.mission.world.set_initial_charge(full, 3).unwrap();
        let (mut game, at, key) = deploy(game, 0);
        game.mission
            .world
            .place_item_by_id(at, "straw_pile", 1)
            .unwrap();
        (game, at, key, empty, full)
    };
    let (mut game, at, key, empty, full) = start();
    examine(&mut game, key);
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    table.press(Input::Char('f'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.field_at(at, FieldKind::Fire), 1);
    assert_eq!(game.mission.world.tool_charges(empty), Some(0));
    assert_eq!(game.mission.world.tool_charges(full), Some(2));
    assert!(game.commands().starts_with("{work:"));
    let (mut replay, ..) = start();
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "fireplace ignition");
}

/// Get and Escape identify the brazier. Inspecting its live fire adds
/// the fuel estimate and keeps the selected pickup square.
#[test]
fn fireplace_examine_reports_fuel_on_cancel_and_pickup() {
    let (mut game, at, key) = brazier(0);
    let before = game.mission.world.elapsed_moves();
    let mut table = Table::new(&game);
    examine(&mut game, key);
    let menu = current(&game, Language::En).unwrap();
    let keys = menu
        .rows
        .iter()
        .map(|r| (r.shortcut, r.enabled))
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        [(Some('g'), true), (Some('f'), true), (Some('t'), true)]
    );
    assert_eq!(menu.rows[2].cells[0], "Take down the brazier");
    assert!(menu.actions.iter().any(|a| a.key == Some('f')));
    table.press(Input::Esc, &mut game);
    assert_eq!(message(&game, Language::En), "That is a brazier.");
    let id = game.mission.world.place_single_by_id(at, "rag").unwrap();
    examine(&mut game, key);
    let fueled = current(&game, Language::En).unwrap();
    assert!(fueled.actions.iter().any(|a| a.key == Some('f')));
    table.press(Input::Esc, &mut game);
    game.mission
        .world
        .add_field(at, FieldKind::Fire, 1)
        .unwrap();
    examine(&mut game, key);
    let menu = current(&game, Language::En).unwrap();
    let fuel = &menu.passage.unwrap().paragraphs[0];
    assert!(fuel.starts_with("There is a fire here."));
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), fuel);
    assert!(message(&game, Language::Ko).starts_with("여기에 불이 있습니다."));
    examine(&mut game, key);
    table.press(Input::Char('g'), &mut game);
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(game.menu.pickup_rows(&game.mission.world)[0].item.id, id);
    assert_eq!(message(&game, Language::En), fuel);
    let mut log = game.visible_messages();
    assert_eq!(log.next().unwrap().1.message.text(Language::En), fuel);
    assert_eq!(
        log.next().unwrap().1.message.text(Language::En),
        "That is a brazier."
    );
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// Extinguishing a blazing brazier removes every intensity for 200 moves
/// without requiring a bottle. Restore the menu and use the actual e key.
#[test]
fn fireplace_examine_extinguishes_the_entire_fire_without_water() {
    let (mut game, at, key) = brazier(3);
    let before = game.mission.world.elapsed_moves();
    let paid = u64::from(game.mission.world.elapsed_cost(200));
    examine(&mut game, key);
    let menu = current(&game, Language::En).unwrap();
    assert_eq!(
        menu.rows
            .iter()
            .filter_map(|r| r.shortcut)
            .collect::<Vec<_>>(),
        ['g', 'e', 't']
    );
    assert!(menu.passage.unwrap().paragraphs[0].contains("too big and unpredictable"));
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    table.press(Input::Char('e'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.field_at(at, FieldKind::Fire), 0);
    assert_eq!(game.mission.world.elapsed_moves() - before, paid);
    assert_eq!(game.mission.world.examine_action(at), Some("fireplace"));
    assert!(game.commands().starts_with("{work:"));
    assert!(game.visible_messages().any(|(_, m)| m
        .message
        .text(Language::En)
        .contains("you put out the fire in the brazier.")));
    assert_same(&game, &reload(&game), "extinguished brazier");
}

/// Only a burning fixture asks for confirmation. Save at the question,
/// decline once, then agree and verify that the fire stays on the floor.
#[test]
fn fireplace_examine_confirms_takedown_without_extinguishing() {
    let (mut game, at, key) = brazier(1);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, key);
    let mut table = Table::new(&game);
    table.press(Input::Char('t'), &mut game);
    let question = current(&game, Language::En).unwrap();
    assert_eq!(
        question.title,
        "Really take down the brazier while it's on fire?"
    );
    assert!(question
        .rows
        .iter()
        .any(|r| r.selected && r.shortcut == Some('n')));
    let mut saved = reload(&game);
    assert_same(&game, &saved, "burning brazier question");
    table.press(Input::Char('n'), &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.examine_action(at), Some("fireplace"));
    assert!(message(&game, Language::En).starts_with("There is a fire here."));
    assert!(game.commands().is_empty());
    table.press(Input::Char('y'), &mut saved);
    assert_eq!(saved.mode, Mode::Move);
    assert!(saved
        .mission
        .world
        .map()
        .at(at)
        .unwrap()
        .furniture
        .is_none());
    assert_eq!(saved.mission.world.field_at(at, FieldKind::Fire), 1);
    assert_eq!(saved.mission.world.elapsed_moves(), before);
    assert!(saved.commands().starts_with("{work:"));
}
