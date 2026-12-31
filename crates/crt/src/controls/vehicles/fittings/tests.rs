//! The new rows of the device list, driven by the commands of a player.

use crt_core::{Direction, MapSpec, Point, World};
use serde_json::{json, Value};

use crate::{
    client::{
        tests::{checkout, Table},
        Command,
    },
    controls::panels::tests::{frames, replayed},
    controls::Session,
    mission::{Mission, Start},
    view::{panels, Language},
};

const LIST: &str = "vehicle-devices";

/// A BN survivor who knows engines, with a tame horse to the east.
fn imported() -> Mission<'static> {
    imported_with(None)
}

/// The same, with the overmap people of the save.
fn imported_with(people: Option<Value>) -> Mission<'static> {
    use std::{
        fs,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static N: AtomicUsize = AtomicUsize::new(0);
    let (data, maps) = checkout();
    let dir = std::env::temp_dir().join(format!(
        "crt-fittings-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let pet = json!({"12":{"bp":"num_bp","eff_type":"pet","duration":1,"intensity":1}});
    let player = json!({"turn":43200,"player":{
        "name":"Kai","abs_pos":[5,5,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "skills":{"mechanics":8,"electronics":8},"stamina":8000,
        "worn":[{"typeid":"backpack"}]},
        "active_monsters":[{"typeid":"mon_horse","pos_abs":[6,5,0],"hp":41,"friendly":-1,
            "effects":{"pet":pet}}]});
    let path = dir.join("test.sav");
    fs::write(&path, format!("# version 30\n{player}")).unwrap();
    if let Some(people) = people {
        let overmap = json!({"layers":vec![json!([["field",32400]]);21],"npcs":people});
        fs::write(dir.join("o.0.0"), format!("# version 30\n{overmap}")).unwrap();
    }
    let map = json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]]}]);
    fs::write(dir.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save.unwrap()),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap()
}

/// The same survivor on a wide open floor.
fn yard(items: &[&str]) -> Mission<'static> {
    let data = &checkout().0;
    let mut mission = imported();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(32); 32],"fill_ter":"t_floor"}))
            .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 16, y: 16 }).unwrap();
    let calendar = crt_core::Calendar::new(45, 12, 30).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(crt_core::Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world.enable_settlement(calendar).unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_senses(calendar).unwrap();
    world.enable_mobility(0).unwrap();
    world.enable_training(mission.character().unwrap()).unwrap();
    world.enable_needs().unwrap();
    world.enable_environment(calendar, 42).unwrap();
    for item in items {
        world
            .give_starting_item(data.item_kind(item).unwrap())
            .unwrap();
    }
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), calendar)
        .unwrap();
    mission.world = world;
    mission
}

/// Place a vehicle so that `wanted` holds, wherever its parts turn out to be.
fn placed(
    mission: &Mission<'static>,
    id: &str,
    wanted: impl Fn(&World, u32) -> bool,
) -> (Mission<'static>, u32) {
    let player = mission.world.player();
    for facing in [
        Direction::East,
        Direction::West,
        Direction::North,
        Direction::South,
    ] {
        for dx in -9i32..=9 {
            for dy in -9i32..=9 {
                let at = Point {
                    x: (i32::from(player.x) + dx).max(0) as u16,
                    y: (i32::from(player.y) + dy).max(0) as u16,
                };
                let mut next = mission.clone();
                let Ok(vehicle) = next.world.spawn_vehicle(id, at, facing, 100) else {
                    continue;
                };
                if wanted(&next.world, vehicle) {
                    return (next, vehicle);
                }
            }
        }
    }
    panic!("no place for {id}");
}

fn has(kind: crt_core::vehicles::FittingKind) -> impl Fn(&World, u32) -> bool {
    move |world, vehicle| {
        world
            .vehicle_fittings(vehicle)
            .iter()
            .any(|f| f.kind == kind)
    }
}

fn open(game: &mut Session<'static>) {
    Table::new(game).done(Command::Panel { id: LIST.into() }, game);
}

