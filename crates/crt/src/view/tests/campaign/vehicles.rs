//! Operate BN vehicles from the map and console. Only the ordinary key
//! path builds the action history, including numbered parts and cargo.

use super::*;

fn garage(model: &str, fuel: u8) -> Mission<'static> {
    let mut game = empty_garage();
    game.world
        .spawn_vehicle(model, Point { x: 10, y: 10 }, Direction::East, fuel)
        .unwrap();
    game
}
fn empty_garage() -> Mission<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let cars = data.vehicle_catalog().unwrap();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_training(game.character().unwrap()).unwrap();
    world
        .enable_vehicles(cars, game.calendar().unwrap())
        .unwrap();
    game.world = world;
    game
}

/// Start a bicycle, turn from the map, block a moving exit and then
/// brake, stop and dismount. The same movement must replay exactly.
#[test]
fn map_driving_requires_power_and_a_stationary_exit() {
    let initial = garage("bicycle", 0);
    let mut game = Session::new(initial.clone());
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("$ 조작", "$ controls")),
            "{screen}"
        )
    });
    game.key('$').unwrap();
    assert!(game.key('e').is_err());
    assert!(game.commands().is_empty());
    screens(&game, |lang, screen| {
        for label in [
            lang.text("자전거", "Bicycle"),
            "0/20000 ml",
            lang.text("B 승하차", "B board / exit"),
            lang.text("M 수리", "M repair"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("b$ewd").unwrap();
    let world = &game.mission.world;
    assert_eq!(
        world.boarded_vehicle().unwrap().facing,
        Direction::SouthEast
    );
    let now = world.elapsed_moves();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("5 제동", "5 brake")), "{screen}")
    });
    game.key('$').unwrap();
    assert!(game.key('b').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), now);
    game.replay("5$e$b").unwrap();
    assert!(game.mission.world.boarded_vehicle().is_none());
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.world.vehicle(1),
        replay.mission.world.vehicle(1)
    );
    assert_eq!(
        game.mission.world.elapsed_moves(),
        replay.mission.world.elapsed_moves()
    );
}

/// Correct a typed transfer amount and verify that charge flows in both
/// directions. A powered lamp then consumes the actual vehicle energy.
#[test]
fn vehicle_and_portable_power_use_identical_transfer_rows() {
    let mut initial = garage("bicycle_electric", 50);
    let kind = populated_catalog()
        .0
        .item_kind("light_battery_cell")
        .unwrap();
    let cell = initial.world.give_starting_item(kind).unwrap();
    let mut game = Session::new(initial.clone());
    game.replay("$c*41\u{8}0").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("* 수량 40", "* amount 40")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("소형 배터리", "light battery")),
            "{screen}"
        );
    });
    assert!(game.vehicle.valid(&game.mission, game.mode));
    game.replay(".$u*13.").unwrap();
    assert_eq!(game.mission.world.battery(cell).unwrap().charges, 27);
    let before = game.mission.world.vehicle(1).unwrap().battery_j;
    assert_eq!(before, 223000);
    game.replay("$l").unwrap();
    assert!(game.mission.world.vehicle(1).unwrap().battery_j < before);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.world.vehicle(1),
        replay.mission.world.vehicle(1)
    );
}

/// Empty fuel cannot start the engine. Transfer from a nearby filled
/// jerrycan, then check its remaining contents and the starting engine.
#[test]
fn refuelling_takes_only_the_confirmed_amount() {
    let mut initial = garage("motorcycle_cross", 0);
    let item = initial
        .world
        .place_single_by_id(Point { x: 10, y: 9 }, "jerrycan")
        .unwrap();
    let kind = populated_catalog().0.item_kind("gasoline").unwrap();
    initial.world.place_liquid(item, kind, 500).unwrap();
    let mut game = Session::new(initial);
    game.replay("$b$").unwrap();
    assert!(game.key('e').is_err());
    game.replay("f*113.").unwrap();
    assert_eq!(game.mission.world.contents(item).unwrap().charges, 387);
    assert_eq!(game.mission.vehicle_report().unwrap().transferred, 113);
    game.replay("$e").unwrap();
    assert!(game.mission.world.boarded_vehicle().unwrap().engine_on);
    // The needle of the sidebar reads the tank of the engine. These few
    // millilitres leave it at the empty end.
    let (fuel, left, room) = game.mission.world.vehicle_gauge(1).unwrap();
    assert_eq!((fuel.as_str(), left), ("gasoline", 113));
    assert!(room > left);
}

