use super::*;

const EAST: Point = Point { x: 3, y: 2 };
const WEST: Point = Point { x: 1, y: 2 };

/// The plumbed tank is on the same overmap tile but out of reach. Its
/// contents and the toilet's loose water are supplied separately by each test.
fn bathroom(row: &str, prepare: impl FnOnce(&mut World<'static>)) -> Session<'static> {
    let mut mission = shelter().mission;
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": ["P....", ".....", row, ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": {"W": "t_water_sh", "S": "t_sewage"},
        "furniture": {"P": "f_standing_tank_plumbed", "K": "f_sink", "T": "f_toilet"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    let survivor = Survivor::new(data);
    world.set_survivor(survivor).unwrap();
    world.enable_injuries().unwrap();
    world.enable_needs().unwrap();
    world
        .enable_training(&crt_core::character::CharacterProfile::valley(survivor, 0))
        .unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    world.enable_environment(noon, 42).unwrap();
    world.enable_food_temperature().unwrap();
    world.enable_water_sources(42).unwrap();
    prepare(&mut world);
    mission.world = world;
    Session::new(mission)
}

fn give(world: &mut World, item: &str) {
    let kind = world.map().catalog().item_kind(item).unwrap();
    world.give_starting_item(kind).unwrap();
}

fn loose(game: &Session, at: Point, item: &str) -> u32 {
    let w = &game.mission.world;
    w.ground_instances_at(at)
        .filter(|i| w.item_id(i.kind) == item)
        .map(|i| w.item_units(i.id))
        .sum()
}

fn bottled(game: &Session, kind: &str, expected: u16) {
    let w = &game.mission.world;
    let bottle = w
        .instances()
        .find(|i| w.item_id(i.kind) == "bottle_plastic")
        .unwrap();
    let stack = w.contents(bottle.id).unwrap();
    assert_eq!(w.item_id(stack.kind), kind);
    assert_eq!(stack.charges, expected);
}

fn keys(game: &Session) -> String {
    current(game, Language::En)
        .unwrap()
        .rows
        .iter()
        .filter_map(|r| r.shortcut)
        .collect()
}

fn state(game: &Session) -> Vec<u8> {
    serde_json::to_vec(&game.mission.world.snapshot().unwrap()).unwrap()
}

/// Dry sinks offer no water. Items on the counter cause BN's g/w prompt
/// first, so using the faucet must leave the rock where it was.
#[test]
fn dry_sink_separates_pickup_from_using_the_fixture() {
    let mut game = bathroom("...K.", |_| {});
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), "The sink is dry.");
    assert!(message(&game, Language::Ko).contains("싱크대"));
    game.mission.world.place_single_by_id(EAST, "rock").unwrap();
    examine(&mut game, '6');
    assert_eq!(keys(&game), "gw");
    frames(&game);
    game.key('w').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), "The sink is dry.");
    examine(&mut game, '6');
    game.key('g').unwrap();
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(game.menu.pickup_at, Some(EAST));
    assert_eq!(loose(&game, EAST, "rock"), 1);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Assign with a hose, fill a bottle and drink the last serving. Drawing
/// from the sink must debit the connected tank exactly once per action.
#[test]
fn sink_dispenses_only_the_assigned_network_stock() {
    let mut game = bathroom("...K.", |w| {
        for item in ["plumber_toolkit", "hose", "bottle_plastic"] {
            give(w, item);
        }
        w.fluid_add_liquid_charges(w.fluid_omt_of(EAST), "water_clean", 3)
            .unwrap();
    });
    examine(&mut game, '6');
    assert_eq!(keys(&game), "a");
    game.key('a').unwrap();
    assert_eq!(
        game.mission.world.fixture_assigned_liquid(EAST),
        Some("water_clean")
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    examine(&mut game, '6');
    assert_eq!(keys(&game), "du");
    game.key('d').unwrap();
    assert_eq!(keys(&game), "ecg");
    game.key('c').unwrap();
    assert!(current(&game, Language::En).unwrap().rows[0].cells[0].contains("(0/2)"));
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    Table::new(&game).press(Input::Enter, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), cost);
    bottled(&game, "water_clean", 2);
    assert_eq!(
        game.mission.world.fixture_liquids(EAST),
        [("water_clean".to_owned(), 1)]
    );
    examine(&mut game, '6');
    game.key('d').unwrap();
    assert_eq!(keys(&game), "eg");
    game.key('e').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert!(game.mission.world.fixture_liquids(EAST).is_empty());
    examine(&mut game, '6');
    assert_eq!(keys(&game), "u");
    game.key('u').unwrap();
    assert_eq!(game.mission.world.fixture_assigned_liquid(EAST), None);
    assert_eq!(loose(&game, HOME, "hose"), 1);
    assert_eq!(state(&replayed(&game)), state(&game));
}

