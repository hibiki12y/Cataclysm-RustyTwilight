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
use serde_json::json;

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
    assert_eq!(game.panel.id, INSPECTION.id);
    let inspection = current(&game, Language::En).unwrap();
    assert!(inspection.vehicle_plan.is_some());
    assert!(inspection
        .rows
        .iter()
        .any(|row| row.selected && row.detail.contains("saddle")));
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
    assert!(saved.get("vehicle_mending").is_none());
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

/// Start with a real scenario cart so a checkpoint can reconstruct its
/// surroundings, vehicle systems and active examination from the same map.
fn inspect_cart() -> (Session<'static>, u32, Point, u64) {
    let mut game = shelter();
    let (dir, at) = cart(&mut game);
    let id = game.mission.world.vehicle_at(at).unwrap().id;
    assert!(game.lists().all(|def| def.id != INSPECTION.id));
    assert!(game.open_panel(INSPECTION.id).is_err());
    examine(&mut game, dir);
    game.key('e').unwrap();
    let row = game.panel.row.unwrap();
    assert_eq!(game.panel.id, INSPECTION.id);
    assert_eq!(row >> 32, u64::from(id));
    (game, id, at, row)
}

/// Resume an unfinished Korean label, clear it again and replay the same
/// physical edits. Inspecting the plan and changing text take no game time.
#[test]
fn vehicle_plan_names_and_labels_survive_reload_and_replay() {
    let (mut game, id, at, row) = inspect_cart();
    let before = game.mission.world.elapsed_moves();
    game.pick(INSPECTION.id, row, 'e').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert!(list.vehicle_plan.is_none());
    assert_eq!(list.edit.unwrap().char_limit, Some(100));
    assert!(game.type_text(&"a".repeat(101)).is_err());
    assert!(game.replace_panel_text(&"가".repeat(101)).is_err());
    assert!(game.type_text("\u{202e}").is_err());
    game.type_text("bicycle").unwrap();
    game.key('\n').unwrap();
    for lang in [Language::Ko, Language::En] {
        let list = current(&game, lang).unwrap();
        assert!(list.title.ends_with("bicycle"), "{}", list.title);
        let plan = serde_json::to_value(list.vehicle_plan.unwrap()).unwrap();
        assert_eq!(plan["name"], "bicycle");
        assert_eq!(
            plan["mounts"][0]["row"],
            serde_json::to_value(&list.rows[0]).unwrap()["id"]
        );
    }
    let mut game = reload(&game);
    assert_eq!(
        game.mission.world.vehicle(id).unwrap().custom_name(),
        Some("bicycle")
    );
    game.pick(INSPECTION.id, row, 'a').unwrap();
    game.type_text("식량").unwrap();
    let mut copy = reload(&game);
    assert_same(&game, &copy, "open vehicle label editor");
    let label = "짐".repeat(100);
    copy.replace_panel_text(&label).unwrap();
    assert!(copy.key('1').is_err());
    copy.key('\n').unwrap();
    assert_eq!(copy.mission.world.vehicle_label(at), Some(label.as_str()));
    frames(&copy);
    let mut game = reload(&copy);
    assert_same(&copy, &game, "saved vehicle label");
    game.pick(INSPECTION.id, row, 'a').unwrap();
    assert_eq!(
        current(&game, Language::En).unwrap().edit.unwrap().text,
        label
    );
    game.replace_panel_text("").unwrap();
    game.key('\n').unwrap();
    assert_eq!(game.mission.world.vehicle_label(at), None);
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), before);
    let mut replay = shelter();
    assert_eq!(cart(&mut replay).1, at);
    replay.replay(game.commands()).unwrap();
    assert_same(&game, &replay, "vehicle name and label replay");
}

