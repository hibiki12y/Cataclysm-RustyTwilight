//! The turret list through client commands, on a BN military humvee with its
//! M240 turret, parked on an open lot.
use super::*;
use crate::{
    client::{
        tests::{checkout, Table},
        Command, Input, Refused,
    },
    controls::panels::tests::{frames, replayed},
    mission::Start,
    view::panels,
};
use crt_core::{vehicles::VehicleAction, Direction, MapSpec, Point, Survivor, Wave, World};
use serde_json::json;

fn open() -> Command {
    Command::Panel {
        id: PANEL.id.into(),
    }
}

/// A campaign with the survivor on the driver's seat of the humvee, the turret
/// one seat behind. `loaded` puts a belt of rounds into the M240.
fn parked(loaded: bool) -> Session<'static> {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        ranged: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut initial = start.build(data, Some(maps)).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40);40],"fill_ter":"t_pavement"}))
            .unwrap();
    let here = Point { x: 10, y: 10 };
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 8 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_training(initial.character().unwrap()).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
        .unwrap();
    let id = world
        .spawn_vehicle("humvee", here, Direction::East, 100)
        .unwrap();
    if loaded {
        for item in ["belt308", "762_51"] {
            let kind = data.item_kind(item).unwrap();
            world.give_starting_item(kind).unwrap();
        }
    }
    world.vehicle_action(id, VehicleAction::Board).unwrap();
    if loaded {
        let turret = world.vehicle_turrets(id)[0];
        world.reload_turret(turret).unwrap();
    }
    initial.world = world;
    Session::new(initial)
}

fn rows(game: &Session, lang: Language) -> Vec<PanelRow> {
    panels::current(game, lang).unwrap().rows
}

fn aim(row: u64) -> Command {
    Command::Choose {
        panel: PANEL.id.into(),
        row,
        action: '.',
    }
}

/// The list names the turret with its load and says why it cannot fire, on
/// both screen sizes and in both languages; a refused aim takes no time and
/// changes nothing.
#[test]
fn the_turret_list_shows_why_a_turret_refuses() {
    let mut game = parked(false);
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let wanted = [
        (Language::Ko, "포탑에 탄약이 없습니다."),
        (Language::En, "The turret is out of ammo."),
    ];
    for (lang, reason) in wanted {
        let row = &rows(&game, lang)[0];
        assert!(row.detail.starts_with(reason), "{}", row.detail);
    }
    for screen in frames(&game) {
        assert!(
            screen.contains("탄약이 없습니다") || screen.contains("out of ammo"),
            "{screen}"
        );
    }
    let saved = json!(game.mission.world.snapshot().unwrap());
    let row = rows(&game, Language::En)[0].id;
    table.refused(aim(row), &mut game, Refused::NotNow);
    assert_eq!(json!(game.mission.world.snapshot().unwrap()), saved);
}

/// From the driver's seat: take aim, move the cursor and confirm. The square
/// is confirmed once, the shot takes time and replays the same from history.
#[test]
fn a_turret_is_aimed_from_the_driver_seat_and_replays() {
    let mut game = parked(true);
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let row = rows(&game, Language::En)[0].id;
    table.done(aim(row), &mut game);
    let cursor = game.map_cursor().unwrap().at;
    for screen in frames(&game) {
        assert!(
            screen.contains("AIM") || screen.contains("조준"),
            "{screen}"
        );
    }
    let free = game.commands().len();
    let start = game.mission.world.elapsed_moves();
    let at = Point {
        x: cursor.x + 8,
        y: cursor.y,
    };
    game.move_cursor(at).unwrap();
    // One turret shows its line of fire until `t` hides it, for free.
    let lines = |game: &Session| {
        let paths = game.turret_aim().unwrap().paths(&game.mission.world);
        let screens = frames(game);
        assert!(!paths.is_empty() || !screens.iter().any(|s| s.contains('•')));
        let hints = ["Hide lines of fire", "사격 경로 숨기기"];
        let hides = |s: &String| hints.iter().any(|hint| s.contains(hint));
        assert!(screens.iter().all(|s| hides(s) != paths.is_empty()));
        paths.len()
    };
    assert!(lines(&game) > 2);
    table.press(Input::Char('t'), &mut game);
    assert_eq!(lines(&game), 0);
    table.press(Input::Char('t'), &mut game);
    assert!(lines(&game) > 2);
    assert_eq!(game.commands().len(), free);
    game.key('.').unwrap();
    assert!(game.commands().len() > free);
    assert!(game.mission.world.elapsed_moves() > start);
    for screen in frames(&game) {
        assert!(
            screen.contains("포탑") || screen.contains("urret"),
            "{screen}"
        );
    }
    let saved = json!(game.mission.world.snapshot().unwrap());
    let copy = replayed(&game);
    assert_eq!(json!(copy.mission.world.snapshot().unwrap()), saved);
}

