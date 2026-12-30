//! Reach all four sides by real player input rather than transplanting a
//! survivor across a map boundary.

mod assembly;
mod claim_reports;
mod community;
pub(crate) mod drawn_ground;
mod route;
mod vehicles;

use super::*;
use crate::checkpoint::imported_by;
use crate::mission::Start;
use crt_core::{overmap::RegionCoord, Direction, MapLibrary};

fn checkout() -> &'static (Catalog, MapLibrary) {
    crate::client::tests::checkout()
}

/// Match native robot controls, deployment, firearm, pulse and death revisions in both
/// directions. Each matching pair is the accepted control for the same map.
#[test]
fn robot_item_rules_must_match_the_import() {
    use crate::mission::CampaignRules::{
        self, DeathBlasts, DeathEffects, DeathSpawns, MonsterGuns, NativeRobotControls,
        NativeRobotItems, RobotPulses,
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
        (CampaignRules::default(), CampaignRules::default()),
        (CampaignRules::default(), DeathBlasts),
        (DeathBlasts, CampaignRules::default()),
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
        let save = imported_by(load(), save_rules);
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
                let reason = if save_rules.wave() == rules.wave() {
                    "invalid BN world start"
                } else {
                    "different waves"
                };
                assert!(format!("{error:#}").contains(reason), "{error:#}");
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// The campaign of the walking scripts, which read exact values.
fn start(seed: u64) -> Session<'static> {
    started(seed, crate::mission::CampaignRules::pinned())
}

fn started(seed: u64, campaign_rules: crate::mission::CampaignRules) -> Session<'static> {
    let (data, maps) = checkout();
    let game = Start {
        campaign: true,
        campaign_rules,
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

/// Change the saved game and sign it again, so that only the consistency
/// checks can refuse it.
fn forged(
    session: &Session,
    edit: impl FnOnce(&mut serde_json::Value),
) -> anyhow::Result<Session<'static>> {
    let (data, maps) = checkout();
    let bytes = checkpoint::encode(data, session)?;
    let mut file: serde_json::Value = serde_json::from_slice(&bytes)?;
    edit(&mut file["game"]);
    let bytes = checkpoint::signed(file)?;
    checkpoint::decode_with_maps(&bytes, data, maps)
}

/// A new campaign writes one wave number into its rules and its world. Stop
/// in the middle of a walk with a meal, then compare the resumed game with
/// the uninterrupted one. A restart must begin with the same rules.
#[test]
fn a_new_campaign_keeps_its_wave_across_a_save_and_a_restart() {
    use serde_json::json;
    let (data, _) = checkout();
    let wave = json!(crt_core::Wave::CURRENT);
    let mut run = started(42, Default::default());
    run.replay(",14!.~2").unwrap();
    let bytes = checkpoint::encode(data, &run).unwrap();
    let game = &serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["game"];
    assert_eq!(game["campaign_rules"], json!({ "wave": wave }));
    assert_eq!(game["state"]["world"]["wave"], wave);
    let mut resumed = resume(&run);
    for session in [&mut run, &mut resumed] {
        session.replay("17!.~1aedd").unwrap();
        assert!(session.mission.world.in_wave(0));
    }
    assert_eq!(
        checkpoint::encode(data, &resumed).unwrap(),
        checkpoint::encode(data, &run).unwrap()
    );
    resumed.key('r').unwrap();
    assert_eq!(resumed.mission.world.elapsed_moves(), 0);
    assert_eq!(resumed.mission.world.wave(), Some(crt_core::Wave::CURRENT));
}

/// The last campaign before the waves plays on without one. Its save has no
/// trace of the number, and a changed number, rule set or release is refused
/// even with a correct checksum.
#[test]
fn a_campaign_of_0_206_never_gains_a_wave() {
    use crate::mission::CampaignRules;
    use serde_json::json;
    let (data, maps) = checkout();
    let start = Start {
        campaign: true,
        campaign_rules: CampaignRules::DeathBlasts,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut old = Session::new(start.build(data, Some(maps)).unwrap());
    old.replay(",14!~2").unwrap();
    let mut upgraded = forged(&old, |game| {
        assert_eq!(game["campaign_rules"], "death_blasts");
        assert!(game["state"]["world"].get("wave").is_none());
        game["version"] = json!("0.206.0");
    })
    .unwrap();
    for session in [&mut old, &mut upgraded] {
        session.replay("17!~1aedd").unwrap();
        assert_eq!(session.mission.world.wave(), None);
    }
    assert_eq!(
        checkpoint::encode(data, &upgraded).unwrap(),
        checkpoint::encode(data, &old).unwrap()
    );
    upgraded.key('r').unwrap();
    assert!(!upgraded.mission.world.in_wave(0));

    let wave = json!(crt_core::Wave::CURRENT);
    let refused = |session: &Session, edit: &dyn Fn(&mut serde_json::Value), reason: &str| {
        let Err(error) = forged(session, edit) else {
            panic!("accepted despite {reason}");
        };
        assert!(format!("{error:#}").contains(reason), "{error:#}");
    };
    refused(
        &old,
        &|game| game["campaign_rules"] = json!({ "wave": wave }),
        "changed wave rules",
    );
    refused(
        &old,
        &|game| game["state"]["world"]["wave"] = wave.clone(),
        "changed wave rules",
    );
    let new = self::start(42);
    refused(
        &new,
        &|game| game["version"] = json!("0.206.0"),
        "campaign rules are newer than the save",
    );
    refused(
        &new,
        &|game| game["campaign_rules"] = json!("death_blasts"),
        "changed wave rules",
    );
    refused(
        &new,
        &|game| game["campaign_rules"] = json!({ "wave": wave.as_u64().unwrap() + 1 }),
        "need a newer CRT",
    );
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
/// The 1024 seeds take turns with the four directions. One test for each
/// direction lets them run at the same time.
fn sweep_crossings(n: usize) {
    for seed in (n as u64..1024).step_by(4) {
        verify_crossing(seed, n);
    }
}

#[test]
#[ignore = "256 live campaign routes to the east, each with a return after loading"]
fn campaign_seed_sweep_east() {
    sweep_crossings(0);
}

#[test]
#[ignore = "256 live campaign routes to the south, each with a return after loading"]
fn campaign_seed_sweep_south() {
    sweep_crossings(1);
}

#[test]
#[ignore = "256 live campaign routes to the west, each with a return after loading"]
fn campaign_seed_sweep_west() {
    sweep_crossings(2);
}

#[test]
#[ignore = "256 live campaign routes to the north, each with a return after loading"]
fn campaign_seed_sweep_north() {
    sweep_crossings(3);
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

/// What: a new campaign makes a region with a map extra, and its save opens again with the
/// same map, also while the region is parked. A campaign of 0.209.0 gets the region without
/// it. Why: a save holds only changes against the generated map. How: world 228 has a wasp
/// nest at (2,-1); walk there map by map, save, reload, go back and reload again.
#[test]
fn a_campaign_keeps_its_map_extra_across_a_save() {
    let (data, maps) = checkout();
    let campaign = |wave: &str| {
        let start = Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::Wave(
                crt_core::Wave::of_release(wave).unwrap(),
            ),
            seed: Some(228),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    };
    // Walk to the exit on that side and cross it, as a player does.
    let cross = |run: &mut Session<'static>, key: char, direction: Direction| {
        let exit = run.mission.region_exit(direction).unwrap();
        for _ in 0..200 {
            let world = &run.mission.world;
            if world.player() == exit {
                break;
            }
            let route = world.walking_route(exit).expect("an open way");
            run.key(crate::controls::step_key(route.steps[0])).unwrap();
        }
        assert_eq!(run.mission.world.player(), exit);
        run.key(key).unwrap();
    };
    let paper = |w: &crt_core::World| {
        (0..24)
            .flat_map(|y| (0..24).map(move |x| crt_core::Point { x, y }))
            .filter(|&p| w.map().at(p).unwrap().terrain.id.contains("paper"))
            .count()
    };
    let nest = RegionCoord::new(2, -1);
    let mut new = campaign(env!("CARGO_PKG_VERSION"));
    let mut old = campaign("0.209.0");
    let plain = old
        .mission
        .campaign
        .as_mut()
        .unwrap()
        .restore_region(data, &nest.zone_id())
        .unwrap();
    assert_eq!(paper(&plain), 0);
    cross(&mut new, 'd', Direction::East);
    cross(&mut new, 'w', Direction::North);
    cross(&mut new, 'd', Direction::East);
    assert_eq!(new.mission.world.active_zone(), nest.zone_id());
    assert!(paper(&new.mission.world) > 20);
    let mut resumed = resume(&new);
    assert_eq!(paper(&resumed.mission.world), paper(&new.mission.world));
    // Leave the region, so that the save parks it, and load once more.
    for session in [&mut new, &mut resumed] {
        cross(session, 'a', Direction::West);
    }
    assert_eq!(
        checkpoint::encode(data, &resume(&resumed)).unwrap(),
        checkpoint::encode(data, &new).unwrap()
    );
}

/// What: restoring a `bridgehead_ground` frontier region succeeds for every
/// river orientation, including bridgeheads whose North edge is water. Why:
/// `prepare_restore_region` previously hardcoded `Direction::South` (entering
/// from the North edge), failing with `missing arrival tile` whenever that edge
/// was waterlogged. How: find one `BridgePart::Head` of each cardinal road
/// orientation on seed 2026 (including `frontier/-7/4`), assert `restore_region`
/// builds each cleanly, and round-trip a world snapshot containing it.
#[test]
fn bridgehead_ground_restores_across_all_orientations() {
    use crt_core::overmap::{BridgePart, Frontier};
    let (data, maps) = checkout();
    let wave = crt_core::Wave::CURRENT;
    let plan = Frontier::new(2026).with_wave(Some(wave));
    let mut found = [None; 4];
    let dirs = [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ];
    for x in -14..=14 {
        for y in -14..=14 {
            let coord = RegionCoord::new(x, y);
            if let Some(BridgePart::Head { road }) = plan.bridge(coord) {
                let idx = dirs.iter().position(|&d| d == road).unwrap();
                found[idx].get_or_insert(coord);
            }
        }
    }
    assert!(
        found.iter().all(Option::is_some),
        "expected all 4 bridgehead orientations near origin on seed 2026"
    );
    assert_eq!(
        plan.bridge(RegionCoord::new(-7, 4)),
        Some(BridgePart::Head {
            road: Direction::South,
        })
    );

    let start_cfg = Start {
        campaign: true,
        campaign_rules: crate::mission::CampaignRules::Wave(wave),
        seed: Some(2026),
        survivor: Some(Survivor::new(data)),
        ..Default::default()
    };
    let mut mission = start_cfg.build(data, Some(maps)).unwrap();
    let campaign = mission.campaign.as_mut().unwrap();
    for (dir, coord) in dirs.into_iter().zip(found) {
        let coord = coord.unwrap();
        let region = plan.generate(data, maps, coord).unwrap();
        assert_eq!(region.map_id, "bridgehead_ground");
        if dir != Direction::North {
            assert!(
                plan.entry(coord, &region.generated.map, Direction::South)
                    .is_none(),
                "bridgehead with road {dir:?} should have closed north edge"
            );
        }
        let world = campaign
            .restore_region(data, &coord.zone_id())
            .unwrap_or_else(|e| panic!("restoring {coord:?} (road {dir:?}): {e:#}"));
        assert_eq!(world.map().width(), 24);
        assert_eq!(world.map().height(), 24);
    }

    // Round-trip a World snapshot that actually visited `frontier/-7/4`.
    let coord = RegionCoord::new(-7, 4);
    let zone_id = coord.zone_id();
    let mut live = start_cfg.build(data, Some(maps)).unwrap();
    let fresh = live
        .campaign
        .as_mut()
        .unwrap()
        .restore_region(data, &zone_id)
        .unwrap();
    let arrival = fresh.player();
    live.world
        .enter_zone_at(&zone_id, Some(fresh), arrival)
        .unwrap();
    let snap = live.world.snapshot().unwrap();
    let mut restored = start_cfg.build(data, Some(maps)).unwrap();
    let rest_campaign = restored.campaign.as_mut().unwrap();
    restored
        .world
        .restore_snapshot(&snap, |id| rest_campaign.restore_region(data, id))
        .unwrap();
    assert_eq!(restored.world.active_zone(), zone_id);
}

/// What: a campaign of the terminal starts in a lab with gear that finds no
/// room on the survivor. Why: the gear lay on the stairs of the valley, and the
/// start stopped with "changed surface landing". How: start the professions
/// that carry too much, look for it beside them and load the game.
#[test]
fn a_campaign_starts_in_a_lab_with_too_much_gear() {
    let (data, maps) = checkout();
    for (scenario, profession) in [
        ("lab_chal", "labtech"),
        ("lab_chal", "bionic_labtech"),
        ("lab_staff", "bionic_installer"),
    ] {
        let options = crt_core::character::CharacterOptions {
            scenario: scenario.into(),
            profession: profession.into(),
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            seed: Some(1),
            survivor: Some(Survivor::new(data)),
            character: Some(&options),
            ..Default::default()
        };
        let game = Session::new(start.build(data, Some(maps)).unwrap());
        let world = &game.mission.world;
        assert!(world.elevation() < 0, "{profession}");
        let here = world.player();
        let near = std::iter::once(here).chain(Direction::ALL.map(|d| here.neighbor(d).unwrap()));
        let on_floor = near.flat_map(|p| world.ground_instances_at(p)).count();
        assert!(on_floor > 0, "{profession}");
        let bytes = crate::checkpoint::encode(data, &game).unwrap();
        let loaded = crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert!(crate::checkpoint::encode(data, &loaded).unwrap() == bytes);
    }
}

/// What: a game of 0.218.0 that began above stairs with too much gear keeps
/// that gear where it lay. Why: loading builds the start again and refuses the
/// save when it differs, so the clear stairs of 0.219.0 must not reach older
/// games. How: start a rancher under both rules, look whether the gear went
/// along, and load the game.
#[test]
fn an_older_campaign_keeps_the_gear_on_its_stairs() {
    let (data, maps) = checkout();
    let options = crt_core::character::CharacterOptions {
        scenario: "alone".into(),
        profession: "rancher".into(),
        freeform: true,
        ..Default::default()
    };
    let old = crt_core::Wave::of_release("0.218.0").unwrap();
    let released = crt_core::Wave::of_release("0.219.0").unwrap();
    let beside = [old, released].map(|wave| {
        let start = Start {
            campaign: true,
            campaign_rules: crate::mission::CampaignRules::Wave(wave),
            seed: Some(1),
            survivor: Some(Survivor::new(data)),
            character: Some(&options),
            ..Default::default()
        };
        let game = Session::new(start.build(data, Some(maps)).unwrap());
        let bytes = crate::checkpoint::encode(data, &game).unwrap();
        crate::checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        let world = &game.mission.world;
        let here = world.player();
        let near = std::iter::once(here).chain(Direction::ALL.map(|d| here.neighbor(d).unwrap()));
        near.flat_map(|p| world.ground_instances_at(p)).count()
    });
    assert!(beside[0] < beside[1], "{beside:?}");
}