fn row(game: &Session, name: &str) -> (u64, String) {
    let list = panels::current(game, Language::En).unwrap();
    let all: Vec<_> = list.rows.iter().map(|row| row.cells.join(" ")).collect();
    let found = list.rows.iter().find(|row| row.cells[1] == name);
    let found = found.unwrap_or_else(|| panic!("no {name} in {all:?}"));
    (found.id, found.cells.join(" "))
}

fn choose(game: &mut Session<'static>, name: &str) {
    let row = row(game, name).0;
    let command = Command::Choose {
        panel: LIST.into(),
        row,
        action: '.',
    };
    Table::new(game).done(command, game);
}

/// Move the cursor of the open list to `to` and confirm it.
fn point_at(game: &mut Session<'static>, to: Point) {
    let from = game.mission.world.player();
    let (dx, dy) = (
        i32::from(to.x) - i32::from(from.x),
        i32::from(to.y) - i32::from(from.y),
    );
    for _ in 0..dx.abs().max(dy.abs()) {
        let key = match (dx.signum(), dy.signum()) {
            (1, 0) => 'l',
            (-1, 0) => 'h',
            (0, 1) => 'j',
            (0, -1) => 'k',
            (1, 1) => 'n',
            (-1, 1) => 'b',
            (1, -1) => 'u',
            _ => 'y',
        };
        game.key(key).unwrap();
    }
    game.key('.').unwrap();
}

/// The screens fit, and a replay of the commands reaches the same state.
fn settled(game: &Session<'static>) -> Value {
    for frame in frames(game) {
        assert!(!frame.contains('…'), "{frame}");
    }
    let saved = json!(game.mission.world.snapshot().unwrap());
    let copy = replayed(game);
    assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
    saved
}

/// Two vehicles of one square, for parts that a shipped vehicle keeps where
/// only a boarded survivor reaches them: a cart with controls, a camera and a
/// battery, and a trailer with an animal compartment.
fn with_carts(mut mission: Mission<'static>) -> Mission<'static> {
    let part = |id: &str, item: &str, location: &str, epower: i32, flags: &[&str]| {
        json!({"type":"vehicle_part","id":id,"item":item,"location":location,
            "symbol":"+","durability":100,"epower":epower,"flags":flags})
    };
    let rows = json!([
        part("t_frame", "frame", "structure", 0, &["MOUNTABLE", "INITIAL_PART"]),
        part("t_wheel", "wheel", "center", 0, &["CONTROLS"]),
        part("t_cam", "frame", "on_roof", -10, &["CAMERA"]),
        part("t_cell", "storage_battery", "under", 0, &["FUEL_STORE"]),
        {"type":"vehicle","id":"t_cart","name":"cart",
            "parts":[{"x":0,"y":0,"parts":["t_frame","t_wheel","t_cam","t_cell"]}]},
        part("animal_compartment", "animal_locker", "center", 0,
            &["CARGO", "CAPTURE_MONSTER_VEH"]),
        {"type":"vehicle","id":"t_trailer","name":"trailer",
            "parts":[{"x":0,"y":0,"parts":["t_frame","animal_compartment"]}]},
    ]);
    let cars = crt_core::vehicles::VehicleCatalog::from_json(&rows.to_string()).unwrap();
    let data = &checkout().0;
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(32); 32],"fill_ter":"t_floor"}))
            .unwrap();
    let start = mission.world.player();
    let mut world = World::new(spec.build(data).unwrap(), start).unwrap();
    let calendar = crt_core::Calendar::new(45, 12, 30).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.set_survivor(crt_core::Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world.enable_monster_tactics().unwrap();
    world.enable_advanced_tactics().unwrap();
    world.enable_lifecycle(42).unwrap();
    world.enable_senses(calendar).unwrap();
    world.enable_mobility(0).unwrap();
    world.enable_training(mission.character().unwrap()).unwrap();
    world.enable_needs().unwrap();
    world.enable_environment(calendar, 42).unwrap();
    world.enable_vehicles(&cars, calendar).unwrap();
    mission.world = world;
    mission
}

