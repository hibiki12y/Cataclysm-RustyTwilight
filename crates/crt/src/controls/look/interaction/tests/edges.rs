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

#[path = "edges/vehicle.rs"]
mod vehicle;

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

/// Put a window on the old side of a real crossing and a small room on the
/// new side. Use persistent construction edits so the normal loader can
/// rebuild both maps at every stage of the interaction.
fn border_window(terrain: &str) -> (Session<'static>, Point, Direction) {
    let (mut game, _, at, dir) = border("rock");
    let old = game.mission.world.active_zone().to_owned();
    cross(&mut game);
    let world = &mut game.mission.world;
    world.place_test_terrain(&old, at, terrain).unwrap();
    let here = world.player();
    let current = world.active_zone().to_owned();
    for y in here.y.saturating_sub(1)..=(here.y + 1).min(world.map().height() - 1) {
        for x in 0..=1 {
            world
                .place_test_terrain(&current, Point { x, y }, "t_floor")
                .unwrap();
        }
    }
    let game = reload(&game);
    (game, at, dir)
}

/// Use the normal e prompt across the western edge. The saved menu, peek
/// and recentered cursor all refer to the same negative coordinate. Both
/// jobs must report their result and charge once without crossing the edge.
#[test]
fn edge_examine_curtains_keeps_the_prompt_view_and_messages() {
    use crate::view::panels::current;
    let (mut game, at, dir) = border_window("t_curtains");
    let here = game.mission.world.player();
    let relative = [-1, at.y as i16];
    choose(&mut game, "examine_manual", dir);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "neighboring curtain menu");
    for lang in [Language::En, Language::Ko] {
        let list = current(&copy, lang).unwrap();
        assert_eq!(
            list.title,
            lang.text("커튼으로 뭘 할까요?", "Do what with the curtains?")
        );
        assert_eq!(list.rows.len(), 2);
        assert!(list.rows[0].selected && list.rows[0].enabled);
        assert_eq!(list.rows[0].shortcut, Some('p'));
        assert_eq!(list.rows[1].shortcut, Some('t'));
    }
    let mut table = Table::new(&copy);
    let before = copy.mission.world.elapsed_moves();
    let cost = u64::from(copy.mission.world.elapsed_cost(200));
    table.press(Input::Char('p'), &mut copy);
    assert_eq!(copy.mission.world.elapsed_moves() - before, cost);
    assert_eq!(copy.mission.world.player(), here);
    assert_eq!(copy.mission.world.peeked_edge(), Some(relative));
    assert_eq!(copy.look_cursor().unwrap().edge, Some(relative));
    assert!(copy.visible_messages().any(|(_, m)| m
        .message
        .text(Language::En)
        .contains("peek through the curtains")));
    table.press(Input::Right, &mut copy);
    copy = reload(&copy);
    table.press(Input::Char('0'), &mut copy);
    assert_eq!(copy.look_cursor().unwrap().edge, Some(relative));
    table.press(Input::Esc, &mut copy);
    assert_eq!(copy.mission.world.peeked_edge(), None);
    assert_eq!(copy.mission.world.elapsed_moves() - before, cost);
    choose(&mut copy, "examine_manual", dir);
    let before = copy.mission.world.elapsed_moves();
    let cost = u64::from(copy.mission.world.elapsed_cost(1000));
    table.press(Input::Char('t'), &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(copy.mission.world.player(), here);
    assert_eq!(copy.mission.world.elapsed_moves() - before, cost);
    assert!(copy
        .visible_messages()
        .any(|(_, m)| m.message.text(Language::Ko).contains("커튼 봉")));
    assert_same(&copy, &reload(&copy), "neighboring window without curtains");
    choose(&mut copy, "examine_manual", dir);
    assert!(copy.pick("examine", 0, 't').is_err());
}

/// Drawing back the curtain disables p even if the client sends a stale
/// shortcut. The removal row remains selected and Enter works after reload.
#[test]
fn edge_examine_curtains_disables_peek_when_drawn_back() {
    use crate::view::panels::current;
    let (mut game, _, dir) = border_window("t_window_domestic");
    choose(&mut game, "examine_manual", dir);
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.rows.len(), 2);
    assert!(!list.rows[0].enabled);
    assert_eq!(list.rows[0].shortcut, Some('p'));
    assert!(list.rows[1].selected);
    assert!(!game.examine_peek_available());
    assert!(game.pick("examine", 0, 'p').is_err());
    let mut copy = reload(&game);
    let mut table = Table::new(&copy);
    let before = game.mission.world.elapsed_moves();
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(message(&game, Language::En), "Never mind.");
    assert_eq!(message(&game, Language::Ko), "아무것도 하지 않습니다.");
    assert!(game.mission.world.neighbor_curtain(dir).is_some());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    table.press(Input::Enter, &mut copy);
    assert_eq!(copy.mode, Mode::Move);
    assert!(copy.mission.world.neighbor_curtain(dir).is_none());
}

