//! Hand armor uses the ordinary item lists, equipment controls and saves.

use super::*;
use crate::mission::{PickupMode, ShelterKit};
use crt_core::{Outcome, Side, WeaponWear};

fn kit(pickup: PickupMode) -> Session<'static> {
    armor_kit(42, pickup)
}

fn armor_kit(seed: u64, pickup: PickupMode) -> Session<'static> {
    let data = catalog();
    Session::new(
        Mission::build_valley(
            data,
            seed,
            Some(Survivor::new(data)),
            None,
            pickup,
            ShelterKit::Armor,
            WeaponWear::Normal,
        )
        .unwrap(),
    )
}

fn pair(id: &str) -> Session<'static> {
    Session::new(
        Mission::valley(
            catalog(),
            42,
            Some(Survivor::new(catalog())),
            Some(id),
            PickupMode::Automatic,
        )
        .unwrap(),
    )
}

fn reload(run: &Session) -> Session<'static> {
    checkpoint::decode(&checkpoint::encode(catalog(), run).unwrap(), catalog()).unwrap()
}

/// Wear both pieces, move the shield and use the original torso shortcuts.
/// Gloves cover both hands equally, so changing sides preserves handling time.
#[test]
fn gloves_and_shield_share_the_inventory_with_torso_armor() {
    let mut run = kit(PickupMode::Automatic);
    run.replay(",12").unwrap();
    check_screen(
        &run,
        &[
            ("> #12", "> #12"),
            ("양손  피복률 95%", "Both hands  Cover 95%"),
            ("#12 한손 취급 1.12s", "#12 1H handling 1.12s"),
        ],
    );
    run.replay(",w;12e;13ei").unwrap();
    check_screen(
        &run,
        &[
            ("장갑 #12 양손 95%", "Gloves #12 Both hands 95%"),
            ("방패 #13 왼팔·왼손 90%", "Shield #13 L arm/hand 90%"),
            (";13[ 왼쪽  ;13] 오른쪽", ";13[ left  ;13] right"),
            ("손 부담  왼쪽 25  오른쪽 10", "Hand enc  L 25  R 10"),
            ("#15 양손 취급 2.85s", "#15 2H handling 2.85s"),
            ("Q 종료", "Q quit"),
        ],
    );
    for (cols, rows) in [(56, 22), (56, 23), (56, 24), (76, 25)] {
        assert_fits(&run, cols, rows);
    }
    run.replay(";13").unwrap();
    check_screen(
        &run,
        &[
            ("#13  왼팔·왼손  피복률 90%", "#13  L arm/hand  Cover 90%"),
            ("#13 한손 취급 2.60s", "#13 1H handling 2.60s"),
            ("버리기 ×1  2.50s", "Drop ×1  2.50s"),
            ("[ 왼쪽   ] 오른쪽", "[ left   ] right"),
        ],
    );
    run.replay("]").unwrap();
    assert_eq!(
        run.mission.last,
        Some((Outcome::ShieldSide(Side::Right), 250))
    );
    check_screen(
        &run,
        &[
            (
                "방패를 오른팔로 옮겼습니다.",
                "Shield moved to the right arm.",
            ),
            ("2.50 s", "2.50 s"),
        ],
    );
    run.replay("sdvdxi").unwrap();
    assert_eq!(run.mission.world.armor(), Some(Item::Kevlar));
    check_screen(
        &run,
        &[
            ("장갑 #12 양손 95%", "Gloves #12 Both hands 95%"),
            ("방패 #13 오른팔·오른손 90%", "Shield #13 R arm/hand 90%"),
            ("손 부담  왼쪽 10  오른쪽 25", "Hand enc  L 10  R 25"),
            ("#15 양손 취급 2.85s", "#15 2H handling 2.85s"),
        ],
    );
}

