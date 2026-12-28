//! Examine an obstacle using real terrain and furniture from the catalog.
use super::*;
use crate::controls::{gear_testing::give, step_key};
use crt_core::Posture;

fn course(middle: &str, dexterity: u8) -> Session<'static> {
    let mut mission = shelter().mission;
    let (data, _) = checkout();
    let spec: MapSpec = serde_json::from_value(json!({
        "rows": [".....", ".....", middle, ".....", "....."],
        "fill_ter": "t_floor",
        "terrain": {"F": "t_splitrail_fence", "C": "t_chainfence", "#": "t_wall"},
        "furniture": {"B": "f_barricade_road", "T": "f_table_flipped"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), HOME).unwrap();
    world.enable_wave(Wave::CURRENT).unwrap();
    world
        .set_survivor(Survivor {
            dexterity,
            ..Survivor::new(data)
        })
        .unwrap();
    world.enable_injuries().unwrap();
    world.enable_mobility(0).unwrap();
    let noon = Calendar::new(0, 12, 14).unwrap();
    world.enable_senses(noon).unwrap();
    world.enable_settlement(noon).unwrap();
    mission.world = world;
    Session::new(mission)
}

fn state(game: &Session) -> Vec<u8> {
    serde_json::to_vec(&game.mission.world.snapshot().unwrap()).unwrap()
}

/// A low barricade and a tall fence face opposite directions. Confirm only
/// the selected crossing and compare the landing, price and replay.
#[test]
fn examine_climb_uses_the_target_and_the_correct_movement_command() {
    for (row, key, command, x, moves) in [
        (".B.F.", '4', "_4v", 0, 300),
        (".B.F.", '6', "_6g", 4, 320),
        ("...C.", '6', "_6g", 4, 420),
    ] {
        let mut game = course(row, 8);
        let initial = state(&game);
        examine(&mut game, key);
        for language in [Language::En, Language::Ko] {
            let list = current(&game, language).unwrap();
            assert_eq!(
                list.title,
                language.text("장애물을 넘으시겠습니까?", "Climb obstacle?")
            );
            assert_eq!(list.rows.len(), 2);
            assert_eq!(list.rows[0].shortcut, Some('y'));
            assert_eq!(list.rows[1].shortcut, Some('n'));
        }
        game.key('n').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(state(&game), initial);
        assert!(game.commands().is_empty());
        examine(&mut game, key);
        game.pick(EXAMINE.id, 0, 'y').unwrap();
        assert_eq!(game.mode, Mode::Move);
        assert_eq!(game.commands(), command);
        assert_eq!(game.mission.world.player(), Point { x, y: HOME.y });
        assert_eq!(game.mission.world.elapsed_moves(), moves);
        assert_eq!(state(&game), state(&replayed(&game)));
    }
}

/// A blocked landing and a prone survivor are refused for free, while a
/// guaranteed slip on chain link pays for exactly one attempt without moving.
#[test]
fn examine_climb_distinguishes_a_refusal_from_a_slip() {
    for (row, prone) in [("...T#", false), ("...F#", false), ("...B.", true)] {
        let mut game = course(row, 8);
        if prone {
            game.mission.world.set_posture(Posture::Prone).unwrap();
        }
        let before = state(&game);
        examine(&mut game, '6');
        if row.contains('T') {
            let list = current(&game, Language::En).unwrap();
            assert!(list
                .rows
                .iter()
                .any(|r| r.cells[0] == "Climb flipped table"));
            game.key('c').unwrap();
        }
        game.key('y').unwrap();
        assert_eq!(game.mode, Mode::Move);
        let (ko, en) = if prone {
            ("현재 상태", "current state")
        } else {
            ("착지할 공간", "no clear landing")
        };
        assert!(message(&game, Language::Ko).contains(ko));
        assert!(message(&game, Language::En).contains(en));
        assert_eq!(state(&game), before);
        assert!(game.commands().is_empty());
    }
    let mut game = course("...C.", 1);
    game.scenario_action("examine").unwrap();
    game.key('Y').unwrap();
    assert_eq!(game.commands(), "_6g");
    assert_eq!(game.mission.world.player(), HOME);
    assert_eq!(game.mission.world.elapsed_moves(), 400);
    assert_eq!(state(&game), state(&replayed(&game)));
}

/// Flip a deployed table in the shelter. Its own transform action must stay
/// available beside c. Reload the confirmation and vault without folding it.
#[test]
fn examine_climb_restores_the_flipped_table_question() {
    let mut game = shelter();
    let table = give(&mut game, "tourist_table");
    let world = &mut game.mission.world;
    let here = world.player();
    let (dir, at, landing) = Direction::ALL
        .into_iter()
        .find_map(|d| {
            let at = here.neighbor(d)?;
            let landing = at.neighbor(d)?;
            world.map().standing_cost(landing)?;
            (world.clone().deploy_furniture(table, at).is_ok()).then_some((d, at, landing))
        })
        .expect("space for a table and a landing");
    world.deploy_furniture(table, at).unwrap();
    let key = step_key(dir);
    examine(&mut game, key);
    assert!(game.pick(EXAMINE.id, 0, 'c').is_err());
    game.key('t').unwrap();
    let before = game.mission.world.elapsed_moves();
    let cost = u64::from(game.mission.world.elapsed_cost(300));
    let history = game.commands().to_owned();
    examine(&mut game, key);
    let list = current(&game, Language::En).unwrap();
    assert!(list.rows.iter().any(|r| r.shortcut == Some('t')));
    assert!(list.rows.iter().any(|r| r.shortcut == Some('c')));
    game.key('c').unwrap();
    let mut loaded = reload(&game);
    assert_same(&game, &loaded, "flipped table confirmation");
    game.key('\u{1b}').unwrap();
    assert!(current(&game, Language::En)
        .unwrap()
        .rows
        .iter()
        .any(|r| r.selected && r.shortcut == Some('c')));
    let mut invalid = loaded.panel().unwrap().clone();
    invalid.pages.last_mut().unwrap().key += 1;
    assert!(game.restore_panel(invalid).is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    assert_eq!(game.commands(), history);
    Table::new(&loaded).press(Input::Enter, &mut loaded);
    let world = &loaded.mission.world;
    assert_eq!(world.player(), landing);
    assert_eq!(world.elapsed_moves() - before, cost);
    assert_eq!(loaded.commands(), format!("{history}_{key}v"));
    assert_eq!(
        world.map().at(at).unwrap().furniture.unwrap().id,
        "f_tourist_table_flipped"
    );
    assert_same(&loaded, &reload(&loaded), "landed beyond the flipped table");
}
