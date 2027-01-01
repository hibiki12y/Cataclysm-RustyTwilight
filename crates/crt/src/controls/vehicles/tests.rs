//! Two devices that exist only in the tests, on a vehicle that no other test
//! uses. One belongs to the whole vehicle, the other to each of its wheels.
use super::*;
use crate::{
    client::{
        tests::{encode, Table},
        Command, Refused,
    },
    controls::panels::tests::{frames, game, reload, replayed, stocked},
    mission::CampaignRules,
    view::panels,
};
use crt_core::Wave;
use serde_json::json;

const MODEL: &str = "scooter_electric";

pub(super) const LAMP: Device = Device {
    number: 200,
    moving: true,
    mounts: |game, v| {
        let here = v.prototype == MODEL && game.world.in_wave(2);
        here.then_some(None).into_iter().collect()
    },
    row: |_, v, _, lang| DeviceRow {
        name: lang
            .text("전조등과 계기판 조명", "Headlight and dashboard")
            .into(),
        state: if v.lights_on {
            lang.text("켜짐 10 W", "on 10 W").into()
        } else {
            lang.text("꺼짐", "off").into()
        },
        detail: lang
            .text(
                "켜 두면 배터리를 쓰고, 주변의 적이 멀리서도 차량을 알아봅니다.",
                "Uses the battery and shows the vehicle to enemies far away.",
            )
            .into(),
        enabled: true,
    },
    act: |game, id, _, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        game.world.vehicle_action(id, VehicleAction::ToggleLights)?;
        Ok(Step::Changed)
    },
};

pub(super) const WHEEL: Device = Device {
    number: 201,
    moving: false,
    mounts: |_, v| {
        let wheels = v.parts.iter().enumerate();
        wheels
            .filter(|(_, p)| v.prototype == MODEL && p.part == "wheel_small")
            .map(|(i, _)| Some(i))
            .collect()
    },
    row: |_, v, part, lang| {
        let hp = v.parts[part.unwrap()].hp;
        DeviceRow {
            name: lang
                .text("작은 바퀴의 공기", "Air in the small wheel")
                .into(),
            state: format!("{hp} HP"),
            detail: String::new(),
            enabled: hp > 0,
        }
    },
    act: |game, id, part, deed| match deed {
        Deed::Act('.') => Ok(Step::Text {
            field: "loss",
            label: ("뺄 양", "Amount to let out"),
            text: String::new(),
            limit: 3,
        }),
        Deed::Text { text, .. } => {
            let loss = text.parse().context("not a number")?;
            let part = part.context("a wheel is a part")?;
            let kind = crt_core::DamageType::True;
            game.world.damage_vehicle_part(id, part, kind, loss)?;
            Ok(Step::Changed)
        }
        _ => bail!("no such action"),
    },
};

/// Stand beside the scooter in a new campaign.
fn parked() -> Session<'static> {
    let mut initial = game().initial.clone();
    let here = initial.world.player();
    let placed = [-3i32, 3].into_iter().chain([-2, 2, -1, 1]).any(|dy| {
        let y = (i32::from(here.y) + dy.signum()) as u16;
        let at = crt_core::Point { x: here.x, y };
        let world = &mut initial.world;
        world.spawn_vehicle(MODEL, at, Direction::East, 50).is_ok()
    });
    assert!(placed);
    Session::new(initial)
}

fn open() -> Command {
    Command::Panel {
        id: DEVICE_LIST.id.into(),
    }
}

fn rows(game: &Session, lang: Language) -> Vec<(u64, Vec<String>, bool)> {
    let list = panels::current(game, lang).unwrap();
    let rows = list.rows.into_iter();
    rows.map(|row| (row.id, row.cells, row.enabled)).collect()
}

/// The rows of the two devices of the tests, in English.
fn tested(game: &Session) -> Vec<(u64, Vec<String>, bool)> {
    let mut all = rows(game, Language::En);
    all.retain(|row| [200, 201].contains(&(row.0 >> 24 & 0xff)));
    all
}

/// Every number must be unique, because the history keeps only the number.
#[test]
fn devices_have_unique_numbers() {
    let numbers: std::collections::BTreeSet<_> = DEVICES.iter().map(|d| d.number).collect();
    assert_eq!(numbers.len(), DEVICES.len());
    assert!(!numbers.contains(&0));
}

