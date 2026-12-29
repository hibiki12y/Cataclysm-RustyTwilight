use super::*;
use crt_core::Posture;

const EAST: Point = Point { x: 3, y: 2 };

/// Replace the east window of a real shelter so both the indoor check and
/// a save during the question use the scenario map and its real coordinates.
fn shelter_peephole(terrain: &str) -> (Session<'static>, Point) {
    let mut game = shelter();
    let world = &mut game.mission.world;
    let at = world.player().neighbor(Direction::East).unwrap();
    let zone = world.active_zone().to_owned();
    world.place_test_terrain(&zone, at, terrain).unwrap();
    (game, at)
}

/// A boarded or welded door asks before spending any time. Esc and the
/// unavailable open attempt must both leave the last paid action intact.
#[test]
fn examine_peephole_cancel_and_open_are_free() {
    for terrain in ["t_door_boarded_peep", "t_door_metal_welded_peephole"] {
        let (mut game, at) = shelter_peephole(terrain);
        game.key('5').unwrap();
        let before = game.mission.world.elapsed_moves();
        let commands = game.commands().to_owned();
        let last = game.mission.last;
        assert!(before > 0 && !commands.is_empty());
        let mut table = Table::new(&game);
        examine(&mut game, '6');
        for language in [Language::En, Language::Ko] {
            let menu = current(&game, language).unwrap();
            assert_eq!(
                menu.title,
                language.text("문을 어떻게 하시겠습니까?", "Do what with the door?")
            );
            assert_eq!(menu.rows.len(), 2);
            let peek = &menu.rows[0];
            let open = &menu.rows[1];
            assert!(peek.enabled && peek.selected && open.enabled && !open.selected);
            assert_eq!((peek.shortcut, open.shortcut), (Some('1'), Some('2')));
            assert_eq!(
                peek.cells[0],
                language.text("문구멍으로 엿보기", "Peek through peephole.")
            );
            assert_eq!(open.cells[0], language.text("문 열기", "Open door."));
        }
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(message(&game, Language::En), "Never mind.");
        assert_eq!(game.commands(), commands);
        assert_eq!(game.mission.world.elapsed_moves(), before);
        assert_eq!(game.mission.last, last);
        examine(&mut game, '6');
        table.press(Input::Down, &mut game);
        let mut copy = reload(&game);
        table.press(Input::Enter, &mut copy);
        table.press(Input::Char('2'), &mut game);
        for g in [&game, &copy] {
            assert_eq!(g.mode, Mode::Move);
            assert_eq!(message(g, Language::Ko), "이 문은 열 수 없습니다.");
            assert_eq!(message(g, Language::En), "You cannot open this door.");
            assert_eq!(g.mission.world.map().at(at).unwrap().terrain.id, terrain);
            assert_eq!(g.mission.world.peeked(), None);
            assert_eq!(g.mission.world.elapsed_moves(), before);
            assert_eq!(g.commands(), commands);
        }
        assert_eq!(game.mission.last, last);
    }
}

/// The first number and Enter perform the same paid peek. A normal closed
/// door skips the question and uses the same work order without opening it.
#[test]
fn examine_peephole_peeks_once_with_or_without_the_question() {
    for terrain in ["t_door_boarded_peep", "t_door_c_peep"] {
        let (mut game, at) = shelter_peephole(terrain);
        let world = &game.mission.world;
        let here = world.player();
        let before = world.elapsed_moves();
        let cost = u64::from(world.elapsed_cost(200));
        let row = world
            .examine_offers(at)
            .into_iter()
            .find(|o| o.job.id == "door_peephole" && o.plan.is_ok())
            .unwrap()
            .row();
        let mut table = Table::new(&game);
        examine(&mut game, '6');
        if terrain == "t_door_boarded_peep" {
            let mut copy = reload(&game);
            table.press(Input::Char('1'), &mut game);
            table.press(Input::Enter, &mut copy);
            assert_same(&game, &copy, "number and Enter at a boarded door");
        }
        assert_eq!(game.map_cursor().unwrap().at, at);
        assert_eq!(game.mission.world.player(), here);
        assert_eq!(game.mission.world.peeked(), Some(at));
        assert_eq!(game.mission.world.elapsed_moves() - before, cost);
        assert_eq!(game.commands(), format!("{{work:{row}:.}}"));
        table.press(Input::Esc, &mut game);
        assert_eq!(game.mission.world.peeked(), None);
        assert_eq!(game.mission.world.map().at(at).unwrap().terrain.id, terrain);
        assert_eq!(game.mission.world.elapsed_moves() - before, cost);
    }
}

