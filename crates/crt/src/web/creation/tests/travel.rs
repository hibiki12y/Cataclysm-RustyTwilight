mod chart;
mod levels;
mod look;
mod melee;
mod nearby;
mod pickup;
mod safety;

use super::*;
use crate::controls::step_key;
use crt_core::{
    character::OvermapOrigin,
    overmap::{ScenarioStart, Vertical},
    Direction, Wave, World,
};
use std::collections::BTreeSet;

fn shelter(seed: u64) -> Session<'static> {
    shelter_with_rules(seed, Default::default())
}

fn shelter_with_rules(seed: u64, rules: crate::mission::CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Lee".into()),
        location: Some("sloc_shelter".into()),
        map_start: true,
        ..Default::default()
    };
    let mut setup = start(data, seed, &options);
    setup.campaign_rules = rules;
    Session::new(setup.build(data, Some(maps)).unwrap())
}

fn cemetery() -> Session<'static> {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Sky".into()),
        scenario: "surrounded".into(),
        profession: "marsoc".into(),
        location: Some("sloc_cemetery".into()),
        freeform: true,
        map_start: true,
        ..Default::default()
    };
    Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap())
}

/// Each police device starts with its own charged cell. Resume before
/// activation and check the identities and charges of all three copies.
#[test]
fn police_officer_starts_with_a_battery_in_each_device() {
    let game = play("evacuee", "cop");
    let check = |world: &World<'_>| {
        let mut ids = BTreeSet::new();
        for name in ["two_way_radio", "flashlight", "tazer"] {
            let tool = world
                .instances()
                .find(|it| it.position.is_none() && world.item_id(it.kind) == name)
                .unwrap();
            let mut children = world.nested(tool.id);
            let cell = children
                .next()
                .unwrap_or_else(|| panic!("missing battery in {name}"));
            assert!(children.next().is_none());
            assert_eq!(world.item_id(cell.kind), "light_disposable_cell");
            assert!(world.instance(cell.id).is_none());
            assert!(!world.tool_running(tool.id));
            assert!(!world.can_load_tool_cell(tool.id));
            assert_eq!(world.removable_tool_cell(tool.id).unwrap().0, cell.id);
            assert_eq!(world.battery(cell.id).unwrap().charges, 300);
            assert!(ids.insert((tool.id, cell.id)));
        }
        assert!(!world
            .instances()
            .any(|it| it.position.is_none() && world.item_id(it.kind) == "light_disposable_cell"));
        assert_eq!(world.elapsed_moves(), 0);
        ids
    };
    let pairs = check(&game.mission.world);
    let mut loaded = reload(&game);
    assert_eq!(check(&loaded.mission.world), pairs);
    let world = &loaded.mission.world;
    let lamp = world
        .item_uses()
        .into_iter()
        .find(|it| world.item_id(it.kind) == "flashlight")
        .unwrap();
    let row = crate::controls::uses::row(&lamp).unwrap();
    loaded.open_panel("use-item").unwrap();
    loaded.pick("use-item", row, '.').unwrap();
    let active = reload(&loaded);
    let world = &active.mission.world;
    assert_eq!(world.running_charges(lamp.item), Some(299));
    for (tool, cell) in pairs {
        if tool != lamp.item {
            assert_eq!(world.removable_tool_cell(tool).unwrap().0, cell);
            assert_eq!(world.battery(cell).unwrap().charges, 300);
        }
    }
}

/// Fire once, open the two physical reload choices and resume on the
/// second one. Only that magazine can move from the pouch into the pistol.
#[test]
fn police_officer_can_reload_from_the_issued_leg_pouch() {
    use crate::{
        client::{tests::Table, Command, Input},
        view::panels::current,
    };
    let mut game = play("evacuee", "cop");
    let world = &game.mission.world;
    let pouch = world
        .instances()
        .find(|it| world.item_id(it.kind) == "legpouch_large")
        .unwrap();
    assert!(pouch.equipped);
    let [first, second] = world
        .nested(pouch.id)
        .map(|it| it.id)
        .collect::<Vec<_>>()
        .try_into()
        .expect("two spares in the worn leg pouch");
    assert_eq!(world.elapsed_moves(), 0);
    for id in [first, second] {
        let (round, count) = world.magazine_load(id).unwrap();
        assert_eq!((world.item_id(round), count), ("45_jhp", 12));
        assert!(world.instance(id).is_none());
    }
    let mut desk = Table::new(&game);
    desk.type_keys("*10", &mut game);
    desk.press(Input::Down, &mut game);
    desk.press(Input::Down, &mut game);
    desk.press(Input::Char('.'), &mut game);
    let gun = game.mission.world.wielded_ranged().unwrap();
    assert_eq!(gun.rounds, 11);
    let previous = gun.magazine_id.unwrap();
    let before = game.mission.world.elapsed_moves();
    desk.done(
        Command::Action {
            id: "reload_item".into(),
        },
        &mut game,
    );
    desk.press(Input::Char('r'), &mut game);
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.id, "reload-item");
    assert_eq!(list.rows.len(), 2);
    for (row, id) in list.rows.iter().zip([first, second]) {
        assert!(row.cells[0].ends_with(&format!("#{id}")));
        assert_eq!(row.cells[2], "leg magazine pouch");
    }
    desk.press(Input::Down, &mut game);
    let mut game = reload(&game);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    desk.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    let prompt = current(&game, Language::En).unwrap();
    assert_eq!(prompt.title, "Eject USP .45 magazine from USP .45?");
    assert_eq!(prompt.rows[0].shortcut, Some('1'));
    assert_eq!(prompt.rows[1].shortcut, Some('2'));
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.nested(pouch.id).count(), 2);
    desk.press(Input::Char('1'), &mut game);
    let game = reload(&game);
    let world = &game.mission.world;
    let loaded = world.wielded_ranged().unwrap();
    assert_eq!((loaded.magazine_id, loaded.rounds), (Some(second), 12));
    assert_eq!(
        world.nested(pouch.id).map(|it| it.id).collect::<Vec<_>>(),
        [first]
    );
    assert_eq!(world.magazine_load(first), Some((gun.ammo.unwrap(), 12)));
    assert_eq!(world.magazine_load(previous), Some((gun.ammo.unwrap(), 11)));
    assert_eq!(
        world.elapsed_moves() - before,
        u64::from(world.elapsed_cost(128 + world.handling_cost(previous).unwrap()))
    );
}

