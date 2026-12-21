//! Reach all four sides by real player input rather than transplanting a
//! survivor across a map boundary.

mod assembly;
mod claim_reports;
mod community;
mod vehicles;

use super::*;
use crate::mission::Start;
use crt_core::{overmap::RegionCoord, Direction, MapLibrary};

/// Teacher and vehicle tests also replay older campaigns. Construct the
/// journal those clients wrote, keeping the live loader strict about
/// markers that belong to later revisions.
fn imported_for_rules(
    save: crt_core::BnSave,
    rules: crate::mission::CampaignRules,
) -> crt_core::BnSave {
    use crate::mission::CampaignRules;
    let mut source = serde_json::to_value(save).unwrap();
    if rules < CampaignRules::DeathBlasts {
        source
            .as_object_mut()
            .unwrap()
            .remove("death_blasts")
            .unwrap();
    }
    if rules < CampaignRules::DeathEffects {
        source
            .as_object_mut()
            .unwrap()
            .remove("death_effects")
            .unwrap();
    }
    if rules < CampaignRules::RobotPulses {
        source
            .as_object_mut()
            .unwrap()
            .remove("robot_pulses")
            .unwrap();
    }
    if rules < CampaignRules::MonsterGuns {
        source
            .as_object_mut()
            .unwrap()
            .remove("monster_guns")
            .unwrap();
    }
    if rules < CampaignRules::NativeRobotItems {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_robot_items")
            .unwrap();
    }
    if rules < CampaignRules::NativeRobotControls {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_robot_controls")
            .unwrap();
    }
    if rules < CampaignRules::NativeCompanionActions {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_companion_actions")
            .unwrap();
    }
    if rules < CampaignRules::NativeCompanions {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_companions")
            .unwrap();
    }
    if rules < CampaignRules::NativePetPush {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_push")
            .unwrap();
    }
    if rules < CampaignRules::NativeMountedCombat {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_mounted_combat")
            .unwrap();
    }
    if rules < CampaignRules::NativePetStashActivity {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_stash_activity")
            .unwrap();
    }
    if rules < CampaignRules::NativeMountStairs {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_mount_stairs")
            .unwrap();
    }
    if rules < CampaignRules::NativeMountFear {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_mount_fear")
            .unwrap();
    }
    if rules < CampaignRules::NativePetTraining {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_training")
            .unwrap();
    }
    if rules < CampaignRules::NativePetPlay {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_play")
            .unwrap();
    }
    if rules < CampaignRules::NativePetFeeding {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_feeding")
            .unwrap();
    }
    if rules < CampaignRules::NativePetArmor {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_armor")
            .unwrap();
    }
    if rules < CampaignRules::NativePetBags {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_bags")
            .unwrap();
    }
    if rules < CampaignRules::NativePetLeashes {
        source
            .as_object_mut()
            .unwrap()
            .remove("native_pet_leashes")
            .unwrap();
    }
    if rules < CampaignRules::NativeCages {
        source
            .as_object_mut()
            .unwrap()
            .remove("caged_animals")
            .unwrap();
    }
    if rules < CampaignRules::NativeEvolution {
        source["missions"]
            .as_object_mut()
            .unwrap()
            .remove("evolution")
            .unwrap();
        let strip = |area: &mut serde_json::Value| {
            if let Some(actors) = area
                .pointer_mut("/actors/states")
                .and_then(serde_json::Value::as_array_mut)
            {
                for actor in actors {
                    actor.as_object_mut().unwrap().remove("evolution").unwrap();
                }
            }
        };
        strip(&mut source["nearby"]);
        for area in source["floors"].as_array_mut().unwrap() {
            strip(area);
        }
    }
    let journal = source["missions"].as_object_mut().unwrap();
    for (introduced, key) in [
        (CampaignRules::NativeTracker, "native_tracker"),
        (CampaignRules::NativeHorde, "native_horde"),
        (CampaignRules::NativeAnimals, "native_animals"),
        (CampaignRules::NativePacks, "native_packs"),
        (CampaignRules::NativeCity, "native_city"),
        (CampaignRules::NativeDogs, "native_dogs"),
        (CampaignRules::NativeCarriers, "native_carriers"),
    ] {
        if rules < introduced {
            assert_eq!(journal.remove(key), Some(serde_json::Value::Bool(true)));
        }
    }
    serde_json::from_value(source).unwrap()
}

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_start_maps(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
        )
        .unwrap()
    })
}

