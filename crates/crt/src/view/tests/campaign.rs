//! Exercise the campaign through ordinary keys and rendered terminal frames.

use super::*;
use crate::mission::Start;

fn campaign(kit: Option<&str>) -> Session<'static> {
    let (data, maps) = populated_catalog();
    let start = Start {
        campaign: true,
        seed: Some(42),
        survivor: Some(Survivor::new(data)),
        ranged_kit: kit,
        ..Default::default()
    };
    Session::new(start.build(data, Some(maps)).unwrap())
}

fn screens(session: &Session, check: impl Fn(Language, &str)) {
    for language in [Language::Ko, Language::En] {
        for (cols, rows) in [(MIN_COLS, MIN_ROWS), (80, 24)] {
            let screen = sized_frame(session, language, cols, rows);
            assert!(
                screen.contains(language.text("Q 종료", "Q quit")),
                "{screen}"
            );
            assert!(
                !screen.contains(language.text("남은 시간", "Time left")),
                "{screen}"
            );
            assert!(!screen.contains("18446744"), "{screen}");
            check(language, &screen);
        }
    }
}

/// Distinguish tile coordinates from neighboring region addresses. The
/// four cardinal entrances and controls must fit without spending a turn.
#[test]
fn paused_map_pairs_each_direction_with_its_gate_and_destination() {
    let mut game = campaign(None);
    let initial = frame(&game, Language::En);
    screens(&game, |lang, screen| {
        assert!(screen.contains(lang.text("황혼 계곡  (0,0)", "Dusk Valley  (0,0)")));
        assert!(screen.contains(lang.text("M 지도 G 출구", "M map G exit")));
        assert!(!screen.contains(lang.text("중계", "relay")));
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        for (ko, en) in [
            ("캠페인 지도", "CAMPAIGN MAP"),
            ("방문 지역 1", "Visited 1"),
            ("일시 정지", "PAUSED"),
            ("출구 좌표", "Exit tile"),
            ("지역 좌표", "Address"),
            ("현재 위치 (101,77)", "Local tile (101,77)"),
        ] {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
        }
        for (direction, label, destination) in [
            (Direction::North, "W ↑", "(0,-1)"),
            (Direction::East, "D →", "(1,0)"),
            (Direction::South, "S ↓", "(0,1)"),
            (Direction::West, "A ←", "(-1,0)"),
        ] {
            let p = game.mission.region_exit(direction).unwrap();
            let row = screen.lines().find(|line| line.contains(label)).unwrap();
            assert!(row.contains(&format!("({},{})", p.x, p.y)), "{row}");
            assert!(row.contains(lang.text("도시", "City")), "{row}");
            assert!(row.ends_with(&format!("{destination} +")), "{row}");
        }
    });
    assert!(game.key('d').is_err());
    game.key('m').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Cycle the route with G. Each local marker must agree with the selected
/// exit on the paused map, including without colors, then clear completely.
#[test]
fn cycling_exits_updates_both_maps_and_does_not_move_the_survivor() {
    let mut game = campaign(None);
    let initial = frame(&game, Language::Ko);
    for (ko, en, key) in [
        ("→ 동쪽 출구", "→ East exit", "D →"),
        ("↓ 남쪽 출구", "↓ South exit", "S ↓"),
        ("← 서쪽 출구", "← West exit", "A ←"),
        ("↑ 북쪽 출구", "↑ North exit", "W ↑"),
    ] {
        game.key('g').unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text(ko, en)), "{screen}");
            assert!(
                screen.contains(lang.text("> 자동 이동", "> auto-walk")),
                "{screen}"
            );
            assert!(screen.contains('•'), "{screen}");
        });
        game.key('m').unwrap();
        screens(&game, |_, screen| {
            assert!(screen.contains(&format!("* {key}")), "{screen}");
            assert_eq!(screen.matches("[+]").count(), 1, "{screen}");
        });
        game.key('m').unwrap();
    }
    game.key('g').unwrap();
    assert_eq!(frame(&game, Language::Ko), initial);
    assert!(game.commands().is_empty());
    assert_eq!(game.mission.world.elapsed_moves(), 0);
}

/// Keep the return key visible when the selected exit points ahead. A
/// round trip marks both regions as visited and a restart clears the chart.
#[test]
fn arrival_gate_and_selected_direction_survive_a_round_trip() {
    let mut game = campaign(None);
    let initial = frame(&game, Language::En);
    // A guard interrupts the initial walk. Equip the bat and jacket, then
    // resume after each contact until the east gate is reachable.
    game.replay("aeddvag>>>>>>>").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("[D] → 도시", "[D] → City")),
            "{screen}"
        );
    });
    game.key('d').unwrap();
    let name = game.mission.region_name().to_owned();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("도시  (1,0)", "City  (1,0)")),
            "{screen}"
        );
        assert!(screen.contains(&name), "{screen}");
        assert!(
            screen.contains(lang.text("[A] ← 황혼 계곡", "[A] ← Dusk Valley")),
            "{screen}"
        );
        assert!(
            screen.contains(lang.text("→ 동쪽 출구", "→ East exit")),
            "{screen}"
        );
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("방문 지역 2", "Visited 2")),
            "{screen}"
        );
        assert!(screen.contains("(0,0) ●"), "{screen}");
        assert!(screen.contains("* D →"), "{screen}");
        assert!(screen.contains(lang.text("도로", "Road")), "{screen}");
    });
    game.replay("mam").unwrap();
    screens(&game, |_, screen| {
        assert!(screen.contains("[●]"), "{screen}");
        assert!(screen.contains("(1,0) ●"), "{screen}");
    });
    game.key('r').unwrap();
    assert_eq!(frame(&game, Language::En), initial);
}

/// Travel directly from the city to a road without passing through the
/// valley. The local map name, address and trail connections all change.
#[test]
fn a_third_region_keeps_previous_visits_and_marks_trails() {
    let mut game = campaign(None);
    game.replay("aeddvag>>>>>>>d>d").unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("도로  (2,0)", "Road  (2,0)")),
            "{screen}"
        );
        assert!(screen.contains("4way_road"), "{screen}");
        assert!(
            screen.contains(lang.text("[A] ← 도시", "[A] ← City")),
            "{screen}"
        );
    });
    game.key('m').unwrap();
    screens(&game, |lang, screen| {
        assert!(
            screen.contains(lang.text("방문 지역 3", "Visited 3")),
            "{screen}"
        );
        assert!(screen.contains(lang.text("샛길", "Trail")), "{screen}");
        assert!(screen.contains("(1,0) ●"), "{screen}");
    });
}

/// Campaigns have no relay deadline. Open each panel from a real ranged
/// loadout and verify the elapsed clock remains paused throughout.
#[test]
fn campaign_inventory_treatment_and_aim_have_no_deadline() {
    let mut game = campaign(Some("glock_19"));
    game.key('5').unwrap();
    let elapsed = game.mission.world.elapsed_moves();
    for keys in ["i", "if", "f*"] {
        game.replay(keys).unwrap();
        screens(&game, |lang, screen| {
            assert!(screen.contains(lang.text("경과", "Elapsed")), "{screen}");
            assert!(screen.contains(&seconds(elapsed)), "{screen}");
        });
        assert_eq!(game.mission.world.elapsed_moves(), elapsed);
    }
}