/// With empty hands the fire key must offer the soldier's actual rifle.
/// Cancel without spending time, then reload the menu and compare the
/// digit with Enter, including the magazine and the replayed aim state.
#[test]
fn quick_draw_from_the_shoulder_aims_the_issued_rifle() {
    use crate::{
        client::{tests::Table, Input},
        controls::Mode,
    };
    let mut game = play("evacuee", "soldier");
    let mut desk = Table::new(&game);
    let rifle = game
        .mission
        .world
        .instances()
        .find(|it| it.equipped && game.mission.world.item_id(it.kind) == "m4a1")
        .unwrap()
        .id;
    assert_eq!(game.mission.world.weapon_instance(), None);
    desk.press(Input::Char('*'), &mut game);
    let en = crate::view::panels::current(&game, Language::En).unwrap();
    assert_eq!(en.id, "fire");
    let row = en
        .rows
        .iter()
        .find(|r| r.cells[0].starts_with("Wield: M4A1"))
        .unwrap();
    assert!(row.cells[0].ends_with("(30)"), "{row:?}");
    let ko = crate::view::panels::current(&game, Language::Ko).unwrap();
    assert!(ko
        .rows
        .iter()
        .any(|r| r.id == row.id && r.cells[0].starts_with("손에 들기: ")));
    desk.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert!(game.mission.world.worn_armor_ids().any(|id| id == rifle));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    desk.press(Input::Char('*'), &mut game);
    let mut digit = reload(&game);
    desk.press(Input::Char(row.shortcut.unwrap()), &mut digit);
    assert_eq!(digit.mode, Mode::Aim);
    let world = &digit.mission.world;
    assert_eq!(world.weapon_instance(), Some(rifle));
    assert!(!world.worn_armor_ids().any(|id| id == rifle));
    assert_eq!(world.wielded_ranged().unwrap().rounds, 30);
    assert!(world.elapsed_moves() > 0);
    let aimed = reload(&digit);
    assert_eq!(aimed.mode, Mode::Aim);
    assert_eq!(aimed.mission.world.weapon_instance(), Some(rifle));
    desk.press(Input::Enter, &mut game);
    assert_eq!(game.commands(), digit.commands());
    assert_eq!(game.mission.world.elapsed_moves(), world.elapsed_moves());
}

/// The police outfit specifies the holster for this loaded pistol. Resume
/// before and after drawing with the fire key to catch a loose or copied gun.
#[test]
fn police_officer_draws_the_issued_pistol_and_aims() {
    use crate::{
        client::{tests::Table, Input},
        controls::Mode,
    };
    let game = play("evacuee", "cop");
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves(), 0);
    assert_eq!(world.weapon_instance(), None);
    let [draw] = world.quick_draws().try_into().expect("one holstered gun");
    assert_eq!(draw.rounds, 12);
    let host = world.instance(draw.holster).unwrap();
    assert!(host.equipped);
    assert_eq!(world.item_id(host.kind), "holster");
    assert!(!world
        .instances()
        .any(|it| world.item_id(it.kind) == "usp_45"));

    let mut game = reload(&game);
    assert_eq!(game.mission.world.quick_draws(), [draw]);
    let mut table = Table::new(&game);
    table.press(Input::Char('*'), &mut game);
    let list = crate::view::panels::current(&game, Language::En).unwrap();
    assert_eq!(list.id, "fire");
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].cells[0], "Draw: USP .45 from holster (12)");
    table.press(Input::Enter, &mut game);
    assert_eq!(game.mode, Mode::Aim);
    let world = &game.mission.world;
    assert_eq!(world.weapon_instance(), Some(draw.gun));
    assert_eq!(world.nested(draw.holster).count(), 0);
    let gun = world.wielded_ranged().unwrap();
    assert_eq!(world.item_id(gun.weapon), "usp_45");
    assert_eq!(world.item_id(gun.magazine.unwrap()), "usp45mag");
    assert_eq!(world.item_id(gun.ammo.unwrap()), "45_jhp");
    assert_eq!((gun.rounds, gun.capacity), (12, 12));
    let loaded = reload(&game);
    assert_eq!(loaded.mode, Mode::Aim);
    assert_eq!(loaded.mission.world.weapon_instance(), Some(draw.gun));
    assert_eq!(loaded.mission.world.wielded_ranged(), Some(gun));
}

/// A digit must draw the same pistol as Enter and record its physical row.
/// Compare both paths from a saved police outfit, then reload the aimed gun.
#[test]
fn quick_draw_digit_replays_the_same_pistol_as_enter() {
    use crate::{
        client::{tests::Table, Input},
        controls::Mode,
    };
    let mut game = play("evacuee", "cop");
    let [draw] = game.mission.world.quick_draws().try_into().unwrap();
    let mut desk = Table::new(&game);
    desk.press(Input::Char('*'), &mut game);
    let mut enter = reload(&game);
    desk.press(Input::Enter, &mut enter);
    desk.press(Input::Char('1'), &mut game);
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.commands(), enter.commands());
    assert_eq!(game.mission.world.elapsed_moves(), 76);
    let loaded = reload(&game);
    assert_eq!(loaded.mode, Mode::Aim);
    assert_eq!(loaded.mission.world.weapon_instance(), Some(draw.gun));
    assert_eq!(loaded.mission.world.wielded_ranged().unwrap().rounds, 12);
}

