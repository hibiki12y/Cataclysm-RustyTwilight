//! The arithmetic of BN's mood triggers and of monsters that heal. Nothing
//! here reads the world.

use crate::BodyPart;
use std::cmp::Ordering;

/// The range of a mood that is between two clamps. BN clamps after each action
/// only, so a save can hold a little more than 100.
pub(super) const LIMIT: i32 = 1000;

pub(super) fn bounded(value: i32) -> i32 {
    value.clamp(-LIMIT, LIMIT)
}

/// The range that `monster::process_triggers` leaves.
pub(super) fn calm(value: i32) -> i32 {
    value.clamp(-100, 100)
}

/// `monster::apply_damage` with integer division.
pub(super) fn hurt_amount(damage: u32) -> i32 {
    i32::try_from(damage / 3)
        .unwrap_or(LIMIT)
        .min(LIMIT)
        .saturating_add(1)
}

/// PLAYER_WEAK, for a survivor at this `Character::hp_percentage`.
pub(super) fn weak_amount(percent: u32) -> Option<i32> {
    (percent <= 70).then(|| 10 - percent as i32 / 10)
}

/// `Character::hp_percentage`: head and torso count more. BN also has eyes,
/// mouth, hands and feet, whose own pools of the size of the others never take
/// damage here.
pub(super) fn hp_percentage(parts: impl Iterator<Item = (BodyPart, u16, u16)>) -> u32 {
    let (mut now, mut most) = (0, 0);
    for (part, hp, max) in parts {
        let (weight, spare) = match part {
            BodyPart::Head => (4, 6),
            BodyPart::Torso => (3, 0),
            _ => (1, 0),
        };
        now += weight * u32::from(hp) + spare * u32::from(max);
        most += (weight + spare) * u32::from(max);
    }
    100 * now / most.max(1)
}

pub(super) fn step_towards(value: i32, rest: i32) -> i32 {
    match value.cmp(&rest) {
        Ordering::Less => value + 1,
        Ordering::Greater => value - 1,
        Ordering::Equal => value,
    }
}

/// The anger part of `monster::batch_turns`: the anger after an absence and
/// the seconds that are left for healing.
pub(super) fn cool_down(anger: i32, rest: i32, seconds: u64) -> (i32, u64) {
    let (mut anger, mut n) = (i64::from(anger), i64::try_from(seconds).unwrap_or(i64::MAX));
    let rest = i64::from(rest);
    if (anger - rest).abs() > 15 {
        let by = (n / 4).min((anger - rest).abs() - 15);
        n -= by * 4;
        anger += if anger < rest { by } else { -by };
    }
    let gap = (anger - rest).abs();
    if anger > rest {
        anger -= (n / 8 + i64::from(n % 8 != 0)).min(gap);
    } else {
        anger += (n / 8).min(gap);
    }
    (anger as i32, n as u64)
}

/// The multiplier of one effect in thousandths.
pub(super) fn factor(base: i32, scaling: i32, intensity: u8) -> i64 {
    1000 + i64::from(base) + (i64::from(intensity) - 1) * i64::from(scaling)
}

/// BN rounds after every effect, halves away from zero.
pub(super) fn healing(per_second: u16, factors: impl Iterator<Item = i64>) -> u16 {
    factors.fold(per_second, |amount, factor| {
        let scaled = i64::from(amount)
            .saturating_mul(factor.max(0))
            .saturating_add(500)
            / 1000;
        u16::try_from(scaled).unwrap_or(u16::MAX)
    })
}

/// `regenerates_in_dark` on a square with this light.
pub(super) fn dark_healing(light: u8, missing: u16) -> u16 {
    if light >= 11 {
        return 0;
    }
    (110 - 10 * u16::from(light)).min(missing).min(50)
}

/// The level of `onfire` while this many whole seconds of fire are left.
pub(super) fn fire_level(seconds: u64) -> u8 {
    (seconds.saturating_sub(1) / 5 + 1).min(3) as u8
}

/// The level of `corroding` once the second has passed.
pub(super) fn acid_level(seconds: u32) -> u8 {
    (seconds.saturating_sub(1) / 5 + 1).min(5) as u8
}

/// The healing of an absence as health per so many seconds.
pub(super) fn away_rate(per_second: u16, revives: bool, living: bool) -> (u64, u64) {
    if per_second > 0 {
        (u64::from(per_second), 1)
    } else if revives {
        (1, 3600)
    } else if living {
        (1, 14400)
    } else {
        (0, 1)
    }
}

/// Weather of BN whose `sun_intensity` is none.
/// BN's `power_rating` of a monster: its size from tiny 0 to huge 4, less
/// one, and 2 more for a machine.
pub(super) fn monster_power(size_penalty: i16, electronic: bool) -> i8 {
    let size = match size_penalty {
        30 => 0,
        15 => 1,
        0 => 2,
        -10 => 3,
        _ => 4,
    };
    size - 1 + if electronic { 2 } else { 0 }
}

/// BN's `rate_target` of a target that is seen. A monster with
/// PRIORITIZE_TARGETS divides the distance by the target's power.
pub(super) fn rating(distance: u16, power: Option<i8>) -> f32 {
    match power {
        _ if distance == 0 => f32::MAX,
        None => f32::from(distance),
        Some(power) if power > 0 => f32::from(distance) / f32::from(power),
        Some(_) => f32::MAX,
    }
}

pub(super) fn hides_sun(weather: &str) -> bool {
    matches!(
        weather,
        "heavy_rain" | "thunder" | "lightning" | "acid_rain" | "snowstorm"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Compare each formula with numbers that are worked out from BN's source.
    #[test]
    fn the_formulas_of_bn() {
        assert_eq!(
            [1, 2, 3, 10, 15].map(hurt_amount),
            [1, 1, 2, 4, 6],
            "1 + damage/3"
        );
        assert_eq!(
            [71, 70, 50, 9].map(weak_amount),
            [None, Some(3), Some(5), Some(10)]
        );
        assert_eq!(
            [(50, 0, 100), (50, 0, 200), (50, 0, 400), (-30, 20, 300)]
                .map(|(a, r, n)| cool_down(a, r, n).0),
            [25, 7, 0, 20]
        );
        assert_eq!(
            [1, 2, 3].map(|i| healing(50, [factor(-300, -150, i)].into_iter())),
            [35, 28, 20]
        );
        // Molerat on fire and corroding: 10*0.7 = 7, then 7*0.6 = 4.2.
        assert_eq!(healing(10, [700, 600].into_iter()), 4);
        assert_eq!(healing(10, [-5].into_iter()), 0);
        assert_eq!(
            [11, 10, 8, 6, 0].map(|light| dark_healing(light, 100)),
            [0, 10, 30, 50, 50]
        );
        assert_eq!(dark_healing(0, 2), 2);
        assert_eq!([0, 1, 5, 6, 11, 50].map(fire_level), [1, 1, 1, 2, 3, 3]);
        assert_eq!([1, 5, 6, 40].map(acid_level), [1, 1, 2, 5]);
        // Values that a mod may write stay inside the integers.
        assert_eq!(step_towards(-1, i32::MAX), 0);
        assert_eq!(step_towards(i32::MAX, i32::MIN), i32::MAX - 1);
        assert_eq!(
            healing(50, [factor(i32::MAX, i32::MAX, 3)].into_iter()),
            u16::MAX
        );
        assert_eq!(healing(50, [factor(i32::MIN, i32::MIN, 3)].into_iter()), 0);
    }
}
