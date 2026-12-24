//! The pure rules of sleep: how soft a square is, whether the survivor can
//! fall asleep there, what wakes them and how warm the bed is. No `World`.

use crate::random::Random;

/// BN `comfort_level`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comfort {
    Uncomfortable,
    Neutral,
    Slight,
    Comfortable,
    Very,
}

impl Comfort {
    pub fn of(sum: i32) -> Self {
        match sum {
            10.. => Self::Very,
            5.. => Self::Comfortable,
            3.. => Self::Slight,
            0.. => Self::Neutral,
            _ => Self::Uncomfortable,
        }
    }

    /// The level counts for the chance to sleep, not the sum.
    pub fn value(self) -> i32 {
        match self {
            Self::Uncomfortable => -7,
            Self::Neutral => 0,
            Self::Slight => 3,
            Self::Comfortable => 5,
            Self::Very => 10,
        }
    }

    /// Extra repayment of sleep debt in percent.
    pub fn debt_bonus(self) -> i32 {
        match self {
            Self::Uncomfortable | Self::Neutral => 0,
            Self::Slight => 10,
            Self::Comfortable => 20,
            Self::Very => 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sleeper {
    pub fatigue: i32,
    pub stimulant: i32,
    pub insomnia: bool,
    /// Traits, implants, habits and water.
    pub extra: i32,
}

/// `rate_sleep_spot` of BN without the roll.
pub(super) fn readiness(level: Comfort, sleeper: &Sleeper) -> i32 {
    let mut s = level.value() + sleeper.extra;
    s += if sleeper.fatigue < 192 {
        -((192 - sleeper.fatigue) / 4)
    } else {
        (sleeper.fatigue - 190) / 16
    };
    let stimulant = sleeper.stimulant;
    let stimulant = if stimulant > 0 || !sleeper.insomnia {
        stimulant.saturating_mul(2)
    } else {
        stimulant
    };
    // Far beyond any roll, and safe to add one to.
    s.saturating_sub(stimulant).clamp(-1_000_000, 1_000_000)
}

/// Both ends included, as BN's `rng`.
pub(in crate::world) fn between(rolls: &mut Random, low: i32, high: i32) -> i32 {
    let span = (i64::from(high) - i64::from(low) + 1).max(1) as u64;
    (i64::from(low) + rolls.below(span) as i64) as i32
}

pub(in crate::world) fn one_in(rolls: &mut Random, n: i32) -> bool {
    n <= 1 || rolls.below(n as u64) == 0
}

pub(super) fn light_wakes(light: i32, fatigue: i32, heavy: bool, rolls: &mut Random) -> bool {
    let mut roll =
        between(rolls, 5, 200).saturating_add(between(rolls, 0, fatigue.saturating_mul(10)));
    if heavy {
        roll = roll.saturating_add(roll / 4);
    }
    roll < light && (fatigue < 10 || one_in(rolls, fatigue / 2))
}

/// Every noise is judged on its own.
pub(in crate::world) fn noise_wakes(
    volume: i32,
    ambient: i32,
    resist: i32,
    rolls: &mut Random,
) -> bool {
    between(rolls, ambient, 10 + ambient + resist) <= volume
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Discomfort {
    Cold,
    Hot,
}

/// A part that is very cold or very hot. BN counts in units of 2 mC around
/// 5000 for 37 C.
pub(super) fn warmth_wakes(centi_c: i32, fatigue: i32, rolls: &mut Random) -> Option<Discomfort> {
    let t = 5 * centi_c - 13500;
    if t < 2000 - fatigue / 2 && (t < 500 - fatigue / 2 || one_in(rolls, t * 6 + 30000)) {
        return Some(Discomfort::Cold);
    }
    if t > 8000 + fatigue / 2 && (t > 9500 + fatigue / 2 || one_in(rolls, 90000 - t)) {
        return Some(Discomfort::Hot);
    }
    None
}

/// Lift the target temperature of a part by the bed, in hundredths of a
/// degree. The bed never brings a part above 37 C, nor the target above 40 C.
pub(in crate::world) fn lifted(x: i32, temp: i32, bonus: i32, rate: f64) -> i32 {
    let limit = (f64::from(temp) + f64::from(3700 - temp) / rate).min(4000.) as i32;
    if bonus <= 0 || x >= limit {
        x
    } else {
        (x + bonus).min(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chances(level: Comfort, fatigue: i32) -> usize {
        let s = readiness(
            level,
            &Sleeper {
                fatigue,
                ..Sleeper::default()
            },
        );
        (-8..=8).filter(|roll| s + roll > 0).count()
    }

    /// The table of BN's chances out of 17: each level of comfort against six
    /// values of fatigue, by trying all seventeen rolls.
    #[test]
    fn the_chance_to_sleep_is_that_of_bn() {
        use Comfort::{Comfortable, Neutral, Slight, Uncomfortable, Very};
        for (fatigue, row) in [
            (100, [0, 0, 0, 0, 0]),
            (160, [0, 0, 3, 5, 10]),
            (176, [0, 4, 7, 9, 14]),
            (192, [1, 8, 11, 13, 17]),
            (238, [4, 11, 14, 16, 17]),
            (383, [13, 17, 17, 17, 17]),
        ] {
            let got =
                [Uncomfortable, Neutral, Slight, Comfortable, Very].map(|c| chances(c, fatigue));
            assert_eq!(got, row, "fatigue {fatigue}");
        }
    }

    /// A stimulant keeps the survivor awake twice as much; a depressant helps,
    /// but only half as much with insomnia.
    #[test]
    fn stimulants_and_insomnia() {
        let s = |stimulant, insomnia, extra| {
            readiness(
                Comfort::Comfortable,
                &Sleeper {
                    fatigue: 383,
                    stimulant,
                    insomnia,
                    extra,
                },
            )
        };
        assert_eq!(s(0, false, 0), 17);
        assert_eq!(s(10, false, 0), -3);
        assert_eq!(s(-10, false, 0), 37);
        assert_eq!(s(-10, true, -12), 15);
        assert_eq!(s(10, true, -12), -15);
    }

    /// A noise wakes by a roll from the ambient noise to ten above it: at 35
    /// ambient, 34 never does, 40 in 6 of 11 cases and 45 always.
    #[test]
    fn noise_and_temperature_limits() {
        let count = |volume, resist| {
            (0..2000)
                .filter(|&seed| noise_wakes(volume, 35, resist, &mut Random(seed)))
                .count()
        };
        assert_eq!(count(34, 0), 0);
        assert_eq!(count(45, 0), 2000);
        assert!((1000..1200).contains(&count(40, 0)));
        assert!((400..640).contains(&count(45, 30)));
        let mut rolls = Random(1);
        assert_eq!(warmth_wakes(2700, 192, &mut rolls), Some(Discomfort::Cold));
        assert_eq!(warmth_wakes(3700, 192, &mut rolls), None);
        assert!(!light_wakes(5, 0, false, &mut rolls));
    }

    /// One minute of a torso at 36 C in air of 35 C: a bed lifts the target up
    /// to the value that brings the part to 37 C, nothing cools it.
    #[test]
    fn the_bed_only_warms() {
        let rate = 0.1130795633;
        assert_eq!(lifted(3500, 3600, 200, rate), 3700);
        assert_eq!(lifted(3500, 3600, 0, rate), 3500);
        assert_eq!(lifted(3500, 3600, -400, rate), 3500);
        assert_eq!(lifted(3500, 3750, 200, rate), 3500);
        assert_eq!(lifted(3600, 3690, 4000, rate), 3778);
    }
}