/// Match native robot controls, deployment, firearm, pulse and death revisions in both
/// directions. Each matching pair is the accepted control for the same map.
#[test]
fn robot_item_rules_must_match_the_import() {
    use crate::mission::CampaignRules::{
        DeathBlasts, DeathEffects, DeathSpawns, MonsterGuns, NativeRobotControls, NativeRobotItems,
        RobotPulses,
    };
    let (data, maps) = checkout();
    let root = std::env::temp_dir().join(format!("crt-robot-rules-{}", std::process::id()));
    std::fs::create_dir_all(root.join("maps/-1.-1.0")).unwrap();
    let character = serde_json::json!({"turn":0,"player":{
        "id":1,"name":"Kai","abs_pos":[-7,-7,0],"str_max":8,"dex_max":8,"int_max":8,
        "per_max":8,"stamina":8000}});
    let map = serde_json::json!([{"version":30,"coordinates":[-1,-1,0],
        "terrain":[["t_pavement",144]]}]);
    let path = root.join("test.sav");
    std::fs::write(&path, format!("# version 30\n{character}")).unwrap();
    std::fs::write(root.join("maps/-1.-1.0/-1.-1.0.map"), map.to_string()).unwrap();
    let load = || crt_core::BnSave::load_world(&path, data).unwrap();
    assert!(load().includes_native_robot_items());
    assert!(load().includes_monster_guns());
    assert!(load().includes_robot_pulses());
    assert!(load().includes_death_effects());
    assert!(load().includes_death_blasts());
    for (save_rules, rules) in [
        (DeathBlasts, DeathBlasts),
        (DeathBlasts, DeathSpawns),
        (DeathSpawns, DeathBlasts),
        (DeathSpawns, DeathSpawns),
        (DeathEffects, DeathEffects),
        (DeathEffects, RobotPulses),
        (RobotPulses, DeathEffects),
        (RobotPulses, RobotPulses),
        (MonsterGuns, RobotPulses),
        (RobotPulses, MonsterGuns),
        (MonsterGuns, MonsterGuns),
        (NativeRobotItems, MonsterGuns),
        (MonsterGuns, NativeRobotItems),
        (NativeRobotItems, NativeRobotItems),
        (NativeRobotControls, NativeRobotControls),
        (NativeRobotItems, NativeRobotControls),
        (NativeRobotControls, NativeRobotItems),
    ] {
        let save = imported_for_rules(load(), save_rules);
        let built = Start {
            campaign: true,
            seed: Some(42),
            campaign_rules: rules,
            bn_import: Some(&save),
            ..Default::default()
        }
        .build(data, Some(maps));
        match built {
            Ok(_) => assert_eq!(save_rules, rules),
            Err(error) => {
                assert_ne!(save_rules, rules);
                assert!(
                    format!("{error:#}").contains("invalid BN world start"),
                    "{error:#}"
                );
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

fn start(seed: u64) -> Session<'static> {
    let (data, maps) = checkout();
    let game = Start {
        campaign: true,
        seed: Some(seed),
        survivor: Some(Survivor {
            strength: 20,
            dexterity: 20,
            melee: 10,
            ..Survivor::new(data)
        }),
        ..Default::default()
    }
    .build(data, Some(maps))
    .unwrap();
    Session::new(game)
}

fn resume(session: &Session) -> Session<'static> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, session).unwrap();
    let restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
    assert_eq!(
        crate::report(&restored.mission),
        crate::report(&session.mission)
    );
    assert_eq!(restored.guide_exit, session.guide_exit);
    assert_eq!(restored.guide_stair, session.guide_stair);
    restored
}

/// Check real east, south, west and north round trips. The survivor's
/// most recent location on a parked map never chooses the next arrival.
#[test]
fn four_live_exits_keep_the_selected_direction_on_restore() {
    for n in 0..4 {
        verify_crossing(42, n);
    }
}

fn verify_crossing(seed: u64, n: usize) {
    let mut run = start(seed);
    // Rotation changes the shelter walls. Check both access and the real
    // pack identities before a meal, then start over for the crossing.
    let w = &run.mission.world;
    let shelf = w.player().neighbor(Direction::North).unwrap();
    for (id, name, portions) in [
        (14, "water_clean", 6),
        (16, "apple", 1),
        (17, "crackers", 8),
    ] {
        assert_eq!(w.instance(id).unwrap().position, Some(shelf));
        let food = w.food(id).unwrap();
        assert_eq!(Some(food.kind), w.map().catalog().item_kind(name));
        assert_eq!(food.portions, portions);
        assert_eq!(w.consume_cost(id), Some(250));
    }
    assert_eq!(w.food(14).unwrap().id, 15);
    for id in [19, 31, 47, 51, 54] {
        let bench = w.instance(id).unwrap().position.unwrap();
        assert_ne!(bench, shelf);
        assert!(w.can_access_items(bench));
        assert_eq!(w.map().at(bench).unwrap().furniture.unwrap().id, "f_bench");
    }
    run.replay(",14!~2,17!").unwrap();
    assert_eq!(run.mission.world.food(14).unwrap().portions, 5);
    assert_eq!(run.mission.world.food(17).unwrap().portions, 7);
    run = resume(&run);
    run.key('r').unwrap();
    assert_eq!(run.mission.world.elapsed_moves(), 0);
    assert_eq!(run.mission.world.food(14).unwrap().portions, 6);
    assert_eq!(run.mission.world.food(17).unwrap().portions, 8);
    let (direction, out, back) = [
        (Direction::East, 'd', 'a'),
        (Direction::South, 's', 'w'),
        (Direction::West, 'a', 'd'),
        (Direction::North, 'w', 's'),
    ][n];
    run.replay("aeddva").unwrap();
    run.replay(&"g".repeat(n + 1)).unwrap();
    let gate = run.mission.region_exit(direction).unwrap();
    for _ in 0..96 {
        if run.mission.world.player() == gate || run.mission.phase.finished() {
            break;
        }
        // A grab from the side blocks the next route step without spending
        // a turn. Use the ordinary escape command before resuming the guide.
        if run.mission.world.grabbed() {
            run.replay("@g").unwrap();
        } else {
            run.key('>')
                .unwrap_or_else(|err| panic!("{seed} {direction:?} {err:#}"));
        }
    }
    assert_eq!(
        run.mission.world.player(),
        gate,
        "seed {seed} {direction:?}"
    );
    let before = run.mission.world.elapsed_moves();
    run.key(out).unwrap();
    assert_eq!(
        run.mission.region_coord(),
        RegionCoord::VALLEY.neighbor(direction).unwrap()
    );
    assert!(run.mission.world.elapsed_moves() > before);
    let mut resumed = resume(&run);
    run.key(back).unwrap();
    resumed.key(back).unwrap();
    assert_eq!(resumed.mission.world.player(), gate);
    assert_eq!(resumed.mission.region_coord(), RegionCoord::VALLEY);
    assert_eq!(resumed.mission.visited_regions().count(), 2);
    assert_eq!(crate::report(&resumed.mission), crate::report(&run.mission));
}

/// Wet clothing and two grabs used to strand this survivor short of
/// the eastern gate. Follow the real guide there and back after a save.
#[test]
fn a_loaded_survivor_can_reach_the_eastern_gate_without_drowning() {
    verify_crossing(212, 0);
}

/// Reload the last pre-block campaign before the pursuing zombie attacks.
/// The grab and bite must survive a second save without the new arm blocks
/// moving the torso wound or changing health on the return to the valley.
#[test]
fn a_pre_block_campaign_keeps_its_torso_wound() {
    use crate::mission::CampaignRules;
    use crt_core::BodyPart::*;

    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::TailoringAdjustments,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut city = Session::new(start.build(data, Some(maps)).unwrap());
    city.replay("aeddvag>>>>>>>>d;2.>da").unwrap();
    let mut run = resume(&city);
    assert!(!run.mission.world.equipment_blocks_enabled());
    run.replay("gg>").unwrap();
    assert!(run.mission.world.grabbed());
    let mut home = resume(&run);
    home.replay("@g1>;2ea").unwrap();
    let w = &home.mission.world;
    assert_eq!(w.active_zone(), "valley");
    assert!(!w.grabbed());
    assert_eq!(w.weapon_instance(), Some(2));
    assert_eq!(w.blocking_instance(), None);
    assert_eq!(w.hp(), 92);
    let wounds = w.injuries().unwrap();
    for (part, hp) in [
        (Head, 84),
        (Torso, 77),
        (ArmL, 79),
        (ArmR, 84),
        (LegL, 84),
        (LegR, 80),
    ] {
        assert_eq!(wounds.part(part).hp, hp, "{part:?}");
    }
    assert!(wounds.part(LegR).bitten);
}

/// Try a different boundary on each seed and compare the first action
/// after restoring in the neighboring BN site to uninterrupted play.
#[test]
#[ignore = "1024 live campaign routes, each with a return after loading"]
fn campaign_seed_sweep() {
    for seed in 0..1024 {
        verify_crossing(seed, seed as usize % 4);
    }
}

/// Reopen a remembered landing in darkness. Bogus or conflicting
/// selections must fail even when the checkpoint has a valid checksum.
#[test]
fn stair_guide_validates_saved_choices_against_the_current_floor() {
    let (data, maps) = checkout();
    let mut run = start(42);
    run.replay("y[").unwrap();
    let landing = run.mission.world.player();
    // The landing gets light from the surface. Walk past the wall
    // beyond its door so the route has to use remembered terrain.
    run.replay("dddddssssmg").unwrap();
    assert!(!run.mission.world.can_see(landing));
    assert!(run.mission.world.remembered(landing).is_some());
    assert_eq!(run.guide_stair, Some(landing));
    let mut next = resume(&run);
    assert_eq!(next.mode, Mode::Overmap);
    let reject = |s: &Session| {
        let bytes = checkpoint::encode(data, s).unwrap();
        assert!(checkpoint::decode_with_maps(&bytes, data, maps).is_err());
    };
    run.guide_exit = Some(Direction::East);
    reject(&run);
    run.guide_exit = None;
    run.guide_stair = Some(run.mission.world.player());
    reject(&run);
    next.replay("m>").unwrap();
    assert_eq!(next.mission.world.player(), landing);
    next.key(']').unwrap();
    let mut home = resume(&next);
    assert!(!home.guide && home.guide_stair.is_none());
    home.guide = true;
    home.guide_stair = Some(home.mission.world.player());
    reject(&home);
}