/// What: the camera and plow rows switch their parts, which stay on while
/// time passes. Why: both switches were rules that no key reached. How:
/// stand by the controls, choose the row, wait, and replay.
#[test]
fn switches_stay_on_while_turns_pass() {
    use crt_core::vehicles::FittingKind::*;
    for (base, id, kind, name) in [
        (with_carts(yard(&[])), "t_cart", Camera, "Camera system"),
        (yard(&[]), "oldtractor", Plow, "Plow"),
    ] {
        let (mission, vehicle) = placed(&base, id, has(kind));
        let mut game = Session::new(mission);
        open(&mut game);
        assert!(row(&game, name).1.contains("off"));
        choose(&mut game, name);
        assert!(row(&game, name).1.contains("on"), "{id}");
        settled(&game);
        game.key('\u{1b}').unwrap();
        game.replay("...").unwrap();
        let on = game.mission.world.vehicle_fittings(vehicle);
        assert!(on.iter().any(|f| f.kind == kind && f.on), "{id}");
    }
}

/// What: the rack row loads a bicycle and unloads it again. Why: no key
/// reached the rack. How: park a bicycle where the rack can take it, choose
/// the row twice, and replay between.
#[test]
fn the_rack_loads_and_unloads_a_bicycle() {
    use crt_core::vehicles::FittingKind::BikeRack;
    let ready = |world: &World, car: u32| {
        let mut copy = world.clone();
        let rack = copy.vehicle_fittings(car);
        let rack = rack.iter().find(|f| f.kind == BikeRack);
        rack.is_some_and(|f| {
            let answer = copy.use_bike_rack(car, f.part);
            answer.is_err_and(|e| e.to_string().contains("beside the rack"))
        })
    };
    let (base, car) = placed(&yard(&[]), "suv_electric_rack", ready);
    let loads = |world: &World, bike: u32| {
        let mut copy = world.clone();
        let rack = copy.vehicle_fittings(car);
        let rack = rack.iter().find(|f| f.kind == BikeRack).unwrap();
        bike != car && copy.use_bike_rack(car, rack.part).is_ok()
    };
    let (mission, _) = placed(&base, "bicycle", loads);
    let parts = |game: &Session| game.mission.world.vehicles().count();
    let mut game = Session::new(mission);
    assert_eq!(parts(&game), 2);
    open(&mut game);
    assert!(row(&game, "Bike rack").1.contains("empty"));
    choose(&mut game, "Bike rack");
    assert_eq!(parts(&game), 1);
    assert!(!row(&game, "Bike rack").1.contains("empty"));
    settled(&game);
    choose(&mut game, "Bike rack");
    assert_eq!(parts(&game), 2);
    settled(&game);
}

/// What: the harness row ties a tame horse that then stays while turns pass.
/// Why: no key reached the harness, and a hitched animal must not wander off.
/// How: point at the horse, wait, replay, and free it.
#[test]
fn a_harnessed_horse_waits_at_the_cart() {
    use crt_core::vehicles::FittingKind::Harness;
    let mission = imported();
    let horse = mission.world.monsters()[0].position;
    let fits = |world: &World, cart: u32| {
        let mut copy = world.clone();
        let fittings = copy.vehicle_fittings(cart);
        let Some(yoke) = fittings.iter().find(|f| f.kind == Harness) else {
            return false;
        };
        let slot = copy.monsters()[0].spawn_index();
        copy.harness_animal(cart, yoke.part, slot).is_ok()
    };
    let (mission, _) = placed(&mission, "dogsled", fits);
    let mut game = Session::new(mission);
    open(&mut game);
    choose(&mut game, "Harness");
    point_at(&mut game, horse);
    assert!(!row(&game, "Harness").1.contains("empty"));
    let yoked = game.mission.world.monsters()[0].position;
    settled(&game);
    game.key('\u{1b}').unwrap();
    game.replay("..........").unwrap();
    assert_eq!(game.mission.world.monsters()[0].position, yoked);
    open(&mut game);
    choose(&mut game, "Harness");
    assert!(row(&game, "Harness").1.contains("empty"));
    settled(&game);
}

