//! Checkpoint validation and deterministic ranged sessions through the real keys.
use super::*;
use crate::controls::AimCursor;
use crate::mission::{PickupMode, Start};
use crt_core::Point;

fn run(seed: u64, kit: &str, pickup: PickupMode) -> Session<'static> {
    Session::new(
        Start {
            survivor: Some(Survivor::new(catalog())),
            seed: Some(seed),
            ranged_kit: Some(kit),
            pickup,
            ..Start::default()
        }
        .build(catalog(), None)
        .unwrap(),
    )
}

/// A valid checksum does not make an invalid transient cursor restorable.
/// Reject an out-of-map target, an unowned grenade and an inconsistent mode.
#[test]
fn forged_aim_cursors_cannot_bypass_the_live_selection_rules() {
    let mut live = run(42, "glock_19", PickupMode::Automatic);
    live.replay(":*ddd+").unwrap();
    let valid = live.aim.unwrap();
    for cursor in [
        None,
        Some(AimCursor {
            target: Point { x: u16::MAX, y: 0 },
            ..valid
        }),
        Some(AimCursor {
            thrown: Some(15),
            ..valid
        }),
        Some(AimCursor {
            thrown: Some(1),
            ..valid
        }),
    ] {
        live.aim = cursor;
        let bytes = checkpoint::encode(catalog(), &live).unwrap();
        assert!(checkpoint::decode(&bytes, catalog()).is_err());
    }
    live.aim = Some(valid);
    live.mode = Mode::Move;
    assert!(checkpoint::decode(&checkpoint::encode(catalog(), &live).unwrap(), catalog()).is_err());
}

/// A thrown objective moves the guide to the real landing tile. The relay
/// remains locked until that same battery is picked up again.
#[test]
fn throwing_the_relay_battery_updates_the_objective() {
    let mut live = run(42, "glock_19", PickupMode::Manual);
    let route = live.solution();
    let (first, _) = route.split_once(",1.").unwrap();
    live.replay(first).unwrap();
    live.replay(",1.").unwrap();
    assert_eq!(live.mission.phase, Phase::ReachRelay);
    live.replay(";1@ddd.").unwrap();
    let pos = live.mission.world.instance(1).unwrap().position.unwrap();
    assert_eq!(live.mission.target(), Some(pos));
    assert_eq!(live.mission.phase, Phase::FindBattery);
    let restored =
        checkpoint::decode(&checkpoint::encode(catalog(), &live).unwrap(), catalog()).unwrap();
    assert_eq!(restored.mission.target(), Some(pos));
}

/// Save on an active sight once per seed and compare the next random shot.
/// Independently replay the solver's melee route for both pickup policies.
#[test]
#[ignore = "extended release check for 1024 armed survival starts"]
fn all_armed_seeds_resume_aim_and_reach_the_relay() {
    let kits = [
        "glock_19",
        "shortbow",
        "ar15",
        "longbow",
        "sw_619",
        "remington_870",
    ];
    for seed in 0..1024 {
        let pickup = if seed % 2 == 0 {
            PickupMode::Automatic
        } else {
            PickupMode::Manual
        };
        let mut live = run(seed, kits[(seed / 2) as usize % kits.len()], pickup);
        let mut trial = Session::new(live.initial.clone());
        let route = trial.solution();
        trial
            .replay(&route)
            .unwrap_or_else(|e| panic!("seed {seed}: {e:#}"));
        assert_eq!(trial.mission.phase, Phase::Transmitted, "seed {seed}");
        live.replay(":*").unwrap();
        // The nearest visible target can be over 30 tiles away, beyond a
        // handgun's range. Move through the actual cursor keys to a known tile.
        let here = live.mission.world.player();
        let target = Point {
            x: here.x + 1,
            y: here.y,
        };
        while live.aim.unwrap().target != target {
            let from = live.aim.unwrap().target;
            let key = if from.x < target.x {
                'd'
            } else if from.x > target.x {
                'a'
            } else if from.y < target.y {
                's'
            } else {
                'w'
            };
            live.key(key).unwrap();
        }
        live.key('+').unwrap();
        assert_eq!(live.mode, Mode::Aim, "seed {seed}");
        let mut resumed =
            checkpoint::decode(&checkpoint::encode(catalog(), &live).unwrap(), catalog()).unwrap();
        assert_eq!(live.aim, resumed.aim);
        for session in [&mut live, &mut resumed] {
            session.replay(".").unwrap();
        }
        assert!(live.mission.world.ranged_report().is_some(), "seed {seed}");
        assert_eq!(
            crate::report(&live.mission),
            crate::report(&resumed.mission),
            "seed {seed}"
        );
    }
}