/// The bicycle of the garage has only its bell, so a campaign of the release
/// before has no device for it. Neither the buttons, F1 nor the console mention
/// the list then, and a client that asks for it is refused.
#[test]
fn a_vehicle_without_devices_shows_no_list() {
    let mut with = parked();
    let release = Wave::of_release("0.209.0").unwrap();
    let mut without = stocked(CampaignRules::Wave(release));
    for (game, found) in [(&mut with, true), (&mut without, false)] {
        let listed = |game: &Session| game.lists().any(|def| def.id == DEVICE_LIST.id);
        assert_eq!(listed(game), found);
        let labels = Language::En.choices(game);
        assert_eq!(labels.iter().any(|item| item.label == "Devices"), found);
        game.key('$').unwrap();
        for frame in frames(game) {
            let hint = ["장치 7: Esc→9/F1", "Devices 7: Esc→9/F1"];
            assert_eq!(
                hint.iter().any(|text| frame.contains(text)),
                found,
                "{frame}"
            );
        }
        game.key('$').unwrap();
        let mut table = Table::new(game);
        if found {
            table.done(open(), game);
        } else {
            table.refused(open(), game, Refused::Gone);
        }
    }
}

/// Both sizes and both languages show each name, state and detail in full.
#[test]
fn every_device_fits_on_the_smallest_screen() {
    let mut game = parked();
    game.open_panel(DEVICE_LIST.id).unwrap();
    let screens = frames(&game);
    for (lang, screens) in [Language::Ko, Language::En]
        .into_iter()
        .zip(screens.chunks(2))
    {
        let rows = rows(&game, lang);
        // Alongside the three test rows are the horn, light, brake hold and motor.
        assert_eq!(rows.len(), 7);
        for screen in screens {
            for text in rows.iter().flat_map(|(_, cells, _)| cells) {
                assert!(screen.contains(text.as_str()), "{text}\n{screen}");
            }
            assert!(screen.contains(lang.text("Enter 전환", "Enter Switch")));
            assert!(!screen.contains('…'), "{screen}");
        }
    }
}

/// Switch the lamp, let some air out of a wheel and break it. Each step is
/// recorded once, tells its new state and survives a save and a replay.
#[test]
fn a_device_works_the_same_live_saved_and_replayed() {
    let mut game = parked();
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let ids: Vec<_> = tested(&game).iter().map(|row| row.0).collect();
    let choose = |row, action| Command::Choose {
        panel: DEVICE_LIST.id.into(),
        row,
        action,
    };
    let v = |game: &Session| game.mission.world.vehicles().last().unwrap().clone();
    table.done(choose(ids[0], '.'), &mut game);
    assert!(v(&game).lights_on);
    assert!(frames(&game).iter().any(|f| f.contains("on 10 W")));

    let wheel = (ids[1] & 0xff_ffff) as usize - 1;
    let full = v(&game).parts[wheel].hp;
    for (loss, left) in [("5", full - 5), ("999", 0)] {
        let moves = game.commands().len();
        table.done(choose(ids[1], '.'), &mut game);
        assert_eq!(game.commands().len(), moves, "asking is not an action");
        // Save while the text is open.
        let mut game2 = reload(&game);
        for game in [&mut game, &mut game2] {
            for ch in loss.chars().chain(['\n']) {
                game.key(ch).unwrap();
            }
            assert_eq!(v(game).parts[wheel].hp, left);
        }
        assert!(encode(&game2) == encode(&game));
        assert_eq!(frames(&game2), frames(&game));
        let state = format!("{left} HP");
        assert!(frames(&game).iter().all(|f| f.contains(&state)));
    }
    // The broken wheel stays in the list but cannot be used.
    assert!(!tested(&game)[1].2);
    let saved = json!(game.mission.world.snapshot().unwrap());
    assert!(game.pick(DEVICE_LIST.id, ids[1], '.').is_err());
    let unknown = choose(ids[1] + (1 << 24), '.');
    table.refused(unknown, &mut game, Refused::Gone);
    assert_eq!(json!(game.mission.world.snapshot().unwrap()), saved);
    let copy = replayed(&game);
    assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
}

/// A moving vehicle keeps the row that needs a stop, but refuses it. A game
/// with older rules does not have the lamp at all.
#[test]
fn a_device_obeys_the_motion_and_the_rules_of_the_game() {
    let mut game = parked();
    let id = game.mission.world.vehicles().last().unwrap().id;
    let list = VehicleMenu::nearby(&game.mission.world);
    let index = list.iter().position(|v| v.id == id).unwrap();
    game.replay(&format!("${}b", "]".repeat(index))).unwrap();
    game.replay("$e").unwrap();
    let moved = ["$w$.", "$s$."].into_iter().any(|keys| {
        game.replay(keys).is_ok() && game.mission.world.boarded_vehicle().unwrap().speed != 0
    });
    assert!(moved);
    game.open_panel(DEVICE_LIST.id).unwrap();
    let enabled: Vec<_> = tested(&game).iter().map(|row| row.2).collect();
    assert_eq!(enabled, [true, false, false]);
    // The horn works while the scooter moves.
    assert!(rows(&game, Language::En)[0].2);

    let world = &game.mission.world;
    assert_eq!(world.wave(), Some(Wave::CURRENT));
    let v = world.vehicle(id).unwrap();
    // The wheel adds both the cruise switch and the target speed prompt.
    assert_eq!(devices(&game.mission, v).count(), 9);
    let older = stocked(CampaignRules::Wave(Wave::of_release("0.208.0").unwrap()));
    assert_eq!(devices(&older.mission, v).count(), 2);
}