/// Reassigning a cart or opening the other cart must invalidate a pending
/// label. A stale physical row can never silently become the selected one.
#[test]
fn vehicle_plan_rechecks_ownership_and_the_physical_mount() {
    let (mut game, id, at, row) = inspect_cart();
    let (dir, other) = cart(&mut game);
    let before = game.mission.world.elapsed_moves();
    let foreign =
        u64::from(game.mission.world.vehicle_at(other).unwrap().id) << 32 | u64::from(row as u32);
    let mut invalid = game.panel.clone();
    invalid.row = Some(foreign);
    assert!(game.restore_panel(invalid).is_err());
    assert!(game.pick(INSPECTION.id, foreign, 'e').is_err());
    game.pick(INSPECTION.id, row, 'a').unwrap();
    game.type_text("supply").unwrap();
    let saved = game.panel.clone();
    game.mission
        .world
        .set_vehicle_owner(id, Some("free_merchants"))
        .unwrap();
    assert!(game.restore_panel(saved).is_err());
    assert!(game.key('\n').is_err());
    assert_eq!(game.mission.world.vehicle_label(at), None);
    game.key('\u{1b}').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert!(!list
        .actions
        .iter()
        .any(|item| matches!(item.key, Some('a' | 'e'))));
    assert!(game.pick(INSPECTION.id, row, 'e').is_err());
    game.key('\u{1b}').unwrap();
    examine(&mut game, dir);
    game.key('e').unwrap();
    assert_eq!(game.panel.row, Some(foreign));
    assert!(game.pick(INSPECTION.id, row, 'a').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), before);
}

/// The console must start on the damaged part. A physical r on the intact
/// cart must do nothing and s must not scroll a tankless cart.
#[test]
fn vehicle_plan_repair_targets_the_damaged_part_without_acting() {
    use crate::client::{keys::translate, Command, Input};
    let (mut game, id, _, row) = inspect_cart();
    for key in ['r', 's'] {
        assert!(translate(Input::Char(key), &game).is_none());
    }
    let before = game.mission.world.elapsed_moves();
    let index = game.mission.world.vehicle(id).unwrap().parts.len() - 1;
    game.mission
        .world
        .damage_vehicle_part(id, index, crt_core::DamageType::True, 5)
        .unwrap();
    let action = translate(Input::Char('r'), &game).unwrap();
    assert_eq!(
        action,
        Command::Choose {
            panel: INSPECTION.id.into(),
            row,
            action: 'r'
        }
    );
    game.pick(INSPECTION.id, row, 'r').unwrap();
    assert_eq!(game.mode, Mode::Vehicle);
    assert_eq!(game.vehicle.input, VehicleInput::Repair);
    assert_eq!(game.vehicle.index, index);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// Repair from an intact saddle should first move the plan cursor to the
/// damaged wheel. Only a second press there can start choosing the repair.
#[test]
fn repair_from_an_intact_mount_moves_to_the_damage_first() {
    let mut game = open_floor();
    let world = &mut game.mission.world;
    let north = world.player().neighbor(Direction::North).unwrap();
    let id = world
        .spawn_vehicle("bicycle", north, Direction::East, 0)
        .unwrap();
    let index = world
        .vehicle(id)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "wheel_bicycle")
        .unwrap();
    world
        .damage_vehicle_part(id, index, crt_core::DamageType::True, 5)
        .unwrap();
    let before = world.elapsed_moves();
    examine(&mut game, Direction::North);
    game.key('e').unwrap();
    let saddle = game.panel.row.unwrap();
    game.pick(INSPECTION.id, saddle, 'r').unwrap();
    assert_eq!(game.panel.id, INSPECTION.id);
    let wheel = game.panel.row.unwrap();
    assert_ne!(saddle, wheel);
    assert!(current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .any(|row| row.id == wheel && row.detail.contains("wheel")));
    assert!(game.pick(INSPECTION.id, saddle, 'r').is_err());
    game.pick(INSPECTION.id, wheel, 'r').unwrap();
    assert_eq!(game.mode, Mode::Vehicle);
    assert_eq!(game.vehicle.input, VehicleInput::Repair);
    assert_eq!(game.vehicle.index, index);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
}