/// Stow a filled bottle taken from the ground and retrieve it to a worn
/// jacket. The vessel and its nested liquid must retain their original ids.
#[test]
fn cargo_round_trip_preserves_both_physical_ids() {
    let mut initial = garage("bicycle", 0);
    let data = &populated_catalog().0;
    let jacket = initial
        .world
        .give_starting_item(data.item_kind("jacket_leather").unwrap())
        .unwrap();
    let bottle = initial
        .world
        .place_single_by_id(Point { x: 10, y: 9 }, "bottle_plastic")
        .unwrap();
    let liquid = initial
        .world
        .place_liquid(bottle, data.item_kind("water_clean").unwrap(), 2)
        .unwrap();
    initial
        .world
        .apply(crt_core::Action::ToggleInstance(jacket));
    let mut game = Session::new(initial);
    game.replay("$o.").unwrap();
    assert!(game.mission.world.instance(bottle).is_none());
    assert!(game.mission.world.cargo_item(bottle).is_some());
    game.replay("$t.").unwrap();
    assert_eq!(game.mission.world.contents(bottle).unwrap().id, liquid);
    assert!(game.mission.world.cargo_item(bottle).is_none());
}

/// Remove an actual bicycle horn using a nearby screwdriver. Enter the
/// part id and reinstall it on the original mount without using a new horn.
#[test]
fn workbench_part_selection_and_id_entry_survive_replay() {
    let mut initial = garage("bicycle", 0);
    initial
        .world
        .place_single_by_id(Point { x: 10, y: 9 }, "screwdriver")
        .unwrap();
    let mut game = Session::new(initial.clone());
    game.replay("$x3").unwrap();
    screens(&game, |lang, screen| {
        let horn = lang.text("자전거 경적", "bicycle horn");
        assert!(screen.contains(horn), "{screen}")
    });
    game.replay(".$i").unwrap();
    let index = game
        .mission
        .world
        .vehicle(1)
        .unwrap()
        .parts
        .iter()
        .position(|p| p.offset == [0, 0])
        .unwrap()
        + 1;
    game.replay(&format!("{index}/horn_bicycle.")).unwrap();
    assert!(game.vehicle.valid(&game.mission, game.mode));
    game.key('.').unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 30_000);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.world.vehicle(1),
        replay.mission.world.vehicle(1)
    );
}

/// The assembly and deployment pages remain usable with no nearby vehicle.
/// Check both translations and minimum-size rendering through ordinary keys.
#[test]
fn assembly_actions_stay_visible_before_and_after_folding() {
    let mut initial = empty_garage();
    initial
        .world
        .enable_settlement(initial.calendar().unwrap())
        .unwrap();
    initial.world.enable_vehicle_assembly().unwrap();
    let mut game = Session::new(initial);
    let tile = game
        .mission
        .world
        .player()
        .neighbor(Direction::East)
        .unwrap();
    game.mission
        .world
        .place_single_by_id(tile, "foldframe")
        .unwrap();
    game.replay("$n1s").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            lang.text("접이식 경량 프레임", "foldable light frame"),
            "foldable-light frame",
            lang.text("놓을 방향", "place"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay(".$h1d").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            lang.text("조립 차량", "Custom vehicle"),
            lang.text("차체 기준", "local"),
            lang.text("접이식 경량 프레임", "foldable light frame"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    let before = game.mission.world.elapsed_moves();
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    game.replay("z.$v1s").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("조립 차량", "Custom vehicle")),
            "{screen}"
        );
        assert!(screen.contains(" ml"), "{screen}");
    });
    game.key('.').unwrap();
    assert!(game.mission.world.folded_vehicles().next().is_none());
}

/// Select the salvaged horn using free previous/next part actions. The
/// resulting command must replay on a clean copy using the physical horn.
#[test]
fn installation_list_records_the_selected_part() {
    let mut initial = garage("bicycle", 0);
    initial
        .world
        .place_single_by_id(Point { x: 10, y: 9 }, "screwdriver")
        .unwrap();
    let mut game = Session::new(initial.clone());
    game.replay("$x3.$i1").unwrap();
    let time = game.mission.world.elapsed_moves();
    game.replay("><").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), time);
    assert_eq!(game.vehicle.part, "horn_bicycle");
    game.key('.').unwrap();
    assert!(game.commands().ends_with("$i1/horn_bicycle.."));
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.world.vehicle(1),
        replay.mission.world.vehicle(1)
    );
}

