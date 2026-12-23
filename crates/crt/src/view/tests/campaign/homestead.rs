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

/// A shelter campaign of the current rules with the tools to take up a floor
/// on a neighbouring square, and the direction of the floor to take up.
fn floor_job(lit: bool) -> (Session<'static>, char) {
    let (data, maps) = populated_catalog();
    let mut options = crt_core::character::CharacterOptions::default();
    options.skills.insert("fabrication".into(), 3);
    let start = Start {
        campaign: true,
        seed: Some(42),
        character: Some(&options),
        clock: crate::mission::ClockStart {
            hour: Some(12),
            ..Default::default()
        },
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut game = Session::new(start.build(data, Some(maps)).unwrap());
    let world = &mut game.mission.world;
    let player = world.player();
    let floors: Vec<_> = crt_core::Direction::ALL
        .into_iter()
        .filter_map(|d| player.neighbor(d).map(|p| (d, p)))
        .filter(|&(_, p)| {
            world
                .map()
                .at(p)
                .is_some_and(|c| c.terrain.id == "t_floor" && c.furniture.is_none())
        })
        .collect();
    let (d, site) = *floors
        .iter()
        .find(|(_, p)| world.items_at(*p).is_empty())
        .expect("an empty floor square beside the survivor");
    let (_, tools) = *floors
        .iter()
        .find(|(_, p)| *p != site)
        .expect("a second floor square");
    // The shelter is an unlit basement.
    if lit {
        let lamp = data.item_kind("flashlight").expect("flashlight");
        world.give_starting_item(lamp).unwrap();
        let outcome = world.apply(crt_core::Action::ToggleLight);
        assert!(world.can_see_fine_details(), "{outcome:?}");
    }
    for name in ["hammer", "chisel", "crowbar", "shovel"] {
        world.place_item_by_id(tools, name, 1).unwrap();
    }
    (game, crate::controls::step_key(d))
}

/// The panel of a construction shows the condition and by-product rows and a
/// refusal of the new conditions in both languages at both sizes. A finished
/// job reports the leftovers, which survive a checkpoint and stay out of
/// every other report.
#[test]
fn a_finished_floor_leaves_boards_that_the_report_counts() {
    let (mut game, d) = floor_job(true);
    game.replay(&format!("|{d}b/constr_remove_floor.")).unwrap();
    let mut leaves = false;
    for _ in 0..8 {
        let screen = sized_frame(&game, Language::En, 80, 40);
        leaves |= screen.contains("Leaves   2x4 5–10");
        game.key('d').unwrap();
        assert!(game.homestead.valid(&game.mission, game.mode));
    }
    assert!(leaves, "the by-product row is reachable");
    game.replay(".|>|>").unwrap();
    let report = *game.mission.homestead_report().unwrap();
    assert!(report.completed, "{report:?}");
    assert!((15..=30).contains(&report.leftovers), "{report:?}");
    let mark = format!("+{}", report.leftovers);
    screens(&game, |_, screen| assert!(screen.contains(&mark), "{screen}"));
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, &game).unwrap();
    let again = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(again.mission.homestead_report(), Some(&report));
    let campaign = game.mission.campaign.as_mut().unwrap();
    campaign.homestead_report.as_mut().unwrap().completed = false;
    let bytes = crate::checkpoint::encode(data, &game).unwrap();
    assert!(crate::checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// The fire ring refuses a wooden floor and the unlit basement refuses the
/// floor job. A resume that is refused by `|>` opens the panel with the
/// reason and leaves the world and the recorded keys alone.
#[test]
fn a_refused_construction_names_its_reason() {
    let (mut game, d) = floor_job(false);
    game.replay(&format!("|{d}b/constr_firering.")).unwrap();
    screens(&game, |lang, screen| {
        let text = lang.text(
            "불에 타는 바닥에는 지을 수 없습니다.",
            "The surface here can burn.",
        );
        assert!(screen.contains(text), "{screen}");
    });
    game.replay(&format!("||{d}b/constr_remove_floor.")).unwrap();
    assert!(game.key('.').is_err());
    screens(&game, |lang, screen| {
        let text = lang.text(
            "너무 어두워 지금은 건설할 수 없습니다.",
            "It is too dark to construct right now.",
        );
        assert!(screen.contains(text), "{screen}");
    });

    let (mut game, d) = floor_job(true);
    game.replay(&format!("|{d}b/constr_remove_floor.."))
        .unwrap();
    let job = game.mission.world.current_build().expect("a job").target;
    game.mission
        .world
        .spawn_monster(job, "mon_zombie")
        .unwrap();
    game.key('|').unwrap();
    let commands = game.commands().to_owned();
    let elapsed = game.mission.world.elapsed_moves();
    assert!(game.key('>').is_err());
    assert_eq!(game.commands(), commands);
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    screens(&game, |lang, screen| {
        let text = lang.text("작업할 칸을 먼저 비우세요.", "Clear the work site first.");
        assert!(screen.contains(text), "{screen}");
    });
}
