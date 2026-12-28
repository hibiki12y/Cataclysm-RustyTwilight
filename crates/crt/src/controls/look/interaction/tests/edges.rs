//! Examine real parked squares from the first column of the next area.
use super::*;
use crate::{
    client::{
        tests::{assert_same, encode, Table},
        Command, Input, Reply,
    },
    controls::{gear_testing::give, step_key, transfer, Mode},
    mission::{InjuryStart, PickupMode, PowerOptions, Start},
};
use crt_core::{character::CharacterOptions, Catalog, MapLibrary, Survivor};
use std::{path::Path, sync::OnceLock};

fn data() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (mut data, maps) = Catalog::load_with_start_maps(&root).unwrap();
        data.enable_implant_rules();
        (data, maps)
    })
}

fn reload(game: &Session) -> Session<'static> {
    let (data, maps) = data();
    crate::checkpoint::decode_with_maps(&encode(game), data, maps).unwrap()
}

/// Start with a switchable blindfold so the same square can be examined
/// in sight and from memory. Leave a free diagonal beside the crossing.
fn border(item: &str) -> (Session<'static>, u64, Point, Direction) {
    border_with_kit(item, None)
}

fn border_with_kit(
    item: &str,
    ranged_kit: Option<&str>,
) -> (Session<'static>, u64, Point, Direction) {
    let (data, maps) = data();
    let options = CharacterOptions {
        name: Some("Lee".into()),
        location: Some("sloc_shelter".into()),
        map_start: true,
        freeform: true,
        bionics: vec!["bio_sunglasses".into()],
        ..Default::default()
    };
    let start = Start {
        seed: Some(42),
        campaign: true,
        scenario_world: true,
        pickup: PickupMode::Manual,
        frontier_spawns: Some(false),
        powers: PowerOptions {
            implants: data.implant_rules(),
            ..Default::default()
        },
        character: Some(&options),
        survivor: Some(Survivor::new(data)),
        combat: true,
        ranged: true,
        ranged_kit,
        injury_start: Some(InjuryStart::default()),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let item = give(&mut game, item);
    let world = &game.mission.world;
    let (edge, _) = world.native_exit(Direction::East).unwrap();
    for step in world.walking_route(edge).unwrap().steps {
        game.key(step_key(step)).unwrap();
    }
    let world = &game.mission.world;
    assert_eq!(world.player(), edge);
    let (at, dir) = [
        (Direction::North, Direction::NorthWest),
        (Direction::South, Direction::SouthWest),
    ]
    .into_iter()
    .find_map(|(step, dir)| {
        let at = edge.neighbor(step)?;
        let cell = world.map().at(at)?;
        (cell.furniture.is_none()
            && matches!(cell.terrain.cost, 2 | 3)
            && !world.can_examine_at(at))
        .then_some((at, dir))
    })
    .expect("an ordinary square beside the crossing");
    (game, item, at, dir)
}

fn cross(game: &mut Session<'static>) {
    if game.safe_mode.enabled {
        game.scenario_action("safemode").unwrap();
    }
    game.key('6').unwrap();
    assert_eq!(game.mission.world.player().x, 0);
}

fn choose(game: &mut Session<'static>, action: &str, dir: Direction) {
    let mut table = Table::new(game);
    let world = &game.mission.world;
    let before = (
        world.elapsed_moves(),
        world.player(),
        game.commands().to_owned(),
    );
    table.done(Command::Action { id: action.into() }, game);
    table.done(Command::Key { key: step_key(dir) }, game);
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves(), before.0);
    assert_eq!(world.player(), before.1);
    assert_eq!(game.commands(), before.2);
}

fn message<'a>(game: &'a Session, lang: Language) -> &'a str {
    let Some(Notice::Kept(message)) = &game.notice else {
        panic!("missing edge description");
    };
    message.text(lang)
}