/// Ride across a real terrain pit, then reopen the console. Both languages
/// show the puncture, remaining wheel HP and inability to start rolling.
#[test]
fn a_broken_wheel_is_shown_on_the_map_and_in_the_vehicle_console() {
    let mut game = empty_garage();
    let (data, _) = populated_catalog();
    let mut rows = vec![".".repeat(32); 32];
    rows[10].replace_range(12..=12, "o");
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":rows,"fill_ter":"t_pavement","terrain":{"o":"t_pit"}
    }))
    .unwrap();
    let mut w = World::new(spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
    w.set_survivor(Survivor::new(data)).unwrap();
    w.seed_combat(42);
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_ranged().unwrap();
    w.enable_vehicles(data.vehicle_catalog().unwrap(), game.calendar().unwrap())
        .unwrap();
    w.enable_traps(42).unwrap();
    w.enable_vehicle_hazards(42).unwrap();
    w.spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
        .unwrap();
    game.world = w;
    let mut session = Session::new(game);
    session.replay("$b$ew").unwrap();
    let check = |lang: Language, screen: &str| {
        assert!(screen.contains(lang.text("펑크", "Puncture")), "{screen}");
        assert!(screen.contains("40→0 HP"), "{screen}");
    };
    screens(&session, check);
    session.key('$').unwrap();
    screens(&session, |lang, screen| {
        check(lang, screen);
        assert!(
            screen.contains(lang.text("바퀴 지지 불가", "No wheel support")),
            "{screen}"
        );
    });
}

/// Use the vehicle keys to switch both appliances and choose an actual
/// cargo mount. The compact panel must keep its footer and replay the slot.
#[test]
fn refrigeration_switches_and_selected_hold_replay_in_both_languages() {
    let mut initial = empty_garage();
    let time = initial.calendar().unwrap();
    let world = &mut initial.world;
    world.enable_needs().unwrap();
    world.enable_environment(time, 42).unwrap();
    world.enable_food_temperature().unwrap();
    world.enable_vehicle_refrigeration().unwrap();
    world
        .spawn_vehicle("food_truck", Point { x: 14, y: 10 }, Direction::East, 50)
        .unwrap();
    let apple = world
        .give_starting_item(populated_catalog().0.item_kind("apple").unwrap())
        .unwrap();
    let holds = world.cargo_holds(1);
    let row = holds.iter().position(|h| h.name == "minifreezer").unwrap();
    let part = holds[row].part;
    let mut game = Session::new(initial.clone());
    game.replay("$").unwrap();
    screens(&game, |_, screen| {
        assert!(
            screen.contains("0/30 W") && screen.contains("0/45 W"),
            "{screen}"
        );
    });
    game.replay("y$k$").unwrap();
    screens(&game, |lang, screen| {
        for text in [
            lang.text("Y 냉장  켬", "Y fridge  on"),
            lang.text("K 냉동  켬", "K freezer  on"),
            "30/30 W",
            "45/45 W",
        ] {
            assert!(screen.contains(text), "{screen}");
        }
    });
    game.replay(&format!("o1{}", ">".repeat(row + 1))).unwrap();
    assert!(game.vehicle.valid(&game.mission, game.mode));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("< > 적재칸", "< > Hold")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("소형 냉동고", "minifreezer")),
            "{screen}"
        );
    });
    game.replay(".$t").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("소형 냉동고", "minifreezer")),
            "{screen}"
        )
    });
    let mut copied = Session::new(initial);
    copied.replay(game.commands()).unwrap();
    let v = copied.mission.world.vehicle(1).unwrap();
    assert_eq!(v.cargo, [apple]);
    assert_eq!(v.cargo_parts, [part]);
    assert_eq!(Some(v), game.mission.world.vehicle(1));
}