/// The sniper's M24 and pistol have distinct holsters. Keep each digit with
/// its gun when the cursor moves or a filter hides the other row.
#[test]
fn quick_draw_digits_stay_with_the_visible_guns() {
    use crate::{
        client::{tests::Table, Input},
        controls::Mode,
    };
    let mut game = play("evacuee", "sniper_police");
    let [pistol, rifle] = game.mission.world.quick_draws().try_into().unwrap();
    let mut desk = Table::new(&game);
    desk.press(Input::Char('*'), &mut game);
    let list = crate::view::panels::current(&game, Language::En).unwrap();
    let [first, second] = list.rows.as_slice() else {
        panic!("{list:?}")
    };
    assert!(first.selected && !second.selected);
    assert_eq!((first.shortcut, second.shortcut), (Some('1'), Some('2')));
    let terminal = crate::view::View {
        language: Language::En,
        color: false,
    };
    let frame = terminal.frame(&game, 80, 24);
    assert!(
        frame.contains("> 1 Draw: USP") && frame.contains("  2 Draw: M24"),
        "{frame}"
    );
    let mut enter = reload(&game);
    desk.press(Input::Enter, &mut enter);
    assert_eq!(enter.mode, Mode::Aim);
    assert_eq!(enter.mission.world.weapon_instance(), Some(pistol.gun));
    assert_eq!(enter.mission.world.wielded_ranged().unwrap().rounds, 12);

    let mut direct = reload(&game);
    desk.press(Input::Char('2'), &mut direct);
    assert_eq!(direct.mode, Mode::Aim);
    assert_eq!(direct.mission.world.weapon_instance(), Some(rifle.gun));
    assert_eq!(direct.mission.world.quick_draws(), [pistol]);

    let mut other = reload(&game);
    desk.press(Input::Down, &mut other);
    desk.press(Input::Char('1'), &mut other);
    assert_eq!(other.mission.world.weapon_instance(), Some(pistol.gun));
    assert_eq!(other.mission.world.quick_draws(), [rifle]);
    assert_eq!(other.commands(), enter.commands());

    desk.press(Input::Char('/'), &mut game);
    desk.press(Input::Char('1'), &mut game);
    assert_eq!(game.text_field().unwrap().text, "1");
    desk.press(Input::Backspace, &mut game);
    game.type_text("M24").unwrap();
    desk.press(Input::Enter, &mut game);
    let mut game = reload(&game);
    let shown = crate::view::panels::current(&game, Language::Ko).unwrap();
    assert_eq!(shown.rows.len(), 1);
    assert_eq!(shown.rows[0].id, second.id);
    assert_eq!(shown.rows[0].shortcut, Some('2'));
    let frame = terminal.frame(&game, 80, 24);
    assert!(
        frame.contains("> 2 Draw: M24") && !frame.contains("Draw: USP"),
        "{frame}"
    );
    let before = game.commands().to_owned();
    for key in ['0', '1', '3', '9'] {
        assert!(game.key(key).is_err());
    }
    assert!(game.pick("fire", first.id, '.').is_err());
    assert_eq!(game.mode, Mode::Panel);
    assert_eq!(game.commands(), before);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert_eq!(game.mission.world.weapon_instance(), None);
    desk.press(Input::Char('2'), &mut game);
    assert_eq!(game.mode, Mode::Aim);
    assert_eq!(game.commands(), direct.commands());
    assert_eq!(game.mission.world.weapon_instance(), Some(rifle.gun));
}

/// In BN TARGET the left button can only point, even on the reticle.
/// Compare two clicks and a right-button shot to the ordinary fire key.
#[test]
fn scenario_target_clicks_select_and_only_the_right_button_fires() {
    use crate::client::{tests::Table, Button, Command};
    use crate::web::window::local_command;
    let (data, _) = checkout();
    let mut game = cemetery();
    let mut table = Table::new(&game);
    game.key('*').unwrap();
    let target = game.aim.unwrap().target;
    assert_ne!(target, game.mission.world.player());
    let mut drawn = target;
    crate::view::scene::MapWindow::for_mission(&game.mission)
        .unwrap()
        .translate(&mut drawn);
    let before = game.mission.world.elapsed_moves();
    let mut typed = reload(&game);
    game.key('0').unwrap();
    for button in [Button::Primary, Button::Primary, Button::Secondary] {
        let click = Command::Click {
            x: drawn.x,
            y: drawn.y,
            button,
        };
        table.done(local_command(click, &game, false), &mut game);
        if button == Button::Primary {
            assert_eq!(game.aim.unwrap().target, target);
            assert_eq!(game.mission.world.elapsed_moves(), before);
        }
    }
    typed.key('.').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    assert!(checkpoint::encode(data, &game).unwrap() == checkpoint::encode(data, &typed).unwrap());
}

fn position(game: &Session<'_>) -> [i32; 3] {
    let world = &game.mission.world;
    world.map().absolute_position(world.player()).unwrap()
}