/// A brazier takes precedence over a loose item. The player can still
/// choose the real item with directional pickup after a save and reload.
#[test]
fn edge_examine_reports_the_brazier_before_offering_explicit_pickup() {
    let (mut game, brazier, at, dir) = border("brazier");
    let world = &mut game.mission.world;
    world.deploy_furniture(brazier, at).unwrap();
    assert_eq!(world.examine_action(at), Some("fireplace"));
    let id = world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    assert!(message(&game, Language::En).contains("brazier"));
    assert!(message(&game, Language::Ko).contains("화로"));
    assert!(message(&game, Language::Ko).contains("줍기"));
    let mut copy = reload(&game);
    assert_same(&game, &copy, "viewed the brazier from across the border");
    let (view, pos) = copy.mission.world.neighbor_pickup_view(dir).unwrap();
    assert_eq!(pos, at);
    assert_eq!(view.examine_action(at), Some("fireplace"));
    assert_eq!(view.instance(id).unwrap().position, Some(at));
    choose(&mut copy, "pickup_manual", dir);
    assert_eq!(copy.mode, Mode::Nearby);
    assert_eq!(copy.menu.pickup_rows(&copy.mission.world)[0].item.id, id);
}

/// An item can exist in a sealed container. Neither e nor g should list
/// the contents of a closed smoker on the other side of the crossing.
#[test]
fn edge_examine_does_not_offer_the_contents_of_a_sealed_smoker() {
    let (mut game, smoker, at, dir) = border("metal_smoking_rack");
    let world = &mut game.mission.world;
    world.deploy_furniture(smoker, at).unwrap();
    let id = world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    assert!(!game.has_neighbor_pickup(dir));
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    assert!(message(&game, Language::En).ends_with("firmly sealed."));
    assert!(message(&game, Language::Ko).contains("밀봉"));
    choose(&mut game, "pickup_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    let (view, pos) = game.mission.world.neighbor_pickup_view(dir).unwrap();
    assert_eq!(pos, at);
    assert_eq!(view.instance(id).unwrap().position, Some(at));
}

/// The parked map remembers a nailboard that the survivor installed.
/// Examining its loose item neither disarms it nor opens the pickup list.
#[test]
fn edge_examine_reports_a_known_trap_before_the_item() {
    let (mut game, board, at, dir) = border("board_trap");
    let world = &mut game.mission.world;
    assert_eq!(world.deploy_trap(at, board, false).unwrap(), Some(at));
    world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    assert!(message(&game, Language::En).contains("spiked board"));
    assert!(message(&game, Language::Ko).contains("못 박힌 판자"));
    assert!(game.has_neighbor_pickup(dir));
    game.key('4').unwrap();
    assert_eq!(
        game.mission.world.known_trap(at).unwrap().id,
        "tr_nailboard"
    );
}

/// A resident on a parked map cannot be addressed using a local NPC
/// index. Announce that exact person and leave the floor item untouched.
#[test]
fn edge_examine_addresses_the_visible_resident_before_the_ground() {
    let (mut game, _, at, dir) = border("rock");
    let world = &mut game.mission.world;
    let npc = world.spawn_npc("thug", at).unwrap();
    let name = world.npc(npc).unwrap().name.clone();
    world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    for lang in [Language::Ko, Language::En] {
        assert!(message(&game, lang).contains(lang.resident_name(&name)));
    }
    assert!(game.has_neighbor_pickup(dir));
}

/// An actual zombie and a rag share the same ordinary square. The zombie
/// is announced in both languages. A blindfold hides them both from e.
#[test]
fn edge_examine_observes_a_monster_before_pickup_but_not_from_memory() {
    let (mut game, _, at, dir) = border("rock");
    let world = &mut game.mission.world;
    let id = world.place_single_by_id(at, "rag").unwrap();
    world.spawn_tutorial_zombie(at).unwrap();
    cross(&mut game);
    let mut hidden = reload(&game);
    hidden
        .mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(hidden.has_neighbor_pickup(dir));
    choose(&mut hidden, "examine_manual", dir);
    assert_eq!(hidden.mode, Mode::Move);
    assert_eq!(
        message(&hidden, Language::En),
        "This square is out of sight."
    );
    assert_eq!(message(&hidden, Language::Ko), "그 칸은 보이지 않습니다.");
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(message(&game, Language::En), "There is a zombie.");
    assert!(message(&game, Language::Ko).contains("좀비"));
    assert_eq!(game.menu.pickup_rows(&game.mission.world)[0].item.id, id);
}

/// Right-click a zombie standing on a rag just across the border. Neither
/// weapon state may select the rag or aim locally. Blindfolding the survivor
/// must leave the same click unanswered, even though the rag is still there.
#[test]
fn secondary_on_an_edge_monster_never_targets_the_floor_or_a_local_square() {
    for kit in [None, Some("glock_19")] {
        let (mut game, _, at, dir) = border_with_kit("rock", kit);
        let world = &mut game.mission.world;
        world.place_single_by_id(at, "rag").unwrap();
        world.spawn_tutorial_zombie(at).unwrap();
        cross(&mut game);
        let world = &game.mission.world;
        assert_eq!(world.wielded_ranged().is_some(), kit.is_some());
        let before = (
            world.player(),
            world.elapsed_moves(),
            game.commands().to_owned(),
        );
        let mut table = Table::new(&game);
        let click = Command::WindowAdjacent { direction: dir };
        table.done(click.clone(), &mut game);
        let (ko, en) = if kit.is_some() {
            (
                "사거리 안의 다른 칸을 고르세요.",
                "Choose another square in range.",
            )
        } else {
            (
                "원거리 무기를 들고 있지 않습니다.",
                "You are not wielding a ranged weapon.",
            )
        };
        assert_eq!(message(&game, Language::Ko), ko);
        assert_eq!(message(&game, Language::En), en);
        assert_eq!(game.mode, Mode::Move);
        assert!(game.aim.is_none());
        game.mission
            .world
            .set_bionic("bio_blindfold", true)
            .unwrap();
        assert!(game.has_neighbor_pickup(dir));
        assert!(matches!(table.send(click, &mut game), Reply::Ignored));
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.mission.world.player(), before.0);
        assert_eq!(game.mission.world.elapsed_moves(), before.1);
        assert_eq!(game.commands(), before.2);
    }
}