/// What: the carrier row takes a creature in and lets it out. Why: no key
/// reached the carrier. How: point at a rabbit beside the survivor, replay,
/// then point at a free square.
#[test]
fn the_carrier_holds_and_releases_an_animal() {
    use crt_core::vehicles::FittingKind::Carrier;
    let mut mission = with_carts(yard(&[]));
    let player = mission.world.player();
    let beside = Point {
        x: player.x,
        y: player.y + 1,
    };
    mission.world.spawn_monster(beside, "mon_dog").unwrap();
    let takes = |world: &World, car: u32| {
        let mut copy = world.clone();
        let fittings = copy.vehicle_fittings(car);
        fittings
            .iter()
            .find(|f| f.kind == Carrier)
            .is_some_and(|f| copy.use_vehicle_carrier(car, f.part, beside).is_ok())
    };
    let (mission, _) = placed(&mission, "t_trailer", takes);
    let mut game = Session::new(mission);
    open(&mut game);
    // A wild dog can dodge. The turn still passes and the player is told.
    for attempt in 0.. {
        let dog = game.mission.world.monsters()[0].position;
        choose(&mut game, "Animal carrier");
        point_at(&mut game, dog);
        if game.mission.world.monsters().is_empty() {
            break;
        }
        assert!(attempt < 20, "the dog is never caught");
        let frame = frames(&game).pop().unwrap();
        assert!(frame.contains("avoids the carrier"), "{frame}");
    }
    assert!(!row(&game, "Animal carrier").1.contains("empty"));
    settled(&game);
    choose(&mut game, "Animal carrier");
    point_at(&mut game, beside);
    assert_eq!(game.mission.world.monsters().len(), 1);
    settled(&game);
}

/// What: a worn belt shows as a row that mends it with the tool, the part and
/// the skill. Why: a fault in play had no way to be repaired. How: a saved car
/// with the fault, then the row, then a replay.
#[test]
fn a_worn_belt_is_mended_from_the_list() {
    let mission = yard(&["wrench", "drivebelt"]);
    let player = mission.world.player();
    let engine_in_reach = |world: &World, car: u32| {
        let vehicle = world.vehicle(car).unwrap();
        vehicle
            .parts
            .iter()
            .filter(|p| p.part.starts_with("engine_"))
            .filter_map(|p| vehicle.position(p.offset))
            .any(|p| p.x.abs_diff(player.x) <= 1 && p.y.abs_diff(player.y) <= 1)
    };
    let (mut mission, car) = placed(&mission, "car", engine_in_reach);
    let mut saved = json!(mission.world.snapshot().unwrap());
    let parts = saved["vehicles"]["vehicles"][0]["parts"]
        .as_array_mut()
        .unwrap();
    let engine = parts
        .iter()
        .position(|p| p["part"].as_str().unwrap().starts_with("engine_"))
        .unwrap();
    parts[engine]["systems"]["faults"] = json!(["fault_engine_belt_drive"]);
    let saved = serde_json::from_value(saved).unwrap();
    mission
        .world
        .restore_snapshot(&saved, |_| unreachable!())
        .unwrap();
    let mut game = Session::new(mission);
    open(&mut game);
    let cells = row(&game, "Worn drive belt").1;
    assert!(cells.contains("5 min"), "{cells}");
    let before = game.mission.world.elapsed_moves();
    choose(&mut game, "Worn drive belt");
    let faults = game.mission.world.vehicle_part_faults(car, engine);
    assert!(faults.map_or(true, |f| f.is_empty()));
    assert!(game.mission.world.elapsed_moves() > before);
    settled(&game);
}

/// Put the target second so selecting the first nearby vehicle by mistake
/// cannot satisfy a request from its front wheel.
fn scooters(items: &[&str]) -> (Mission<'static>, [u32; 2]) {
    let mut mission = crate::client::tests::shelter().mission;
    mission.world = yard(items).world;
    let world = &mut mission.world;
    world.enable_tank_liquids().unwrap();
    let ids = [Direction::South, Direction::North].map(|dir| {
        let at = world.player().neighbor(dir).unwrap();
        world
            .spawn_vehicle("scooter", at, Direction::East, 50)
            .unwrap()
    });
    (mission, ids)
}