/// Four by two squares of frames and aisles on two decks.
fn double_decker() -> serde_json::Value {
    let mut parts = Vec::new();
    for i in 0..16 {
        let (x, y, z) = (i % 4, i / 4 % 2, i / 8);
        for (id, base) in [
            ("frame_horizontal_2", "frame"),
            ("aisle_horizontal", "sheet_metal"),
        ] {
            parts.push(json!({"id":id,"base":{"typeid":base},
                "mount_dx":x,"mount_dy":y,"mount_dz":z}));
        }
    }
    // One corner of the upper deck is missing.
    parts.truncate(30);
    json!({"type":"bus_double_decker","name":"Twins","posx":4,"posy":6,"faceDir":0,
        "pivot":[0,0,0],"parts":parts})
}

/// What: the vehicle window goes through the decks of a double-decker bus and
/// one step above it, and its work screen opens on the deck in view. Why: BN
/// 10803 shows one deck with an outline of the one below. How: examine the
/// bus from the road and press the keys of stairs on each deck.
#[test]
fn the_vehicle_window_changes_the_deck() {
    let open = || {
        let mut game = shelter();
        let street = crate::tests::traps::with_vehicle(double_decker());
        game.mission.world = street.mission.world;
        examine(&mut game, Direction::South);
        game.key('e').unwrap();
        game
    };
    let plan = |game: &Session| {
        let list = current(game, Language::En).unwrap();
        frames(game);
        serde_json::to_value(list.vehicle_plan.unwrap()).unwrap()
    };
    let step = |game: &mut Session, key| {
        let row = game.panel.row.unwrap();
        game.pick(INSPECTION.id, row, key)
    };
    let mut game = open();
    let decks: Vec<u32> = game.mission.world.decks(1).map(|v| v.id).collect();
    assert_eq!(decks.len(), 2);
    let ground = plan(&game);
    assert_eq!(ground["deck"]["name"], "Deck +0");
    assert_eq!(ground["deck"]["below"], "Below: no reference");
    assert!(step(&mut game, '>').is_err());
    step(&mut game, '<').unwrap();
    let upper = plan(&game);
    assert_eq!(upper["deck"]["name"], "Deck +1");
    assert_eq!(upper["deck"]["below"], "Below +0: reference only");
    assert_ne!(upper["mounts"], ground["mounts"]);
    step(&mut game, '<').unwrap();
    let empty = plan(&game);
    assert_eq!(empty["deck"]["name"], "Deck +2");
    assert_eq!(empty["mounts"][0]["parts"], serde_json::json!([]));
    assert!(step(&mut game, '<').is_err());
    step(&mut game, 'i').unwrap();
    assert_eq!(game.vehicle.input, VehicleInput::Extend);
    assert!(game.vehicle.upward());

    let mut game = open();
    step(&mut game, '<').unwrap();
    step(&mut game, 'i').unwrap();
    assert_eq!(game.vehicle.input, VehicleInput::Install);
    let listed = VehicleMenu::listed(&game.mission.world);
    assert_eq!(listed[game.vehicle.vehicle].id, decks[1]);
    frames(&game);
}