/// A normal door immediately shows its far side. A boarded door asks
/// first, including after reloading a choice on the other side of the seam.
#[test]
fn edge_examine_peephole_uses_the_players_side_and_charges_only_for_looking() {
    use crate::view::panels::current;

    for terrain in ["t_door_c_peep", "t_door_boarded_peep"] {
        let (mut game, at, dir) = border_window(terrain);
        let here = game.mission.world.player();
        let relative = [-1, at.y as i16];
        let before = game.mission.world.elapsed_moves();
        let cost = u64::from(game.mission.world.elapsed_cost(200));
        let commands = game.commands().to_owned();
        assert!(game.mission.world.neighbor_peephole(dir).is_some());
        if terrain == "t_door_boarded_peep" {
            choose(&mut game, "examine_manual", dir);
            let prompt = current(&game, Language::En).unwrap();
            assert_eq!(prompt.title, "Do what with the door?");
            assert_eq!(prompt.rows.len(), 2);
            assert_eq!(prompt.rows[0].shortcut, Some('1'));
            assert_eq!(prompt.rows[1].shortcut, Some('2'));
            assert!(prompt.rows[0].selected);
            let mut restored = reload(&game);
            assert_same(&game, &restored, "door question at a boundary");
            let mut table = Table::new(&game);
            table.press(Input::Esc, &mut game);
            assert_eq!(message(&game, Language::En), "Never mind.");
            table.press(Input::Char('2'), &mut restored);
            assert_eq!(
                message(&restored, Language::En),
                "You cannot open this door."
            );
            for state in [&game, &restored] {
                assert_eq!(state.mode, Mode::Move);
                assert_eq!(state.mission.world.elapsed_moves(), before);
                assert_eq!(state.commands(), commands);
                assert_eq!(state.mission.world.peeked_edge(), None);
            }
        }
        let mut table = Table::new(&game);
        table.done(
            Command::Action {
                id: "examine_manual".into(),
            },
            &mut game,
        );
        table.done(Command::Key { key: step_key(dir) }, &mut game);
        if terrain == "t_door_boarded_peep" {
            table.press(Input::Enter, &mut game);
        }
        assert_eq!(game.mission.world.elapsed_moves(), before + cost);
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.peeked_edge(), Some(relative));
        assert_eq!(game.look_cursor().unwrap().edge, Some(relative));
        let mut copy = reload(&game);
        assert_same(&game, &copy, "peek at the neighboring door");
        table.press(Input::Esc, &mut copy);
        assert_eq!(copy.mission.world.elapsed_moves(), before + cost);
        assert_eq!(copy.mission.world.peeked_edge(), None);
        assert_eq!(copy.mission.world.player(), here);
        assert_eq!(
            copy.mission
                .world
                .neighbor_peephole(dir)
                .unwrap()
                .terrain
                .id,
            terrain
        );
    }
}

/// The previous floor's displayed flame carries its own signed age. The
/// same e direction through a blindfold must not reveal its fuel.
#[test]
fn edge_examine_fireplace_reports_only_visible_fuel() {
    use crt_core::FieldKind;
    let (mut game, brazier, at, dir) = border("brazier");
    let world = &mut game.mission.world;
    world.deploy_furniture(brazier, at).unwrap();
    world.add_field(at, FieldKind::Fire, 1).unwrap();
    cross(&mut game);
    // An empty brazier has no pickup stack. Inspect the actual floor.
    let (view, pos) = game.mission.world.neighbor_transfer_view(dir).unwrap();
    assert_eq!(pos, at);
    let age = view.signed_field_age_at(at, FieldKind::Fire).unwrap();
    let level = view.field_at(at, FieldKind::Fire);
    let skill = game.mission.world.skill("survival");
    let seen = game
        .adjacent_view()
        .into_iter()
        .find_map(|square| {
            if let EdgeSquare::Shown { at, objects, .. } = square {
                if edge_direction(game.mission.world.player(), at) == Some(dir) {
                    return Some(objects);
                }
            }
            None
        })
        .unwrap();
    assert_eq!(seen.field, Some((FieldKind::Fire, level)));
    assert_eq!(seen.fire_age, Some(age));
    let mut hidden = reload(&game);
    hidden
        .mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    choose(&mut hidden, "examine_manual", dir);
    assert_eq!(
        message(&hidden, Language::En),
        "This square is out of sight."
    );
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Move);
    for lang in [Language::En, Language::Ko] {
        assert_eq!(
            message(&game, lang),
            look::fire_text(lang, level, age, skill)
        );
    }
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

/// A nailboard and a rag share the square across a real crossing.
fn border_trap() -> (Session<'static>, Point, Direction, u64) {
    let (mut game, board, at, dir) = border("board_trap");
    let world = &mut game.mission.world;
    assert_eq!(world.deploy_trap(at, board, false).unwrap(), Some(at));
    let rag = world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    (game, at, dir, rag)
}

