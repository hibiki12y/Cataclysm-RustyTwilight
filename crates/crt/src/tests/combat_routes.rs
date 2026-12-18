//! Detailed combat routes and combat log pages through production controls.

use super::*;
use crate::mission::{PickupMode, Start};

fn start(seed: u64, pickup: PickupMode) -> Session<'static> {
    let data = catalog();
    Session::new(
        Start {
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            combat: true,
            pickup,
            ..Start::default()
        }
        .build(data, None)
        .unwrap_or_else(|err| panic!("seed {seed}: {err:#}")),
    )
}

/// A checksum does not make a log page valid. Reject a forged mode on a
/// basic save and a page that cannot exist for the restored exchange.
#[test]
fn combat_log_must_match_the_active_rules_and_exchange() {
    let mut basic = survival(42);
    basic.mode = Mode::Combat;
    assert!(
        checkpoint::decode(&checkpoint::encode(catalog(), &basic).unwrap(), catalog()).is_err()
    );
    let mut run = start(42, PickupMode::Automatic);
    run.replay("aeddvassssss?").unwrap();
    assert_eq!(run.combat_pages(), 2);
    run.combat_page = 2;
    let bytes = checkpoint::encode(catalog(), &run).unwrap();
    assert!(checkpoint::decode(&bytes, catalog()).is_err());
    run.mode = Mode::Move;
    run.combat_page = 1;
    let bytes = checkpoint::encode(catalog(), &run).unwrap();
    assert!(checkpoint::decode(&bytes, catalog()).is_err());
}

/// Follow each generated route and save on the first exchange. Both runs
/// must retain rolls, armor condition, bleeding, elapsed time and the log page.
#[test]
#[ignore = "extended release check for 1024 detailed combat starts"]
fn combat_seed_sweep() {
    let mut direct = 0;
    let mut encounters = 0;
    let mut armor_hits = 0;
    let mut damaged = 0;
    for seed in 0..1024 {
        let pickup = if seed % 2 == 0 {
            PickupMode::Automatic
        } else {
            PickupMode::Manual
        };
        let mut run = start(seed, pickup);
        let route = run.solution();
        if route.is_empty() {
            // Some survivors cannot take the solver's shortest path. A
            // checkpoint must still reproduce a manually started game.
            run.replay("...").unwrap();
            let restored =
                checkpoint::decode(&checkpoint::encode(catalog(), &run).unwrap(), catalog())
                    .unwrap();
            assert_eq!(
                crate::report(&restored.mission),
                crate::report(&run.mission)
            );
            continue;
        }
        let mut replay = None;
        for (i, key) in route.char_indices() {
            run.key(key)
                .unwrap_or_else(|err| panic!("seed {seed} after {:?}: {err:#}", &route[..=i]));
            if let Some(report) = run.mission.world.combat_report() {
                if !report.armor_damage.is_empty() {
                    damaged += 1;
                }
                if report
                    .attacks
                    .iter()
                    .flat_map(|a| a.damage.iter())
                    .any(|d| d.blocked > 0)
                {
                    armor_hits += 1;
                }
                if replay.is_none() {
                    run.replay("?[").unwrap();
                    let bytes = checkpoint::encode(catalog(), &run).unwrap();
                    let mut restored = checkpoint::decode(&bytes, catalog()).unwrap();
                    assert_eq!(restored.mode, Mode::Combat);
                    assert_eq!(restored.combat_page, run.combat_page);
                    assert_eq!(
                        restored.mission.world.combat_report(),
                        run.mission.world.combat_report()
                    );
                    run.key('?').unwrap();
                    restored.key('?').unwrap();
                    restored.replay(&route[i + 1..]).unwrap();
                    replay = Some(restored);
                }
            }
        }
        assert_eq!(run.mission.phase, Phase::Transmitted, "seed {seed}");
        direct += 1;
        if let Some(continued) = replay {
            assert_eq!(
                crate::report(&continued.mission),
                crate::report(&run.mission),
                "seed {seed}"
            );
            encounters += 1;
        }
    }
    eprintln!("combat direct={direct}/1024, resumed fights={encounters}, blocked exchanges={armor_hits}, armor wear exchanges={damaged}");
    assert_eq!((direct, encounters), (1024, 1024));
    assert!(armor_hits > 0 && damaged > 0);
}
