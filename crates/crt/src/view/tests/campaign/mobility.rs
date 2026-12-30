//! Move across real BN obstacles and water using the same keys that are
//! written to a replay, then interrupt and resume a timed building project.

mod actions;
mod armor;
mod bags;
mod companions;
mod feed;
pub(super) mod leash;
mod orders;
mod play;
mod push;
mod riding;
mod stash;
mod storage;
mod training;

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
        assert!(screen.contains(lang.text("앉기", "Crouching")), "{screen}")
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

/// Build either a wild animal or a saddled BN pet beside the same web.
fn horse_session(wild: bool) -> Session<'static> {
    use serde_json::json;
    use std::fs;
    let (data, maps) = populated_catalog();
    let dir = std::env::temp_dir().join(format!("crt-riding-{}-{wild}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir_all(dir.join("maps/0.0.0")).unwrap();
    let mut player = json!({"turn":43200,"player":{
        "name":"Explorer","abs_pos":[2,2,0],"str_max":8,"dex_max":8,"int_max":8,"per_max":8,
        "skills":{"survival":1},"stamina":8000},
        "active_monsters":[{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":41,"friendly":-1,
            "tack_item":{"typeid":"horse_tack"},
            "effects":{"monster_saddled":{"12":{"bp":12,"eff_type":"monster_saddled","duration":1,"intensity":1}}}}]});
    if wild {
        player["player"]["worn"] = json!([{"typeid": "backpack"}]);
        player["player"]["inv"] = json!([{"typeid":"cattlefodder"},{"typeid":"horse_tack"}]);
        player["active_monsters"] =
            json!([{"typeid":"mon_horse","pos_abs":[3,2,0],"hp":41,"friendly":0}]);
    }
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
    Session::new(mission)
}

/// Inspect, ride and free the horse with the same inputs and fields as
/// the live panel. A command replay must land on the same tile.
#[test]
fn animal_mount_panels_follow_the_live_horse() {
    let mut game = horse_session(false);
    let mission = game.mission.clone();
    game.replay("_6").unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("M 동물 타기", "M mount animal"),
            ("안장", "Saddled"),
            ("생존술 1/1", "Survival 1/1"),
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
            ("기승", "Riding"),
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

/// Follow one horse through feeding, failed bareback mounting, fitting
/// a saddle and remounting. Keep every help line visible in both sizes.
#[test]
fn animal_care_panel_tracks_food_skill_weight_and_remounted_tack() {
    let mut game = horse_session(true);
    let initial = game.mission.clone();
    game.replay("_6").unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("야생", "Wild"),
            ("T 길들이기", "T Tame"),
            ("H 먼저 길들이기", "H Tame first"),
            ("총중량", "Load"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    game.replay("t_6").unwrap();
    let elapsed = game.mission.world.elapsed_moves();
    assert!(game.key('m').is_err());
    assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("생존술 1/4", "Survival 1/4"),
            ("포만", "Fed"),
            ("H 안장 얹기", "H Saddle"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
    });
    game.replay("h_6m_2d_8").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("H 안장 벗기기", "H Remove tack")),
            "{screen}"
        );
    });
    game.replay("h_8h_8m").unwrap();
    let mut replay = Session::new(initial);
    replay.replay(game.commands()).unwrap();
    for session in [&replay, &game] {
        assert!(session.mission.world.ridden_animal().unwrap().saddled());
    }
    assert_eq!(
        game.mission.world.elapsed_moves(),
        replay.mission.world.elapsed_moves()
    );
}