/// In both layouts and languages, select one of two identical freezers,
/// confirm the exact mount and replay the saved key sequence. The group
/// control must report partial power and turn the active freezer off.
#[test]
fn individual_coolers_show_the_selected_switch_and_partial_draw() {
    let mut initial = empty_garage();
    let time = initial.calendar().unwrap();
    let w = &mut initial.world;
    w.enable_needs().unwrap();
    w.enable_environment(time, 42).unwrap();
    w.enable_food_temperature().unwrap();
    w.enable_vehicle_refrigeration().unwrap();
    let mut old = initial.clone();
    old.world
        .spawn_vehicle(
            "icecream_truck",
            Point { x: 14, y: 10 },
            Direction::East,
            50,
        )
        .unwrap();
    let mut legacy = Session::new(old);
    legacy.replay("$").unwrap();
    assert!(legacy.key('j').is_err());
    legacy.replay("k").unwrap();
    assert_eq!(
        legacy.mission.world.vehicle(1).unwrap().cooling_parts.len(),
        2
    );

    let w = &mut initial.world;
    w.enable_compartment_cooling().unwrap();
    w.spawn_vehicle(
        "icecream_truck",
        Point { x: 14, y: 10 },
        Direction::East,
        50,
    )
    .unwrap();
    let mut game = Session::new(initial.clone());
    game.replay("$").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("J 냉장·냉동", "J coolers")),
            "{screen}"
        );
    });
    game.replay("jj").unwrap();
    assert_eq!(game.vehicle.index, 1);
    assert!(game.vehicle.valid(&game.mission, game.mode));
    let mount = crate::controls::VehicleMenu::coolers(&game.mission.world, 1)
        .nth(1)
        .unwrap()
        .part;
    screens(&game, |lang, screen| {
        for text in [
            lang.text(". 전원 전환", ". toggle"),
            "0/45 W",
            &format!("> 2   #{}", mount + 1),
        ] {
            assert!(screen.contains(text), "{screen}");
        }
    });
    game.replay(".").unwrap();
    assert_eq!(game.mission.vehicle_report().unwrap().cooler, Some(mount));
    screens(&game, |lang, screen| {
        let switched = format!("#{} {}", mount + 1, lang.text("켬", "on"));
        assert!(screen.contains(&switched), "{screen}");
    });
    let mut copy = Session::new(initial);
    copy.replay(game.commands()).unwrap();
    assert_eq!(copy.mission.world.vehicle(1), game.mission.world.vehicle(1));
    game.replay("$").unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("일부 켬", "partial")), "{screen}");
        assert!(screen.contains("45/90 W"), "{screen}");
    });
    game.replay("k").unwrap();
    assert!(game
        .mission
        .world
        .vehicle(1)
        .unwrap()
        .cooling_parts
        .is_empty());
}

/// Mapgen's joined vehicles and assembled ones must have a readable name in the panel, the look
/// text and a combat line, at both sizes and in both languages. A saved world is edited to hold
/// the flag, because only mapgen sets it.
#[test]
fn a_wreck_and_an_assembled_vehicle_are_named_in_both_languages() {
    let at = Point { x: 10, y: 10 };
    let initial = |wreck: bool| {
        let mut game = empty_garage();
        let (data, _) = populated_catalog();
        let spec: MapSpec = serde_json::from_value(serde_json::json!({
            "rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"
        }))
        .unwrap();
        let fresh = || {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
            w.set_survivor(Survivor::new(data)).unwrap();
            w.enable_wave(crt_core::Wave::CURRENT).unwrap();
            w.enable_vehicles(data.vehicle_catalog().unwrap(), Default::default())
                .unwrap();
            w.enable_vehicle_assembly().unwrap();
            w
        };
        let mut w = fresh();
        w.spawn_vehicle("bicycle", at, Direction::East, 0).unwrap();
        let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        edit_bicycle(&mut saved, wreck);
        let mut restored = fresh();
        restored
            .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(fresh()))
            .unwrap();
        game.world = restored;
        game
    };
    for (wreck, ko, en) in [
        (true, "잔해", "Wreckage"),
        (false, "조립 차량", "Custom vehicle"),
    ] {
        let mut game = Session::new(initial(wreck));
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let name = language.text(ko, en);
            assert!(view.inspect(&game.mission, at).contains(name));
            let id = crt_core::Combatant::Vehicle(1);
            assert_eq!(view.actor(&game.mission, &id), name);
        }
        game.replay("$").unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        });
    }
}