fn reload(game: &Session<'_>) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, game).unwrap();
    let loaded = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(loaded.commands(), game.commands());
    assert_eq!(position(&loaded), position(game));
    assert_eq!(loaded.mission.region_name(), game.mission.region_name());
    assert_eq!(
        loaded.mission.world.active_zone(),
        game.mission.world.active_zone()
    );
    assert!(bytes == checkpoint::encode(data, &loaded).unwrap());
    loaded
}

pub(super) fn walk_to(game: &mut Session<'_>, at: Point) {
    let route = game
        .mission
        .world
        .walking_route(at)
        .expect("a route from the shelter");
    for step in route.steps {
        game.key(step_key(step)).unwrap();
    }
    assert_eq!(game.mission.world.player(), at);
}

/// The same character can land in each of BN's three evac shelters.
/// Check the actual terrain and its rotated basement and roof, then
/// regenerate each distinct layout from a new game's checkpoint.
#[test]
fn shelter_seeds_select_all_three_buildings() {
    let mut seen = BTreeSet::new();
    for seed in [42, 0, 6, 1, 7, 3, 8, 9, 4, 10, 11, 12] {
        let game = shelter(seed);
        let world = &game.mission.world;
        let [x, y, z] = world.scenario_origin().unwrap();
        assert_eq!(z, 0);
        assert_eq!(world.atlas_position(), [x, y]);
        let id = world.drawn_terrain(world.player()).unwrap();
        let (kind, facing) = id.rsplit_once('_').unwrap();
        assert!(matches!(facing, "north" | "east" | "south" | "west"));
        let suffix = kind.strip_prefix("shelter").unwrap();
        assert_eq!(world.scenario_terrain([x, y, 0]), Some(id));
        assert_eq!(
            world.scenario_terrain([x, y, -1]).unwrap(),
            format!("shelter_under_{facing}")
        );
        assert_eq!(
            world.scenario_terrain([x, y, 1]).unwrap(),
            format!("shelter_roof{suffix}_{facing}")
        );
        if seen.insert(kind.to_owned()) {
            assert_eq!(
                reload(&game).mission.world.scenario_origin(),
                Some([x, y, 0])
            );
        }
        if seen.len() == 3 {
            break;
        }
    }
    assert_eq!(
        seen,
        BTreeSet::from(["shelter", "shelter_1", "shelter_2"].map(String::from))
    );
}

fn assert_reported_exit(game: &Session<'_>, direction: &str, landing: [i32; 3]) {
    let report = crate::report(&game.mission);
    let exit = report["exits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["direction"] == direction)
        .unwrap();
    let [x, y, _] = landing;
    assert_eq!(exit["kind"], "scenario");
    assert_eq!(exit["landing"], serde_json::json!(landing));
    assert_eq!(
        exit["region"],
        serde_json::json!([x.div_euclid(24), y.div_euclid(24)])
    );
}

/// Walk off a 120-square map using normal movement keys. Check the
/// replay's destination from inside the shelter and after reloading
/// on the opposite edge, one square away from the original area.
#[test]
fn shelter_boundary_is_one_step_in_both_directions() {
    let mut game = shelter(42);
    let home = game.mission.world.scenario_origin();
    let map = game.mission.world.map();
    assert_eq!((map.width(), map.height()), (120, 120));
    let (edge, landing) = game.mission.world.native_exit(Direction::East).unwrap();
    assert_eq!(edge.x, 119);
    assert_reported_exit(&game, "east", landing);
    walk_to(&mut game, edge);
    let departure = position(&game);
    assert_eq!(landing, [departure[0] + 1, departure[1], 0]);
    let before = game.mission.world.elapsed_moves();
    game.key('6').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    assert_eq!(position(&game), landing);
    assert_eq!(game.mission.world.player(), Point { x: 0, y: edge.y });
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    let mut returned = reload(&game);
    assert_reported_exit(&returned, "west", departure);
    returned.key('4').unwrap();
    assert_eq!(position(&returned), departure);
    assert_eq!(returned.mission.world.active_zone(), "bn/start");
    assert_eq!(returned.mission.world.player(), edge);
    assert_eq!(reload(&returned).mission.world.scenario_origin(), home);
}

/// What: a step against a tree just over the border of an area is an ordinary
/// blocked step. Why: the ground there is drawn only when the survivor steps,
/// and the step then failed with an internal error and no message. How: walk to
/// a border square without a look at the next area, where a copy of the game
/// shows a tree behind it, and step.
#[test]
fn a_tree_over_the_border_blocks_the_step() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        location: Some("sloc_shelter".into()),
        map_start: true,
        ..Default::default()
    };
    // The square of the area and the one over its border, lane by lane.
    let lane = |dir, n| match dir {
        Direction::North => (Point { x: n, y: 0 }, Point { x: n, y: 119 }),
        Direction::East => (Point { x: 119, y: n }, Point { x: 0, y: n }),
        Direction::South => (Point { x: n, y: 119 }, Point { x: n, y: 0 }),
        _ => (Point { x: 0, y: n }, Point { x: 119, y: n }),
    };
    let (mut game, dir, route) = (42..60)
        .find_map(|seed| {
            // Without a session nobody draws the areas in sight.
            let game = start(data, seed, &options).build(data, Some(maps)).unwrap();
            let known: BTreeSet<_> = game.world.visited_zones().collect();
            let found = [
                Direction::North,
                Direction::East,
                Direction::South,
                Direction::West,
            ]
            .into_iter()
            .find_map(|dir| {
                let mut drawn = game.clone();
                drawn.world.draw_native_neighbor(maps, dir).ok()?;
                let next = drawn.world.visited_zones().find(|id| !known.contains(id))?;
                let next = drawn.world.zone_map(next)?;
                (0..120).map(|n| lane(dir, n)).find_map(|(here, there)| {
                    let cell = next.at(there)?;
                    let tree = cell.terrain.flags.contains("TREE");
                    let route = tree.then(|| game.world.walking_route(here))??;
                    Some((dir, route))
                })
            });
            found.map(|(dir, route)| (game, dir, route))
        })
        .expect("a tree at a border");
    let areas = game.world.visited_zones().count();
    for step in route.steps {
        game.apply(crt_core::Action::Step(step));
    }
    let here = game.world.player();
    assert_eq!(game.region_exit(dir), Some(here));
    let before = game.world.elapsed_moves();
    game.cross_boundary(dir).unwrap();
    assert!(matches!(game.last, Some((crt_core::Outcome::Blocked, 0))));
    assert_eq!(game.world.elapsed_moves(), before);
    assert_eq!(game.world.player(), here);
    assert_eq!(game.world.visited_zones().count(), areas);
}