/// Only the tile east of the survivor is examinable, so automatic and
/// manual direction selection can both be exercised on the same lock.
fn lock(tile: char, posture: Posture) -> Session<'static> {
    let mut mission = shelter().mission;
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", format!("...{tile}."), ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": {"D": "t_door_locked"},
        "furniture": {"S": "f_safe_l", "G": "f_gunsafe_ml", "E": "f_gun_safe_el"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_injuries().unwrap();
    world.enable_mobility(0).unwrap();
    world.set_posture(posture).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    mission.world = world;
    Session::new(mission)
}

fn give(game: &mut Session, item: &str) -> u64 {
    let world = &mut game.mission.world;
    let kind = world.map().catalog().item_kind(item).unwrap();
    world.give_starting_item(kind).unwrap()
}

fn expected(game: &Session, job: &str, tool: Option<u64>) -> String {
    let row = square_jobs(&game.mission.world, EAST)
        .into_iter()
        .find(|o| o.job.id == job && o.order.tool == tool && o.plan.is_ok())
        .expect("available work order")
        .row();
    format!("{{work:{row}:.}}")
}

/// Selecting a door runs one ordinary work command. Put the least effective
/// tool of each kind first so a choice by inventory order fails the test.
#[test]
fn posture_selects_the_best_carried_tool() {
    for posture in [Posture::Standing, Posture::Crouching, Posture::Prone] {
        let mut game = lock('D', posture);
        give(&mut game, "makeshift_crowbar");
        give(&mut game, "hairpin_picklock");
        let pry = give(&mut game, "halligan");
        let pick = give(&mut game, "picklocks");
        let command = if posture == Posture::Standing {
            expected(&game, "pry", Some(pry))
        } else {
            expected(&game, "pick_lock", Some(pick))
        };
        game.scenario_action("examine").unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.commands(), command);
        assert!(game.mission.world.elapsed_moves() > 0);
    }
}

/// A weak bar cannot open a gun safe and a stronger bar on the ground
/// does not count. A carried pick then works even while standing.
#[test]
fn a_weak_bar_falls_back_to_picking() {
    let mut game = lock('G', Posture::Standing);
    give(&mut game, "crowbar");
    game.mission
        .world
        .place_single_by_id(HOME.neighbor(Direction::North).unwrap(), "halligan")
        .unwrap();
    examine(&mut game, '6');
    assert!(message(&game, Language::En).contains("stronger prying tool"));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    let pick = give(&mut game, "crude_picklock");
    let command = expected(&game, "pick_lock", Some(pick));
    examine(&mut game, '6');
    assert_eq!(game.commands(), command);
}

/// The Fingerpick supersedes manual picks. Compare its power cost with
/// an unpowered implant, which still permits prying from a low posture.
#[test]
fn fingerpick_replaces_manual_picks_even_when_flat() {
    for power in [50, 0] {
        let mut game = lock('D', Posture::Crouching);
        game.mission
            .world
            .enable_bionics(&["bio_power_storage", "bio_lockpick"], power)
            .unwrap();
        give(&mut game, "picklocks");
        let command = if power == 0 {
            examine(&mut game, '6');
            assert!(game.commands().is_empty());
            assert_eq!(game.mission.world.elapsed_moves(), 0);
            let pry = give(&mut game, "halligan");
            expected(&game, "pry", Some(pry))
        } else {
            expected(&game, "pick_lock_bionic", None)
        };
        examine(&mut game, '6');
        assert_eq!(game.commands(), command);
        assert_eq!(game.mission.world.bionic_power_j(), 0);
        if power != 0 {
            assert_eq!(
                game.mission.world.map().at(EAST).unwrap().terrain.id,
                "t_door_c"
            );
        }
    }
}