/// With the fencing glove on the right, switching the shield changes the
/// cheaper hand but not the sum. Match the previews against actual drops.
#[test]
fn moving_the_shield_changes_only_one_handed_handling() {
    let mut run = kit(PickupMode::Automatic);
    run.replay("w;14e;13e;12").unwrap();
    check_screen(
        &run,
        &[
            ("손 부담  왼쪽 15  오른쪽 4", "Hand enc  L 15  R 4"),
            ("#12 한손 취급 1.16s", "#12 1H handling 1.16s"),
            ("버리기 ×1  1.16s", "Drop ×1  1.16s"),
        ],
    );
    run.replay(";;15").unwrap();
    check_screen(&run, &[("#15 양손 취급 2.69s", "#15 2H handling 2.69s")]);
    run.replay(";;13];12").unwrap();
    check_screen(
        &run,
        &[
            ("손 부담  왼쪽 0  오른쪽 19", "Hand enc  L 0  R 19"),
            ("#12 한손 취급 1.12s", "#12 1H handling 1.12s"),
            ("버리기 ×1  1.12s", "Drop ×1  1.12s"),
        ],
    );
    run.replay(".").unwrap();
    assert_eq!(run.mission.last.unwrap().1, 112);
    run.replay(";15").unwrap();
    check_screen(
        &run,
        &[
            ("#15 양손 취급 2.69s", "#15 2H handling 2.69s"),
            ("버리기 ×1  2.69s", "Drop ×1  2.69s"),
        ],
    );
    run.replay(".").unwrap();
    assert_eq!(run.mission.last.unwrap().1, 269);
}

/// Resume a filtered shield selection, change sides, and reject a second
/// change to the same side for free. The saved commands must bind the id.
#[test]
fn shield_side_replays_with_the_selected_physical_copy() {
    let mut run = kit(PickupMode::Automatic);
    run.replay("w;13e;/shield.t13").unwrap();
    let mut resumed = reload(&run);
    check_screen(&resumed, &[("> #13", "> #13"), ("[ 왼쪽", "[ left")]);
    resumed.replay("]").unwrap();
    assert_eq!(resumed.commands(), "w;13e;13]");
    resumed = reload(&resumed);
    assert_eq!(resumed.mission.world.shield_side(), Some(Side::Right));
    let elapsed = resumed.mission.world.elapsed_moves();
    resumed.replay(";13]").unwrap();
    assert_eq!(resumed.mission.world.elapsed_moves(), elapsed);
    check_screen(
        &resumed,
        &[
            (
                "이미 그쪽에 방패를 찼습니다.",
                "Shield already on that side.",
            ),
            ("0.00 s", "0.00 s"),
        ],
    );
    resumed.replay(";13[").unwrap();
    assert_eq!(resumed.commands(), "w;13e;13];13[");
    let mut resumed = reload(&resumed);
    assert_eq!(resumed.mission.world.shield_side(), Some(Side::Left));
    resumed.replay(";13.").unwrap();
    assert_eq!(resumed.mission.world.shield_side(), None);
    assert_eq!(resumed.mission.last.unwrap().1, 250);
    resumed.replay("r").unwrap();
    assert_eq!(resumed.mission.world.shield_instance(), None);
    assert_eq!(resumed.commands(), "");
}

/// Both orders of equipping a restrictive shield and a two-handed weapon
/// should explain the conflict without charging time or replacing either item.
#[test]
fn shield_conflicts_are_visible_before_and_after_confirming() {
    let mut run = kit(PickupMode::Automatic);
    for (first, blocked) in [(13, 16), (16, 13), (13, 15)] {
        run.replay(&format!("rw;{first}e;{blocked}")).unwrap();
        let hint = if first == 13 {
            ("방패를 먼저 벗으세요.", "Remove your shield first.")
        } else {
            (
                "양손 무기를 먼저 넣으세요.",
                "Stow your two-handed weapon first.",
            )
        };
        check_screen(&run, &[("E 양손 무기·방패 충돌", "E hands busy"), hint]);
        let before = run.mission.world.elapsed_moves();
        run.replay("e").unwrap();
        assert_eq!(run.mission.last, Some((Outcome::HandsBusy, 0)));
        assert_eq!(run.mission.world.elapsed_moves(), before);
        assert!(run.mission.world.instance(first).unwrap().equipped);
        assert!(!run.mission.world.instance(blocked).unwrap().equipped);
        check_screen(
            &run,
            &[
                (
                    "양손이 필요해 방패와 함께 쓸 수 없습니다.",
                    "This shield blocks two-handed use.",
                ),
                ("0.00 s", "0.00 s"),
            ],
        );
    }
}

