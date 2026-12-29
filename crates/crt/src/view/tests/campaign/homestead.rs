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
            "Build Chair",
            "1800.00s",
            lang.text("의자", "chair"),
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
        assert!(screen.contains("carrot seeds"), "{screen}")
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
            "floor lamp (off)",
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
    floor_job_seed(lit, 1)
}

fn floor_job_seed(lit: bool, seed: u64) -> (Session<'static>, char) {
    let (data, maps) = populated_catalog();
    let mut options = crt_core::character::CharacterOptions::default();
    options.skills.insert("fabrication".into(), 3);
    let start = Start {
        campaign: true,
        // Here no zombie wanders into the light during the job.
        seed: Some(seed),
        character: Some(&options),
        clock: crate::mission::ClockStart {
            // By day the sun comes in through the windows.
            hour: Some(if lit { 12 } else { 0 }),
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
    // The shelter has no lamp of its own.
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
    let (mut game, d, report) = (0..20)
        .find_map(|seed| {
            let (mut game, d) = floor_job_seed(true, seed);
            game.replay(&format!("|{d}b/constr_remove_floor.")).unwrap();
            let mut leaves = false;
            for _ in 0..8 {
                let screen = sized_frame(&game, Language::En, 80, 40);
                leaves |= screen.contains("Leaves   plank 5–10");
                game.key('d').unwrap();
                assert!(game.homestead.valid(&game.mission, game.mode));
            }
            assert!(leaves, "the by-product row is reachable");
            game.replay(".|>|>").unwrap();
            let report = *game.mission.homestead_report().unwrap();
            report.completed.then_some((game, d, report))
        })
        .expect("a seed where no zombie interrupts the floor job");
    let _ = d;
    assert!((15..=30).contains(&report.leftovers), "{report:?}");
    let mark = format!("+{}", report.leftovers);
    screens(&game, |_, screen| {
        assert!(screen.contains(&mark), "{screen}")
    });
    let (data, maps) = populated_catalog();
    let bytes = crate::checkpoint::encode(data, &game).unwrap();
    let again = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(again.mission.homestead_report(), Some(&report));
    let campaign = game.mission.campaign.as_mut().unwrap();
    campaign.homestead_report.as_mut().unwrap().completed = false;
    let bytes = crate::checkpoint::encode(data, &game).unwrap();
    assert!(crate::checkpoint::decode_with_maps(&bytes, data, maps).is_err());
}

/// The fire ring refuses a wooden floor and the dark shelter refuses the
/// floor job at midnight. A resume that is refused by `|>` opens the panel with the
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
    game.replay(&format!("||{d}b/constr_remove_floor."))
        .unwrap();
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
    game.mission.world.spawn_monster(job, "mon_zombie").unwrap();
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

fn takedown_plot() -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".....", ".....", "...c.", ".....", "....."],
        "fill_ter": "t_dirt", "furniture": {"c": "f_chair"}
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let profile = game.character().unwrap().clone();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    for name in ["crowbar", "screwdriver"] {
        world
            .give_starting_item(data.item_kind(name).unwrap())
            .unwrap();
    }
    game.world = world;
    Session::new(game)
}

/// The panel names the result and the pieces of a takedown in both languages
/// and both sizes, the finished job reports what came out, and the recorded
/// command replays to the same report. Why: the client is how a player uses
/// this. How: take a chair apart through the keys.
#[test]
fn a_chair_is_taken_apart_from_the_build_menu() {
    let mut game = takedown_plot();
    let initial = game.mission.clone();
    game.replay("|6b").unwrap();
    screens(&game, |lang, screen| {
        for label in [
            "Deconstruct Furniture",
            "1200.00s",
            lang.text("빈 바닥", "bare floor"),
            lang.text("해체 가능", "Ready to take apart"),
            "plank 4",
        ] {
            assert!(screen.contains(label), "{screen}");
        }
    });
    game.key('.').unwrap();
    let report = *game.mission.homestead_report().unwrap();
    assert!(report.completed);
    let note = report.takedown.unwrap();
    assert_eq!((note.placed, note.lost), (12, 0));
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("해체 완료", "Taken apart")),
            "{screen}"
        );
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.homestead_report(), Some(&report));
}