/// Both types of safe prioritize a strong bar when standing. A prone
/// survivor with no stethoscope spends just ten seconds trying the dial.
#[test]
fn standing_pries_safes_and_prone_tries_the_dial() {
    for tile in ['S', 'E'] {
        let mut game = lock(tile, Posture::Standing);
        let pry = give(&mut game, "halligan");
        let command = expected(&game, "pry", Some(pry));
        examine(&mut game, '6');
        assert_eq!(game.commands(), command);
    }
    let mut game = lock('S', Posture::Prone);
    give(&mut game, "halligan");
    let command = expected(&game, "try_dial", None);
    examine(&mut game, '6');
    assert_eq!(game.commands(), command);
    assert_eq!(game.mission.world.elapsed_moves(), 1000);
}

/// Listening to a safe is lengthy. Verify that declining costs nothing
/// and confirming starts the same job as picking it from Nearby work.
#[test]
fn cracking_a_safe_requires_confirmation() {
    let mut game = lock('S', Posture::Crouching);
    give(&mut game, "halligan");
    give(&mut game, "stethoscope");
    let command = expected(&game, "crack_safe", None);
    examine(&mut game, '6');
    assert_eq!(
        current(&game, Language::En).unwrap().title,
        "Attempt to crack the safe?"
    );
    assert!(current(&game, Language::Ko).unwrap().title.contains("금고"));
    game.key('n').unwrap();
    assert_eq!(game.mode, Mode::Move);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    examine(&mut game, '6');
    let mut replay = Session::new(game.mission.clone());
    game.key('.').unwrap();
    assert_eq!(game.commands(), command);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.world.elapsed_moves(),
        replay.mission.world.elapsed_moves()
    );
    assert!(game.mission.world.elapsed_moves() > 1000);
    assert_eq!(
        game.mission
            .world
            .map()
            .at(EAST)
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_safe_c"
    );
}

/// BN asks before checking the power supply. Neither answering No nor an
/// attempt without a charged hacking tool should advance the clock.
#[test]
fn an_unpowered_gun_safe_attempt_is_free() {
    let mut game = lock('E', Posture::Prone);
    give(&mut game, "halligan");
    for answer in ['n', 'y'] {
        examine(&mut game, '6');
        assert_eq!(
            current(&game, Language::En).unwrap().title,
            "Attempt to hack this safe?"
        );
        game.key(answer).unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert!(game.commands().is_empty());
        assert_eq!(game.mission.world.elapsed_moves(), 0);
    }
    assert!(message(&game, Language::En).contains("enough charges"));
    assert!(message(&game, Language::Ko).contains("충전된 해킹 툴"));
}

/// With both devices charged, restore the second prompt, reject a forged
/// path, then choose the Fingerhack and verify the battery was untouched.
#[test]
fn two_powered_hacking_tools_get_a_second_prompt() {
    let mut game = lock('E', Posture::Standing);
    game.mission
        .world
        .enable_bionics(&["bio_power_storage", "bio_fingerhack"], 100_000)
        .unwrap();
    give(&mut game, "electrohack");
    let cell = give(&mut game, "light_battery_cell");
    game.mission.world.set_initial_charge(cell, 50).unwrap();
    examine(&mut game, '6');
    game.pick(EXAMINE.id, 0, 'y').unwrap();
    let list = current(&game, Language::En).unwrap();
    assert_eq!(list.title, "Use which hacking tool?");
    assert_eq!(list.rows.len(), 2);
    assert_eq!(list.rows[0].cells, ["electrohack"]);
    assert_eq!(list.rows[1].cells, ["Fingerhack"]);
    let saved = game.panel().unwrap().clone();
    game.key('\u{1b}').unwrap();
    assert_eq!(
        current(&game, Language::En).unwrap().title,
        "Attempt to hack this safe?"
    );
    let mut invalid = saved.clone();
    invalid.pages.last_mut().unwrap().key += 1;
    assert!(game.restore_panel(invalid).is_err());
    game.restore_panel(saved).unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    game.key('b').unwrap();
    assert_eq!(game.commands(), format!("{{work:{}:.}}", list.rows[1].id));
    assert!(game.mission.world.bionic_power_j() <= 75_000);
    assert_eq!(game.mission.world.battery(cell).unwrap().charges, 50);
}
