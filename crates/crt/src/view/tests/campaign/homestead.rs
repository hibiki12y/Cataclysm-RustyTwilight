//! Use the normal terminal controls with BN data on a small, predictable plot.

use super::*;
use crate::controls::HomesteadInput;
use crt_core::{Calendar, CropStage};

pub(super) fn plot() -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".....", "..L..", ".....", ".....", "....."],
        "fill_ter": "t_dirt", "furniture": {"L": "f_floor_lamp_off"}
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let mut profile = game.character().unwrap().clone();
    profile.skills.insert("fabrication".into(), 2);
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    for name in ["2x4", "2x4", "2x4", "2x4", "hammer", "nail", "seed_carrot"] {
        world
            .give_starting_item(data.item_kind(name).unwrap())
            .unwrap();
    }
    game.world = world;
    Session::new(game)
}

/// Filtering leaves the clock alone. Building and then moving a chair must
/// consume the original materials and produce the same site on replay.
#[test]
fn construction_and_furniture_move_use_the_selected_sites() {
    let mut game = plot();
    let initial = game.mission.clone();
    game.replay("|6b/constr_chair.").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "constr_chair",
            "1800.00s",
            "f_chair",
            lang.text("건설 가능", "Ready to build"),
            lang.text("일시 정지", "PAUSED"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("adkj").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    assert!(game.commands().is_empty());
    game.key('.').unwrap();
    let from = Point { x: 3, y: 2 };
    let to = Point { x: 3, y: 3 };
    let report = game.mission.homestead_report().unwrap();
    assert_eq!(report.target, from);
    assert_eq!(report.moves, 180_000);
    assert!(report.completed);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("건설  완료", "Build  Done")),
            "{screen}"
        );
    });
    game.replay("|6m3.").unwrap();
    let world = &game.mission.world;
    assert!(world.map().at(from).unwrap().furniture.is_none());
    assert_eq!(world.map().at(to).unwrap().furniture.unwrap().id, "f_chair");
    assert!(game.commands().starts_with("|6b*"));
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        game.mission.homestead_report(),
        replay.mission.homestead_report()
    );
    assert_eq!(
        game.mission.world.elapsed_moves(),
        replay.mission.world.elapsed_moves()
    );
}

/// Reject sowing without a mound, plant the selected physical seed and
/// verify that only a ripe crop yields food from the harvest command.
#[test]
fn till_sow_and_harvest_charge_only_successful_field_work() {
    let mut game = plot();
    game.replay("|6s").unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("seed_carrot"), "{screen}")
    });
    assert!(game.key('.').is_err());
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay("t.|6s.").unwrap();
    let site = Point { x: 3, y: 2 };
    assert_eq!(game.mission.world.elapsed_moves(), 33_000);
    assert_eq!(
        game.mission.world.crop_at(site).unwrap().stage,
        CropStage::Seed
    );
    game.replay("|6h").unwrap();
    assert!(game.key('.').is_err());
    game.key('|').unwrap();
    game.mission
        .world
        .advance_time(22 * 24 * 3600 * 100)
        .unwrap();
    game.replay("|6h").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("수확 가능", "Ready to harvest")),
            "{screen}"
        );
    });
    game.key('.').unwrap();
    let report = game.mission.homestead_report().unwrap();
    assert_eq!(report.input, HomesteadInput::Harvest);
    assert_eq!(report.moves, 1_000);
    assert!(report.harvested > 0);
    assert!(game.mission.world.crop_at(site).is_none());
}

/// Switching a real BN lamp costs one action. Invalid targets must keep
/// the selected floor, the lamp state and the paid action history intact.
#[test]
fn power_switch_does_not_charge_for_an_empty_tile() {
    let mut game = plot();
    game.key('|').unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "f_floor_lamp_off",
            lang.text("전력망", "Grid"),
            "0/0 kJ",
            lang.text("X 강타", "X bash"),
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.replay("v.|6v").unwrap();
    assert!(game.key('.').is_err());
    assert_eq!(game.commands(), "|8v.");
    let target = Point { x: 2, y: 1 };
    assert_eq!(
        game.mission
            .world
            .map()
            .at(target)
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_floor_lamp"
    );
    assert_eq!(game.mission.world.elapsed_moves(), 100);
    game.replay("8x").unwrap();
    let before = game.mission.world.elapsed_moves();
    game.key('.').unwrap();
    assert!(game.mission.world.elapsed_moves() > before);
    assert_eq!(
        game.mission.homestead_report().unwrap().input,
        HomesteadInput::Bash
    );
}

/// Checkpoint validation permits an empty search result and an unfinished
/// move, while rejecting out-of-range rows and state from another mode.
#[test]
fn homestead_validates_search_and_move_independently() {
    let mut game = plot();
    game.replay("|/no_such_plan.").unwrap();
    assert!(game.homestead.valid(&game.mission, game.mode));
    let mut malformed = game.homestead.clone();
    malformed.index = usize::MAX;
    assert!(!malformed.valid(&game.mission, game.mode));
    assert!(!game.homestead.valid(&game.mission, Mode::Move));
    game.replay("6m").unwrap();
    assert!(game.homestead.valid(&game.mission, game.mode));
    assert!(game.key('.').is_err());
    game.key('3').unwrap();
    assert!(game.homestead.valid(&game.mission, game.mode));
    let mut malformed = game.homestead.clone();
    malformed.input = HomesteadInput::Till;
    assert!(!malformed.valid(&game.mission, game.mode));
    game.key('|').unwrap();
    assert!(game.homestead.valid(&game.mission, Mode::Move));
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// A new game lights a fire by the job: the panel names BN's refusal, one key
/// press lights a stick with a lighter and the replay does the same.
#[test]
fn a_new_game_lights_a_fire_from_the_homestead_panel() {
    let mut game = plot();
    let world = &mut game.mission.world;
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.enable_environment(Calendar::default(), 42).unwrap();
    let (data, _) = populated_catalog();
    let lighter = world
        .give_starting_item(data.item_kind("lighter").unwrap())
        .unwrap();
    world.set_initial_charge(lighter, 20).unwrap();
    let initial = game.mission.clone();
    game.replay("|l6").unwrap();
    screens(&game, |lang, screen| {
        let refused = lang.text(
            "불을 붙일 것이 없습니다.",
            "There's nothing to light there.",
        );
        assert!(screen.contains(refused), "{screen}");
    });
    assert!(game.key('.').is_err());
    let at = Point { x: 3, y: 2 };
    game.mission.world.place_item_by_id(at, "stick", 1).unwrap();
    screens(&game, |lang, screen| {
        let ready = lang.text("선택한 칸에 불을 붙입니다.", "Light a fire there.");
        assert!(screen.contains(ready), "{screen}");
    });
    game.key('.').unwrap();
    let report = game.mission.homestead_report().unwrap();
    assert!(report.completed);
    assert_eq!(report.moves, 500);
    assert_eq!(
        game.mission.world.field_at(at, crt_core::FieldKind::Fire),
        1
    );
    let mut replay = Session::new(initial);
    replay
        .mission
        .world
        .place_item_by_id(at, "stick", 1)
        .unwrap();
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        serde_json::to_value(replay.mission.world.snapshot().unwrap()).unwrap(),
        serde_json::to_value(game.mission.world.snapshot().unwrap()).unwrap()
    );
}
