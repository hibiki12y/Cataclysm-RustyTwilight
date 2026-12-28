//! Scenario vehicle interaction through the ordinary examine command.
use super::*;
use crate::{
    client::tests::{assert_same, checkout, shelter},
    controls::{
        gear_testing::give,
        panels::tests::{frames, reload},
        step_key, transfer, Notice,
    },
    mission::Start,
    view::panels::current,
};
use crt_core::{character::CharacterOptions, Survivor};

fn examine(game: &mut Session, dir: Direction) {
    game.scenario_action("examine_manual").unwrap();
    game.key(step_key(dir)).unwrap();
}

/// Use the scenario controls on an open BN floor with space for two vehicles.
fn open_floor() -> Session<'static> {
    let mut game = shelter();
    game.mission.world = crate::tests::traps::with_tools("", 42, "t_floor", &[])
        .mission
        .world;
    game
}

/// Put a shopping cart in sight without removing shelter furniture or items.
fn cart(game: &mut Session) -> (Direction, Point) {
    let world = &mut game.mission.world;
    let here = world.player();
    Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = here.neighbor(dir)?;
            (world.can_drop_at(at)
                && world.can_see(at)
                && world.items_at(at).is_empty()
                && world.map().standing_cost(at).is_some()
                && world
                    .spawn_vehicle("shopping_cart", at, Direction::East, 0)
                    .is_ok())
            .then_some((dir, at))
        })
        .expect("room for shopping cart")
}

/// A loaded hold can share a square with ground items. Selecting either
/// source skips the second question and keeps just its physical item ids.
#[test]
fn cargo_and_ground_open_distinct_pickup_lists_after_reload() {
    let mut game = shelter();
    let cargo = give(&mut game, "rock");
    let (dir, at) = cart(&mut game);
    let ground = game.mission.world.place_single_by_id(at, "rag").unwrap();
    game.replay(&format!(
        "{{transfer:{}:v}}",
        transfer::item_row(cargo).unwrap()
    ))
    .unwrap();
    let before = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    examine(&mut game, dir);
    let list = current(&game, Language::En).unwrap();
    for key in ['g', 'i', 'e'] {
        assert!(list.rows.iter().any(|row| row.shortcut == Some(key)));
    }
    assert!(game.pick("examine", 0, 'v').is_err());
    frames(&game);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "cart examination");
    game.key('g').unwrap();
    let row = list
        .rows
        .iter()
        .find(|row| row.shortcut == Some('i'))
        .unwrap();
    copy.pick("examine", row.id, '.').unwrap();
    for (game, expected) in [(&game, cargo), (&copy, ground)] {
        let world = &game.mission.world;
        assert_eq!(game.menu.pickup_at, Some(at));
        let items = game.menu.pickup_rows(world);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item.id, expected);
        assert_eq!(world.elapsed_moves(), before);
        assert_eq!(game.commands(), commands);
        assert!(world.cargo_item(cargo).is_some());
        assert_eq!(world.instance(ground).unwrap().position, Some(at));
    }
}

/// The front wheel and saddle belong to the same bicycle. Only the saddle
/// offers driving, and examining while driving returns to that exact mount.
#[test]
fn only_controls_on_the_examined_tile_offer_driving() {
    let mut game = open_floor();
    let here = game.mission.world.player();
    let seat = here.neighbor(Direction::North).unwrap();
    let id = game
        .mission
        .world
        .spawn_vehicle("bicycle", seat, Direction::East, 0)
        .unwrap();
    examine(&mut game, Direction::NorthEast);
    let wheel = current(&game, Language::En).unwrap();
    assert!(wheel.rows[0].detail.contains("wheel"));
    assert!(!wheel.rows.iter().any(|row| row.shortcut == Some('v')));
    assert!(game.pick("examine", 0, 'v').is_err());
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    examine(&mut game, Direction::North);
    let page = current(&game, Language::En).unwrap();
    assert!(page.rows[0].detail.contains("saddle"));
    assert!(page.rows.iter().any(|row| row.shortcut == Some('v')));
    let mut invalid = game.panel.clone();
    invalid.pages[0].key = Key::Vehicle(id + 1, seat).id();
    assert!(!invalid.valid_interaction(&game));
    let intact = game.mission.world.clone();
    let saddle = intact
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "saddle_pedal")
        .unwrap();
    game.mission
        .world
        .damage_vehicle_part(id, saddle, crt_core::DamageType::True, 999)
        .unwrap();
    // BN gives both the saddle and the foot pedals CONTROLS. A damaged
    // saddle alone still leaves one working control on the same mount.
    assert!(current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .any(|row| row.shortcut == Some('v')));
    let pedals = intact
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "foot_pedals")
        .unwrap();
    game.mission
        .world
        .damage_vehicle_part(id, pedals, crt_core::DamageType::True, 999)
        .unwrap();
    assert!(game.pick("examine", 0, 'v').is_err());
    assert!(!current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .any(|row| row.shortcut == Some('v')));
    game.mission.world = intact;
    game.key('v').unwrap();
    assert_eq!(game.mode, Mode::Vehicle);
    assert!(game.commands().is_empty());
    game.key('b').unwrap();
    assert_eq!(game.mission.world.boarded_vehicle().unwrap().id, id);
    let before = game.mission.world.elapsed_moves();
    game.scenario_action("examine").unwrap();
    assert_eq!(game.panel.examined_vehicle(), Some((id, seat)));
    game.key('e').unwrap();
    assert_eq!(game.panel.id, look::PANEL.id);
    assert!(!current(&game, Language::En).unwrap().rows.is_empty());
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// A second nearby vehicle must not steal an operation. Examine the folding
/// wagon, then confirm that the regular fold action leaves the cart in place.
#[test]
fn folding_targets_the_examined_vehicle_among_multiple_neighbors() {
    let mut game = open_floor();
    let world = &mut game.mission.world;
    let north = world.player().neighbor(Direction::North).unwrap();
    let south = world.player().neighbor(Direction::South).unwrap();
    let cart = world
        .spawn_vehicle("shopping_cart", north, Direction::East, 0)
        .unwrap();
    let wagon = world
        .spawn_vehicle("folding_wagon", south, Direction::East, 0)
        .unwrap();
    examine(&mut game, Direction::North);
    assert!(game.pick("examine", 0, 'f').is_err());
    game.key('\u{1b}').unwrap();
    examine(&mut game, Direction::South);
    game.key('f').unwrap();
    assert_eq!(game.vehicle.input, VehicleInput::Fold);
    assert!(game.commands().is_empty());
    game.key('.').unwrap();
    let world = &game.mission.world;
    assert_eq!(world.vehicle_at(north).unwrap().id, cart);
    assert!(world.vehicle_at(south).is_none());
    assert!(world.folded_vehicles().any(|(v, _)| v.id == wagon));
}

