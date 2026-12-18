//! Exercise the same mission, controller and frame builder used by the interactive client.

use std::path::Path;
use std::sync::OnceLock;

use crt_core::Catalog;
use unicode_width::UnicodeWidthStr;

use crate::controls::{Mode, Session};
use crate::mission::{Mission, Phase};
use crate::view::{Language, View};

fn valley(seed: u64) -> Session<'static> {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    let data = CATALOG.get_or_init(|| {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    });
    Session::new(Mission::generate(data, seed).unwrap())
}

fn assert_fits(session: &Session, cols: u16, rows: u16) {
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let frame = view.frame(session, cols, rows);
        assert!(frame.lines().count() <= usize::from(rows));
        for line in frame.lines() {
            assert!(
                line.width() <= usize::from(cols),
                "{line:?} was {} columns, limit {cols}",
                line.width()
            );
        }
        assert!(frame.contains('@'));
        assert!(!frame.contains('\x1b'));
    }
}

/// The longest seed, both languages, both map scales and navigation overlays must fit the terminal.
#[test]
fn viewport_fits_across_resizes() {
    let mut session = valley(u64::MAX);
    for keys in ["", "g", "m", "m", "r"] {
        session.replay(keys).unwrap();
        for (cols, rows) in [(56, 21), (75, 22), (76, 21), (80, 24), (110, 34)] {
            assert_fits(&session, cols, rows);
        }
        assert_eq!(session.mission.world.elapsed_moves(), 0);
    }
}

/// Opening the map pauses input. Guidance and a restart must leave the original route intact.
#[test]
fn overmap_and_guidance_do_not_change_the_mission() {
    let mut session = valley(42);
    let view = View {
        language: Language::Ko,
        color: false,
    };
    let initial = view.frame(&session, 80, 24);
    session.key('m').unwrap();
    let board = view.frame(&session, 80, 24);
    assert!(board.contains("지역 지도") && board.contains("B4") && board.contains("E2"));
    assert!(session.key('8').is_err());
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    session.replay("mg").unwrap();
    let guided = view.frame(&session, 80, 24);
    assert!(guided.contains('•') && guided.contains("경로"));
    assert_eq!(session.mission.world.elapsed_moves(), 0);
    let keys = session.solution();
    let mut after_pickup = false;
    for key in keys.chars() {
        session.key(key).unwrap();
        if !after_pickup && session.mission.phase == Phase::ReachRelay {
            let frame = view.frame(&session, 56, 21);
            assert!(frame.contains("배터리를 챙겼습니다") && frame.contains("E2"));
            assert!(frame.contains('•'));
            after_pickup = true;
        }
    }
    assert!(after_pickup);
    assert_eq!(session.mission.phase, Phase::Transmitted);
    assert_fits(&session, 56, 21);
    session.replay("mr").unwrap();
    assert_eq!(session.mode, Mode::Move);
    assert!(!session.guide);
    assert_eq!(view.frame(&session, 80, 24), initial);
    assert_eq!(session.solution(), keys);
}

/// Probe a fixed seed range in release mode without paying for a thousand regions on every edit.
#[test]
#[ignore = "extended release check for 1024 generated regions"]
fn valley_seed_sweep() {
    for seed in 0..1024 {
        let mut session = valley(seed);
        let keys = session.solution();
        session.replay(&keys).unwrap();
        assert_eq!(session.mission.phase, Phase::Transmitted, "seed {seed}");
        assert_eq!(session.mission.world.player(), session.mission.relay);
        let moves = session.mission.world.elapsed_moves();
        assert_eq!(session.mission.limit, (moves * 7).div_ceil(500) * 100);
        assert!(session.mission.remaining() > 0);
    }
}