/// A toilet has no implicit supply. A different liquid cannot substitute
/// for raw water, and the pickup menu should open only for solid items.
#[test]
fn empty_toilet_ignores_clean_water_and_preserves_pickup() {
    let mut game = bathroom("...T.", |w| {
        w.place_item_by_id(EAST, "water_clean", 1).unwrap();
    });
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), "This toilet is empty.");
    assert!(message(&game, Language::Ko).contains("변기"));
    game.mission.world.place_single_by_id(EAST, "rock").unwrap();
    examine(&mut game, '6');
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(game.menu.pickup_at, Some(EAST));
    assert_eq!(loose(&game, EAST, "water_clean"), 1);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
}

/// Decline the unsafe drink and back out of vessel selection. Restoring
/// the real submenu then taking two servings and drinking one must replay.
#[test]
fn toilet_water_is_finite_and_browsing_never_samples_it() {
    let mut game = bathroom("...T.", |w| {
        give(w, "bottle_plastic");
        w.place_item_by_id(EAST, "water", 3).unwrap();
    });
    let before = state(&game);
    examine(&mut game, '6');
    assert_eq!(keys(&game), "ecg");
    game.key('j').unwrap();
    game.key('w').unwrap();
    assert!(current(&game, Language::En).unwrap().rows[0].selected);
    game.key('e').unwrap();
    assert_eq!(keys(&game), "yn");
    assert!(current(&game, Language::Ko)
        .unwrap()
        .title
        .contains("더러워보이는데"));
    game.key('n').unwrap();
    assert_eq!(game.mode, Mode::Move);
    examine(&mut game, '6');
    game.key('c').unwrap();
    frames(&game);
    let menu: PanelMenu =
        serde_json::from_value(serde_json::to_value(game.panel().unwrap()).unwrap()).unwrap();
    game.key('\u{1b}').unwrap();
    assert_eq!(keys(&game), "ecg");
    assert!(game.commands().is_empty());
    assert_eq!(state(&game), before);
    let mut game = replayed(&game);
    game.open_panel(EXAMINE.id).unwrap();
    let mut invalid = menu.clone();
    invalid.pages.last_mut().unwrap().key += 1;
    assert!(game.restore_panel(invalid).is_err());
    game.restore_panel(menu).unwrap();
    assert_eq!(keys(&game), "a");
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    Table::new(&game).press(Input::Enter, &mut game);
    assert_eq!(game.mission.world.elapsed_moves(), cost);
    assert_eq!(loose(&game, EAST, "water"), 1);
    bottled(&game, "water", 2);
    let w = &game.mission.world;
    let last = w.ground_instances_at(EAST).next().unwrap();
    let drink = u64::from(w.consume_cost(last.id).unwrap());
    examine(&mut game, '6');
    assert_eq!(keys(&game), "eg");
    game.key('e').unwrap();
    game.key('y').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), cost + drink);
    assert_eq!(loose(&game, EAST, "water"), 0);
    assert_eq!(state(&replayed(&game)), state(&game));
    examine(&mut game, '6');
    assert_eq!(message(&game, Language::En), "This toilet is empty.");
}