/// Mount the gunslinger's real starting horse. Examining a vehicle must
/// warn without opening the console, dismounting or spending a turn.
#[test]
fn mounted_survivor_cannot_interact_with_a_vehicle() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        profession: "gunslinger".into(),
        skills: [("survival".into(), 4)].into(),
        map_start: true,
        freeform: true,
        ..Default::default()
    };
    let start = Start {
        campaign: true,
        scenario_world: true,
        frontier_spawns: Some(false),
        seed: Some(42),
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut game.mission.world;
    let dir = Direction::ALL
        .into_iter()
        .find(|&dir| world.can_mount(dir))
        .unwrap();
    world.mount_animal(dir).unwrap();
    let (dir, _) = cart(&mut game);
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, dir);
    assert_eq!(game.mode, Mode::Move);
    let Some(Notice::Kept(message)) = &game.notice else {
        panic!("missing mounted refusal");
    };
    assert_eq!(
        message.text(Language::En),
        "You cannot interact with a vehicle while mounted."
    );
    assert!(game.mission.world.is_riding());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// E is scoped to a physical controls tile. Even a command naming a known
/// device on the other scooter must fail, while the general list keeps both.
#[test]
fn electronics_stay_with_the_examined_vehicle_across_restore() {
    use crate::controls::vehicles::tests::LAMP;
    let mut game = open_floor();
    let world = &mut game.mission.world;
    let north = world.player().neighbor(Direction::North).unwrap();
    let south = world.player().neighbor(Direction::South).unwrap();
    let [other, target] = [north, south].map(|at| {
        world
            .spawn_vehicle("scooter_electric", at, Direction::East, 50)
            .unwrap()
    });
    let [other_lamp, target_lamp] =
        [other, target].map(|id| device_id(world.vehicle(id).unwrap(), &LAMP, None));
    game.open_panel(DEVICE_LIST.id).unwrap();
    let all = current(&game, Language::En).unwrap();
    for lamp in [other_lamp, target_lamp] {
        assert!(all.rows.iter().any(|row| row.id == lamp));
    }
    game.key('\u{1b}').unwrap();
    examine(&mut game, Direction::South);
    game.key('E').unwrap();
    let menu = current(&game, Language::En).unwrap();
    assert_eq!(menu.id, DEVICE_LIST.id);
    assert!(menu.rows.iter().any(|row| row.id == target_lamp));
    assert!(menu
        .rows
        .iter()
        .all(|row| row.id >> 32 == u64::from(target)));
    let saved = serde_json::to_value(&game.panel).unwrap();
    let mut invalid = game.panel.clone();
    invalid.row = Some(other_lamp);
    assert!(game.restore_panel(invalid).is_err());
    let mut invalid = game.panel.clone();
    invalid.pages[0].key = Key::Vehicle(target, north).id();
    assert!(game.restore_panel(invalid).is_err());
    game.restore_panel(serde_json::from_value(saved).unwrap())
        .unwrap();
    assert!(game.pick(DEVICE_LIST.id, other_lamp, '.').is_err());
    assert!(use_device(&mut game, other_lamp, &Deed::Act('.')).is_err());
    assert!(game.commands().is_empty());
    game.pick(DEVICE_LIST.id, target_lamp, '.').unwrap();
    assert!(!game.mission.world.vehicle(other).unwrap().lights_on);
    assert!(game.mission.world.vehicle(target).unwrap().lights_on);
    assert!(current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .all(|row| row.id >> 32 == u64::from(target)));
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
    game.open_panel(DEVICE_LIST.id).unwrap();
    assert!(current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .any(|row| row.id == other_lamp));
}
