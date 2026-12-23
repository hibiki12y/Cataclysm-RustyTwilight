use super::*;

fn flags(names: &'static [&'static str]) -> Build {
    Build::from_flags(|f| names.contains(&f))
}

/// The multiplier of BN from accuracy alone, at the points of its four
/// bands and on their limits. Pure function, no world.
#[test]
fn accuracy_curve_follows_bn() {
    for (goodhit, expected) in [
        (0.0, 1.5),
        (0.2, 1.5),
        (0.35, 1.766 - 0.35 * 4.0 / 3.0),
        (0.5, 1.766 - 0.5 * 4.0 / 3.0),
        (0.65, 0.95),
        (0.8, 0.8),
        (0.9, 0.4),
        (0.999, 0.01),
    ] {
        assert!((severity(goodhit) - expected).abs() < 1e-5, "{goodhit}");
    }
}

/// Stats and skill narrow the spread only when the shooter is at full
/// stamina (BN divides integers), but the critical bonus stays. Weak stats
/// never raise the spread above 0.9.
#[test]
fn marksman_from_stats_skill_and_stamina() {
    for (attributes, skill, rested, variance, bonus) in [
        (16, 0, true, 0.9, 0.0),
        (24, 4, true, 0.05, 1.0),
        (24, 4, false, 0.9, 1.0),
        (8, 0, true, 0.9, 0.0),
    ] {
        let by = Marksman::survivor(attributes, skill, rested, true);
        assert!((by.variance - variance).abs() < 1e-9, "{by:?}");
        assert!((by.bonus - bonus).abs() < 1e-9, "{by:?}");
    }
}

/// Without skill the best factor is 1.5 on every part; skill and stats add
/// up to 2.0 on a head, 1.5 on a torso and 1.25 on a limb. Each case grades a
/// perfect hit many times so that all parts occur.
#[test]
fn only_skill_or_stats_exceed_the_accuracy_factor() {
    let plain = Marksman::survivor(16, 0, true, true);
    let skilled = Marksman::survivor(24, 4, false, true);
    let mut rng = Random(1);
    for _ in 0..500 {
        let normal = grade(0.0, &plain, &flags(&[]), &mut rng);
        assert_eq!(
            normal.severity,
            if normal.part.is_limb() { 1.25 } else { 1.5 }
        );
        let strong = grade(0.0, &skilled, &flags(&[]), &mut rng);
        let cap = match strong.part {
            BodyPart::Head => 2.0,
            BodyPart::Torso => 1.5,
            _ => 1.25,
        };
        assert_eq!(strong.severity, cap);
    }
}

trait Limb {
    fn is_limb(self) -> bool;
}

impl Limb for BodyPart {
    fn is_limb(self) -> bool {
        !matches!(self, BodyPart::Head | BodyPart::Torso)
    }
}

/// The critical bonus grows from 0 at 0.2 to skill plus stats at 0, before
/// the part caps (bonus 1.0 here).
#[test]
fn critical_bonus_grows_toward_a_perfect_hit() {
    let by = Marksman::survivor(24, 4, true, true);
    let wide = Build {
        head: None,
        head_cap: 9.0,
        torso_cap: 9.0,
        limb_cap: 9.0,
    };
    for (goodhit, expected) in [
        (0.0, 2.5),
        (0.1, 2.0),
        (0.2, 1.5),
        (0.21, 1.766 - 0.21 * 4.0 / 3.0),
    ] {
        let got = grade(goodhit, &by, &wide, &mut Random(3)).severity;
        assert!((got - expected).abs() < 1e-9, "{goodhit}: {got}");
    }
}

/// NO_RANGED_CRIT: no bonus and at most 1.1 on every part, still critical.
#[test]
fn no_ranged_crit_caps_at_eleven_tenths() {
    let by = Marksman::survivor(24, 4, true, false);
    let mut rng = Random(5);
    for _ in 0..200 {
        let got = grade(0.0, &by, &flags(&[]), &mut rng);
        assert_eq!((got.severity, got.critical), (1.1, true), "{:?}", got.part);
    }
}

/// Each monster flag of the caps, and their priority.
#[test]
fn flags_change_the_part_caps() {
    let cap = |names: &'static [&'static str], part| flags(names).cap(part);
    use BodyPart::{ArmL, Head, Torso};
    assert_eq!(cap(&[], Head), 2.0);
    assert_eq!(cap(&["NO_HEAD_BONUS_CRIT", "HEAD_BONUS_CRIT_2"], Head), 1.5);
    assert_eq!(cap(&["HEAD_BONUS_CRIT_1", "HEAD_BONUS_CRIT_2"], Head), 2.5);
    assert_eq!(cap(&["HEAD_BONUS_CRIT_2"], Head), 3.0);
    for (name, limit) in [
        (["PROJECTILE_RESISTANT_1"], 1.1),
        (["PROJECTILE_RESISTANT_2"], 0.8),
        (["PROJECTILE_RESISTANT_3"], 0.5),
        (["PROJECTILE_RESISTANT_4"], 0.2),
    ] {
        let build = Build::from_flags(|f| name.contains(&f));
        assert_eq!(
            (build.cap(Torso), build.cap(ArmL), build.cap(Head)),
            (limit, limit, 2.0)
        );
    }
    assert_eq!(cap(&["TORSO_BONUS_CRIT_1"], Torso), 1.75);
    assert_eq!(
        cap(&["TORSO_BONUS_CRIT_1", "TORSO_BONUS_CRIT_2"], Torso),
        2.0
    );
    assert_eq!(cap(&["TORSO_BONUS_CRIT_2"], ArmL), 1.25);
}