/// What: the cruise control device cycles target speed through the panel, and
/// both KO and EN vehicle consoles display the active cruise target at 56x21
/// and 80x24. Why: client boundary & UI check for `veh-cruise`. How: open
/// `vehicle-devices` beside the scooter, switch Cruise control, check replay
/// and both screen sizes.
#[test]
fn cruise_device_cycles_and_shows_on_vehicle_screen() {
    let mut game = parked();
    let id = game.mission.world.vehicles().last().unwrap().id;
    let index = VehicleMenu::nearby(&game.mission.world)
        .iter()
        .position(|v| v.id == id)
        .unwrap();
    game.replay(&format!("${}b", "]".repeat(index))).unwrap();
    let mut table = Table::new(&game);
    table.done(
        Command::Panel {
            id: DEVICE_LIST.id.into(),
        },
        &mut game,
    );
    let cruise = panels::current(&game, Language::En)
        .unwrap()
        .rows
        .into_iter()
        .find(|row| row.cells[1] == "Cruise control")
        .unwrap()
        .id;
    table.done(
        Command::Choose {
            panel: DEVICE_LIST.id.into(),
            row: cruise,
            action: '.',
        },
        &mut game,
    );
    assert_eq!(game.mission.world.vehicle_cruise(id), Some(1));
    for screen in frames(&game) {
        assert!(
            screen.contains("순항 제어") || screen.contains("Cruise control"),
            "{screen}"
        );
    }
    let saved = json!(game.mission.world.snapshot().unwrap());
    let copy = replayed(&game);
    assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
    game.key('\u{1b}').unwrap();
    game.key('$').unwrap();
    let index = VehicleMenu::nearby(&game.mission.world)
        .iter()
        .position(|v| v.id == id)
        .unwrap();
    for _ in 0..index {
        game.key(']').unwrap();
    }
    for (i, screen) in frames(&game).iter().enumerate() {
        let want = if i < 2 { "순항 +1" } else { "Cruise +1" };
        assert!(screen.contains(want), "{screen}");
    }
}

/// What: the removal of a wheel names the jack and the strength it needs, in
/// both languages at both sizes. Why: `veh-workshop` acceptance 1. How: open
/// the removal list of the vehicle screen on the scooter's wheel.
#[test]
fn a_wheel_removal_names_its_jack() {
    let mut game = parked();
    game.replay("$x").unwrap();
    let id = VehicleMenu::nearby(&game.mission.world)[game.vehicle.vehicle].id;
    let world = &game.mission.world;
    let wheel = (0..world.vehicle(id).unwrap().parts.len())
        .find(|&i| {
            let need = world.vehicle_jacking(id, &VehicleWork::Remove(i));
            need.is_some_and(|need| !need.lift)
        })
        .expect("a wheel");
    game.vehicle.index = wheel;
    let shown = frames(&game);
    let (ko, en) = shown.split_at(2);
    assert!(ko.iter().all(|f| f.contains("필요: 잭")), "{}", ko[0]);
    assert!(en.iter().all(|f| f.contains("Needs jack")), "{}", en[0]);
}