/// An arm-only targe can already be worn with a greatclub. When switching
/// to a restrictive shield, the weapon is what needs to be put away.
#[test]
fn swapping_a_targe_for_a_shield_names_the_blocking_weapon() {
    let mut run = kit(PickupMode::Automatic);
    let world = &mut run.mission.world;
    let north = world.player().neighbor(crt_core::Direction::North).unwrap();
    let targe = world
        .place_single_by_id(north, "shield_targe_wooden")
        .unwrap();
    run.replay(&format!("w;{targe}e;16e;13")).unwrap();
    check_screen(
        &run,
        &[(
            "양손 무기를 먼저 넣으세요.",
            "Stow your two-handed weapon first.",
        )],
    );
    run.key('e').unwrap();
    assert_eq!(run.mission.last, Some((Outcome::HandsBusy, 0)));
    assert_eq!(run.mission.world.shield_instance(), Some(targe));
    assert_eq!(run.mission.world.weapon_instance(), Some(16));
}

/// Without pockets, taking an item would equip it directly. Confirm that
/// the blocked ground item stays selectable and succeeds after a shield drop.
#[test]
fn manual_pickup_explains_when_the_hands_are_busy() {
    let mut run = kit(PickupMode::Manual);
    run.replay(",13.,16").unwrap();
    check_screen(
        &run,
        &[("> #16", "> #16"), ("양손 무기·방패 충돌", "Hands busy")],
    );
    run.replay(".").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::HandsBusy, 0)));
    run.replay(";13.,16.").unwrap();
    assert_eq!(run.mission.world.weapon_instance(), Some(16));
    run.replay(",13.").unwrap();
    assert_eq!(run.mission.last, Some((Outcome::HandsBusy, 0)));
    assert_eq!(run.mission.world.shield_instance(), None);
}

/// The optional supply pair also uses physical ids. Inspect the unselected
/// shield, try changing its side, then check an arm-only targe and a left glove.
#[test]
fn requested_pairs_keep_the_worn_id_and_real_coverage() {
    let mut run = pair("shield_wooden");
    run.replay("w;13ei").unwrap();
    check_screen(
        &run,
        &[
            ("#13  목제 방패 (왼쪽) × 2", "#13  wooden shield (left) × 2"),
            ("왼팔·왼손 90%", "L arm/hand 90%"),
        ],
    );
    run.replay(";12").unwrap();
    check_screen(
        &run,
        &[
            (
                "#12  한쪽 팔·손  피복률 90%",
                "#12  One arm/hand  Cover 90%",
            ),
            ("E 착용 후", "E to wear"),
        ],
    );
    for key in ['[', ']'] {
        assert!(run.key(key).is_err());
        assert_eq!(run.mission.world.shield_instance(), Some(13));
    }
    run.replay("e;12]i").unwrap();
    check_screen(
        &run,
        &[
            (
                "#12  목제 방패 (오른쪽) × 2",
                "#12  wooden shield (right) × 2",
            ),
            ("오른팔·오른손 90%", "R arm/hand 90%"),
        ],
    );
    let mut targe = pair("shield_targe_wooden");
    targe.replay("w;13e;13]i").unwrap();
    check_screen(
        &targe,
        &[
            ("오른팔 55%", "R arm 55%"),
            ("손 부담  왼쪽 0  오른쪽 0", "Hand enc  L 0  R 0"),
        ],
    );
    let mut glove = pair("gauntlet_fencing_l");
    glove.replay("w;12ei").unwrap();
    check_screen(
        &glove,
        &[
            ("왼손 100%", "L hand 100%"),
            ("손 부담  왼쪽 4  오른쪽 0", "Hand enc  L 4  R 0"),
        ],
    );
}

