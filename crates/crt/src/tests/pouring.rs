//! Liquid transfers use the same two item lists as pickups and drops.

use super::*;
use crate::mission::PickupMode;
use crt_core::{Direction, Outcome};

fn water_kit() -> Session<'static> {
    Session::new(
        Mission::water_kit(catalog(), 42, Survivor::new(catalog()), PickupMode::Manual).unwrap(),
    )
}

fn reload(run: &Session) -> Session<'static> {
    checkpoint::decode(&checkpoint::encode(catalog(), run).unwrap(), catalog()).unwrap()
}

/// Vary shelter orientation and cabin loot. Both vessels must stay within
/// reach after a restart, and the generated relay route must still work.
#[test]
#[ignore = "extended release check for 1024 water kit missions"]
fn water_kit_seed_sweep() {
    for seed in 0..1024 {
        let mission = Mission::water_kit(
            catalog(),
            seed,
            Survivor::new(catalog()),
            PickupMode::Manual,
        )
        .unwrap();
        let mut run = Session::new(mission);
        run.replay(&run.solution()).unwrap();
        assert_eq!(run.mission.phase, Phase::Transmitted, "seed {seed}");
        run.replay("r,12f13.,12f1").unwrap();
        let mut resumed = reload(&run);
        for session in [&mut run, &mut resumed] {
            session.replay("3.,5.,13.;13.,13.").unwrap();
            let world = &session.mission.world;
            assert_eq!(world.contents(12), None, "seed {seed}");
            assert_eq!(world.contents(13).unwrap().charges, 2);
            assert_eq!(world.load().volume_ml, 550);
            assert_eq!(world.elapsed_moves(), 627);
        }
        assert_eq!(
            crate::report(&run.mission),
            crate::report(&resumed.mission),
            "seed {seed}"
        );
    }
}

fn check_screen(run: &Session, labels: &[(&str, &str)]) {
    for (cols, rows) in [(56, 21), (80, 24)] {
        assert_fits(run, cols, rows);
        for language in [Language::Ko, Language::En] {
            let frame = View {
                language,
                color: false,
            }
            .frame(run, cols, rows);
            for &(ko, en) in labels {
                assert!(frame.contains(language.text(ko, en)), "{frame}");
            }
        }
    }
}

/// The water has its own number but is handled through its bottle. Check
/// both lists at minimum size and cancel without recording a transfer.
#[test]
fn filled_bottle_shows_its_contents_and_cancel_is_free() {
    let mut run = water_kit();
    let initial = crate::report(&run.mission);
    run.replay(",12").unwrap();
    check_screen(
        &run,
        &[
            ("플라스틱 병", "plastic bottle"),
            ("#14 깨끗한 물 ×2", "#14 clean water ×2"),
            ("500/500ml", "500/500ml"),
            ("F 따르기 250ml", "F pour 250ml"),
        ],
    );
    run.replay("f").unwrap();
    check_screen(
        &run,
        &[
            ("받을 용기", "POUR INTO"),
            ("> #13", "> #13"),
            ("수액 주머니", "IV bag"),
            ("비어 있음   0/500ml", "Empty   0/500ml"),
            ("출발 용기 #12", "From #12"),
            ("#14 깨끗한 물 ×2", "#14 clean water ×2"),
            ("따르기 ×1  1.00s", "Pour ×1  1.00s"),
            ("Esc 취소", "Esc cancel"),
        ],
    );
    for key in ['d', '*', 'e', 'f'] {
        assert!(run.key(key).is_err());
    }
    run.replay(",").unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), "");
    assert_eq!(crate::report(&run.mission), initial);
    run.replay(",13").unwrap();
    assert!(run.key('f').is_err());
    assert_eq!(run.menu.pour_from, None);
}

/// Pick a carried source and a ground destination through different
/// filters. Reopen a checkpoint in each selector and reverse the pour.
#[test]
fn pouring_resumes_with_the_right_source_and_destination() {
    let mut run = water_kit();
    run.replay(",5.,12.;/water_clean.f/iv ").unwrap();
    run = reload(&run);
    assert_eq!(run.menu.pour_from, Some(12));
    run.replay("bag..").unwrap();
    assert_eq!(run.commands(), ",5.,12.;12f13.");
    let first = run.mission.world.contents(13).unwrap();
    assert_eq!(first.charges, 1);
    assert_ne!(first.id, 14);
    assert_eq!(run.mission.world.contents(12).unwrap().id, 14);
    run.replay(";12f1").unwrap();
    run = reload(&run);
    run.replay("3.").unwrap();
    assert!(run.mission.world.contents(12).is_none());
    assert_eq!(run.mission.world.contents(13).unwrap().id, first.id);
    assert_eq!(run.mission.world.contents(13).unwrap().charges, 2);
    run.replay(",13f12.").unwrap();
    assert_eq!(run.commands(), ",5.,12.;12f13.;12f13.,13f12.");
    assert_eq!(run.mission.world.elapsed_moves(), 500);
    assert_eq!(
        crate::report(&reload(&run).mission),
        crate::report(&run.mission)
    );
    run.replay("r").unwrap();
    assert_eq!(
        crate::report(&run.mission),
        crate::report(&water_kit().mission)
    );
}