/// What: removing a heavy non-`NEEDS_JACKING` part names the lift quality and
/// strength in both languages at 56x21 and 80x24. Why: `veh-workshop` `LIFT`
/// requirement UI check. How: park a car and pick a part whose `jacking` has
/// `lift == true`.
#[test]
fn a_heavy_part_removal_names_its_lift() {
    let mut initial = game().initial.clone();
    let data = initial.world.map().catalog();
    let spec: crt_core::MapSpec =
        serde_json::from_value(json!({"rows": vec![".".repeat(32); 32], "fill_ter": "t_floor"}))
            .unwrap();
    let mut world =
        crt_core::World::new(spec.build(data).unwrap(), crt_core::Point { x: 16, y: 16 }).unwrap();
    let calendar = crt_core::Calendar::new(45, 12, 30).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(crt_core::Survivor::new(data)).unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), calendar)
        .unwrap();
    initial.world = world;
    let here = initial.world.player();
    let placed = (-5i32..=5)
        .flat_map(|dx| (-5i32..=5).map(move |dy| (dx, dy)))
        .find_map(|(dx, dy)| {
            let at = crt_core::Point {
                x: (i32::from(here.x) + dx).max(0) as u16,
                y: (i32::from(here.y) + dy).max(0) as u16,
            };
            let mut copy = initial.clone();
            let id = copy
                .world
                .spawn_vehicle("car", at, Direction::East, 50)
                .ok()?;
            let ok = VehicleMenu::nearby(&copy.world).iter().any(|v| v.id == id);
            ok.then_some((copy, id))
        });
    let (initial, id) = placed.expect("a car beside the survivor");
    let mut game = Session::new(initial);
    game.replay("$x").unwrap();
    let world = &game.mission.world;
    let heavy = (0..world.vehicle(id).unwrap().parts.len())
        .find(|&i| {
            world
                .vehicle_jacking(id, &VehicleWork::Remove(i))
                .is_some_and(|need| need.lift)
        })
        .expect("a heavy non-jacking part");
    game.vehicle.index = heavy;
    let shown = frames(&game);
    let (ko, en) = shown.split_at(2);
    assert!(ko.iter().all(|f| f.contains("필요: 인양기")), "{}", ko[0]);
    assert!(en.iter().all(|f| f.contains("Needs lift")), "{}", en[0]);
}

/// `VehicleMenu::nearby` excludes an adjacent vehicle hidden behind opaque
/// walls when senses are enabled, while still listing a visible one.
#[test]
fn nearby_excludes_vehicle_behind_opaque_walls() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut data, maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
    data.enable_implant_rules();
    let data: &'static crt_core::Catalog = Box::leak(Box::new(data));
    let maps: &'static crt_core::MapLibrary = Box::leak(Box::new(maps));
    let temp = std::env::temp_dir().join(format!("crt-blind-vehicles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
    let raw = serde_json::json!({
        "turn": 43200,
        "player": {
            "name": "Explorer",
            "abs_pos": [4, 4, 0],
            "str_max": 8,
            "dex_max": 8,
            "int_max": 8,
            "per_max": 8,
            "stamina": 8000,
            "my_bionics": [
                {"id": "bio_power_storage", "powered": false},
                {"id": "bio_blindfold", "powered": false}
            ],
            "power_level": "90 kJ",
            "max_power_level": "100 kJ"
        }
    });
    std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
    let map =
        serde_json::json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_pavement",144]]}]);
    std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map.to_string()).unwrap();
    let save = crt_core::BnSave::load_world(&temp.join("test.sav"), data);
    let _ = std::fs::remove_dir_all(&temp);
    let save = save.unwrap();
    let mut mission = crate::mission::Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let cart_at = mission.world.player().neighbor(Direction::East).unwrap();
    let cart = mission
        .world
        .spawn_vehicle("shopping_cart", cart_at, Direction::East, 0)
        .unwrap();
    assert!(mission.world.can_see(cart_at));
    assert!(VehicleMenu::nearby(&mission.world)
        .iter()
        .any(|v| v.id == cart));
    mission.world.set_bionic("bio_blindfold", true).unwrap();
    assert!(!mission.world.can_see(cart_at));
    assert!(VehicleMenu::nearby(&mission.world).is_empty());
}