/// A finished save retains the worn side for inspection. The carried list
/// must no longer offer or accept the two shield commands.
#[test]
fn the_final_shield_side_is_read_only_after_reload() {
    let mut run = kit(PickupMode::Automatic);
    run.replay("w;13e;13]").unwrap();
    run.replay(&".".repeat(300)).unwrap();
    assert_eq!(run.mission.phase, Phase::TimedOut);
    run.replay(";13").unwrap();
    let mut resumed = reload(&run);
    let saved = resumed.commands().to_string();
    for key in ['[', ']'] {
        assert!(resumed.key(key).is_err());
        assert_eq!(resumed.mission.world.shield_side(), Some(Side::Right));
        assert_eq!(resumed.commands(), saved);
    }
    check_screen(
        &resumed,
        &[(
            "#13  오른팔·오른손  피복률 90%",
            "#13  R arm/hand  Cover 90%",
        )],
    );
    for language in [Language::Ko, Language::En] {
        let view = View {
            language,
            color: false,
        };
        let frame = view.frame(&resumed, 56, 21);
        assert!(
            !frame.contains(language.text("[ 왼쪽", "[ left")),
            "{frame}"
        );
    }
}

/// Save with the shield selected, switch arms in both sessions, then compare
/// a run wearing the extra armor with the normal manual and automatic routes.
#[test]
#[ignore = "extended release check for 1024 manual and automatic armor kit missions"]
fn hand_armor_seed_sweep() {
    for seed in 0..1024 {
        let mut run = armor_kit(seed, PickupMode::Manual);
        let route = run.solution();
        run.replay(",14.,13.,5.;13").unwrap();
        let mut resumed = reload(&run);
        for session in [&mut run, &mut resumed] {
            assert_eq!(session.menu.id, Some(13), "seed {seed}");
            assert_eq!(session.mission.world.shield_side(), Some(Side::Left));
            session.key(']').unwrap();
            assert_eq!(
                session.mission.last,
                Some((Outcome::ShieldSide(Side::Right), 250))
            );
            let world = &session.mission.world;
            assert_eq!(world.gloves_instance(), Some(14));
            assert_eq!(world.shield_instance(), Some(13));
            assert_eq!(world.armor_instance(), Some(5));
            assert_eq!(world.shield_side(), Some(Side::Right));
            assert_eq!(world.hand_encumbrance(Side::Left), 0);
            assert_eq!(world.hand_encumbrance(Side::Right), 19);
        }
        assert_eq!(
            crate::report(&run.mission),
            crate::report(&resumed.mission),
            "seed {seed}"
        );

        // We already put on the jacket. Pick up the bat and walk the same route.
        run.replay(",2.").unwrap();
        assert!(run.mission.world.bat_equipped(), "seed {seed}");
        run.replay(route.strip_prefix(",2.,5.").unwrap()).unwrap();
        assert_eq!(
            run.mission.phase,
            Phase::Transmitted,
            "equipped seed {seed}"
        );

        resumed.key('r').unwrap();
        assert_eq!(resumed.mission.world.shield_side(), None);
        assert_eq!(resumed.mission.world.gloves_instance(), None);
        assert_eq!(resumed.solution(), route);
        resumed.replay(&route).unwrap();
        assert_eq!(
            resumed.mission.phase,
            Phase::Transmitted,
            "manual seed {seed}"
        );

        let mut automatic = armor_kit(seed, PickupMode::Automatic);
        automatic.replay(&automatic.solution()).unwrap();
        assert_eq!(
            automatic.mission.phase,
            Phase::Transmitted,
            "automatic seed {seed}"
        );
    }
}