/// `t` in the list switches the automatic fire of a turret. It then shoots
/// a foe by itself while the survivor waits, and a replay does the same.
#[test]
fn a_switched_on_turret_fires_by_itself() {
    let mut initial = parked(true).initial.clone();
    // On foot beside the vehicle, so that the wait key only waits.
    let id = initial.world.boarded_vehicle().unwrap().id;
    initial
        .world
        .vehicle_action(id, VehicleAction::Exit)
        .unwrap();
    let turret_at = {
        let world = &initial.world;
        world.turret(world.vehicle_turrets(id)[0]).unwrap().square
    };
    let foe = Point {
        x: turret_at.x,
        y: turret_at.y + 8,
    };
    initial.world.spawn_monster(foe, "mon_zombie").unwrap();
    let mut game = Session::new(initial);
    let turret = { game.mission.world.vehicle_turrets(id)[0] };
    let health = game.mission.world.monsters()[0].hp;
    game.open_panel(PANEL.id).unwrap();
    for frame in frames(&game) {
        assert!(
            frame.contains("자동 사격") || frame.contains("Auto fire"),
            "{frame}"
        );
    }
    game.key('t').unwrap();
    assert!(game.mission.world.turret_auto_fire(turret));
    for frame in frames(&game) {
        assert!(frame.contains("자동") || frame.contains("auto"), "{frame}");
    }
    game.key('\u{1b}').unwrap();
    for _ in 0..3 {
        game.key('.').unwrap();
    }
    let hurt = |game: &Session| {
        game.mission
            .world
            .monsters()
            .first()
            .map_or(true, |m| m.hp < health)
    };
    assert!(hurt(&game));
    let again = replayed(&game);
    assert!(again.mission.world.turret_auto_fire(turret));
    assert!(hurt(&again));
}

/// Auto-aim must skip a closer camouflaged monster hidden by `can_see_monster`
/// and start the cursor on the visible target instead.
#[test]
fn turret_aim_skips_hidden_camouflage_monster() {
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        ranged: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut initial = start.build(data, Some(maps)).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40);40],"fill_ter":"t_pavement"}))
            .unwrap();
    let here = Point { x: 10, y: 10 };
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 8 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_training(initial.character().unwrap()).unwrap();
    world
        .enable_senses(crt_core::Calendar::new(0, 12, 14).unwrap())
        .unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
        .unwrap();
    let id = world
        .spawn_vehicle("humvee", here, Direction::East, 100)
        .unwrap();
    for item in ["belt308", "762_51"] {
        let kind = data.item_kind(item).unwrap();
        world.give_starting_item(kind).unwrap();
    }
    world.vehicle_action(id, VehicleAction::Board).unwrap();
    let turret_ref = world.vehicle_turrets(id)[0];
    world.reload_turret(turret_ref).unwrap();
    let turret_at = world.turret(turret_ref).unwrap().square;
    let hidden = Point {
        x: turret_at.x,
        y: turret_at.y + 9,
    };
    let visible = Point {
        x: turret_at.x,
        y: turret_at.y + 12,
    };
    world
        .spawn_monster(hidden, "mon_zombie_soldier_camo_2")
        .unwrap();
    world.spawn_monster(visible, "mon_zombie").unwrap();
    assert!(world.can_see(hidden));
    assert!(!world.can_see_monster(&world.monsters()[0]));
    assert!(world.can_see_monster(&world.monsters()[1]));
    initial.world = world;
    let mut game = Session::new(initial);
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let row = rows(&game, Language::En)[0].id;
    table.done(aim(row), &mut game);
    assert_eq!(game.map_cursor().unwrap().at, visible);
}

/// What: turret list details and fire-mode notices display localized mode
/// names instead of raw internal tokens like `DEFAULT` or `AUTO`. Why: #409
/// showed `DEFAULT ×1` on vehicle turret rows. How: inspect `mode_label`
/// across modes/languages and check the humvee M240 row detail.
#[test]
fn turret_fire_modes_use_localized_labels() {
    assert_eq!(mode_label(Language::Ko, "DEFAULT", 1), "단발");
    assert_eq!(mode_label(Language::En, "DEFAULT", 1), "Single");
    assert_eq!(mode_label(Language::Ko, "DEFAULT", 4), "점사");
    assert_eq!(mode_label(Language::En, "DEFAULT", 4), "Burst");
    assert_eq!(mode_label(Language::Ko, "AUTO", 5), "연사");
    assert_eq!(mode_label(Language::En, "AUTO", 5), "Auto");
    assert_eq!(
        mode_label(Language::En, "custom_mod_mode", 2),
        "custom_mod_mode"
    );

    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        ranged: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut initial = start.build(data, Some(maps)).unwrap();
    let spec: MapSpec =
        serde_json::from_value(json!({"rows":vec![".".repeat(40);40],"fill_ter":"t_pavement"}))
            .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 10, y: 10 }).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_training(initial.character().unwrap()).unwrap();
    world.enable_injuries().unwrap();
    world.enable_combat().unwrap();
    world.enable_ranged().unwrap();
    world.prepare_gun_mods().unwrap();
    world.prepare_advanced_gun_mods().unwrap();
    world.prepare_burst_fire().unwrap();
    world
        .enable_vehicles(data.vehicle_catalog().unwrap(), initial.calendar().unwrap())
        .unwrap();
    let id = world
        .spawn_vehicle("aapc-gl", Point { x: 10, y: 13 }, Direction::East, 100)
        .unwrap();
    world.vehicle_action(id, VehicleAction::Board).unwrap();
    initial.world = world;
    let mut game = Session::new(initial);
    let mut table = Table::new(&game);
    table.done(open(), &mut game);
    let ko = &rows(&game, Language::Ko)[0].detail;
    let en = &rows(&game, Language::En)[0].detail;
    assert!(!ko.contains("DEFAULT") && !ko.contains("AUTO"), "{ko}");
    assert!(!en.contains("DEFAULT") && !en.contains("AUTO"), "{en}");
    assert!(ko.contains("단발 ×1"), "{ko}");
    assert!(en.contains("Single ×1"), "{en}");
}