/// What: a dresser in the hand goes around the survivor and with them over the
/// border of an area, by keys alone. Why: BN has one map, and the browser takes
/// such a step for a way out of the area. How: stand at the east edge, lead the
/// dresser from the north to the east, push it on, pull it back, and push it
/// into a wall. The save must open and play on after every key.
#[test]
fn furniture_in_hand_goes_along_over_the_border() {
    let mut game = shelter(42);
    let (edge, landing) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, edge);
    let (_, maps) = checkout();
    let world = &mut game.mission.world;
    world.draw_native_neighbor(maps, Direction::East).unwrap();
    let there = |id: &&str| {
        let at = Point { x: 0, y: edge.y };
        world.zone_map(id).unwrap().absolute_position(at) == Some(landing)
    };
    let east = world.visited_zones().find(there).unwrap().to_owned();
    for y in edge.y - 1..=edge.y + 1 {
        for x in 0..3 {
            let at = Point { x: edge.x - x, y };
            world.place_test_terrain("bn/start", at, "t_floor").unwrap();
            let at = Point { x, y };
            world.place_test_terrain(&east, at, "t_floor").unwrap();
        }
    }
    let north = edge.neighbor(Direction::North).unwrap();
    world.place_test_furniture(north, "f_dresser").unwrap();
    for key in ['G', '.'] {
        game.key(key).unwrap();
    }
    let last = |game: &Session<'_>| {
        let (_, line) = game.visible_messages().next().unwrap();
        line.message.text(Language::En).to_owned()
    };
    let held = |game: &Session<'_>| game.mission.world.held_furniture().map(|(side, _)| side);
    for (key, side) in [('6', Direction::NorthEast), ('2', Direction::East)] {
        game.key(key).unwrap();
        assert_eq!(last(&game), "You move the dresser.");
        assert_eq!(game.mission.world.player(), edge);
        assert_eq!(held(&game), Some(side));
        game = reload(&game);
    }
    let [x, y, z] = landing;
    for (key, at) in [('6', x), ('6', x + 1), ('4', x), ('4', x - 1), ('4', x - 2)] {
        game.key(key).unwrap();
        assert_eq!(position(&game), [at, y, z]);
        assert_eq!(held(&game), Some(Direction::East));
        game = reload(&game);
    }

    // The dresser hits a wall beyond the border. The try takes its time.
    game.key('6').unwrap();
    let wall = Point { x: 1, y: edge.y };
    let world = &mut game.mission.world;
    world.place_test_terrain(&east, wall, "t_wall").unwrap();
    let before = game.mission.world.elapsed_moves();
    game.key('6').unwrap();
    assert_eq!(last(&game), "The dresser collides with something.");
    assert_eq!(game.mission.world.player(), edge);
    assert!(game.mission.world.elapsed_moves() > before);
    reload(&game);
}

/// Walk across the shelter border with the ocular implant closed. Neither
/// entering a fresh area nor restoring it may reveal the neighboring floor.
#[test]
fn scenario_blindfold_does_not_reveal_a_new_area_on_entry_or_load() {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Lee".into()),
        map_start: true,
        location: Some("sloc_shelter".into()),
        freeform: true,
        bionics: vec!["bio_sunglasses".into()],
        ..Default::default()
    };
    let mut game = Session::new(start(data, 42, &options).build(data, Some(maps)).unwrap());
    let (edge, landing) = game.mission.world.native_exit(Direction::East).unwrap();
    game.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    walk_to(&mut game, edge);
    game.key('6').unwrap();
    assert_eq!(position(&game), landing);
    let here = game.mission.world.player();
    let next = here.neighbor(Direction::East).unwrap();
    let mut restored = reload(&game);
    for current in [&game, &restored] {
        let world = &current.mission.world;
        assert!(world.can_see(here));
        assert!(!world.can_see(next));
        assert!(world.remembered(here).is_some());
        assert!(world.remembered(next).is_none());
    }
    restored
        .mission
        .world
        .set_bionic("bio_blindfold", false)
        .unwrap();
    restored.key('.').unwrap();
    assert!(restored.mission.world.can_see(next));
    assert!(restored.mission.world.remembered(next).is_some());
}