/// The panel does not call a stair ready to take apart and names why, because
/// the client refuses work that removes a way to another floor. Why: `.` did
/// nothing under "Ready to take apart". How: select a wooden stair, read the
/// panel before and after `.`, and see that no time passes.
#[test]
fn the_panel_names_why_a_stair_stays() {
    let mut game = takedown_plot();
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".....", ".....", "...c.", ".....", "....."],
        "fill_ter": "t_dirt",
        "terrain": {"c": data.terrain("t_wood_stairs_down").unwrap().id}
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let profile = game.mission.character().unwrap().clone();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    for name in ["crowbar", "screwdriver", "hammer", "saw"] {
        world
            .give_starting_item(data.item_kind(name).unwrap())
            .unwrap();
    }
    game.mission.world = world;
    let refused = |lang: Language, screen: &str| {
        let text = lang.text(
            "계단이 없어지는 작업은 할 수 없습니다.",
            "This would remove the stairs.",
        );
        assert!(screen.contains(text), "{screen}");
        let ready = lang.text("해체 가능", "Ready to take apart");
        assert!(!screen.contains(ready), "{screen}");
    };
    game.replay("|6b").unwrap();
    screens(&game, refused);
    let elapsed = game.mission.world.elapsed_moves();
    assert!(game.key('.').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    screens(&game, refused);
}

/// A construction that BN has and CRT cannot run is named instead of being
/// missing without a word. Why: players look for the vehicle frame. How:
/// filter for it.
#[test]
fn an_unsupported_construction_is_named() {
    let mut game = takedown_plot();
    game.replay("|6b/constr_veh.").unwrap();
    screens(&game, |lang, screen| {
        let text = lang.text("아직 지원하지 않는 건설", "Not supported yet");
        assert!(screen.contains(text), "{screen}");
    });
}

/// Choosing a direction keeps the building that the player has selected, also
/// in a campaign of an earlier release, and puts an untouched cursor on the
/// take-apart plan. Why: the cursor picks what `.` starts. How: move the
/// cursor and then look at a chair and at empty ground.
#[test]
fn a_direction_keeps_the_chosen_building() {
    let mut older = plot();
    older.replay("|bjj").unwrap();
    for keys in ["1", "6", "4"] {
        older.replay(keys).unwrap();
        assert_eq!(older.homestead.index, 2, "{keys}");
    }
    let mut game = takedown_plot();
    game.replay("|bjj").unwrap();
    for keys in ["4", "6", "8"] {
        game.replay(keys).unwrap();
        assert_eq!(game.homestead.index, 2, "{keys}");
    }
    // Close the menu and open it again with an untouched cursor.
    game.replay("||6b").unwrap();
    assert!(game.homestead.index >= 549, "{}", game.homestead.index);
    game.replay("4").unwrap();
    assert!(game.homestead.index >= 549, "{}", game.homestead.index);
}

/// The panel lists the pieces of what stands on the square. Why: completion
/// takes apart the chair, not the console under it, as in BN. How: select the
/// console plan on a chair that stands on a console.
#[test]
fn the_panel_shows_the_pieces_of_the_furniture_on_top() {
    let mut game = takedown_plot();
    let (data, _) = populated_catalog();
    let console = data.terrain("t_console").unwrap();
    let chair = data.furniture("f_chair").unwrap();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": [".....", ".....", "...c.", ".....", "....."],
        "fill_ter": "t_dirt",
        "terrain": {"c": console.id}, "furniture": {"c": chair.id}
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 2, y: 2 }).unwrap();
    let mut profile = game.mission.character().unwrap().clone();
    profile.skills.insert("electronics".into(), 8);
    profile.skills.insert("fabrication".into(), 8);
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_wave(crt_core::Wave::CURRENT).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    game.mission.world = world;
    game.replay("|6b/constr_remove_t_console.").unwrap();
    screens(&game, |_, screen| {
        assert!(
            screen.contains("Advanced Object Deconstruction"),
            "{screen}"
        );
        assert!(screen.contains("plank 4"), "{screen}");
    });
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

/// Checks `LP-BUG-08`: pressing `2` (South) in the homestead menu at the south
/// edge of the map refuses with a localized off-map notice rather than silently
/// flipping to North without explanation.
#[test]
fn south_edge_rejects_off_map_direction_with_notice() {
    let mut game = plot();
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": ["...", "...", "..."],
        "fill_ter": "t_dirt"
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 1, y: 2 }).unwrap();
    let profile = game.mission.character().unwrap().clone();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    game.mission.world = world;

    game.key('|').unwrap();
    let before = game.homestead.target;
    assert!(game.key('2').is_err());
    assert_eq!(game.homestead.target, before);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("지도 밖 방향입니다.", "That direction is outside the map.")),
            "{screen}"
        );
    });
}