fn inspect_scooter(game: &mut Session, key: char) {
    use crate::controls::{step_key, vehicles::INSPECTION};
    game.scenario_action("examine_manual").unwrap();
    game.key(step_key(Direction::NorthEast)).unwrap();
    game.key('e').unwrap();
    game.pick(INSPECTION.id, game.panel.row.unwrap(), key)
        .unwrap();
}

/// From the front wheel, m should show only faults on this scooter. A saved
/// selection cannot operate the horn or mend a neighbor's identical engine.
#[test]
fn mend_stays_with_the_examined_scooter_through_restore_and_replay() {
    use super::super::{device_id, noise::HORN, use_device, Deed, Mode};
    let (mut mission, [other, target]) = scooters(&["wrench", "drivebelt"]);
    let world = &mut mission.world;
    let engine = world
        .vehicle(target)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.part == "engine_1cyl")
        .unwrap();
    let mut saved = json!(world.snapshot().unwrap());
    for vehicle in saved["vehicles"]["vehicles"].as_array_mut().unwrap() {
        vehicle["parts"][engine]["systems"]["faults"] = json!(["fault_engine_belt_drive"]);
    }
    world
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| unreachable!())
        .unwrap();
    let [foreign, fault] =
        [other, target].map(|id| device_id(world.vehicle(id).unwrap(), &super::BELT, Some(engine)));
    let horn = device_id(world.vehicle(target).unwrap(), &HORN, None);
    let before = world.elapsed_moves();
    let mut game = Session::new(mission);
    inspect_scooter(&mut game, 'm');
    let menu = panels::current(&game, Language::En).unwrap();
    assert_eq!(menu.id, LIST);
    assert_eq!(menu.rows.len(), 1);
    assert_eq!(menu.rows[0].id, fault);
    assert_eq!(panels::selected(&game), Some(fault));
    let saved = json!(game.panel);
    assert_eq!(saved["vehicle_mending"], true);
    let mut invalid = game.panel.clone();
    invalid.pages.clear();
    assert!(game.restore_panel(invalid).is_err());
    for row in [foreign, horn] {
        let mut invalid = game.panel.clone();
        invalid.row = Some(row);
        assert!(game.restore_panel(invalid).is_err());
        assert!(game.pick(LIST, row, '.').is_err());
        assert!(use_device(&mut game, row, &Deed::Act('.')).is_err());
    }
    game.restore_panel(serde_json::from_value(saved).unwrap())
        .unwrap();
    let unclaimed = game.mission.world.clone();
    game.mission
        .world
        .set_vehicle_owner(target, Some("free_merchants"))
        .unwrap();
    assert!(game.pick(LIST, fault, '.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert!(game.commands().is_empty());
    game.mission.world = unclaimed;
    game.pick(LIST, fault, '.').unwrap();
    assert_eq!(game.mode, Mode::Move);
    let world = &game.mission.world;
    assert!(world.elapsed_moves() > before);
    assert!(world
        .vehicle_part_faults(target, engine)
        .unwrap()
        .is_empty());
    assert!(world
        .vehicle_part_faults(other, engine)
        .unwrap()
        .contains("fault_engine_belt_drive"));
    assert_eq!(
        json!(replayed(&game).mission.world.snapshot().unwrap()),
        json!(world.snapshot().unwrap())
    );
}

/// The wheel has no tank, so both liquid actions must look elsewhere on the
/// same scooter. Opening either console must leave the liquid untouched.
#[test]
fn refill_and_siphon_from_a_wheel_open_the_correct_scooter_tank() {
    use super::super::{Mode, VehicleInput, VehicleMenu};
    let (mut mission, [_, target]) = scooters(&["hose"]);
    let world = &mut mission.world;
    let west = world.player().neighbor(Direction::West).unwrap();
    let east = world.player().neighbor(Direction::East).unwrap();
    let bottle = world.place_single_by_id(west, "bottle_plastic").unwrap();
    let gas = world.map().catalog().item_kind("gasoline").unwrap();
    world.place_liquid(bottle, gas, 4).unwrap();
    world.place_single_by_id(east, "canteen").unwrap();
    let before = json!(world.snapshot().unwrap());
    for key in ['f', 's'] {
        let mut game = Session::new(mission.clone());
        inspect_scooter(&mut game, key);
        assert_eq!(game.mode, Mode::Vehicle);
        assert_eq!(game.vehicle.input, VehicleInput::Tanks);
        let world = &game.mission.world;
        assert_eq!(VehicleMenu::nearby(world)[game.vehicle.vehicle].id, target);
        let option = &world.vehicle_tank_options(target)[game.vehicle.index];
        assert_eq!(option.drain, key == 's');
        assert_eq!(
            world.vehicle(target).unwrap().parts[option.part].offset,
            [0, 0]
        );
        assert_eq!(json!(world.snapshot().unwrap()), before);
        assert!(game.commands().is_empty());
    }
}

/// What: the nearby-work list picks the lock of a car door. Why: a locked
/// vehicle door had no way in. How: a saved car with locked doors, the list,
/// and picks until one opens it.
#[test]
fn the_work_list_picks_a_car_door() {
    let mut mission = yard(&["picklocks"]);
    let player = mission.world.player();
    mission
        .world
        .spawn_vehicle(
            "car",
            Point {
                x: player.x + 8,
                y: player.y,
            },
            Direction::East,
            100,
        )
        .unwrap();
    let mut saved = json!(mission.world.snapshot().unwrap());
    let parts = saved["vehicles"]["vehicles"][0]["parts"]
        .as_array_mut()
        .unwrap();
    for part in parts {
        if part["part"].as_str().unwrap().starts_with("door") {
            part["systems"]["locked"] = json!(true);
        }
    }
    // The same car again, where one of its locked doors is beside the survivor.
    let car = saved["vehicles"]["vehicles"][0].clone();
    let mut door = None;
    'places: for dx in -5i32..=5 {
        for dy in -5i32..=5 {
            let mut moved = saved.clone();
            moved["vehicles"]["vehicles"][0] = car.clone();
            moved["vehicles"]["vehicles"][0]["origin"] =
                json!({"x":i32::from(player.x) + dx,"y":i32::from(player.y) + dy});
            let mut next = mission.clone();
            let moved = serde_json::from_value(moved).unwrap();
            if next
                .world
                .restore_snapshot(&moved, |_| unreachable!())
                .is_err()
            {
                continue;
            }
            let beside = (-1i32..=1)
                .flat_map(|x| (-1i32..=1).map(move |y| (x, y)))
                .map(|(x, y)| Point {
                    x: (i32::from(player.x) + x) as u16,
                    y: (i32::from(player.y) + y) as u16,
                })
                .find(|&at| next.world.vehicle_door_locked(at));
            if let Some(at) = beside {
                (mission, door) = (next, Some(at));
                break 'places;
            }
        }
    }
    let door = door.expect("a door beside the survivor");
    let mut game = Session::new(mission);
    for attempt in 0.. {
        game.key('\'').unwrap();
        let list = panels::current(&game, Language::En).unwrap();
        let pick = list
            .rows
            .iter()
            .find(|row| row.cells.join(" ").contains("Pick the lock"))
            .unwrap_or_else(|| panic!("no pick row"));
        let command = Command::Choose {
            panel: list.id.into(),
            row: pick.id,
            action: '.',
        };
        for frame in frames(&game) {
            assert!(!frame.is_empty());
        }
        Table::new(&game).done(command, &mut game);
        if !game.mission.world.vehicle_door_locked(door) {
            break;
        }
        assert!(attempt < 40, "the lock never opens");
        game.key('\u{1b}').unwrap();
    }
    let saved = json!(game.mission.world.snapshot().unwrap());
    let copy = replayed(&game);
    assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
}