/// Place a shelter on a negative overmap. Check adjacent squares on
/// opposite sides of the tile boundaries where division toward zero
/// would otherwise place the survivor in the wrong overmap tile.
#[test]
fn negative_shelter_coordinates_use_whole_overmap_tiles() {
    let (data, maps) = checkout();
    let characters = data.character_catalog().unwrap();
    let mut location = characters.start_location("sloc_shelter").unwrap().clone();
    location.absolute_place_location = OvermapOrigin { x: -4, y: -4 };
    let (world, _) = World::new_scenario(
        data,
        maps,
        ScenarioStart {
            seed: 42,
            location: &location,
            bordered: false,
            map_extra: None,
            survivor: Survivor::new(data),
            wave: Wave::CURRENT,
        },
    )
    .unwrap();
    let [x, y, z] = world.scenario_origin().unwrap();
    assert!(x < 0 && y < 0);
    assert_eq!(world.atlas_position(), [x, y]);
    for (offset, delta) in [(0, -2), (47, -1), (48, 0), (71, 0), (72, 1), (119, 2)] {
        let p = Point {
            x: offset,
            y: offset,
        };
        assert_eq!(world.atlas_tile(p), [x + delta, y + delta]);
        assert_eq!(
            world.drawn_terrain(p),
            world.scenario_terrain([x + delta, y + delta, z])
        );
    }
}

/// Descend the shelter stairs and climb its roof ladder. Restore on
/// each destination before taking the reverse stair, so both restored
/// floors must reconnect to the same starting tile.
#[test]
fn shelter_stairs_return_from_both_saved_floors() {
    let mut game = shelter(42);
    let [x, y, _] = game.mission.world.scenario_origin().unwrap();
    for (dir, out, back, z) in [(Vertical::Down, '>', '<', -1), (Vertical::Up, '<', '>', 1)] {
        let world = &game.mission.world;
        let stair = (48..72)
            .flat_map(|y| (48..72).map(move |x| Point { x, y }))
            .filter(|&p| dir.available(world.map().at(p).unwrap()))
            .find(|&p| world.walking_route(p).is_some())
            .expect("reachable shelter stairs");
        walk_to(&mut game, stair);
        assert!(game.mission.can_travel_vertical(dir));
        game.key(out).unwrap();
        let world = &game.mission.world;
        assert_eq!(position(&game)[2], z);
        assert_eq!(world.atlas_position(), [x, y]);
        assert_eq!(
            world.drawn_terrain(world.player()),
            world.scenario_terrain([x, y, z])
        );
        game = reload(&game);
        game.key(back).unwrap();
        assert_eq!(position(&game)[2], 0);
        assert_eq!(game.mission.world.active_zone(), "bn/start");
        assert_eq!(game.mission.world.atlas_position(), [x, y]);
    }
    assert_eq!(reload(&game).mission.world.visited_zones().count(), 3);
}