/// Checks `LP-BUG-08`: standing on a sealed `f_displaycase` holding an item
/// explains in `NEARBY` that it must be bashed open, and `Surroundings` labels
/// distance-0 items under the survivor as `here` instead of `0`.
#[test]
fn sealed_displaycase_nearby_hint_and_here_bearing() {
    let mut game = plot();
    let (data, _) = populated_catalog();
    let map: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": ["...", ".D.", "..."],
        "fill_ter": "t_floor",
        "furniture": {"D": "f_displaycase"}
    }))
    .unwrap();
    let mut world = World::new(map.build(data).unwrap(), Point { x: 0, y: 1 }).unwrap();
    let profile = game.mission.character().unwrap().clone();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world
        .place_item_by_id(Point { x: 1, y: 1 }, "stick", 1)
        .unwrap();
    game.mission.world = world;
    game.key('d').unwrap();
    assert_eq!(game.mission.world.player(), Point { x: 1, y: 1 });

    game.key(',').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text(
                "봉인된 보관함 안입니다. | X 강타로 깨서 꺼내세요.",
                "Sealed container here. Smash open with | X bash."
            )),
            "{screen}"
        );
    });
    game.open_panel("look").unwrap();
    let look_menu = crate::controls::PanelMenu {
        id: "look".into(),
        ..Default::default()
    };
    for lang in [Language::Ko, Language::En] {
        let panel = crate::view::look::list(&game, &look_menu, lang);
        let stick_row = panel
            .rows
            .iter()
            .find(|r| r.terms.iter().any(|t| t == "stick"))
            .expect("stick row in Surroundings");
        assert!(
            stick_row
                .cells
                .iter()
                .any(|c| c == lang.text("여기", "here")),
            "{:?}",
            stick_row.cells
        );
    }

    // Opaque sealed vending machine and unseen display case behind a wall must
    // not leak that they hold items.
    let opaque: MapSpec = serde_json::from_value(serde_json::json!({
        "rows": ["...", ".V.", "..."],
        "fill_ter": "t_floor",
        "furniture": {"V": "f_vending_c"}
    }))
    .unwrap();
    let mut world = World::new(opaque.build(data).unwrap(), Point { x: 0, y: 1 }).unwrap();
    world.set_survivor(profile.survivor(data)).unwrap();
    world.enable_training(&profile).unwrap();
    world.enable_settlement(Calendar::default()).unwrap();
    world
        .place_item_by_id(Point { x: 1, y: 1 }, "stick", 1)
        .unwrap();
    game = plot();
    game.mission.world = world;
    game.key(',').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            !screen.contains(lang.text("봉인된 보관함", "Sealed container")),
            "{screen}"
        );
    });

    let temp = std::env::temp_dir().join(format!(
        "crt-sealed-blind-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(temp.join("maps/0.0.0")).unwrap();
    let raw = serde_json::json!({
        "turn": 43200,
        "player": {
            "name": "Lin", "abs_pos": [5, 5, 0],
            "str_max": 8, "dex_max": 8, "int_max": 8, "per_max": 8, "stamina": 8000,
            "my_bionics": [
                {"id": "bio_power_storage", "powered": false},
                {"id": "bio_blindfold", "powered": false}
            ],
            "power_level": "90 kJ",
            "max_power_level": "100 kJ"
        }
    });
    std::fs::write(temp.join("test.sav"), format!("# version 30\n{raw}")).unwrap();
    let map_json = serde_json::json!([{
        "version": 30,
        "coordinates": [0, 0, 0],
        "terrain": [["t_floor", 144]],
        "furniture": [[6, 5, "f_displaycase"]]
    }]);
    std::fs::write(temp.join("maps/0.0.0/0.0.0.map"), map_json.to_string()).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
    let (mut imp_data, imp_maps) = crt_core::Catalog::load_with_maps(&root).unwrap();
    imp_data.enable_implant_rules();
    let imp_data: &'static crt_core::Catalog = Box::leak(Box::new(imp_data));
    let imp_maps: &'static crt_core::MapLibrary = Box::leak(Box::new(imp_maps));
    let save = crt_core::BnSave::load_world(&temp.join("test.sav"), imp_data);
    let _ = std::fs::remove_dir_all(&temp);
    let save = save.unwrap();
    let mut mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Start::default()
    }
    .build(imp_data, Some(imp_maps))
    .unwrap();
    let case_pos = mission.world.player().neighbor(Direction::East).unwrap();
    mission
        .world
        .place_item_by_id(case_pos, "stick", 1)
        .unwrap();
    mission.world.set_bionic("bio_blindfold", true).unwrap();
    let mut game = Session::new(mission);
    assert!(!game.mission.world.can_see(case_pos));
    assert!(game
        .mission
        .world
        .instances()
        .any(|it| it.position == Some(case_pos)));
    game.key(',').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            !screen.contains(lang.text("봉인된 보관함", "Sealed container")),
            "{screen}"
        );
    });
}
