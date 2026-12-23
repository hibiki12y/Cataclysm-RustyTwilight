//! The numbers of one blast that need no world, calculated from BN.
use super::*;

/// The passes over a square fall by a fifth of the power, and the remainder
/// of BN's single precision decides how many there are.
#[test]
fn passes_fall_by_a_fifth() {
    assert_eq!(passes(100, Share::Full), [100, 80, 60, 40, 20]);
    assert_eq!(passes(100, Share::Half), [50, 30, 10]);
    assert_eq!(passes(70, Share::Full), [70, 56, 42, 28, 14]);
    assert_eq!(passes(70, Share::Half), [35, 21, 7]);
    assert_eq!(passes(16, Share::Full), [16, 12, 9, 6, 3, 0]);
    assert_eq!(passes(5, Share::Half), [2, 1, 0]);
    assert!(passes(50, Share::None).is_empty());
    assert_eq!(share(5, 2), Share::Full);
    assert_eq!(share(5, 3), Share::Half);
    assert_eq!(share(2, 3), Share::None);
}

/// The distance raises the resistance of a tile, and items lose power in
/// single precision, which integers get wrong at 79 and 39.
#[test]
fn distance_shares() {
    assert!(resist_factor(6, 1, 0.0).abs() < 1e-6);
    assert!((resist_factor(6, 3, 0.0) - 1.0 / 3.0).abs() < 1e-6);
    assert!((resist_factor(6, 3, 0.3) - 1.0 / 30.0).abs() < 1e-6);
    assert!((resist_factor(2, 2, 0.0) - 0.5).abs() < 1e-6);
    let items = |power, radius: u16| -> Vec<u16> {
        (0..=radius).map(|d| item_power(power, radius, d)).collect()
    };
    assert_eq!(items(100, 6), [100, 83, 66, 50, 33, 16, 0]);
    assert_eq!(items(120, 6), [120, 100, 79, 60, 39, 20, 0]);
    assert_eq!(items(70, 2), [70, 35, 0]);
    assert!(smoke_stays(6, 3) && !smoke_stays(6, 4) && !smoke_stays(2, 2));
    assert_eq!([5, 11, 31].map(fire_level), [1, 2, 3]);
    assert!(sets_off(30, 30) && !sets_off(29, 30) && !sets_off(3000, 0));
}

fn item(chip: u32, per_quarter: Option<u64>) -> Durability {
    Durability {
        chip,
        wear: 0,
        limit: 4000,
        revives: false,
        per_quarter,
    }
}

/// The largest force and roll that BN compares. The roll is inclusive for a
/// pack, and a type without a damage range never breaks.
#[test]
fn what_a_blast_destroys() {
    // A rag: cotton, threshold 62, one charge per 250 ml.
    let rag = item(6, Some(1));
    assert_eq!(fate(100, &rag, 0.1532), Fate::Destroyed);
    assert_eq!(fate(100, &rag, 0.1533), Fate::Kept);
    assert_eq!(fate(61, &rag, 0.0), Fate::Kept);
    // roll * 62 == 9.5 * 1 is inclusive.
    assert_eq!(fate(100, &rag, 9.5 / 62.0), Fate::Destroyed);
    let none = Durability {
        limit: 0,
        ..item(2, Some(50))
    };
    assert_eq!(fate(3000, &none, 0.0), Fate::Kept);
    // A hammer of threshold 70: c = (3000 - 70) / 4, destroyed above 70 / c.
    let hammer = item(10, None);
    assert_eq!(fate(3000, &hammer, 0.096), Fate::Destroyed);
    assert_eq!(fate(3000, &hammer, 0.095), Fate::Kept);
    // Plastic at 400: 1 - 62 / 84.5.
    let drive = item(6, None);
    assert_eq!(fate(200, &drive, 1.0), Fate::Kept);
    assert_eq!(fate(400, &drive, 0.74), Fate::Destroyed);
    assert_eq!(fate(400, &drive, 0.73), Fate::Kept);
}

/// Wear lowers the threshold and reinforcement raises it.
#[test]
fn wear_changes_the_threshold() {
    let chance = |wear: i64| {
        let worn = Durability {
            wear,
            ..item(6, None)
        };
        let lost = (0..10_000)
            .filter(|&n| fate(400, &worn, f64::from(n) / 10_000.0) == Fate::Destroyed)
            .count();
        lost as f64 / 10_000.0
    };
    for (wear, odds) in [(0, 0.266), (4000, 0.349), (-1000, 0.245), (2000, 0.308)] {
        assert!((chance(wear) - odds).abs() < 0.002, "{wear}: {}", chance(wear));
    }
}

/// A body that can rise is pulped from its chip resistance alone: flesh at 66
/// with 1 - 2 / 16, plastic with 1 - 6 / 15.
#[test]
fn bodies_are_pulped() {
    let body = |chip| Durability {
        revives: true,
        ..item(chip, None)
    };
    let odds = |chip, force| {
        (0..1600)
            .filter(|&n| fate(force, &body(chip), f64::from(n) / 1600.0) != Fate::Kept)
            .count() as f64
            / 1600.0
    };
    assert!((odds(2, 66) - 0.875).abs() < 0.002);
    assert!((odds(6, 66) - 0.6).abs() < 0.002);
    assert_eq!(odds(2, 10), 0.0);
}