/// Resolve every location advertised by the editor on the real map. This
/// smaller pass covers rare start terrain before the full profession matrix.
#[test]
#[ignore = "draws every distinct starting location in the checkout"]
fn every_web_location_has_a_playable_map() {
    use crt_core::parallel::{par_map_indexed, Options, PoolKind};
    let (data, maps) = checkout();
    let characters = data.character_catalog().unwrap();
    let mut seen = BTreeSet::new();
    let mut cases = Vec::new();
    for scene in characters.scenarios_in_order() {
        let job = characters
            .professions_in_order()
            .filter(|job| characters.permits(&scene.id, &job.id))
            .min_by_key(|job| (job.id != "unemployed", job.points))
            .unwrap();
        for location in &scene.allowed_locs {
            if seen.insert(location) {
                cases.push((&scene.id, &job.id, location));
            }
        }
    }
    let results = par_map_indexed(
        &cases,
        Options::new(PoolKind::Batch),
        |_, &(scenario, profession, location)| -> Result<()> {
            let _turn = crt_core::parallel::scoped_turn_threads(1);
            let options = CharacterOptions {
                name: Some("Morgan".into()),
                scenario: scenario.clone(),
                profession: profession.clone(),
                location: Some(location.clone()),
                map_start: true,
                freeform: true,
                ..Default::default()
            };
            let mission = start(data, 42, &options).build(data, Some(maps))?;
            let w = &mission.world;
            let at = w.scenario_origin().context("no scenario overmap")?;
            let id = w.drawn_terrain(w.player()).context("no starting terrain")?;
            let sections = w.scenario_sections().unwrap();
            let mut missing = Vec::new();
            for y in 0..5 {
                for x in 0..5 {
                    if !sections.iter().any(|s| {
                        s.origin
                            == Point {
                                x: x * 24,
                                y: y * 24,
                            }
                    }) {
                        missing.push(
                            w.scenario_terrain([
                                at[0] + i32::from(x) - 2,
                                at[1] + i32::from(y) - 2,
                                at[2],
                            ])
                            .unwrap_or("?"),
                        );
                    }
                }
            }
            ensure!(
                missing.is_empty(),
                "missing sections around {id} at {at:?}: {missing:?}"
            );
            ensure!(
                w.atlas_position() == [at[0], at[1]] && i32::from(w.elevation()) == at[2],
                "wrong starting tile"
            );
            ensure!(
                w.map().standing_cost(w.player()).is_some(),
                "unwalkable start"
            );
            let mut game = Session::new(mission);
            game.key('.')?;
            let bytes = checkpoint::encode(data, &game)?;
            let restored = checkpoint::decode_with_maps(&bytes, data, maps)?;
            ensure!(
                restored.mission.world.scenario_origin() == Some(at),
                "changed placement"
            );
            Ok(())
        },
    );
    let errors = cases
        .iter()
        .zip(results)
        .filter_map(|((scene, job, place), result)| {
            result
                .err()
                .map(|e| format!("{scene}/{job}/{place}: {e:#}"))
        })
        .collect::<Vec<_>>();
    eprintln!("{} locations, {} failures", cases.len(), errors.len());
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// Walk to the real generated seam. The visible landing cell must be on
/// the canvas before the click, and have the same name and absolute address
/// after the area changes, including on the return trip from a loaded game.
#[test]
fn scenario_web_window_crosses_with_the_pointer_and_keeps_visible_cells() {
    use crate::{
        client::{status::Status, tests::Table, Button, Command},
        view::{scene::Cell, snapshot::Snapshot, Language, View},
        web::{delta::SceneEncoder, window::local_command},
    };
    let mut game = shelter(42);
    let mut table = Table::new(&game);
    let mut encoder = SceneEncoder::new();
    let mut watcher = SceneEncoder::new();
    let view = View {
        language: Language::En,
        color: false,
    };
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    for direction in [Direction::East, Direction::West] {
        let before = checkpoint::encode(&checkout().0, &game).unwrap();
        let snapshot = Snapshot::for_web(&game, Status::default(), Language::En);
        let scene = &snapshot.scene;
        let window = scene.window.unwrap();
        assert_eq!((scene.width, scene.height, window.padding), (240, 240, 60));
        let here = scene.player.at;
        let there = here.neighbor(direction).unwrap();
        assert_eq!(
            window.local(here, &game.mission),
            Some(game.mission.world.player())
        );
        assert_eq!(window.local(there, &game.mission), None);
        let Cell::Shown { terrain, .. } = scene.cell(there).unwrap() else {
            panic!("neighbor is visible");
        };
        let landing_name = scene.id(terrain.id);
        let text = view.inspect_web(&game.mission, scene, there);
        assert!(!text.is_empty() && text != "Out of sight");
        assert_eq!(
            view.inspect_web(&game.mission, scene, here),
            view.inspect(&game.mission, game.mission.world.player())
        );
        assert_eq!(
            view.inspect_web(&game.mission, scene, Point { x: 239, y: 239 }),
            "Out of sight"
        );
        let full = serde_json::to_value(encoder.encode(&snapshot)).unwrap();
        let watched = serde_json::to_value(watcher.encode_for_role(&snapshot, true)).unwrap();
        assert_eq!(full["scene"], watched["scene"]);
        assert!(watched["hud"].get("seed").is_none());
        let expected = every_square(&serde_json::to_value(scene).unwrap());
        let actual = every_square(&full["scene"]);
        assert!(
            actual == expected,
            "the full scene changed during transmission"
        );
        let delta = serde_json::to_value(encoder.encode(&snapshot)).unwrap();
        assert_eq!(delta["scene"]["delta"], true);
        assert_eq!(delta["scene"]["window"], full["scene"]["window"]);
        assert_eq!(delta["scene"]["cells"], serde_json::json!([]));
        assert!(before == checkpoint::encode(&checkout().0, &game).unwrap());
        let click = |at: Point| Command::Click {
            x: at.x,
            y: at.y,
            button: Button::Primary,
        };
        assert_eq!(
            local_command(click(here), &game, false),
            click(game.mission.world.player())
        );
        assert!(!matches!(
            local_command(click(there), &game, true),
            Command::Key { .. }
        ));
        let step = local_command(click(there), &game, false);
        assert_eq!(
            step,
            Command::Key {
                key: step_key(direction)
            }
        );
        table.done(step, &mut game);
        let [x, y] = window.origin;
        assert_eq!(
            position(&game),
            [x + i32::from(there.x), y + i32::from(there.y), 0]
        );
        let world = &game.mission.world;
        assert_eq!(
            world.map().at(world.player()).unwrap().terrain.id,
            landing_name
        );
        game = reload(&game);
    }
    assert_eq!(game.mission.world.active_zone(), "bn/start");
    assert_eq!(game.mission.world.player(), border);
}

/// Preview a point three steps beyond a real boundary, cancel and confirm
/// it with another click. Both directions must retain the same absolute target
/// and every stride must save exactly what the corresponding key would save.
#[test]
fn scenario_window_walk_keeps_the_world_target_across_both_edges() {
    use crate::{
        client::{
            status::status,
            tests::{assert_same, encode, Table},
            Button, Command,
        },
        view::{scene::Cell, snapshot::Snapshot, Language},
        web::window::local_command,
    };
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let mut table = Table::new(&game);
    let snapshot = |game: &Session<'_>, table: &Table| {
        Snapshot::for_web(
            game,
            status(&table.slots, table.walk.as_ref(), None),
            Language::En,
        )
    };
    for dx in [3, -5] {
        let mut typed = reload(&game);
        let before = encode(&game);
        let [x, y, z] = position(&game);
        let goal = [x + i32::from(dx), y, z];
        let frame = snapshot(&game, &table);
        let here = frame.scene.player.at;
        let target = Point {
            x: here.x.checked_add_signed(dx).unwrap(),
            y: here.y,
        };
        assert!(matches!(frame.scene.cell(target), Some(Cell::Shown { .. })));
        let click = Command::Click {
            x: target.x,
            y: target.y,
            button: Button::Primary,
        };
        let command = local_command(click.clone(), &game, false);
        assert_eq!(command, Command::WindowClick { at: target });
        table.done(command.clone(), &mut game);
        let shown = snapshot(&game, &table);
        let route = shown.status.route.as_ref().unwrap();
        assert_eq!(route.target, target);
        assert_eq!(route.steps.last(), Some(&target));
        assert!(route
            .steps
            .iter()
            .all(|&p| matches!(shown.scene.cell(p), Some(Cell::Shown { .. }))));
        assert!(!route.moving);
        table.done(Command::Back {}, &mut game);
        assert!(table.walk.is_none());
        assert!(encode(&game) == before);
        table.done(command, &mut game);
        table.done(local_command(click, &game, false), &mut game);
        assert!(encode(&game) == before);
        for _ in 0..route.steps.len() {
            let shown = snapshot(&game, &table);
            let route = shown.status.route.as_ref().unwrap();
            assert!(route.moving);
            let [ox, oy] = shown.scene.window.unwrap().origin;
            assert_eq!(
                [
                    ox + i32::from(route.target.x),
                    oy + i32::from(route.target.y),
                    z
                ],
                goal
            );
            let dir = table.walk.as_ref().unwrap().steps[0].0;
            typed.key(step_key(dir)).unwrap();
            table.done(Command::Stride {}, &mut game);
            assert_same(&game, &typed, dir);
        }
        assert!(table.walk.is_none());
        assert_eq!(position(&game), goal);
        game = reload(&game);
    }
    assert_eq!(game.mission.world.active_zone(), "bn/start");
}