/// What: BN asks before a step onto a known trap also when it lies in the next
/// area. Why: `prompt_dangerous_tile` knows no areas, but a square out of sight
/// must not tell its danger. How: step at a nailboard across the boundary, say
/// no, then ask the same with covered eyes, and at last say yes.
#[test]
fn a_step_across_the_boundary_asks_only_about_what_is_in_sight() {
    use crate::client::Question;
    use crt_core::{StepDanger, StepWarning};
    let (mut game, at, dir, _) = border_trap();
    let key = step_key(dir);
    let warned = |game: &Session| {
        matches!(game.step_warning(key), Some(StepWarning::Danger(found))
        if matches!(found[..], [StepDanger::Trap(trap)] if trap.id == "tr_nailboard"))
    };
    assert!(warned(&game));
    let ahead = game.step_warning('4').is_some();
    assert!(!ahead, "bare ground asks nothing");

    let mut blind = reload(&game);
    let world = &mut blind.mission.world;
    world.set_bionic("bio_blindfold", true).unwrap();
    assert!(blind.step_warning(key).is_none(), "nobody sees the board");

    let before = (
        game.commands().to_owned(),
        game.mission.world.elapsed_moves(),
    );
    let mut table = Table::new(&game);
    table.done(Command::Key { key }, &mut game);
    assert_eq!(game.question, Some(Question::Step(key)));
    table.press(Input::Char('n'), &mut game);
    let after = (
        game.commands().to_owned(),
        game.mission.world.elapsed_moves(),
    );
    assert_eq!((game.question, after), (None, before));
    table.done(Command::Key { key }, &mut game);
    table.press(Input::Char('y'), &mut game);
    assert_eq!(game.mission.world.player(), at, "the step crossed over");
}

/// Reload the prompt before refusing. Neither answer may remove the
/// board, start pickup, spend a turn or create a replay record.
#[test]
fn edge_examine_reports_a_known_trap_before_the_item() {
    use crate::view::panels::current;
    let (mut game, at, dir, _) = border_trap();
    let history = game.commands().to_owned();
    let before = game.mission.world.elapsed_moves();
    choose(&mut game, "examine_manual", dir);
    let mut copy = reload(&game);
    assert_same(&game, &copy, "neighboring nailboard prompt");
    for lang in [Language::Ko, Language::En] {
        let list = current(&copy, lang).unwrap();
        assert!(list
            .title
            .contains(lang.text("못 박힌 판자", "spiked board")));
        assert!(list
            .title
            .ends_with(lang.text("해체하시겠습니까?", "Disarm?")));
        assert_eq!(list.rows.len(), 2);
        assert_eq!(list.rows[0].shortcut, Some('y'));
        assert_eq!(list.rows[1].shortcut, Some('n'));
        assert!(list.rows[1].selected);
    }
    let mut table = Table::new(&game);
    table.press(Input::Enter, &mut game);
    table.press(Input::Esc, &mut copy);
    for state in [&game, &copy] {
        assert_eq!(state.mode, Mode::Move);
        assert_eq!(state.commands(), history);
        assert_eq!(state.mission.world.elapsed_moves(), before);
        assert!(state.has_neighbor_pickup(dir));
        assert_eq!(
            state.mission.world.neighbor_disarm_target(dir).unwrap().id,
            "tr_nailboard"
        );
    }
    game.key('4').unwrap();
    assert_eq!(
        game.mission.world.known_trap(at).unwrap().id,
        "tr_nailboard"
    );
}

