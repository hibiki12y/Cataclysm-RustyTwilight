//! The autodoc, the autoclave and the lift from the examine key.
use super::question::{beside, give, title};
use super::*;
use crate::mission::Start;
use crt_core::character::CharacterOptions;

fn labels(game: &Session) -> Vec<String> {
    let list = current(game, Language::En).expect("a menu");
    list.rows.iter().map(|r| r.cells[0].clone()).collect()
}

fn set(game: &mut Session, at: Point, terrain: &str) {
    let world = &mut game.mission.world;
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, at, terrain).unwrap();
}

/// What: the autodoc looks for a couch and a patient before it shows the menu
/// of BN. Why: CRT only said "That is an Autodoc Mk. XI". How: examine it
/// without a couch, from beside the couch and while lying on it, then try
/// treatments that a healthy survivor does not need.
#[test]
fn the_autodoc_needs_a_patient_on_its_couch() {
    let (mut game, at) = beside("f_autodoc");
    examine(&mut game, '6');
    assert!(message(&game, Language::En).starts_with("No connected couches found."));
    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    let far = at.neighbor(Direction::East).unwrap();
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, far, "t_floor").unwrap();
    world.place_test_furniture(far, "f_autodoc_couch").unwrap();
    examine(&mut game, '6');
    assert!(message(&game, Language::En).starts_with("No patient found located"));

    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_autodoc_couch").unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "Autodoc Mk. XI.  Status: Online.  Please choose operation"
    );
    let list = current(&game, Language::En).unwrap();
    let keys: String = list.rows.iter().filter_map(|r| r.shortcut).collect();
    assert_eq!(keys, "iuswrb");
    let warning = &list.passage.unwrap().paragraphs[0];
    assert!(warning.contains("Operator missing") && warning.contains("Arm splints: 0"));

    game.key('w').unwrap();
    assert_eq!(
        message(&game, Language::En),
        "You don't have any wounds that need treatment."
    );
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    examine(&mut game, '6');
    game.key('i').unwrap();
    assert_eq!(game.mode, Mode::Powers);
    assert_eq!(game.powers.page, crate::controls::PowersPage::Install);
    game.cancel();

    examine(&mut game, '6');
    game.key('b').unwrap();
    assert_eq!(game.panel().unwrap().id, "blood-analysis");
    let spent = game.mission.world.elapsed_moves();
    assert!(spent >= 400, "{spent}");
    game.cancel();
    assert_eq!(replayed(&game).mission.world.elapsed_moves(), spent);
}

/// What: an autoclave opens the list of implants to sterilize. Why: BN
/// `autoclave_empty`; CRT only named the furniture. How: examine it with
/// nothing to sterilize, which BN answers with one line.
#[test]
fn an_autoclave_without_implants_says_so() {
    let (mut game, _) = beside("f_autoclave");
    give(&mut game, "rock");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "You don't have any devices to sterilize."
    );
}