/// A shopping cart parks above a ground item. Examination reports the
/// vehicle first. Only pickup opens the two real, independently saved sources.
#[test]
fn edge_examine_distinguishes_vehicle_cargo_from_the_ground() {
    let (mut game, cargo, at, dir) = border("rock");
    let world = &mut game.mission.world;
    world
        .spawn_vehicle("shopping_cart", at, Direction::East, 0)
        .unwrap();
    let ground = world.place_single_by_id(at, "rag").unwrap();
    game.replay(&format!(
        "{{transfer:{}:v}}",
        transfer::item_row(cargo).unwrap()
    ))
    .unwrap();
    assert!(game.mission.world.cargo_item(cargo).is_some());
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    assert!(message(&game, Language::En).contains("cargo"));
    assert!(message(&game, Language::Ko).contains("쇼핑 카트"));
    assert!(message(&game, Language::Ko).contains("짐칸"));
    choose(&mut game, "pickup_manual", dir);
    assert_eq!(game.mode, Mode::Nearby);
    let mut table = Table::new(&game);
    let mut copy = reload(&game);
    table.press(Input::Enter, &mut game);
    assert_eq!(game.menu.pickup_rows(&game.mission.world)[0].item.id, cargo);
    table.press(Input::Down, &mut copy);
    table.press(Input::Enter, &mut copy);
    assert_eq!(
        copy.menu.pickup_rows(&copy.mission.world)[0].item.id,
        ground
    );
}