/// A click beyond sight cannot scout a route. If a monster enters the
/// planned path after the crossing, stop before moving or bump-attacking it.
#[test]
fn scenario_window_walk_rechecks_sight_and_danger_before_spending_moves() {
    use crate::{
        client::{tests::Table, Button, Command, Refused, Reply},
        view::{scene::MapWindow, snapshot::Snapshot, Language},
        web::window::local_command,
    };
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let mut table = Table::new(&game);
    let before = position(&game);
    let elapsed = game.mission.world.elapsed_moves();
    let click = |x, y| Command::Click {
        x,
        y,
        button: Button::Primary,
    };
    let unknown = local_command(click(0, 0), &game, false);
    table.refused(unknown, &mut game, Refused::Unreachable);
    assert!(table.walk.is_none());
    assert_eq!(position(&game), before);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    let frame = Snapshot::for_web(&game, Default::default(), Language::En);
    let here = frame.scene.player.at;
    let target = click(here.x + 3, here.y);
    let blocked = local_command(target.clone(), &game, true);
    assert!(matches!(table.send(blocked, &mut game), Reply::Ignored));
    assert!(table.walk.is_none());
    table.done(local_command(target, &game, false), &mut game);
    table.done(Command::Walk {}, &mut game);
    table.done(Command::Stride {}, &mut game);
    assert_ne!(game.mission.world.active_zone(), "bn/start");
    let window = MapWindow::for_mission(&game.mission).unwrap();
    let target = window
        .local(table.walk.as_ref().unwrap().steps[0].1, &game.mission)
        .unwrap();
    game.mission
        .world
        .spawn_enemy(target, crt_core::ZombieKind::Basic)
        .unwrap();
    let before = position(&game);
    let elapsed = game.mission.world.elapsed_moves();
    table.refused(Command::Stride {}, &mut game, Refused::WalkStopped);
    assert!(table.walk.is_none());
    assert_eq!(position(&game), before);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
}

/// A scene with one entry in `cells` for each square, in the order of the
/// map. Frames name memories and squares that look alike together.
fn every_square(scene: &serde_json::Value) -> serde_json::Value {
    let mut scene = crate::web::tests::spread(scene);
    let memory = scene.as_object_mut().unwrap().remove("mem");
    let cells = scene["cells"].as_array_mut().unwrap();
    for entry in memory.iter().flat_map(|mem| mem.as_array().unwrap()) {
        cells.push(crate::web::tests::memory(entry));
    }
    cells.sort_unstable_by_key(|cell| {
        (
            cell["at"]["y"].as_u64().unwrap(),
            cell["at"]["x"].as_u64().unwrap(),
        )
    });
    scene
}

/// Look back at a smoke bank after a real crossing. Both clients should see
/// connected smoke sprites, but neither should receive the gas behind them.
#[test]
fn scenario_web_window_shows_only_visible_parked_fields() {
    use crate::{
        view::{scene::Cell, snapshot::Snapshot, Language, View},
        web::delta::SceneEncoder,
    };
    let mut game = shelter(42);
    let (border, _) = game.mission.world.native_exit(Direction::East).unwrap();
    walk_to(&mut game, border);
    let behind = border.neighbor(Direction::West).unwrap();
    let world = &mut game.mission.world;
    world.add_field(behind, FieldKind::ToxicGas, 2).unwrap();
    world.add_field(border, FieldKind::Smoke, 3).unwrap();
    game.key(step_key(Direction::East)).unwrap();
    let world = &mut game.mission.world;
    assert_ne!(world.active_zone(), "bn/start");
    world
        .add_field(world.player(), FieldKind::Smoke, 1)
        .unwrap();
    let snapshot = Snapshot::for_web(&game, Default::default(), Language::En);
    let scene = &snapshot.scene;
    let here = scene.player.at;
    let bank = here.neighbor(Direction::West).unwrap();
    let behind = bank.neighbor(Direction::West).unwrap();
    let smoke = |at| {
        let Some(Cell::Shown {
            contents: Some(c), ..
        }) = scene.cell(at)
        else {
            panic!("expected visible square at {at:?}");
        };
        let field = c.field.expect("visible smoke");
        assert_eq!(scene.id(field.id), FieldKind::Smoke.id());
        field
    };
    assert_ne!(smoke(here).links & 8, 0);
    assert_ne!(smoke(bank).links & 2, 0);
    assert!(smoke(bank).level >= 2);
    assert!(!matches!(scene.cell(behind), Some(Cell::Shown { .. })));
    let view = View {
        language: Language::En,
        color: false,
    };
    assert!(view
        .inspect_web(&game.mission, scene, bank)
        .starts_with("Smoke "));
    assert!(!view
        .inspect_web(&game.mission, scene, behind)
        .contains("Toxic gas"));
    let watched =
        serde_json::to_value(SceneEncoder::new().encode_for_role(&snapshot, true)).unwrap();
    assert_eq!(
        every_square(&watched["scene"]),
        every_square(&serde_json::to_value(scene).unwrap())
    );
    assert!(watched["hud"].get("seed").is_none());
}