/// A web click, Up with Enter, Y and replay all take down the same board once.
/// The component stays beside the rag on the original map, including on load.
#[test]
fn edge_examine_disarm_restores_the_actual_trap_and_rejects_duplicate_clicks() {
    use crate::view::panels::current;
    let (mut game, at, dir, rag) = border_trap();
    let mut replay = reload(&game);
    let offset = game.commands().len();
    let world = &game.mission.world;
    let here = world.player();
    let zone = world.active_zone().to_owned();
    let local_ground = world.items_at(at).to_vec();
    let expected_time = world.elapsed_moves() + u64::from(world.elapsed_cost(100));
    let old = world
        .neighbor_pickup_view(dir)
        .unwrap()
        .0
        .active_zone()
        .to_owned();
    choose(&mut game, "examine_manual", dir);
    let click = current(&game, Language::En).unwrap().rows[0]
        .command
        .clone();
    let mut table = Table::new(&game);
    let mut enter = reload(&game);
    let mut key = reload(&game);
    table.done(click.clone(), &mut game);
    table.press(Input::Up, &mut enter);
    table.press(Input::Enter, &mut enter);
    table.press(Input::Char('Y'), &mut key);
    replay.replay(&game.commands()[offset..]).unwrap();
    assert_same(&game, &enter, "restored confirmation");
    assert_same(&game, &key, "keyboard confirmation");
    assert_same(&game, &replay, "recorded disarm");
    let mut copy = reload(&game);
    assert_same(&game, &copy, "disarmed trap on the neighboring map");
    let world = &copy.mission.world;
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(world.elapsed_moves(), expected_time);
    assert_eq!(world.player(), here);
    assert_eq!(world.active_zone(), zone);
    assert_eq!(world.items_at(at), local_ground);
    let event = world.trap_event().unwrap();
    assert_eq!(event.zone.as_deref(), Some(old.as_str()));
    assert_eq!(event.position, at);
    assert_eq!(event.outcome, crt_core::TrapOutcome::Disarmed);
    assert_eq!(event.recovered, 1);
    assert!(world.neighbor_disarm_target(dir).is_none());
    let (view, pos) = world.neighbor_pickup_view(dir).unwrap();
    assert_eq!(pos, at);
    assert_eq!(view.instance(rag).unwrap().position, Some(pos));
    assert_eq!(
        view.instances()
            .filter(|i| i.position == Some(pos) && view.item_id(i.kind) == "board_trap")
            .count(),
        1
    );
    assert!(copy.mission.world.disarm_neighbor_trap(dir).is_err());
    assert!(matches!(
        table.send(click, &mut copy),
        Reply::Ignored | Reply::Refused(_)
    ));
    assert_eq!(copy.commands(), game.commands());
    assert_eq!(copy.mission.world.elapsed_moves(), expected_time);
    copy.key('4').unwrap();
    assert_eq!(copy.mission.world.active_zone(), old);
    assert!(copy.mission.world.known_trap(at).is_none());
}

/// A remembered trap does not confer sight. Invalidate the visual
/// confirmation between rendering it and delivering a previously sent click.
#[test]
fn edge_examine_disarm_rechecks_visibility_when_choosing_and_restoring() {
    use crate::view::panels::current;
    let (mut game, _, dir, _) = border_trap();
    let history = game.commands().to_owned();
    let before = game.mission.world.elapsed_moves();
    choose(&mut game, "examine_manual", dir);
    let menu = game.panel().unwrap().clone();
    let click = current(&game, Language::En).unwrap().rows[0]
        .command
        .clone();
    let mut table = Table::new(&game);
    game.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(game.mission.world.neighbor_disarm_target(dir).is_none());
    assert!(matches!(
        table.send(click, &mut game),
        Reply::Ignored | Reply::Refused(_)
    ));
    game.cancel();
    assert!(game.restore_panel(menu.clone()).is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), history);
    game.mission
        .world
        .set_bionic("bio_blindfold", false)
        .unwrap();
    assert!(game.mission.world.neighbor_disarm_target(dir).is_some());
    // Timed blindness leaves adjacent terrain visible but hides the trap.
    game.mission
        .world
        .take_dose(crt_core::Dose {
            id: "blind",
            seconds: 10,
            ..Default::default()
        })
        .unwrap();
    assert!(game.mission.world.gaze().blind());
    assert!(game.mission.world.neighbor_disarm_target(dir).is_none());
    assert!(game.mission.world.disarm_neighbor_trap(dir).is_err());
    assert!(game.restore_panel(menu).is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), history);
}

/// A grappler can drag the survivor away on the disarm turn. Combine the
/// original feedback with a displaced survivor, then reject a false origin.
#[test]
fn edge_examine_disarm_feedback_validates_the_attempt_before_displacement() {
    use crate::checkpoint;
    let (mut game, _, dir, _) = border_trap();
    choose(&mut game, "examine_manual", dir);
    game.key('y').unwrap();
    let event = game.mission.world.trap_event().unwrap().clone();
    let here = game.mission.world.player();
    game.key('6').unwrap();
    let moved = game.mission.world.player();
    assert!(moved.x > here.x);
    let mut saved: serde_json::Value = serde_json::from_slice(&encode(&game)).unwrap();
    saved["game"]["state"]["world"]["traps"]["last"] = serde_json::json!(event);
    let (data, maps) = data();
    let restore =
        |value| checkpoint::decode_with_maps(&checkpoint::signed(value).unwrap(), data, maps);
    let loaded = restore(saved.clone()).unwrap();
    let world = &loaded.mission.world;
    assert_eq!(world.trap_event(), Some(&event));
    assert_eq!(world.player(), moved);
    saved["game"]["state"]["world"]["traps"]["last"]["attempted_from"] = serde_json::json!(moved);
    assert!(restore(saved).is_err());
}