/// Ride through the real valley and city gates with the normal direction
/// keys. Check the return hint, animal identity and replayed elapsed time.
#[test]
fn mounted_travel_uses_the_same_exit_keys_in_the_valley_and_city() {
    use crt_core::Direction::{East, West};
    let mut game = pinned_campaign(None);
    game.replay("aeddvag>>>>>>>>").unwrap();
    let gate = game.mission.region_exit(East).unwrap();
    let west = gate.neighbor(West).unwrap();
    let world = &mut game.mission.world;
    assert_eq!(world.player(), gate);
    world.practice("survival", 100_000, 1);
    assert!(world.skill("survival") >= 1);
    for name in ["cattlefodder", "horse_tack"] {
        let id = world.place_single_by_id(west, name).unwrap();
        assert!(matches!(
            world.apply(crt_core::Action::Pickup(id)),
            Outcome::PickedUp(_)
        ));
    }
    world.spawn_monster(west, "mon_horse").unwrap();
    let start = game.mission;
    let mut game = Session::new(start.clone());
    game.replay("_4t_4h_4md").unwrap();
    assert_eq!(game.mission.world.player(), gate);
    let hp = game.mission.world.ridden_animal().unwrap().hp;
    game.key('d').unwrap();
    assert_eq!(game.mission.world.active_zone(), "frontier/1/0");
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("기승", "Riding")), "{screen}");
        assert!(
            screen.contains(lang.text("[A] ← 황혼 계곡", "[A] ← Dusk Valley")),
            "{screen}"
        );
    });
    game.key('a').unwrap();
    let mut replay = Session::new(start);
    replay.replay(game.commands()).unwrap();
    for session in [&game, &replay] {
        let world = &session.mission.world;
        let mount = world.ridden_animal().unwrap();
        assert_eq!(world.active_zone(), "valley");
        assert_eq!(
            (mount.kind.id(), mount.hp, mount.position),
            ("mon_horse", hp, gate)
        );
        assert!(mount.saddled());
        assert_eq!(world.monster_origin(mount).0, "valley");
    }
    assert_eq!(
        game.mission.world.elapsed_moves(),
        replay.mission.world.elapsed_moves()
    );
}

/// The valley campaign has one gate for each neighbor, and a dresser on it
/// would lock the survivor in. So the dresser bumps there and stays, while a
/// chair, which can be climbed over, may stand on the gate. Lead both from the
/// square north of the east gate onto it.
#[test]
fn held_furniture_cannot_block_a_gate_of_the_valley() {
    use crt_core::Direction::{East, North, West};
    let mut game = campaign(None);
<<<<<<< ours
=======
    // A zombie on the way could hold the survivor, by the rolls of the day.
    let world = &mut game.mission.world;
    let foes: Vec<_> = world.monsters().iter().map(|m| m.position).collect();
    assert!(foes.into_iter().all(|at| world.kill_test_monster(at)));
    game.replay("aeddvag>>>>>>>>").unwrap();
>>>>>>> theirs
    let gate = game.mission.region_exit(East).unwrap();
    game.replay("aeddvag").unwrap();
    // Monsters stop the walk, and how often depends on the newest combat rules.
    for _ in 0..30 {
        if game.mission.world.player() != gate {
            game.key('>').unwrap();
        }
    }
    assert_eq!(game.mission.world.player(), gate);
    let [north, west] = [North, West].map(|dir| gate.neighbor(dir).unwrap());
    for at in [north, west] {
        let world = &mut game.mission.world;
        world.place_test_terrain("valley", at, "t_floor").unwrap();
    }
    game.key('a').unwrap();
    assert_eq!(game.mission.world.player(), west);
    for (furniture, enters) in [("f_dresser", false), ("f_chair", true)] {
        let mut game = Session::new(game.mission.clone());
        let world = &mut game.mission.world;
        world.place_test_furniture(north, furniture).unwrap();
        world.grab_furniture(north).unwrap();
        let before = world.elapsed_moves();
        game.key('s').unwrap();
        let world = &game.mission.world;
        assert_eq!(world.player(), west);
        assert!(world.elapsed_moves() > before);
        let held = world.furniture_grab().unwrap().0;
        assert_eq!(held, if enters { gate } else { north }, "{furniture}");
    }
}
