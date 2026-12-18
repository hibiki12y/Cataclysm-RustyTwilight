//! Battery selection goes through the same controls and views as ordinary gear.

use super::*;
use crate::mission::PickupMode;
use crt_core::Outcome;

fn start(id: &str, pickup: PickupMode) -> Session<'static> {
    Session::new(
        Mission::valley(
            catalog(),
            42,
            Some(Survivor::new(catalog())),
            Some(id),
            pickup,
        )
        .unwrap(),
    )
}

/// Exercise every optional cell, including heavy storage batteries. Resume
/// partway through a draw and compare both copies after a drop and restart.
#[test]
#[ignore = "extended release check for 1024 battery missions"]
fn battery_seed_sweep() {
    let data = catalog();
    let cells: Vec<_> = data
        .item_ids()
        .filter(|id| data.item_kind(id) != Some(Item::Battery))
        .filter_map(|id| data.item_definition(id)?.battery.map(|stats| (id, stats)))
        .collect();
    assert_eq!(cells.len(), 23);
    for seed in 0..1024 {
        let (id, stats) = cells[seed as usize % cells.len()];
        let mut run = Session::new(
            Mission::valley(
                data,
                seed,
                Some(Survivor::new(data)),
                Some(id),
                PickupMode::Automatic,
            )
            .unwrap(),
        );
        run.replay("w;12c.;12u4").unwrap();
        let saved = checkpoint::encode(data, &run).unwrap();
        let mut resumed = checkpoint::decode(&saved, data).unwrap();
        let before = if stats.rechargeable {
            stats.capacity
        } else {
            stats.initial
        };
        for session in [&mut run, &mut resumed] {
            session.replay("0.;12.,12.").unwrap();
            let world = &session.mission.world;
            assert_eq!(
                world.battery(12).unwrap().charges,
                before.saturating_sub(40),
                "{id} seed {seed}"
            );
            assert_eq!(world.battery(13).unwrap().charges, stats.initial);
            assert_eq!(world.count(data.item_kind(id).unwrap()), 2);
        }
        assert_eq!(crate::report(&run.mission), crate::report(&resumed.mission));
        resumed.replay("r").unwrap();
        assert_eq!(
            resumed.mission.world.battery(12).unwrap().charges,
            stats.initial
        );
        resumed.replay(&resumed.solution()).unwrap();
        assert_eq!(
            resumed.mission.phase,
            Phase::Transmitted,
            "{id} seed {seed}"
        );
    }
}

/// Even a correctly checksummed menu must target a carried cell that is
/// visible in the original filter and cannot double as a quantity or pour.
#[test]
fn saved_battery_selection_requires_a_visible_carried_cell() {
    let mut run = start("light_battery_cell", PickupMode::Manual);
    run.replay(",5.,12.;12c4").unwrap();
    let good = run.menu.clone();
    for invalid in 0..6 {
        run.menu = good.clone();
        match invalid {
            0 => run.menu.id = Some(5),
            1 => run.menu.id = Some(13),
            2 => run.menu.filter = "bandages".into(),
            3 => run.menu.count = Some(1),
            4 => run.menu.pour_from = Some(12),
            _ => run.menu.power = None,
        }
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        assert!(checkpoint::decode(&bytes, catalog()).is_err(), "{invalid}");
    }
}