/// The resident's real wound report takes precedence over a loose rag.
/// Check both languages, a restored inspection and the original clock.
#[test]
fn edge_examine_addresses_the_visible_resident_before_the_ground() {
    use crate::view::panels::current;

    let (mut game, _, at, dir) = border("rock");
    let world = &mut game.mission.world;
    let npc = world.spawn_npc("thug", at).unwrap();
    let name = world.npc(npc).unwrap().name.clone();
    let rag = world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    let here = game.mission.world.player();
    let before = game.mission.world.elapsed_moves();
    let commands = game.commands().to_owned();
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.panel().unwrap().examined_npc(), Some(npc));
    for lang in [Language::Ko, Language::En] {
        let list = current(&game, lang).unwrap();
        assert!(list
            .title
            .contains(lang.resident_name(&game.mission.world, &name)));
        for row in list.rows {
            assert_eq!(row.enabled, row.shortcut == Some('w'));
            if !row.enabled {
                assert_eq!(
                    row.detail,
                    lang.text("더 가까이 다가가세요.", "Move closer to interact.")
                );
            }
        }
    }
    let menu = game.panel.clone();
    let mut copy = reload(&game);
    assert_same(&game, &copy, "resident beside the crossing");
    let mut wrong = menu.clone();
    wrong.pages[0].row += 1;
    assert!(copy.restore_panel(wrong).is_err());
    let mut wrong = menu.clone();
    wrong.pages[0].key = Key::EdgeNpc([-1, here.y as i16]).id();
    assert!(copy.restore_panel(wrong).is_err());
    let mut table = Table::new(&game);
    let list = current(&game, Language::En).unwrap();
    let talk = list
        .rows
        .iter()
        .find(|row| row.shortcut == Some('t'))
        .unwrap();
    table.done(talk.command.clone(), &mut game);
    assert!(game.pick(EXAMINE.id, talk.id, '.').is_err());
    assert!(game.mission.world.talking_to().is_none());
    table.press(Input::Char('w'), &mut game);
    let wounds = current(&game, Language::En).unwrap();
    assert!(wounds.title.starts_with("Limbs of: "));
    assert!(wounds.title.contains(&name));
    assert!(wounds.rows.len() >= 6);
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "wounds across the crossing");
    table.press(Input::Enter, &mut resumed);
    table.press(Input::Esc, &mut game);
    table.press(Input::Esc, &mut copy);
    for g in [&game, &resumed, &copy] {
        assert_eq!(g.mode, Mode::Move);
        assert!(g.panel().is_none());
        assert_eq!(g.mission.world.elapsed_moves(), before);
        assert_eq!(g.mission.world.player(), here);
        assert_eq!(g.commands(), commands);
        let (view, position) = g.mission.world.neighbor_pickup_view(dir).unwrap();
        assert_eq!(view.instance(rag).unwrap().position, Some(position));
    }
    copy.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(copy.restore_panel(menu).is_err());
    choose(&mut copy, "examine_manual", dir);
    assert_eq!(copy.mode, Mode::Move);
    assert_eq!(message(&copy, Language::En), "This square is out of sight.");
}