fn edit_bicycle(value: &mut serde_json::Value, wreck: bool) {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("prototype").is_some_and(|p| p == "bicycle") {
                if wreck {
                    map.insert("systems".into(), serde_json::json!({"wreck": true}));
                } else {
                    map.insert("prototype".into(), "none".into());
                }
            }
            map.values_mut().for_each(|v| edit_bicycle(v, wreck));
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(|v| edit_bicycle(v, wreck)),
        _ => {}
    }
}

/// The list of a vehicle says behind the name how many items a loaded sack
/// holds, on every level: hammer, zipper bag, screwdriver and bottle.
#[test]
fn a_loaded_sack_shows_how_much_it_holds() {
    let mut initial = garage("bicycle", 0);
    initial.world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let sack = super::item_names::filled_sack(&mut initial.world, Point { x: 10, y: 9 });
    let mut game = Session::new(initial);
    game.replay("$o.").unwrap();
    assert!(game.mission.world.cargo_item(sack).is_some());
    game.replay("$t").unwrap();
    screens(&game, |lang, screen| {
        let row = screen
            .lines()
            .find(|row| row.contains(&format!("#{sack}  canvas sack")));
        let row = row.unwrap_or_else(|| panic!("{screen}"));
        assert!(row.contains(lang.text("내용물 4개", "4 items")), "{screen}");
    });
}

/// The log names the monster, the vehicle and the health lost, and says when a
/// monster shoves one, in both languages at both sizes. The report panel rolls
/// no accuracy for such a blow. Why: the survivor must see what happens to the
/// car without reading the parts.
#[test]
fn a_monster_at_the_car_is_reported() {
    use crt_core::{Action, Calendar};
    let mut initial = empty_garage();
    let w = &mut initial.world;
    w.enable_wave(crt_core::Wave::CURRENT).unwrap();
    w.enable_injuries().unwrap();
    w.enable_combat().unwrap();
    w.enable_senses(Calendar::default()).unwrap();
    w.spawn_vehicle("car", Point { x: 10, y: 11 }, Direction::East, 0)
        .unwrap();
    assert_eq!(
        w.apply(Action::Open(Direction::South)),
        crt_core::Outcome::Opened
    );
    for _ in 0..2 {
        w.apply(Action::Step(Direction::South));
    }
    w.apply(Action::Close(Direction::North));
    w.spawn_monster(Point { x: 10, y: 9 }, "mon_zombie_hulk")
        .unwrap();
    let mut game = Session::new(initial);
    for _ in 0..20 {
        game.key('.').unwrap();
        if game.mission.world.combat_report().is_some() {
            break;
        }
    }
    let news = crate::view::messages::news(&game, true, false);
    for (language, label, car) in [
        (Language::Ko, "차량 파손", "자동차  -"),
        (Language::En, "Vehicle hit", "Car  -"),
    ] {
        assert!(
            news.iter().any(|m| {
                let line = m.text(language);
                line.starts_with(label) && line.contains(car)
            }),
            "{label}"
        );
    }
    game.key('?').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("전투 기록", "COMBAT")),
            "{screen}"
        );
        assert!(
            !screen.contains("Attack roll 0") && !screen.contains("명중 판정 0"),
            "{screen}"
        );
    });
}

/// Put blood and a label on the rear mount of a bicycle and a lit atomic lamp
/// on the front one, by a saved world that only an import could make.
fn marked_bicycle(blood: u32, label: &str) -> Mission<'static> {
    let mut game = empty_garage();
    let (data, _) = populated_catalog();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"
    }))
    .unwrap();
    let fresh = || {
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.enable_vehicles(data.vehicle_catalog().unwrap(), Default::default())
            .unwrap();
        w.enable_vehicle_assembly().unwrap();
        w
    };
    let mut w = fresh();
    w.spawn_vehicle("bicycle", Point { x: 10, y: 10 }, Direction::East, 0)
        .unwrap();
    let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
    let parts = saved["vehicles"]["vehicles"][0]["parts"]
        .as_array_mut()
        .unwrap();
    let rear = serde_json::json!([-1, 0]);
    let at = parts.iter().position(|p| p["offset"] == rear).unwrap();
    parts[at]["systems"] = serde_json::json!({"blood": blood, "label": label});
    // The first row of the part list, on the middle mount.
    parts[0]["systems"] = serde_json::json!({"blood": blood});
    parts.push(
        serde_json::json!({"part":"atomic_lamp","offset":[1,0],"hp":1,"charges":0,
        "systems":{"lit":"own"}}),
    );
    let mut restored = fresh();
    restored
        .restore_snapshot(&serde_json::from_value(saved).unwrap(), |_| Ok(fresh()))
        .unwrap();
    game.world = restored;
    game
}

