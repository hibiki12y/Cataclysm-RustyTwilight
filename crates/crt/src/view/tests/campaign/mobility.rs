//! Move across real BN obstacles and water using the same keys that are
//! written to a replay, then interrupt and resume a timed building project.

use super::*;
use crt_core::Posture;

fn course(row: &str) -> Session<'static> {
    let mut game = campaign(None).mission;
    let (data, _) = populated_catalog();
    let spec: MapSpec = serde_json::from_value(serde_json::json!({
        "rows":[row], "fill_ter":"t_dirt", "terrain":{"f":"t_chainfence","~":"t_water_dp"},
        "furniture":{"B":"f_barricade_road","c":"f_chair"}
    }))
    .unwrap();
    let mut world = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
    world.set_survivor(Survivor::new(data)).unwrap();
    world.enable_settlement(game.calendar().unwrap()).unwrap();
    world.enable_mobility(0).unwrap();
    game.world = world;
    Session::new(game)
}

/// Changing posture must survive replay even though it is free. Each
/// barrier needs the correct action and only the two crossings spend time.
#[test]
fn posture_and_obstacle_crossings_have_distinct_costs() {
    let mut game = course(".f.B.~.");
    let initial = game.mission.clone();
    game.replay("_c").unwrap();
    assert_eq!(game.mission.world.posture(), Posture::Crouching);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("웅크림", "Crouching")),
            "{screen}"
        )
    });
    game.replay("_l_6").unwrap();
    assert!(game.mobility.valid(&game.mission, game.mode));
    assert!(game.key('g').is_err());
    game.replay("u_6").unwrap();
    assert!(game.key('v').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay("g_6v").unwrap();
    assert_eq!(game.mission.world.elapsed_moves(), 720);
    assert_eq!(game.mission.world.player().x, 4);
    game.key('d').unwrap();
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("수영", "Swimming")), "{screen}")
    });
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        replay.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert!(replay.mission.world.swimming());
}

/// A 15 kg battery submerges the swimmer. The remaining air belongs
/// to the world clock and trying to surface under load must be free.
#[test]
fn submerged_air_is_visible_on_the_map_and_movement_panel() {
    let mut game = course(".~.");
    let item = populated_catalog()
        .0
        .item_kind("medium_storage_battery")
        .unwrap();
    game.mission.world.give_starting_item(item).unwrap();
    game.key('d').unwrap();
    let oxygen = game.mission.world.oxygen().unwrap();
    let label = format!("O₂ {oxygen}s");
    screens(&game, |_, screen| {
        assert!(screen.contains(&label), "{screen}")
    });
    game.key('_').unwrap();
    let before = game.mission.world.elapsed_moves();
    assert!(game.key('s').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), before);
    screens(&game, |lang, screen| {
        assert!(screen.contains(&label), "{screen}");
        assert!(
            screen.contains(lang.text("현재 위치와 자세", "Cannot do that")),
            "{screen}"
        );
    });
    game.replay("_d").unwrap();
    assert!(game.mission.world.oxygen().is_none());
}

/// A push moves both entities forward. Pull toward the same direction
/// to put each of them back on the original square.
#[test]
fn pushing_and_pulling_keep_the_selected_piece_of_furniture() {
    let mut game = course(".c..");
    game.replay("_6f").unwrap();
    assert_eq!(game.mission.world.player().x, 1);
    game.replay("_6b").unwrap();
    assert_eq!(game.mission.world.player().x, 0);
    assert_eq!(
        game.mission
            .world
            .map()
            .at(Point { x: 1, y: 0 })
            .unwrap()
            .furniture
            .unwrap()
            .id,
        "f_chair"
    );
}

/// Start a half-hour job. Resuming away from the original site must fail,
/// and cancellation must free the boards for a fresh full-duration job.
#[test]
fn building_intervals_support_resume_cancel_and_replay() {
    let mut game = super::homestead::plot();
    game.mission.world.enable_mobility(0).unwrap();
    let initial = game.mission.clone();
    game.replay("|6/constr_chair..").unwrap();
    let world = &game.mission.world;
    assert_eq!(world.elapsed_moves(), 60_000);
    assert_eq!(world.current_build().unwrap().remaining(), 120_000);
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("|> 건설 계속", "|> resume build")),
            "{screen}"
        )
    });
    game.replay("a|").unwrap();
    assert!(game.key('>').is_err());
    game.replay("|d|>|-").unwrap();
    assert!(game.mission.world.current_build().is_none());
    game.replay("|6/constr_chair..|>|>").unwrap();
    assert!(game.mission.homestead_report().unwrap().completed);
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    assert_eq!(
        replay.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
    assert_eq!(
        replay.mission.homestead_report(),
        game.mission.homestead_report()
    );
}

/// A loaded pet must show the real survival requirement. Ride it into a
/// web through replay keys and inspect the terrain, tactics and exit panels.
#[test]
fn animal_mount_panels_follow_the_live_horse() {
    use serde_json::json;
    use std::fs;
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-riding-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let player = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "skills":{"survival":1},"stamina":8000},
        "active_monsters":[{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":41,"friendly":-1,
            "tack_item":{"typeid":"horse_tack"},
            "effects":{"monster_saddled":{"12":{"bp":12,"eff_type":"monster_saddled","duration":1,"intensity":1}}}}]});
    let path = dir.join("test.sav");
    fs::write(&path, format!("# version 30\n{player}")).unwrap();
    fs::write(
        dir.join("maps/0.0.0/0.0.0.map"),
        json!([{"version":30,"coordinates":[0,0,0],"terrain":[["t_floor",144]],"fields":[4,2,["fd_web",3,0]]}]).to_string(),
    ).unwrap();
    let save = crt_core::BnSave::load_world(&path, data);
    fs::remove_dir_all(dir).unwrap();
    let save = save.unwrap();
    let mission = Start {
        campaign: true,
        seed: Some(42),
        bn_import: Some(&save),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    let mut game = Session::new(mission.clone());
    game.replay("_6").unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("M 동물 타기", "M mount animal"),
            ("안장", "Saddled"),
            ("생존 1/1", "Survival 1/1"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    assert_eq!(game.mission.world.elapsed_moves(), 0);
    game.replay("md").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("탈것 거미줄 ×3", "Mount web ×3")),
            "{screen}"
        );
        assert!(screen.contains("@G"), "{screen}");
    });
    game.key('@').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("탈것 거미줄 ×3", "Mount web ×3")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("G 탈출 시도", "G attempt escape")),
            "{screen}"
        );
    });
    game.replay("g_2").unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("탑승 중", "Riding"),
            ("D 내리기", "D dismount"),
            ("속도 300", "Speed 300"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    game.key('d').unwrap();
    assert!(!game.mission.world.is_riding());
    let mut replay = Session::new(mission);
    replay.replay(game.commands()).unwrap();
    assert_eq!(replay.mission.world.player(), game.mission.world.player());
    assert_eq!(
        replay.mission.world.elapsed_moves(),
        game.mission.world.elapsed_moves()
    );
}