/// Pour from one toilet into another. The source itself is an invalid
/// destination, and a missing bottle must not give a container shortcut.
#[test]
fn pouring_moves_the_real_stock_to_the_chosen_square() {
    let mut game = bathroom(".T.T.", |w| {
        w.place_item_by_id(EAST, "water", 3).unwrap();
    });
    examine(&mut game, '6');
    assert_eq!(keys(&game), "eg");
    assert!(game.pick(EXAMINE.id, 0, 'c').is_err());
    game.key('g').unwrap();
    assert!(!keys(&game).contains('6'));
    assert!(game.pick(EXAMINE.id, 0, '6').is_err());
    assert_eq!(loose(&game, EAST, "water"), 3);
    assert!(game.commands().is_empty());
    let cost = u64::from(game.mission.world.elapsed_cost(100));
    game.key('4').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), cost);
    assert_eq!(loose(&game, EAST, "water"), 0);
    assert_eq!(loose(&game, WEST, "water"), 3);
    assert_eq!(state(&replayed(&game)), state(&game));
}

/// Shallow water under the survivor is usable, but an infinite source
/// must never materialize a stack on the ground. Filling costs per charge.
#[test]
fn underfoot_water_fills_a_real_bottle() {
    let mut game = bathroom("..W..", |w| give(w, "bottle_plastic"));
    examine(&mut game, '5');
    assert_eq!(keys(&game), "ec");
    game.key('c').unwrap();
    let cost = u64::from(game.mission.world.elapsed_cost(200));
    game.key('a').unwrap();
    bottled(&game, "water", 2);
    assert_eq!(game.mission.world.elapsed_moves(), cost);
    assert_eq!(state(&replayed(&game)), state(&game));
}

/// What: a survivor of a new game fills a glass at a toilet, and is asked
/// about the water before the glass goes into the bag.
/// Why: BN fills an open vessel in the hand, and then `Character::dispose_item`
/// asks. A glass in the bag is not in the list.
/// How: examine the toilet with the glass in the bag, take it into the hand,
/// fill it, load the save, press `=`, load the question too, and pour the
/// water on the ground.
#[test]
fn a_glass_in_the_hand_is_filled_and_asks_before_it_is_stowed() {
    let (mut game, at) = super::question::beside("f_toilet");
    let id = super::question::give(&mut game, "glass");
    let world = &mut game.mission.world;
    world.place_item_by_id(at, "water", 3).unwrap();
    // The replay at the end starts from the same prepared world.
    let start = game.mission.clone();
    game.mission = Session::new(start.clone()).mission;
    let here = game.mission.world.player();
    let list = |game: &Session| current(game, Language::En).unwrap().rows;
    examine(&mut game, '6');
    assert!(game.key('c').is_err(), "nothing to fill");
    while game.mode != Mode::Move {
        game.cancel();
    }
    game.replay(&format!(";{id}e")).unwrap();
    assert_eq!(game.mission.world.weapon_instance(), Some(id));
    examine(&mut game, '6');
    game.key('c').unwrap();
    let rows = list(&game);
    let row = rows.iter().find(|r| r.cells[0].contains("glass")).unwrap();
    assert!(row.cells[0].contains("(0/2)"), "{:?}", row.cells);
    game.key(row.shortcut.unwrap()).unwrap();
    assert_eq!(game.mission.world.contents(id).unwrap().charges, 2);

    let mut game = reload(&game);
    Table::new(&game).press(Input::Char('='), &mut game);
    assert!(game.panel().is_some(), "BN asks first");
    assert_eq!(game.mission.world.contents(id).unwrap().charges, 2);
    let mut game = reload(&game);
    let mut table = Table::new(&game);
    for key in ['1', 'g', '5'] {
        table.press(Input::Char(key), &mut game);
    }
    let w = &game.mission.world;
    assert_eq!((w.weapon_instance(), w.contents(id)), (None, None));
    assert_eq!(loose(&game, here, "water"), 2);
    let mut copy = Session::new(start);
    copy.replay(game.commands()).unwrap();
    assert_eq!(state(&copy), state(&game));
}