/// An office tower with the survivor on a square of its lift, and the key
/// toward the controls.
fn tower() -> (Session<'static>, char) {
    let (data, maps) = checkout();
    let options = CharacterOptions {
        name: Some("Kim".into()),
        scenario: "irs_auditing".into(),
        profession: "irs".into(),
        location: Some("sloc_office_tower".into()),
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
    let is = |p: Point, id: &str| world.map().at(p).is_some_and(|c| c.terrain.id == id);
    let (lift, dir) = (0..world.map().height())
        .flat_map(|y| (0..world.map().width()).map(move |x| Point { x, y }))
        .filter(|&p| is(p, "t_elevator"))
        .find_map(|p| {
            Direction::ALL.into_iter().find_map(|d| {
                let at = p.neighbor(d)?;
                is(at, "t_elevator_control").then_some((p, d))
            })
        })
        .expect("a lift with controls");
    // Leave the map and come back onto the lift.
    let home = world.active_zone().to_owned();
    world.draw_native_neighbor(maps, Direction::North).unwrap();
    let next = world.visited_zones().find(|id| *id != home).unwrap();
    let next = next.to_owned();
    let map = world.zone_map(&next).unwrap();
    let field = (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .filter(|&p| map.standing_cost(p).is_some())
        .find(|&p| world.clone().place_in_zone(&next, None, p).is_ok())
        .unwrap();
    world.place_in_zone(&next, None, field).unwrap();
    world.place_in_zone(&home, None, lift).unwrap();
    (game, crate::controls::step_key(dir))
}

/// What: the controls of a lift list its floors and take the survivor there
/// with what lies on the lift. Why: BN `iexamine::elevator`; in a scenario CRT
/// only named the controls, so no building lift moved. How: start in an office
/// tower, drop a stone, ride to another floor and back, and compare the
/// recorded commands and a saved game.
#[test]
fn a_lift_takes_the_survivor_and_the_items_to_the_chosen_floor() {
    let (mut game, toward) = tower();
    // A save names the start of the game, so it keeps the built one.
    let built = game.initial.clone();
    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    let rock = world.map().catalog().item_kind("rock").unwrap();
    let is_lift = |w: &World, p| w.elevator_tiles(w.player()).contains(&p);
    let side = Direction::ALL
        .into_iter()
        .find(|&d| here.neighbor(d).is_some_and(|p| is_lift(world, (p.x, p.y))))
        .expect("a lift of more than one square");
    world
        .place_item(here.neighbor(side).unwrap(), rock, 3)
        .unwrap();
    game.initial = game.mission.clone();
    let from = game.mission.world.elevation();
    let before = game.mission.world.elapsed_moves();
    examine(&mut game, toward);
    assert_eq!(
        title(&game, Language::En),
        "Please select destination floor"
    );
    let floors = labels(&game);
    assert!(floors.len() > 1, "{floors:?}");
    let list = current(&game, Language::En).unwrap();
    let stay = list.rows.iter().find(|r| !r.enabled).expect("this floor");
    assert!(stay.cells[0].ends_with("(this floor)"));
    let go = list.rows.iter().find(|r| r.enabled).unwrap();
    let (key, to) = (go.shortcut.unwrap(), go.cells[0].clone());
    let to: i8 = to.split('F').next().unwrap().trim().parse().unwrap();
    assert!(game.key(stay.shortcut.unwrap()).is_err() || game.mode == Mode::Panel);
    game.key(key).unwrap();

    let world = &game.mission.world;
    assert_eq!(world.elevation(), to);
    assert!(world.on_lift());
    assert_eq!(world.elapsed_moves(), before, "BN takes no time");
    let stones = |w: &World| {
        w.items_at(w.player().neighbor(side).unwrap())
            .iter()
            .filter(|&&(kind, _)| kind == rock)
            .map(|&(_, n)| n)
            .sum::<u32>()
    };
    assert_eq!(stones(world), 3);
    let again = replayed(&game);
    assert_eq!(again.mission.world.player(), world.player());
    assert_eq!(again.mission.world.elevation(), to);

    game.initial = built;
    let mut game = reload(&game);
    assert_eq!(game.mission.world.elevation(), to);
    let near = game.mission.world.player();
    let toward = Direction::ALL
        .into_iter()
        .find(|&d| {
            near.neighbor(d)
                .is_some_and(|p| game.mission.world.examine_action(p) == Some("elevator"))
        })
        .expect("controls on the other floor");
    examine(&mut game, crate::controls::step_key(toward));
    let list = current(&game, Language::En).unwrap();
    let back = list
        .rows
        .iter()
        .find(|r| r.cells[0].starts_with(&format!("{from:3}F")))
        .expect("the first floor");
    game.key(back.shortcut.unwrap()).unwrap();
    assert_eq!(game.mission.world.elevation(), from);
    assert_eq!(stones(&game.mission.world), 3);
}

/// What: controls without a lift answer that nothing happens. Why: the panel
/// of BN would be empty. How: put controls beside the survivor in the shelter.
#[test]
fn controls_without_a_shaft_do_not_respond() {
    let mut game = shelter();
    let at = game.mission.world.player().neighbor(Direction::East);
    set(&mut game, at.unwrap(), "t_elevator_control");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "The elevator does not respond."
    );
}

/// What: a shower or a bathtub is used from its own square, with the choices
/// of BN, and blood has to go first. Why: CRT only said "That is a shower".
/// How: examine it from beside it, then on it with blood on the floor, clean,
/// and ask for a wash without water; open the liquid of the bathtub.
#[test]
fn a_shower_is_used_from_its_own_square() {
    let (mut game, _) = beside("f_shower");
    examine(&mut game, '6');
    assert_eq!(
        message(&game, Language::En),
        "You need to stand on the shower tile to use it."
    );

    let here = game.mission.world.player();
    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_shower").unwrap();
    world
        .add_field(here, crt_core::FieldKind::Blood, 1)
        .unwrap();
    game.initial = game.mission.clone();
    examine(&mut game, '5');
    assert_eq!(title(&game, Language::En), "Shower Booth");
    assert_eq!(labels(&game), ["Clean the blood away"]);
    assert!(message(&game, Language::En).starts_with("This shower is too bloody to use."));
    game.key('1').unwrap();
    assert_eq!(game.mission.world.wash_place(here).unwrap().bloody, 0);
    examine(&mut game, '5');
    let rows = labels(&game);
    assert!(rows[0].starts_with("Take a ") && rows[0].ends_with("shower"));
    assert!(rows[1].ends_with("shower and cleanse yourself"));
    game.key('1').unwrap();
    assert!(message(&game, Language::En).starts_with("Not enough water"));
    assert!(game.panel().is_none());

    let world = &mut game.mission.world;
    world.place_test_furniture(here, "f_bathtub").unwrap();
    examine(&mut game, '5');
    assert_eq!(title(&game, Language::En), "Bathtub");
    assert_eq!(labels(&game).last().unwrap(), "Manage stored contents");
    game.key('9').unwrap();
    assert!(message(&game, Language::En).starts_with("This keg is empty."));
}

/// What: BN asks before a nerve cluster is torn, and does not ask at a fungal
/// flower. Why: CRT only named them. How: examine both and confirm the first.
#[test]
fn living_furniture_answers_the_examine_key() {
    let (mut game, at) = beside("f_alien_nerve");
    examine(&mut game, '6');
    assert_eq!(
        title(&game, Language::En),
        "This looks important.  Tear open nerve cluster?"
    );
    game.key('y').unwrap();
    let furniture = |game: &Session, at| {
        let cell = game.mission.world.map().at(at).unwrap();
        cell.furniture.map(|f| f.id.clone())
    };
    assert_eq!(furniture(&game, at).as_deref(), Some("f_alien_scar"));

    let (mut game, at) = beside("f_flower_fungal");
    examine(&mut game, '6');
    assert_eq!(furniture(&game, at), None);
}

/// What: an intercom without anyone behind it says so. Why: BN `intercom`.
/// How: examine one far from any resident.
#[test]
fn a_silent_intercom_says_that_no_one_responds() {
    let (mut game, _) = beside("t_intercom");
    examine(&mut game, '6');
    assert_eq!(message(&game, Language::En), "No one responds.");
}