/// What: a sled drives off with its horse still in the harness, and the screen
/// shows it. Why: no screen test drove with a hitched animal. How: harness and
/// board in the rules, drive with the keys of the vehicle menu, replay.
#[test]
fn a_harnessed_horse_pulls_the_sled() {
    use crt_core::vehicles::{FittingKind::Harness, VehicleAction};
    let mission = imported();
    let ready = |world: &mut World, sled: u32| {
        let fittings = world.vehicle_fittings(sled);
        let Some(yoke) = fittings.iter().find(|f| f.kind == Harness) else {
            return false;
        };
        let slot = world.monsters()[0].spawn_index();
        world.harness_animal(sled, yoke.part, slot).is_ok()
            && world.vehicle_action(sled, VehicleAction::Board).is_ok()
            && world.vehicle_action(sled, VehicleAction::Start).is_ok()
    };
    let (mut mission, sled) = placed(&mission, "dogsled", |world, sled| {
        let mut copy = world.clone();
        ready(&mut copy, sled)
            && copy
                .vehicle_action(
                    sled,
                    VehicleAction::Drive {
                        steer: 0,
                        throttle: 1,
                    },
                )
                .is_ok_and(|_| copy.player() != world.player())
    });
    assert!(ready(&mut mission.world, sled));
    let mut game = Session::new(mission);
    let from = game.mission.world.player();
    let horse = game.mission.world.monsters()[0].position;
    game.replay("$w.").unwrap();
    let world = &game.mission.world;
    let to = world.player();
    assert_ne!(to, from);
    let pulled = world.monsters()[0].position;
    assert_eq!(
        (
            i32::from(pulled.x) - i32::from(horse.x),
            i32::from(pulled.y) - i32::from(horse.y)
        ),
        (
            i32::from(to.x) - i32::from(from.x),
            i32::from(to.y) - i32::from(from.y)
        )
    );
    settled(&game);
}