/// Only the selected copy should change. Inspect both the carried list and
/// inventory, then drop and recover that cell to verify its individual level.
#[test]
fn shelter_cells_keep_separate_levels_in_both_views() {
    let mut run = start("light_battery_cell", PickupMode::Manual);
    run.replay(",5.,12").unwrap();
    check_screen(
        &run,
        &[
            ("소형 배터리", "light battery"),
            ("0/100", "0/100"),
            ("주운 뒤 ;에서", "Take, then ;"),
        ],
    );
    run.replay(".,13.;12").unwrap();
    check_screen(
        &run,
        &[
            ("C 충전   U 방전", "C charge   U discharge"),
            ("대피소 충전기 사용 가능", "Shelter charger in reach"),
        ],
    );
    run.replay("c").unwrap();
    check_screen(
        &run,
        &[
            ("배터리 충전", "CHARGE"),
            ("입력량  최대", "Amount  max"),
            ("0 → 100/100   +100   1.00s", "0 → 100/100   +100   1.00s"),
            ("비워 두면 최대량", "leave blank for maximum"),
            ("Enter / . 확인", "Enter / . confirm"),
        ],
    );
    run.replay(".").unwrap();
    check_screen(&run, &[("배터리 충전 +100", "Battery charged +100")]);
    run.replay(";12u40").unwrap();
    check_screen(
        &run,
        &[
            ("배터리 방전", "DISCHARGE"),
            ("입력량  40_", "Amount  40_"),
            ("100 → 60/100   -40   1.00s", "100 → 60/100   -40   1.00s"),
        ],
    );
    run.replay(".").unwrap();
    check_screen(&run, &[("배터리 방전 -40", "Battery discharged -40")]);
    assert_eq!(run.mission.world.elapsed_moves(), 500);
    run.replay("i").unwrap();
    check_screen(
        &run,
        &[
            ("#12 60/100", "#12 60/100"),
            ("#13 0/100", "#13 0/100"),
            ("Q 종료", "Q quit"),
        ],
    );
    run.replay(";12.,12").unwrap();
    check_screen(&run, &[("> #12", "> #12"), ("60/100", "60/100")]);
    run.replay(".i").unwrap();
    check_screen(
        &run,
        &[("#12 60/100", "#12 60/100"), ("#13 0/100", "#13 0/100")],
    );
}

/// Cancel and then resume an amount in a sorted, filtered list. Zero must
/// remain editable and an oversized request must preview the actual change.
#[test]
fn amount_entry_is_free_and_resumes_on_the_same_cell() {
    let mut run = start("light_battery_cell", PickupMode::Automatic);
    run.replay("w;13c0").unwrap();
    assert!(run.key('.').is_err());
    check_screen(&run, &[("1 이상 입력", "Enter at least 1")]);
    run.key('\u{8}').unwrap();
    check_screen(&run, &[("입력량  최대", "Amount  max")]);
    run.replay("50;").unwrap();
    assert_eq!(run.commands(), "w");
    run.replay(";/battery.t13c4").unwrap();
    let save = checkpoint::encode(catalog(), &run).unwrap();
    let mut resumed = checkpoint::decode(&save, catalog()).unwrap();
    check_screen(
        &resumed,
        &[
            ("> #13", "> #13"),
            ("입력량  4_", "Amount  4_"),
            ("P 저장", "P save"),
        ],
    );
    resumed.replay("0.;13c999").unwrap();
    check_screen(&resumed, &[("40 → 100/100   +60", "40 → 100/100   +60")]);
    resumed.replay(".i").unwrap();
    check_screen(
        &resumed,
        &[("#12 0/100", "#12 0/100"), ("#13 100/100", "#13 100/100")],
    );
    assert_eq!(resumed.mission.world.elapsed_moves(), 300);
}

/// An exhausted disposable battery stays in the bag. Both failed actions
/// should explain their cause before and after confirmation and cost no time.
#[test]
fn disposable_cells_remain_visible_at_zero() {
    let mut run = start("light_disposable_cell", PickupMode::Automatic);
    run.replay("w;12").unwrap();
    check_screen(
        &run,
        &[
            ("300/300", "300/300"),
            ("충전 불가   U 방전", "Not rechargeable   U discharge"),
        ],
    );
    run.replay("u.").unwrap();
    for (key, outcome, ko, en) in [
        (
            'c',
            Outcome::NotRechargeable,
            "충전할 수 없는 배터리",
            "not rechargeable",
        ),
        (
            'u',
            Outcome::BatteryEmpty,
            "배터리가 비었습니다.",
            "The battery is empty.",
        ),
    ] {
        run.replay(&format!(";12{key}")).unwrap();
        check_screen(&run, &[(ko, en), ("0/300", "0/300")]);
        run.replay(".").unwrap();
        assert_eq!(run.mission.last, Some((outcome, 0)));
        check_screen(&run, &[(ko, en), ("0.00 s", "0.00 s")]);
    }
    run.replay("i").unwrap();
    check_screen(
        &run,
        &[("#12 0/300", "#12 0/300"), ("#13 300/300", "#13 300/300")],
    );
    assert_eq!(run.mission.world.elapsed_moves(), 200);
}