/// A full IV bag and the rigid bottle would take 1,050 ml in a 1 L
/// jacket. Put down the bottle to free room and try the same pour again.
#[test]
fn pouring_into_a_carried_bag_checks_storage_before_spending_time() {
    let mut run = water_kit();
    run.replay(",5.,12.,13.;12f13.").unwrap();
    assert_eq!(run.mission.world.load().volume_ml, 800);
    run.replay(";12f13").unwrap();
    check_screen(
        &run,
        &[
            ("250/500ml", "250/500ml"),
            ("따르기 ×1  수납 불가", "Pour ×1  No room"),
        ],
    );
    run.replay(".").unwrap();
    run = reload(&run);
    assert_eq!(run.mission.last, Some((Outcome::NoStorage, 0)));
    assert_eq!(run.mission.world.elapsed_moves(), 400);
    run.replay(";12.,12f13.").unwrap();
    assert_eq!(run.mission.world.load().volume_ml, 550);
    let full = run.mission.world.contents(13).unwrap();
    assert_eq!(full.charges, 2);
    run.replay(";13.,13.").unwrap();
    assert_eq!(run.mission.world.contents(13), Some(full));
    assert_eq!(run.mission.world.load().volume_ml, 550);
}

/// Compare carried water before and after pouring. The inventory must
/// distinguish a missing bag from an empty one and keep the menu shortcuts.
#[test]
fn inventory_shows_only_carried_water_and_keeps_shortcuts() {
    let mut run = water_kit();
    for (keys, bottle, bag) in [
        ("i", "—", "—"),
        ("i,5.,13.i", "—", "0ml"),
        ("i,12f13.i", "—", "250ml"),
        ("i,12.i", "250ml", "250ml"),
        ("i;13f12.i", "500ml", "0ml"),
        ("i;12.i", "—", "0ml"),
    ] {
        run.replay(keys).unwrap();
        check_screen(
            &run,
            &[
                (
                    &format!("플라스틱 병 {bottle}"),
                    &format!("plastic bottle {bottle}"),
                ),
                (&format!("수액 주머니 {bag}"), &format!("IV bag {bag}")),
                (", 주변  ; 소지품", ", nearby  ; items"),
                ("Q 종료", "Q quit"),
            ],
        );
        assert_fits(&run, 56, 22);
        assert_fits(&run, 56, 23);
    }
}

/// Even a correctly checksummed checkpoint must not turn an empty or
/// out-of-reach item into a source by changing the menu alone.
#[test]
fn saved_pour_sources_must_belong_to_the_original_list() {
    let mut run = water_kit();
    run.replay(",12f").unwrap();
    for (mode, source) in [(Mode::Nearby, 13), (Mode::Carried, 12), (Mode::Nearby, 14)] {
        run.mode = mode;
        run.menu.pour_from = Some(source);
        let bytes = checkpoint::encode(catalog(), &run).unwrap();
        assert!(checkpoint::decode(&bytes, catalog()).is_err());
    }
}

/// Move away from the only other vessel. An empty destination list must
/// not let an explicit item number bypass the reach check.
#[test]
fn pouring_does_not_reach_distant_containers() {
    let mut run = water_kit();
    run.replay(",5.,12.s;12f").unwrap();
    check_screen(
        &run,
        &[
            (
                "가까이에 받을 용기가 없습니다.",
                "No suitable container in reach.",
            ),
            ("Esc 취소", "Esc cancel"),
        ],
    );
    run.replay("13").unwrap();
    assert!(run.key('.').is_err());
    run.replay(";").unwrap();
    assert_eq!(run.mode, Mode::Move);
    assert_eq!(run.commands(), ",5.,12.s");
    assert_eq!(run.mission.world.contents(12).unwrap().charges, 2);
}

/// With two reachable targets on different lists, scroll across both
/// and confirm that the selected physical id survives a sort.
#[test]
fn pour_targets_include_both_carried_and_adjacent_containers() {
    let mut run = water_kit();
    let world = &mut run.mission.world;
    let east = world.player().neighbor(Direction::East).unwrap();
    world.place_item_by_id(east, "bottle_plastic", 1).unwrap();
    run.replay(",5.,13.,12f").unwrap();
    let rows = run.menu.rows(&run.mission.world, run.mode);
    assert_eq!(rows.iter().map(|it| it.id).collect::<Vec<_>>(), [13, 15]);
    assert!(rows[0].position.is_none());
    assert_eq!(rows[1].position, Some(east));
    run.replay("w").unwrap();
    assert_eq!(run.menu.id, Some(15));
    run.replay("s").unwrap();
    assert_eq!(run.menu.id, Some(13));
    run.replay("stt.").unwrap();
    assert_eq!(run.mission.world.contents(15).unwrap().charges, 1);
    assert!(run.mission.world.contents(13).is_none());
}