/// A bloody mount is drawn pink, above 200 red. A step onto a labelled mount
/// says the text, cut to the screen, also in the message log and after the
/// keys are replayed. The look text, the part list and the state line show the
/// marks. Both languages, both sizes.
#[test]
fn blood_and_labels_show_on_the_map_and_in_the_lists() {
    let at = Point { x: 9, y: 10 };
    for (blood, color) in [(0, 81), (200, 211), (201, 203)] {
        let game = Session::new(marked_bicycle(blood, "약"));
        let view = View {
            language: Language::En,
            color: true,
        };
        let frame = view.frame(&game, 80, 24);
        assert!(frame.contains(&format!("\x1b[38;5;{color}mV")), "{blood}");
    }
    let long = "약상자".repeat(33);
    for label in ["medicine", long.as_str()] {
        let initial = marked_bicycle(9, label);
        let mut game = Session::new(initial.clone());
        for language in [Language::Ko, Language::En] {
            let view = View {
                language,
                color: false,
            };
            let look = view.inspect(&game.mission, at);
            assert!(look.contains(language.text("피 묻음", "bloodstained")));
            assert!(look.contains(language.text("라벨: ", "label: ")), "{look}");
        }
        game.replay("$m").unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text("피 묻음", "bloodst")), "{screen}");
        });
        let mut game = Session::new(initial.clone());
        game.replay("$").unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text("조명 켬", "Lit")), "{screen}");
        });
        let mut game = Session::new(initial.clone());
        game.replay("s").unwrap();
        assert_eq!(game.mission.world.player(), at);
        let start = label.chars().take(8).collect::<String>();
        screens(&game, |lang, screen| {
            let said = format!("{}: {start}", lang.text("여기 라벨", "Label here"));
            assert!(screen.contains(&said), "{screen}");
        });
        let news = crate::view::messages::news(&game, true, true);
        assert!(format!("{news:?}").contains("Label here: "), "{news:?}");
        let mut replay = Session::new(initial);
        replay.replay(game.commands()).unwrap();
        assert_eq!(frame(&replay, Language::Ko), frame(&game, Language::Ko));
    }
}

/// The cargo list of a stocked car names the liquid of a vessel before its
/// compartment, so both fit at 56 columns. The list is longer than a page.
#[test]
fn stocked_cargo_shows_its_liquids() {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let items: Vec<_> = std::iter::once("cola")
        .chain(std::iter::repeat("rag").take(30))
        .collect();
    let cars = crt_core::vehicles::VehicleCatalog::from_json(
        &serde_json::json!([
            {"type":"vehicle_part","id":"trunk","item":"frame","durability":40,
             "flags":["CARGO"],"size":"100 L"},
            {"type":"vehicle","id":"car","parts":[{"x":0,"y":0,"part":"trunk"}],
             "items":[{"x":0,"y":0,"chance":100,"items":items}]}
        ])
        .to_string(),
    )
    .unwrap();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":vec![".".repeat(32);32],"fill_ter":"t_pavement"
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 9, y: 9 }).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    let calendar = game.calendar().unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_needs().unwrap();
    world.enable_environment(calendar, 42).unwrap();
    world.enable_food_temperature().unwrap();
    world.enable_training(game.character().unwrap()).unwrap();
    world.enable_vehicles(&cars, calendar).unwrap();
    world.enable_vehicle_refrigeration().unwrap();
    world
        .spawn_stocked_vehicle("car", Point { x: 10, y: 10 }, Direction::East, 0, 1)
        .unwrap()
        .unwrap();
    game.world = world;
    let mut session = Session::new(game);
    session.replay("$t").unwrap();
    screens(&session, |lang, screen| {
        assert!(
            screen.contains(lang.text(
                "aluminum can dark cola ×1  #1 강철 프레임",
                "aluminum can dark cola ×1  #1 steel frame"
            )),
            "{screen}"
        );
    });
}