/// BN measured these shares (A, 20,000 shots each): NOHEAD never gives the
/// head, a small head only shrinks the zone, and a worse hit reaches the
/// limbs more often. 200,000 draws, tolerance half a point.
#[test]
fn body_parts_follow_the_bn_shares() {
    for (names, goodhit, head, torso) in [
        (&[][..], 0.0, 11.11, 56.67),
        (&["NOHEAD"], 0.0, 0.0, 67.78),
        (&["SMALL_HEAD"], 0.0, 8.89, 58.89),
        (&["TINY_HEAD"], 0.0, 5.56, 62.22),
        (&[], 0.5, 11.11, 48.33),
        (&[], 0.9, 5.56, 38.33),
    ] {
        let build = Build::from_flags(|f| names.contains(&f));
        let mut rng = Random(7);
        let (mut heads, mut torsos) = (0u32, 0u32);
        for _ in 0..200_000 {
            match location(goodhit, 0.9, build.head, &mut rng) {
                BodyPart::Head => heads += 1,
                BodyPart::Torso => torsos += 1,
                _ => {}
            }
        }
        let share = |n| f64::from(n) / 2000.0;
        assert!((share(heads) - head).abs() < 0.5, "{names:?} {goodhit}");
        assert!((share(torsos) - torso).abs() < 0.5, "{names:?} {goodhit}");
    }
}

/// The carcass limit starts above 1.25 times the health and uses the damage
/// before rounding: 16 damage at 0.4 on 5 health is 6.4, limited.
#[test]
fn intact_limits_only_above_the_ratio() {
    for (total, hp, expected) in [
        (37.5, 10, Some(10.0 / 37.5)),
        (37.5, 30, None),
        (37.5, 29, Some(29.0 / 37.5)),
        (6.4, 5, Some(5.0 / 6.4)),
        (6.0, 5, None),
    ] {
        match (intact(total, hp), expected) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9, "{total} {hp}"),
            (a, b) => assert_eq!(a, b, "{total} {hp}"),
        }
    }
}

/// Monster shots must keep their parts and draws after the move of the
/// location rule. The oracle is the earlier function of monster shots,
/// copied here unchanged.
#[test]
fn monster_location_stream_is_unchanged() {
    fn old(error: f64, rng: &mut Random) -> BodyPart {
        let hit = (error + rng.uniform() * 1.8 - 0.9).abs();
        if hit <= 0.1 {
            return BodyPart::Head;
        }
        if hit <= 0.2
            || (if hit <= 0.5 {
                rng.below(5) != 0
            } else if hit <= 0.8 {
                rng.below(2) == 0
            } else {
                rng.below(5) == 0
            })
        {
            return BodyPart::Torso;
        }
        [
            BodyPart::LegL,
            BodyPart::LegR,
            BodyPart::ArmL,
            BodyPart::ArmR,
        ][rng.below(4) as usize]
    }
    let (mut before, mut after) = (Random(42), Random(42));
    for error in [0.0, 0.3, 0.6, 0.9] {
        for _ in 0..2000 {
            assert_eq!(
                old(error, &mut before),
                location(error, 0.9, Some(0.1), &mut after)
            );
        }
    }
    assert_eq!(before, after);
}

/// Acceptance 2 on the shipped data: 92 of 631 monsters have no head after
/// inheritance, among them mon_blob and a drone that only inherits the flag;
/// a zombie has one. A CRT_EXPANSION round inherits NOGIB from another.
#[test]
fn shipped_data_keeps_its_heads_and_nogib_rounds() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let data = crate::Catalog::load(&root.join("data/json")).unwrap();
    let headless = |d: &crate::MonsterDefinition| {
        Build::from_flags(|f| d.flags.contains(f)).head.is_none()
    };
    let all = data.monster_definitions();
    assert_eq!(all.len(), 631);
    assert_eq!(all.filter(|d| headless(d)).count(), 92);
    for (id, without) in [("mon_blob", true), ("mon_zombie", false)] {
        assert_eq!(headless(data.monster_definition(id).unwrap()), without, "{id}");
    }
    let ammo = root.join("data/mods/CRT_EXPANSION/items/crt_ammo.json");
    let rounds = crate::Catalog::from_json(&std::fs::read_to_string(ammo).unwrap()).unwrap();
    for id in ["crt_pellet", "crt_hp_pellet"] {
        let item = rounds.item_kind(id).unwrap();
        assert!(rounds.ammo_stats(item).unwrap().effects.grading().0, "{id}");
    }
}
