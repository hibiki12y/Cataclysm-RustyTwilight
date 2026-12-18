//! Exercise the solver, keyboard input and checkpoint replay on the same combat stream.

use super::*;
use crate::mission::{InjuryStart, PickupMode, Start};

/// Alternate pickup policies across 1,024 starting wounds. Checkpoint just
/// before selecting the leg, then compare the rest of the run with live play.
#[test]
#[ignore = "extended release check for 1024 wounded starts and interrupted treatments"]
fn injury_seed_sweep() {
    let data = catalog();
    for seed in 0..1024 {
        let pickup = if seed % 2 == 0 {
            PickupMode::Automatic
        } else {
            PickupMode::Manual
        };
        let mission = Start {
            seed: Some(seed),
            survivor: Some(Survivor::new(data)),
            pickup,
            injury_start: Some(InjuryStart {
                wound: Some("leg_l:cut:18".parse().unwrap()),
            }),
            ..Start::default()
        }
        .build(data, None)
        .unwrap_or_else(|err| panic!("seed {seed}: {err:#}"));
        let mut live = Session::new(mission);
        let route = live.solution();
        let (before, after) = route
            .split_once("f5")
            .unwrap_or_else(|| panic!("missing treatment on seed {seed}: {route}"));
        live.replay(&format!("{before}f")).unwrap();
        let bytes = checkpoint::encode(data, &live).unwrap();
        let mut restored = checkpoint::decode(&bytes, data).unwrap();
        for run in [&mut live, &mut restored] {
            assert_eq!(run.mode, Mode::Treat, "seed {seed}");
            run.replay(&format!("5{after}")).unwrap();
            assert_eq!(run.mission.phase, Phase::Transmitted, "seed {seed}");
            assert!(run.mission.world.hp() > 0);
            assert!(run.mission.world.injuries().is_some());
        }
        assert_eq!(
            crate::report(&live.mission),
            crate::report(&restored.mission),
            "seed {seed}"
        );
        assert_eq!(live.commands(), restored.commands(), "seed {seed}");
    }
}

/// A valid checksum must not allow treatment to bypass game mode or
/// end-of-mission checks, including in a save written after transmission.
#[test]
fn invalid_treatment_prompts_are_rejected_on_resume() {
    let data = catalog();
    let mut basic = survival(42);
    basic.mode = Mode::Treat;
    assert!(checkpoint::decode(&checkpoint::encode(data, &basic).unwrap(), data).is_err());
    let mut live = Session::new(
        Start {
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            injury_start: Some(InjuryStart::default()),
            ..Start::default()
        }
        .build(data, None)
        .unwrap(),
    );
    live.replay(&live.solution()).unwrap();
    assert_eq!(live.mission.phase, Phase::Transmitted);
    live.mode = Mode::Treat;
    let save = checkpoint::encode(data, &live).unwrap();
    assert!(checkpoint::decode(&save, data).is_err());
}