/// What: the crew seat row gives a seat to the follower and takes it back. Why:
/// BN's `w` of the vehicle screen had no key. How: import a follower, park a
/// dogsled, pick the row twice, replay.
#[test]
fn a_seat_is_given_to_a_follower() {
    let river = json!([{"name":"River","id":2,"abs_pos":[4,5,0],"my_fac":"your_followers",
        "myclass":"NC_SCAVENGER","attitude":3,"str_max":9,
        "chatbin":{"first_topic":"TALK_NPC_EVAC_SURVIVOR"},"inv":[],
        "body":{"torso":{"hp_cur":50,"hp_max":88}}}]);
    let mission = imported_with(Some(river));
    let (mission, _) = placed(&mission, "dogsled", |world, sled| {
        crate::controls::vehicles::VehicleMenu::nearby(world)
            .iter()
            .any(|v| v.id == sled)
            && !world.crew_seats(sled).is_empty()
    });
    let mut game = Session::new(mission);
    open(&mut game);
    assert!(row(&game, "Crew seat").1.contains("nobody"));
    choose(&mut game, "Crew seat");
    assert!(row(&game, "Crew seat").1.contains("River"));
    settled(&game);
    choose(&mut game, "Crew seat");
    assert!(row(&game, "Crew seat").1.contains("nobody"));
    settled(&game);
}

/// What: the row of a headlight tells where it shines and turns it to a square.
/// Why: BN asks for the direction of a lamp when it is installed, and no key
/// did that. How: a parked car with a headlight in reach, its row pointed at a
/// square behind the car, then a reload and a replay.
#[test]
fn a_headlight_is_turned_from_the_list() {
    let mission = yard(&[]);
    let player = mission.world.player();
    let in_reach = |world: &World, car: u32| {
        let vehicle = world.vehicle(car).unwrap();
        vehicle.facing == Direction::East
            && world.vehicle_at(player).is_none()
            && world.lamp_aims(car).iter().any(|&(part, _)| {
                let at = vehicle.position(vehicle.parts[part].offset).unwrap();
                at.x == player.x && at.y.abs_diff(player.y) == 1
            })
    };
    let (mission, car) = placed(&mission, "motorcycle", in_reach);
    let mut game = Session::new(mission);
    open(&mut game);
    let name = {
        let world = &game.mission.world;
        let (part, _) = world.lamp_aims(car)[0];
        let id = &world.vehicle(car).unwrap().parts[part].part;
        Language::En.vehicle_part_name(world, id).to_string()
    };
    let before = row(&game, &name).1;
    assert!(before.ends_with(" E"), "{before}");
    let before = game.mission.world.elapsed_moves();
    choose(&mut game, &name);
    point_at(
        &mut game,
        Point {
            x: player.x - 9,
            ..player
        },
    );
    assert!(row(&game, &name).1.ends_with(" W"));
    assert_eq!(game.mission.world.elapsed_moves(), before + 100);
    settled(&game);
}

