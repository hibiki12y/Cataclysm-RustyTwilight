//! Reach all four sides by real player input rather than transplanting a
//! survivor across a map boundary.

use super::*;
use crate::mission::Start;
use crt_core::{overmap::RegionCoord, Direction, MapLibrary};

fn checkout() -> &'static (Catalog, MapLibrary) {
    static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
    DATA.get_or_init(|| {
        Catalog::load_with_maps(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"))
            .unwrap()
    })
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
        run.key('>')
            .unwrap_or_else(|err| panic!("{seed} {direction:?} {err:#}"));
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

/// Try a different boundary on each seed and compare the first action
/// after restoring in the neighboring BN site to uninterrupted play.
#[test]
#[ignore = "1024 live campaign routes, each with a return after loading"]
fn campaign_seed_sweep() {
    for seed in 0..1024 {
        verify_crossing(seed, seed as usize % 4);
    }
}