/// What: a tank at the pump stands under the name of its vehicle in the
/// language of the player. Why: the core knows the English name only, so a
/// Korean screen showed that. How: put a car beside the survivor and read
/// the row of an offer to fill one of its tanks in both languages.
#[test]
fn a_tank_is_listed_with_the_translated_name_of_its_vehicle() {
    use crt_core::work::{Answer, Ask, Job, Offer, Order, Plan, Target, Words, Worker};
    let mut game = empty_garage();
    let at = Point { x: 10, y: 18 };
    let car = game.world.spawn_vehicle("car", at, Direction::East, 0);
    let offer = Offer {
        job: Job::named("gas_pump").unwrap(),
        order: Order {
            worker: Worker::Survivor,
            target: Target::Here,
            pick: format!("veh/{}/0", car.unwrap()),
            tool: None,
            answer: Answer::None,
        },
        label: Some(Words::new("steel frame", "steel frame")),
        ask: Ask::Nothing,
        plan: Ok(Plan::default()),
    };
    let game = Session::new(game);
    for (language, title) in [
        (Language::Ko, "주유기에서 담기: 자동차: 강철 프레임"),
        (Language::En, "Take from the pump: Car: steel frame"),
    ] {
        let list = language.work_rows(&game, vec![offer.clone()], None);
        assert_eq!(list.rows[0].cells[0], title);
    }
}

/// What: `$ -> T` formats perishable cargo using `Language::freshness` instead
/// of raw `age_seconds`, and shows a carrying-capacity refusal when inventory
/// volume is full (`#537`, `#538`). Why: raw `976088s` obscured spoiled food
/// and `menu.blocked` fell back to a generic supplies message. How: stow an
/// `apple` and a `weldtank` into a `food_truck`, wield a `pockknife` under
/// manual pickup with empty pockets, open `$ -> T`, inspect freshness text,
/// then try taking `weldtank` and check both languages.
#[test]
fn cargo_take_shows_freshness_and_capacity_errors_in_both_languages() {
    let mut initial = empty_garage();
    let time = initial.calendar().unwrap();
    let (data, _) = populated_catalog();
    let world = &mut initial.world;
    world.enable_needs().unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_environment(time, 42).unwrap();
    world.enable_food_temperature().unwrap();
    world.enable_vehicle_refrigeration().unwrap();
    world
        .spawn_vehicle("food_truck", Point { x: 14, y: 10 }, Direction::East, 50)
        .unwrap();
    let apple = world
        .give_starting_item(data.item_kind("apple").unwrap())
        .unwrap();
    let tank = world
        .give_starting_item(data.item_kind("weldtank").unwrap())
        .unwrap();
    let knife = world
        .give_starting_item(data.item_kind("pockknife").unwrap())
        .unwrap();
    assert_eq!(
        world.apply(crt_core::Action::ToggleInstance(knife)),
        crt_core::Outcome::Wielded(data.item_kind("pockknife").unwrap())
    );
    world.set_manual_pickup(true);
    let mut game = Session::new(initial);
    // Stow apple and welding tank into the truck cargo hold.
    for id in [apple, tank] {
        game.replay("$o").unwrap();
        let idx = game
            .vehicle
            .items(&game.mission.world, game.mission.world.vehicle(1).unwrap())
            .iter()
            .position(|it| it.id == id)
            .unwrap();
        game.vehicle.index = idx;
        game.key('.').unwrap();
    }
    game.replay("$t").unwrap();
    let v = game.mission.world.vehicle(1).unwrap();
    let items = game.vehicle.items(&game.mission.world, v);
    assert_eq!(items.len(), 2);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("신선", "Fresh")),
            "expected freshness label in {screen}"
        );
        assert!(
            !screen.contains(" 0s"),
            "expected no raw age_seconds suffix in {screen}"
        );
    });
    let tank_idx = items.iter().position(|it| it.id == tank).unwrap();
    game.vehicle.index = tank_idx;
    assert_eq!(
        game.mission.world.cargo_pickup_outcome(tank),
        Some(Outcome::NoStorage)
    );
    assert!(game.key('.').is_err());
    assert!(game.vehicle.blocked);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text(
                "가방 용량이 부족하여 꺼낼 수 없습니다.",
                "Not enough storage space to carry that."
            )),
            "{screen}"
        );
        assert!(
            !screen.contains(lang.text(
                "위치·차량 상태·필요 물품을 확인하세요.",
                "Check position, vehicle state and supplies."
            )),
            "{screen}"
        );
    });
}