/// Checks: pressing physical `Esc` inside a vehicle submenu (e.g. `$-` Liquid tanks)
/// returns to the `$` Drive view first, and a second `Esc` closes the vehicle panel.
/// Why: guards against `BUG-14` where `Esc` exited the entire `$` panel immediately.
/// How: enter `$`, switch to `-`, send `Input::Esc` through `client::apply` twice,
/// verifying mode and `vehicle.input` after each press.
#[test]
fn vehicle_submenu_esc_returns_to_drive_before_exiting() {
    let (data, maps) = crate::client::tests::checkout();
    let mut mission = crate::mission::Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(crt_core::Survivor::new(data)),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let at = Direction::ALL
        .into_iter()
        .filter_map(|d| mission.world.player().neighbor(d))
        .find(|&p| {
            mission
                .world
                .map()
                .at(p)
                .is_some_and(|c| c.move_cost().is_some() && c.furniture.is_none())
        })
        .expect("open neighbor for shopping_cart");
    mission
        .world
        .spawn_vehicle("shopping_cart", at, Direction::East, 0)
        .unwrap();
    let mut game = Session::new(mission);
    game.key('$').unwrap();
    assert_eq!(game.mode, Mode::Vehicle);
    game.key('-').unwrap();
    assert_eq!(game.vehicle.input, VehicleInput::Tanks);

    let mut table = crate::client::tests::Table::new(&game);
    table.press(crate::client::Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Vehicle);
    assert_eq!(game.vehicle.input, VehicleInput::Drive);

    game.key('i').unwrap();
    game.key('/').unwrap();
    assert!(game.vehicle.editing);
    table.press(crate::client::Input::Esc, &mut game);
    assert!(!game.vehicle.editing);
    assert_eq!(game.mode, Mode::Vehicle);
    assert_eq!(game.vehicle.input, VehicleInput::Install);
    table.press(crate::client::Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Vehicle);
    assert_eq!(game.vehicle.input, VehicleInput::Drive);

    table.press(crate::client::Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
}

/// Vehicle drive refusals surface localized `Said` reasons rather than opaque
/// `not_now` errors across terminal, SDL, and web clients (`#289`).
/// Setup: board a parked `scooter_electric` in `Mode::Vehicle`, attempt to
/// accelerate with the engine off, stop a stopped engine, brake while stopped,
/// then start the engine and attempt to turn at `0 km/h`.
#[test]
fn drive_refusals_return_localized_said_messages() {
    use crate::controls::{panels::Said, Mode};
    use crt_core::vehicles::DriveRefusal;

    let mut game = parked();
    let id = VehicleMenu::nearby(&game.mission.world)[0].id;
    game.key('$').unwrap();
    assert_eq!(game.mode, Mode::Vehicle);
    game.vehicle_key('b').unwrap();

    // Accelerating before starting the engine returns Said(EngineOff).
    let err = game.vehicle_key('w').unwrap_err();
    let said = err.downcast_ref::<Said>().expect("Said for EngineOff");
    assert_eq!(said.0.text(Language::En), "Start the engine first.");
    assert_eq!(said.0.text(Language::Ko), "먼저 시동을 켜야 합니다.");

    // Braking while stationary returns Said(Stationary).
    let err = game.vehicle_key('5').unwrap_err();
    let said = err.downcast_ref::<Said>().expect("Said for Stationary");
    assert_eq!(
        said.0.text(Language::En),
        "The vehicle is already stationary."
    );

    // Turning at 0 km/h with engine running returns Said(NoMovement).
    game.vehicle_key('e').unwrap();
    assert!(game.mission.world.vehicle(id).unwrap().engine_on);
    let err = game.vehicle_key('a').unwrap_err();
    let said = err.downcast_ref::<Said>().expect("Said for NoMovement");
    assert_eq!(
        said.0.text(Language::En),
        "No movement requested. Accelerate or reverse first."
    );
    assert_eq!(
        said.0.text(Language::Ko),
        "차량이 정지해 있어 움직일 수 없습니다. 먼저 가속하거나 후진하세요."
    );

    // Attempting to exit while the engine runs returns DriveRefusal::EngineRunning.
    let err = game
        .mission
        .world
        .vehicle_action(id, VehicleAction::Exit)
        .unwrap_err();
    let why = err
        .downcast_ref::<DriveRefusal>()
        .expect("DriveRefusal::EngineRunning");
    assert_eq!(
        drive_refusal(why).text(Language::En),
        "Stop the engine before leaving."
    );
    assert_eq!(
        drive_refusal(why).text(Language::Ko),
        "내리기 전에 먼저 시동을 끄세요."
    );

    // Verify rotor-aloft and insufficient-wheel wording helpers too.
    assert_eq!(
        drive_refusal(&DriveRefusal::RotorsAloft).text(Language::En),
        "The rotors keep the vehicle aloft."
    );
    assert_eq!(
        drive_refusal(&DriveRefusal::InsufficientWheels).text(Language::Ko),
        "바퀴 지지가 부족해 지상에서 이동할 수 없습니다."
    );
    assert_eq!(
        drive_refusal(&DriveRefusal::AlignCardinalBorder).text(Language::En),
        "Align straight (N/S/E/W) before crossing the area boundary."
    );
    assert_eq!(
        drive_refusal(&DriveRefusal::AlignCardinalBorder).text(Language::Ko),
        "지역 경계를 넘기 전에 동·서·남·북 중 한 방향으로 정렬하세요."
    );
    assert_eq!(
        drive_refusal(&DriveRefusal::OutOfFuel).text(Language::En),
        "Not enough fuel or battery power."
    );
    assert_eq!(
        drive_refusal(&DriveRefusal::OutOfFuel).text(Language::Ko),
        "연료나 배터리가 부족합니다."
    );
}