/// What: harness (`84`) and animal carrier (`85`) device rows show localized
/// Korean species names (`말`, `개`) in Korean mode and English names (`horse`,
/// `Labrador mutt`) in English mode.
/// Why: `#334` — `controls/vehicles/fittings.rs` forwarded raw English
/// `f.holds` straight to `DeviceRow.state`, showing `#1-16 마구 cow` and
/// `마구: cow` in Korean mode.
/// How: harness a tame `mon_horse` onto a `dogsled` and load a `mon_dog` into a
/// `t_trailer` carrier, then inspect `super::row::<84>` and `super::row::<85>`
/// under `Language::Ko` and `Language::En`.
#[test]
fn harness_and_carrier_rows_localize_animal_names() {
    use crt_core::vehicles::FittingKind::{Carrier, Harness};

    let mission = imported();
    let fits = |world: &World, cart: u32| {
        let mut copy = world.clone();
        let Some(yoke) = copy
            .vehicle_fittings(cart)
            .into_iter()
            .find(|f| f.kind == Harness)
        else {
            return false;
        };
        let slot = copy.monsters()[0].spawn_index();
        copy.harness_animal(cart, yoke.part, slot).is_ok()
    };
    let (mut mission, sled) = placed(&mission, "dogsled", fits);
    let yoke = mission
        .world
        .vehicle_fittings(sled)
        .into_iter()
        .find(|f| f.kind == Harness)
        .expect("yoke")
        .part;
    let slot = mission.world.monsters()[0].spawn_index();
    mission.world.harness_animal(sled, yoke, slot).unwrap();
    let sled_v = mission.world.vehicle(sled).unwrap();
    assert_eq!(
        super::row::<84>(&mission, sled_v, Some(yoke), Language::Ko).state,
        "말"
    );
    assert_eq!(
        super::row::<84>(&mission, sled_v, Some(yoke), Language::En).state,
        "horse"
    );

    let mut cm = with_carts(yard(&[]));
    let player = cm.world.player();
    let beside = Point {
        x: player.x,
        y: player.y + 1,
    };
    cm.world.spawn_monster(beside, "mon_dog").unwrap();
    let takes = |world: &World, car: u32| {
        let mut copy = world.clone();
        copy.vehicle_fittings(car)
            .into_iter()
            .find(|f| f.kind == Carrier)
            .is_some_and(|f| copy.use_vehicle_carrier(car, f.part, beside).is_ok())
    };
    let (mut cm, trailer) = placed(&cm, "t_trailer", takes);
    let carrier = cm
        .world
        .vehicle_fittings(trailer)
        .into_iter()
        .find(|f| f.kind == Carrier)
        .expect("carrier")
        .part;
    for _ in 0..20 {
        let dog = cm.world.monsters()[0].position;
        cm.world.use_vehicle_carrier(trailer, carrier, dog).ok();
        if cm.world.monsters().is_empty() {
            break;
        }
    }
    assert!(cm.world.monsters().is_empty(), "dog caught");
    let tr_v = cm.world.vehicle(trailer).unwrap();
    assert_eq!(
        super::row::<85>(&cm, tr_v, Some(carrier), Language::Ko).state,
        "개"
    );
    assert_eq!(
        super::row::<85>(&cm, tr_v, Some(carrier), Language::En).state,
        "Labrador mutt"
    );
}
