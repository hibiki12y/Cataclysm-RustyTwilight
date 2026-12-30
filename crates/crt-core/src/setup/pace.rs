//! How fast the monsters of a new world change their form, see
//! `monster::next_upgrade_time` in monster.cpp.

use crate::{catalog::lifecycle::Upgrade, random::Random, GameOptions};

/// The options of a world for the upgrades of its monsters. Older worlds
/// without a choice keep CRT's original rule, which knows neither BN's
/// multiplier nor its limit. New worlds (`bn == true`, gated by
/// `gates::UI_WORLD_SETUP`) follow BN's defaults (`MONSTER_UPGRADE_FACTOR = 2.0`,
/// `EVOLVE_MAX_ITERS = 5`, `ALWAYS_EVOLVE = false`, season-scaled animal growth).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pace {
    /// MONSTER_UPGRADE_FACTOR, EVOLVE_MAX_ITERS and ALWAYS_EVOLVE, when a new
    /// world runs BN's rule or when any of them was explicitly set.
    evolution: Option<Evolution>,
    /// The days of an animal for each day in its data, in hundredths.
    animals: Option<Animals>,
    /// SPAWN_DELAY. A half-life counts from the cataclysm.
    pub delay: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Evolution {
    factor: f64,
    max_iters: u32,
    always: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Animals {
    Percent(u64),
    /// calendar::season_ratio with this season.
    Season(u8),
}

impl Pace {
    pub(crate) fn new(options: &GameOptions, bn: bool, season_days: u8) -> Self {
        let factor = options.asked_number("MONSTER_UPGRADE_FACTOR", bn);
        let max_iters = options.asked_int("EVOLVE_MAX_ITERS", bn);
        let always = options.asked_bool("ALWAYS_EVOLVE", bn);
        let asked = factor.is_some() || max_iters.is_some() || always.is_some();
        let percent = options.asked_int("ANIMAL_LIFE_CYCLE_SCALING", bn);
        let season = options.asked_int("SEASON_LENGTH", bn);
        Self {
            evolution: (bn || asked).then_some(Evolution {
                factor: factor.unwrap_or(2.0),
                max_iters: max_iters.unwrap_or(5) as u32,
                always: always.unwrap_or(false),
            }),
            animals: match percent {
                Some(percent @ 1..) => Some(Animals::Percent(percent as u64)),
                _ => (bn || season.is_some()).then_some(Animals::Season(season_days)),
            },
            delay: options.asked_int("SPAWN_DELAY", bn).unwrap_or(0) as u64,
        }
    }

    /// Days until the next form, or None if there never is one.
    pub(crate) fn days(self, rule: &Upgrade, animal: bool, rng: &mut Random) -> Option<u64> {
        let days = u64::from(rule.days);
        if self.evolution.is_some_and(|e| e.factor <= 0.0) {
            return None;
        }
        if !rule.half_life {
            return Some(match self.animals.filter(|_| animal) {
                None => days,
                Some(Animals::Percent(percent)) => (days * percent).div_ceil(100).max(1),
                Some(Animals::Season(season)) => {
                    ((days as f64 * f64::from(season) / 14.0).ceil() as u64).max(1)
                }
            });
        }
        let Some(rule) = self.evolution else {
            let mut periods = 0;
            while periods < 31 && rng.below(2) != 0 {
                periods += 1;
            }
            return Some(periods * days + 1 + rng.below(days));
        };
        let half = (days as f64 * rule.factor) as u64;
        let mut due = 1;
        for _ in 0..rule.max_iters {
            if rng.below(2) == 0 {
                return Some(due + rng.below(half + 1));
            }
            due += half;
        }
        rule.always.then_some(due)
    }
}