/// What: `e -> Examine vehicle` exposes engines, seats, wheels, mass, drag,
/// most-damaged part, and selected part descriptions in `VehiclePlan` without
/// changing web asset schemas.
/// Why: `#528` reported that the examine screen omitted vehicle overview stats
/// and part descriptions shown by BN `veh_interact`.
/// How: spawn a damaged car, open `INSPECTION`, and inspect `summary` and
/// `mounts[*].parts[*].detail`.
#[test]
fn vehicle_plan_includes_overview_stats_and_part_descriptions() {
    let (data, _) = checkout();
    let spec: crt_core::MapSpec = serde_json::from_value(json!({
        "rows": vec![".".repeat(32); 32],
        "terrain": { ".": "t_pavement" }
    }))
    .unwrap();
    let mut game = shelter();
    let mut world =
        crt_core::World::new(spec.build(data).unwrap(), Point { x: 16, y: 16 }).unwrap();
    let calendar = crt_core::Calendar::new(45, 12, 30).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), calendar)
        .unwrap();
    game.mission.world = world;
    let here = game.mission.world.player();
    let (dir, id) = Direction::ALL
        .into_iter()
        .find_map(|dir| {
            let at = Point {
                x: here.x,
                y: here.y - 3,
            };
            let mut copy = game.mission.world.clone();
            let id = copy.spawn_vehicle("car", at, Direction::East, 100).ok()?;
            let adj = here.neighbor(dir)?;
            copy.vehicle_at(adj).filter(|v| v.id == id)?;
            game.mission.world = copy;
            Some((dir, id))
        })
        .expect("spawned car adjacent to survivor");
    game.mission
        .world
        .damage_vehicle_part(id, 0, crt_core::DamageType::True, 20)
        .unwrap();
    examine(&mut game, dir);
    game.key('e').unwrap();
    let plan =
        serde_json::to_value(current(&game, Language::En).unwrap().vehicle_plan.unwrap()).unwrap();
    let summary: Vec<&str> = plan["summary"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        summary.iter().any(|l| l.starts_with("Engines:")),
        "{summary:?}"
    );
    assert!(
        summary
            .iter()
            .any(|l| l.contains("Seats: 4/4") && l.contains("Wheels:")),
        "{summary:?}"
    );
    assert!(
        summary
            .iter()
            .any(|l| l.starts_with("Battery ") && l.ends_with(" (1)")),
        "{summary:?}"
    );
    assert!(
        summary
            .iter()
            .any(|l| l.contains("Speed limit:") && l.contains(" tiles/turn")),
        "{summary:?}"
    );
    assert!(
        summary
            .iter()
            .any(|l| l.starts_with("Mass:") && l.contains("Drag:")),
        "{summary:?}"
    );
    assert!(
        summary.iter().any(|l| l.starts_with("Most damaged:")),
        "{summary:?}"
    );
    assert!(
        summary.len() <= 8,
        "summary should stay compact at 1280x800: {summary:?}"
    );
    assert!(plan["mounts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["parts"].as_array().unwrap())
        .any(|p| !p["detail"].as_str().unwrap_or("").is_empty()));
}

/// Remember a parked bicycle from its front wheel, then forget it from the
/// adjacent controls. Neither tracking nor checking the parked brake costs time.
#[test]
fn tracking_from_examine_and_controls_targets_the_same_bicycle() {
    let mut game = open_floor();
    let seat = game
        .mission
        .world
        .player()
        .neighbor(Direction::North)
        .unwrap();
    game.mission
        .world
        .spawn_vehicle("bicycle", seat, Direction::East, 0)
        .unwrap();
    let before = game.mission.world.elapsed_moves();
    let offers = |game: &Session, key, label: &str| {
        let list = current(game, Language::En).unwrap();
        assert!(
            list.rows
                .iter()
                .any(|row| row.shortcut == Some(key) && row.cells.join(" ").contains(label)),
            "{label} missing in {:?}",
            list.rows
        );
    };
    examine(&mut game, Direction::North);
    offers(&game, 'h', "Pull handbrake");
    game.key('h').unwrap();
    game.cancel();
    examine(&mut game, Direction::NorthEast);
    offers(&game, 'K', "Remember vehicle position");
    game.key('K').unwrap();
    assert_eq!(game.mode, Mode::Move);
    game.scenario_action("control_vehicle").unwrap();
    offers(&game, 'K', "Forget vehicle position");
    game.key('K').unwrap();
    assert_eq!(game.mode, Mode::Move);
    examine(&mut game, Direction::North);
    offers(&game, 'K', "Remember vehicle position");
    assert_eq!(game.mission.world.elapsed_moves(), before);
}