/// Open the same parked camper through e and C. The greeting costs one turn,
/// while the story costs none. Reload in mid-sentence and replay the choices
/// from before the greeting, including the speaker's actual id.
#[test]
fn edge_examine_talk_and_chat_share_the_speaker_and_leave_trade_locked() {
    use crate::view::panels::current;
    use crt_core::community::{NpcAction, TalkLock};

    let (mut game, _, at, dir) = border("rock");
    let id = game.mission.world.spawn_npc("survivor_camper", at).unwrap();
    let old = game.mission.world.active_zone().to_owned();
    cross(&mut game);
    let world = &game.mission.world;
    let here = world.player();
    let zone = world.active_zone().to_owned();
    let before = world.elapsed_moves();
    let cost = u64::from(world.elapsed_cost(crt_core::MOVES_PER_TURN));
    let offset = game.commands().len();
    let mut chat = reload(&game);
    let mut replay = reload(&game);
    let mut table = Table::new(&game);
    let list = |game: &Session| current(game, Language::En).unwrap();

    choose(&mut game, "examine_manual", dir);
    let examined = list(&game);
    let talk = examined
        .rows
        .iter()
        .find(|r| r.shortcut == Some('t'))
        .unwrap();
    assert!(talk.enabled && talk.selected);
    assert!(examined
        .rows
        .iter()
        .filter(|r| r.enabled)
        .all(|r| matches!(r.shortcut, Some('t' | 'w'))));
    game = reload(&game);
    table.press(Input::Char('t'), &mut game);
    assert_eq!(game.mission.world.talking_to(), Some(id));
    assert_eq!(game.mission.world.elapsed_moves(), before + cost);
    let target = (u64::from('t') << 32) | u64::from(id);
    assert_eq!(&game.commands()[offset..], format!("{{chat:{target}:.}}"));
    assert_eq!(list(&game).id, "talk");

    table.done(Command::Panel { id: "chat".into() }, &mut chat);
    let picker = list(&chat)
        .rows
        .into_iter()
        .find(|r| r.shortcut == Some('t'))
        .unwrap();
    table.done(picker.command, &mut chat);
    if list(&chat).id == "chat" {
        let speaker = list(&chat)
            .rows
            .into_iter()
            .find(|r| r.id == target)
            .unwrap();
        table.done(speaker.command, &mut chat);
    }
    assert_same(&game, &chat, "same greeting from e and C");

    let answer = list(&game).rows[0].command.clone();
    table.done(answer.clone(), &mut game);
    let topic = game.mission.world.conversation(id).unwrap();
    assert_eq!(topic.topic, "TALK_NPC_CAMPER_SURVIVOR_INTRO");
    assert_eq!(topic.replies[1].locked, Some(TalkLock::OutOfReach));
    let mut resumed = reload(&game);
    assert_same(&game, &resumed, "border conversation");
    assert_eq!(resumed.mission.world.conversation(id), Some(topic));
    let trade = &list(&resumed).rows[1];
    assert!(!trade.enabled);
    assert!(resumed.pick("talk", trade.id, '.').is_err());
    assert!(resumed
        .mission
        .world
        .interact_npc(id, NpcAction::Open)
        .is_err());
    assert!(resumed
        .mission
        .world
        .chat_at_distance(id, NpcAction::Reply(1))
        .is_err());
    let leave = list(&resumed)
        .actions
        .into_iter()
        .find(|a| a.key == Some('x'))
        .unwrap();
    table.done(leave.pick, &mut resumed);
    assert_eq!(resumed.mode, Mode::Move);
    let world = &resumed.mission.world;
    assert_eq!(world.talking_to(), None);
    assert_eq!(world.elapsed_moves(), before + cost);
    assert_eq!(world.player(), here);
    assert_eq!(world.active_zone(), zone);
    assert_eq!(world.npc(id).unwrap().zone, old);
    assert_eq!(world.npc(id).unwrap().position, at);
    replay.replay(&resumed.commands()[offset..]).unwrap();
    assert_same(
        &resumed,
        &replay,
        "only the greeting and answers are recorded",
    );

    // The check on the next reply must use today's sight, not the last
    // displayed list or the remembered terrain behind it.
    chat.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    assert!(chat.mission.world.talking_to().is_none());
    assert!(chat.mission.world.conversation(id).is_none());
    assert!(matches!(table.send(answer, &mut chat), Reply::Refused(_)));
    assert_eq!(chat.mission.world.elapsed_moves(), before + cost);
    assert_eq!(
        chat.commands().len(),
        offset + format!("{{chat:{target}:.}}").len()
    );
    chat.cancel();
    let mut hidden = reload(&chat);
    assert_same(&chat, &hidden, "lost sight without a turn");
    hidden
        .mission
        .world
        .set_bionic("bio_blindfold", false)
        .unwrap();
    assert!(hidden.mission.world.can_chat_at_distance(id));
    assert_eq!(hidden.mission.world.talking_to(), None);
    assert!(hidden.mission.world.has_met(id));
    assert_eq!(hidden.mission.world.elapsed_moves(), before + cost);
}

/// Leave a recruited guard on the previous floor. The ally tutorial can
/// be read there, but its shortcuts cannot issue movement or take control.
#[test]
fn edge_examine_allows_reading_the_ally_tutorial() {
    use crate::view::panels::current;
    use crt_core::community::NpcAction;

    let (mut game, _, at, dir) = border("rock");
    let world = &mut game.mission.world;
    let npc = world.spawn_npc("mi-go_prisoner", at).unwrap();
    world.interact_npc(npc, NpcAction::Open).unwrap();
    world.interact_npc(npc, NpcAction::Reply(0)).unwrap();
    world.interact_npc(npc, NpcAction::Guard).unwrap();
    assert!(world.is_player_ally(npc));
    cross(&mut game);
    let before = game.mission.world.elapsed_moves();
    let here = game.mission.world.player();
    let commands = game.commands().to_owned();
    choose(&mut game, "examine_manual", dir);
    let list = current(&game, Language::En).unwrap();
    let keys: String = list
        .rows
        .iter()
        .filter(|r| r.enabled)
        .filter_map(|r| r.shortcut)
        .collect();
    assert_eq!(keys, "twT");
    let mut table = Table::new(&game);
    table.press(Input::Char('T'), &mut game);
    table.press(Input::Char('s'), &mut game);
    assert_eq!(
        current(&game, Language::En).unwrap().title,
        "Shouted Commands"
    );
    table.press(Input::Esc, &mut game);
    assert_eq!(
        current(&game, Language::En).unwrap().title,
        "NPC Ally Tutorial"
    );
    table.press(Input::Esc, &mut game);
    assert_eq!(game.mode, Mode::Move);
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.mission.world.player(), here);
    assert_eq!(game.commands(), commands);
}