/// Walk two steps away, discharge, then return to the square adjacent to
/// the charger. Only the last charge should work and consume time.
#[test]
fn charger_range_and_full_battery_have_distinct_failures() {
    let mut run = start("light_battery_cell", PickupMode::Manual);
    run.replay(",5.,12.;12c.;12c").unwrap();
    let full = ("배터리가 가득 찼습니다.", "The battery is full.");
    check_screen(&run, &[full]);
    run.replay(".").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::BatteryFull, 0)));
    check_screen(&run, &[full]);
    run.replay("ss;12u40.;12").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::Discharged(40), 100)));
    check_screen(
        &run,
        &[("대피소 출발 지점에서 충전", "Charger at shelter start")],
    );
    run.replay("c").unwrap();
    let away = (
        "대피소 출발 지점 근처에서 충전하세요.",
        "Charge at or next to the shelter start.",
    );
    check_screen(&run, &[away]);
    run.replay(".").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::NoCharger, 0)));
    check_screen(&run, &[away]);
    run.replay("w;12c.").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::Charged(40), 100)));
}

/// The depot battery remains a separate mission objective. Its empty meter
/// must not prevent delivery when two optional cells are present in the world.
#[test]
fn empty_mission_battery_still_completes_the_route() {
    let mut run = start("light_battery_cell", PickupMode::Manual);
    let route = run.solution();
    let (before, after) = route.split_once(",1.").unwrap();
    run.replay(&format!("{before},1.i")).unwrap();
    check_screen(
        &run,
        &[
            ("중형 배터리 × 1", "Medium battery × 1"),
            ("#1 0/500", "#1 0/500"),
        ],
    );
    run.replay("i").unwrap();
    run.replay(after).unwrap();
    assert_eq!(run.mission.phase, Phase::Transmitted);
}

/// A timeout at the charger, death in combat and transmission all leave
/// carried cells inspectable. No finished checkpoint may reopen a power prompt.
#[test]
fn finished_missions_show_battery_levels_without_charge_controls() {
    let mut run = start("light_battery_cell", PickupMode::Automatic);
    let wait = ".".repeat(300);
    for (phase, ending) in [
        (Phase::TimedOut, wait.clone()),
        (Phase::Dead, format!("sssss{wait}")),
        (Phase::Transmitted, format!("s{}", run.solution())),
    ] {
        run.replay("rw;12c40.;12u").unwrap();
        let prompt = run.menu.clone();
        run.replay(&format!(";{ending};/battery.t12")).unwrap();
        assert_eq!(run.mission.phase, phase);
        let saved = checkpoint::encode(catalog(), &run).unwrap();
        let mut resumed = checkpoint::decode(&saved, catalog()).unwrap();
        for session in [&mut run, &mut resumed] {
            let menu = session.menu.clone();
            for key in ['c', 'u'] {
                assert!(session.key(key).is_err());
                assert_eq!(session.menu, menu);
            }
            check_screen(session, &[("> #12", "> #12"), ("40/100", "40/100")]);
            for language in [Language::Ko, Language::En] {
                let frame = View {
                    language,
                    color: false,
                }
                .frame(session, 80, 24);
                assert!(
                    !frame.contains(language.text("C 충전", "C charge")),
                    "{frame}"
                );
                assert!(
                    !frame.contains(language.text("U 방전", "U discharge")),
                    "{frame}"
                );
            }
            assert_eq!(checkpoint::encode(catalog(), session).unwrap(), saved);
        }
        resumed.menu = prompt;
        let invalid = checkpoint::encode(catalog(), &resumed).unwrap();
        assert!(checkpoint::decode(&invalid, catalog()).is_err());
    }
}