/// A loose item across the boundary opens pickup, but the ground under it
/// must still be named using the observed square on the previous map.
#[test]
fn edge_examine_names_the_ground_before_pickup() {
    let (mut game, _, at, dir) = border("rock");
    let terrain = game.mission.world.map().at(at).unwrap().terrain;
    let en = format!(
        "That is a {}.",
        Language::En.terrain_or_furniture_name(terrain)
    );
    let ko = format!("{}입니다.", Language::scenario_korean_tile_name(terrain));
    let id = game.mission.world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    choose(&mut game, "examine_manual", dir);
    assert_eq!(game.mode, Mode::Nearby);
    assert_eq!(message(&game, Language::En), en);
    assert_eq!(message(&game, Language::Ko), ko);
    let (_, last) = game.visible_messages().next().unwrap();
    assert_eq!(last.message.text(Language::En), en);
    assert_eq!(last.count, 1);
    assert_eq!(game.menu.pickup_rows(&game.mission.world)[0].item.id, id);
}

/// An actual zombie and a rag share the same ordinary square. Announce
/// the zombie before the terrain. A blindfold hides them both from e.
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
    let mut log = game.visible_messages();
    let (_, ground) = log.next().unwrap();
    let (_, zombie) = log.next().unwrap();
    assert!(ground.message.text(Language::En).starts_with("That is a "));
    assert_eq!(
        message(&game, Language::En),
        ground.message.text(Language::En)
    );
    assert_eq!(zombie.message.text(Language::En), "There is a zombie.");
    assert!(zombie.message.text(Language::Ko).contains("좀비"));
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
                "원거리 무기를 휘두를 수 없습니다.",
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

/// A shopping cart parks above a ground item. The vehicle menu offers both
/// sources, and ordinary directional pickup still asks which one to open.
#[test]
fn edge_examine_distinguishes_vehicle_cargo_from_the_ground() {
    use crate::view::panels::current;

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
    let menu = current(&game, Language::Ko).unwrap();
    assert!(menu.title.contains("쇼핑 카트"));
    assert_eq!(
        menu.rows
            .iter()
            .filter_map(|r| r.shortcut)
            .collect::<String>(),
        "egi"
    );
    game.key('\u{1b}').unwrap();
    assert_eq!(game.mode, Mode::Move);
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

/// Cross a real shelter boundary, then use V to follow a rag and the cart
/// above it. Saves in LOOK and in the e/Enter description must preserve
/// the selected tab, filter and row on return.
#[test]
fn edge_nearby_restores_the_filtered_item_and_vehicle_after_look() {
    use crate::view::{panels::current, snapshot::Snapshot};
    let (mut game, _, at, _) = border("rock");
    let world = &mut game.mission.world;
    world
        .spawn_vehicle("shopping_cart", at, Direction::East, 0)
        .unwrap();
    world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    let before = (
        game.mission.world.elapsed_moves(),
        game.commands().to_owned(),
    );
    let relative = [-1, at.y as i16];
    let projected = MapWindow::for_mission(&game.mission)
        .unwrap()
        .margin(relative, &game.mission)
        .unwrap();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: LIST_ITEMS.id.into(),
        },
        &mut game,
    );
    let shown = |game: &Session| {
        let list = Snapshot::for_web(game, Default::default(), Language::En)
            .list
            .unwrap();
        assert_eq!(list, current(game, Language::En).unwrap());
        list
    };
    for (key, title, term) in [
        (Key::EdgeItem(relative), "Nearby items", "rag"),
        (
            Key::EdgeVehicle(relative),
            "Nearby vehicles",
            "shopping_cart",
        ),
    ] {
        if matches!(key, Key::EdgeVehicle(_)) {
            table.press(Input::Char('b'), &mut game);
        }
        assert_eq!(shown(&game).title, title);
        table.press(Input::Char('/'), &mut game);
        table.type_keys(term, &mut game);
        table.press(Input::Enter, &mut game);
        let choose = |action| Command::Choose {
            panel: LIST_ITEMS.id.into(),
            row: key.id(),
            action,
        };
        table.done(choose(' '), &mut game);
        let selected = shown(&game);
        let mut matches = selected.rows.iter().filter(|row| row.id == key.id());
        let row = matches.next().unwrap();
        assert!(matches.next().is_none() && row.selected);
        assert_eq!(key, Key::read(row.id).unwrap());
        assert!(crate::controls::look::place(&game.mission.world, key).is_none());
        assert_eq!(selected.nearby.as_ref().unwrap().at, Some(projected));
        assert!(selected.actions.iter().any(|a| a.key == Some('m')));
        for action in ['e', 'l', 'c', 'n'] {
            assert!(!selected.actions.iter().any(|a| a.key == Some(action)));
            assert!(game.pick(LIST_ITEMS.id, key.id(), action).is_err());
        }
        table.done(choose('m'), &mut game);
        assert_eq!(game.look_cursor().unwrap().edge, Some(relative));
        game = reload(&game);
        table.press(Input::Esc, &mut game);
        assert_eq!(shown(&game), selected);
        if matches!(key, Key::EdgeItem(_)) {
            // Web e sends the displayed row's details command.
            table.done(choose('.'), &mut game);
        } else {
            table.press(Input::Enter, &mut game);
        }
        let detail = shown(&game);
        assert!(detail.filter.is_empty());
        assert_eq!(detail.title, row.cells[1]);
        assert!(detail.rows.iter().any(|r| r.cells[0] == row.cells[3]));
        game = reload(&game);
        assert_eq!(shown(&game), detail);
        table.press(Input::Esc, &mut game);
        assert_eq!(shown(&game), selected);
    }
    assert_eq!(game.mission.world.elapsed_moves(), before.0);
    assert_eq!(game.commands(), before.1);
}

/// A previously valid click must stop working as soon as either a filter
/// or a blindfold hides the rag. Also refresh an already open detail page.
#[test]
fn edge_nearby_rechecks_filtered_and_remembered_items() {
    use crate::view::{panels::current, snapshot::Snapshot};
    let (mut game, _, at, _) = border("rock");
    game.mission.world.place_single_by_id(at, "rag").unwrap();
    cross(&mut game);
    let id = Key::EdgeItem([-1, at.y as i16]).id();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: LIST_ITEMS.id.into(),
        },
        &mut game,
    );
    let shown = |game: &Session| current(game, Language::En).unwrap();
    assert!(shown(&game).rows.iter().any(|row| row.id == id));
    let check_hidden = |game: &mut Session| {
        assert!(!shown(game).rows.iter().any(|row| row.id == id));
        for action in [' ', '.', 'm'] {
            assert!(game.pick(LIST_ITEMS.id, id, action).is_err());
        }
    };
    table.press(Input::Char('/'), &mut game);
    table.type_keys("no_such_rag", &mut game);
    table.press(Input::Enter, &mut game);
    check_hidden(&mut game);
    table.press(Input::Char('/'), &mut game);
    table.press(Input::Esc, &mut game);
    assert_eq!(shown(&game).filter, "no_such_rag");
    check_hidden(&mut game);
    table.press(Input::Char('R'), &mut game);
    assert!(shown(&game).filter.is_empty());
    table.done(
        Command::Choose {
            panel: LIST_ITEMS.id.into(),
            row: id,
            action: '.',
        },
        &mut game,
    );
    assert!(!shown(&game).rows.is_empty());
    game.mission
        .world
        .set_bionic("bio_blindfold", true)
        .unwrap();
    let hidden = Snapshot::for_web(&game, Default::default(), Language::En)
        .list
        .unwrap();
    assert_eq!(hidden, shown(&game));
    assert_eq!(hidden.title, "It is gone.");
    assert!(hidden.rows.is_empty());
    table.press(Input::Esc, &mut game);
    check_hidden(&mut game);
}

/// A filled bottle sorts by its contents in the local inventory. Across the
/// boundary only its container is visible, even to V's multilingual filter.
#[test]
fn edge_nearby_groups_a_visible_bottle_without_disclosing_its_contents() {
    use crate::view::{panels::current, snapshot::Snapshot};
    let (mut game, _, at, _) = border("rock");
    let world = &mut game.mission.world;
    let bottle = world.place_single_by_id(at, "bottle_plastic").unwrap();
    let kind = world.instance(bottle).unwrap().kind;
    let water = world.map().catalog().item_kind("water_clean").unwrap();
    assert_eq!(
        world.inventory_group(bottle),
        world.inventory_group_for_kind(kind)
    );
    world.place_liquid(bottle, water, 1).unwrap();
    assert_eq!(
        world.inventory_group(bottle),
        world.inventory_group_for_kind(water)
    );
    assert_ne!(
        world.inventory_group(bottle),
        world.inventory_group_for_kind(kind)
    );
    cross(&mut game);
    let id = Key::EdgeItem([-1, at.y as i16]).id();
    let mut table = Table::new(&game);
    table.done(
        Command::Action {
            id: LIST_ITEMS.id.into(),
        },
        &mut game,
    );
    table.press(Input::Char('o'), &mut game);
    let mut order = Vec::new();
    for language in [Language::En, Language::Ko] {
        let list = Snapshot::for_web(&game, Default::default(), language)
            .list
            .unwrap();
        assert_eq!(list, current(&game, language).unwrap());
        assert!(list.nearby.as_ref().unwrap().categories);
        let row = list.rows.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.cells[0], language.text("저장용기", "CONTAINERS"));
        assert_eq!(row.terms, ["bottle_plastic"]);
        order.push(list.rows.iter().map(|r| r.id).collect::<Vec<_>>());
    }
    assert_eq!(order[0], order[1]);
    table.press(Input::Char('/'), &mut game);
    table.type_keys("water_clean", &mut game);
    table.press(Input::Enter, &mut game);
    let list = current(&game, Language::En).unwrap();
    assert!(!list.rows.iter().any(|r| r.id == id));
    assert!(game.pick(LIST_ITEMS.id, id, '.').is_err());
}
