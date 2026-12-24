//! BN's `activity_speed`: how much work of an activity fits in one second,
//! and how world time turns into work. Nothing here knows the world.

use crate::catalog::{Need, PaceRule, Stat};

/// Above this vision modifier fine work slows down.
const FINE_VISION: f32 = 4.;
/// No pace is higher, so that no sum below can overflow.
pub(super) const MOST: u32 = 100_000;

/// Everything of a worker that the formula reads.
pub(super) struct Hand<'a> {
    pub speed: u32,
    /// The multiplier of the best workbench for what is worked on, or 1.
    pub bench: f32,
    /// BN's `fine_detail_vision_mod`: 1 is perfect, 11 is blind.
    pub vision: f32,
    pub morale: i32,
    /// Number of awake nearby helpers assisting this activity (already capped
    /// to `rule.max_assistants`, 0 when gated off).
    pub assistants: u32,
    /// Worker's `speech` skill level for `calc_assistants_factor`.
    pub speech: i32,
    pub stat: &'a dyn Fn(Stat) -> i32,
    pub skill: &'a dyn Fn(&str) -> i32,
    /// The best level of a quality in reach, or zero.
    pub quality: &'a dyn Fn(&str) -> i32,
}

/// Moves of work in 100 moves of world time: BN's `moves_per_turn`, all in
/// `f32` and multiplied in its order. Helpers count as one.
pub(super) fn rate(rule: &PaceRule, hand: &Hand<'_>) -> u32 {
    let mut total = 1.0_f32;
    if rule.bench {
        total *= hand.bench;
    }
    if rule.speed {
        total *= hand.speed as f32 / 100.;
    }
    let stats = rule.stats.iter().fold(1.0_f32, |all, need| {
        let lead = (hand.stat)(need.of) - need.threshold;
        all * (1. + refine(need.factor * lead as f32, 1))
    });
    total *= stats;
    if !rule.skills.is_empty() {
        total *= pooled(rule.skills.iter().map(|need| skill_bonus(need, hand)));
    }
    if !rule.qualities.is_empty() {
        total *= pooled(rule.qualities.iter().map(|need| tool_bonus(need, hand)));
    }
    if rule.morale {
        total *= morale(hand.morale);
    }
    if rule.light && hand.vision > FINE_VISION {
        total *= (1. - (hand.vision - FINE_VISION) / 7.).clamp(0.05, 2.);
    }
    if rule.max_assistants > 0 && hand.assistants > 0 {
        total *= super::helpers::assistants_factor(
            hand.assistants.min(rule.max_assistants),
            hand.speech,
        );
    }
    // A float cast saturates, so no worker can leave the range.
    ((total * 100.).round() as u32).clamp(1, MOST)
}

fn refine(bonus: f32, denominator: i32) -> f32 {
    bonus.clamp(-75., 100.) / denominator.max(1) as f32 / 100.
}

/// Best bonus first. BN's divisor is an `int` that gets 0.8 times the place,
/// so the first two count in full.
fn pooled(bonuses: impl Iterator<Item = f32>) -> f32 {
    let mut sorted: Vec<f32> = bonuses.collect();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let sum = (1..).zip(sorted).fold(1.0_f32, |sum, (place, bonus)| {
        sum + refine(bonus, (place as f32 * 0.8) as i32)
    });
    sum.clamp(0.25, 2.)
}

fn skill_bonus(need: &Need<String>, hand: &Hand<'_>) -> f32 {
    let lead = (hand.skill)(&need.of) - need.threshold;
    if lead == 0 {
        return 0.;
    }
    let lead = f64::from(lead);
    (f64::from(0.02_f32) * lead.powi(3) - 0.5 * lead.powi(2) + 6. * lead + f64::from(need.factor))
        as f32
}

fn tool_bonus(need: &Need<String>, hand: &Hand<'_>) -> f32 {
    let level = (hand.quality)(&need.of) - need.threshold;
    let at = f64::from(level);
    match need.of.as_str() {
        "CUT_FINE" => {
            (2. * at.powi(3) - 10. * at.powi(2) + 32. * at + f64::from(need.factor)) as f32
        }
        _ if level == 0 => 0.,
        "BUTCHER" => level as f32 * need.factor,
        _ => need.factor * level as f32 / (level as f32 + 1.75),
    }
}

fn morale(level: i32) -> f32 {
    if level > 20 {
        (0.95 + level as f32 / 400.).clamp(0.25, 2.)
    } else if level < -20 {
        let depth = ((-level - 20) as f32 / 180.).clamp(0., 1.);
        let penalty = (1. + depth * (std::f64::consts::E - 1.) as f32).ln();
        (1. - 0.75 * penalty).clamp(0.25, 2.)
    } else {
        1.
    }
}

/// World moves until `want` more moves of work are done, when `part`
/// hundredths of a move are done already.
pub(super) fn need(want: u32, part: u8, rate: u32) -> u32 {
    let missing = (u64::from(want) * 100).saturating_sub(u64::from(part));
    u32::try_from(missing.div_ceil(u64::from(rate.max(1)))).unwrap_or(u32::MAX)
}

/// The work done in `passed` world moves, and the hundredths left over. The
/// sum does not depend on where the time is cut.
pub(super) fn gain(part: u8, passed: u32, rate: u32) -> (u32, u8) {
    let all = u64::from(part) + u64::from(passed) * u64::from(rate);
    (
        u32::try_from(all / 100).unwrap_or(u32::MAX),
        (all % 100) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Case {
        activity: &'static str,
        speed: u32,
        vision: f32,
        morale: i32,
        stats: [i32; 4],
        skills: &'static [(&'static str, i32)],
        tools: &'static [(&'static str, i32)],
    }

    const PLAIN: Case = Case {
        activity: "ACT_CLEAR_RUBBLE",
        speed: 100,
        vision: 1.,
        morale: 0,
        stats: [8; 4],
        skills: &[],
        tools: &[],
    };

    fn pace(case: &Case) -> u32 {
        let data = crate::catalog::checkout::data();
        let rule = data.activity_rule(case.activity).unwrap();
        let level = |list: &[(&str, i32)], id: &str| {
            list.iter().find(|(n, _)| *n == id).map_or(0, |&(_, l)| l)
        };
        rate(
            rule.pace.as_ref().unwrap(),
            &Hand {
                bench: 1.,
                speed: case.speed,
                vision: case.vision,
                morale: case.morale,
                assistants: 0,
                speech: 0,
                stat: &|stat| case.stats[stat as usize],
                skill: &|id| level(case.skills, id),
                quality: &|id| level(case.tools, id),
            },
        )
    }

    /// Why: acceptance line 2 asks for BN's factors. How: each number is the
    /// formula of `activity_speed.cpp` worked out by hand for the record in
    /// `player_activities.json`: speed, stats, skills, tools, light, morale.
    #[test]
    fn the_pace_of_an_activity_follows_bn() {
        let dig = |level| Case {
            tools: if level == 2 {
                &[("DIG", 2)]
            } else {
                &[("DIG", 3)]
            },
            ..PLAIN
        };
        assert_eq!((pace(&dig(2)), pace(&dig(3))), (105, 106));
        let strong = Case {
            stats: [12, 8, 8, 8],
            ..dig(3)
        };
        assert_eq!(pace(&strong), 111);
        assert_eq!(
            pace(&Case {
                speed: 80,
                ..dig(2)
            }),
            84
        );
        for (vision, expected) in [(4., 105), (5., 90), (10., 15), (11., 5)] {
            assert_eq!(pace(&Case { vision, ..dig(2) }), expected, "{vision}");
        }
        let chop = Case {
            activity: "ACT_CHOP_TREE",
            stats: [10, 8, 8, 8],
            skills: &[("fabrication", 3)],
            tools: &[("AXE", 2)],
            ..PLAIN
        };
        assert_eq!(pace(&chop), 124);
        let pick = Case {
            activity: "ACT_LOCKPICK",
            stats: [8, 10, 8, 12],
            skills: &[("mechanics", 4)],
            tools: &[("LOCKPICK", 1)],
            ..PLAIN
        };
        assert_eq!(pace(&pick), 130);
        let cut = |level: &'static [(&'static str, i32)]| {
            pace(&Case {
                activity: "ACT_DISSECT",
                tools: level,
                ..PLAIN
            })
        };
        assert_eq!(
            (cut(&[]), cut(&[("CUT_FINE", 1)]), cut(&[("CUT_FINE", 3)])),
            (40, 64, 100)
        );
        for (morale, expected) in [(100, 120), (20, 100), (-20, 100), (-110, 53), (-200, 25)] {
            let read = Case {
                activity: "ACT_READ",
                morale,
                ..PLAIN
            };
            assert_eq!(pace(&read), expected, "{morale}");
        }
    }

    /// Why: a pause may cut a second anywhere and must not change the work.
    /// How: every cut of 236 moves at rate 106 gives the sum of the whole,
    /// and the time for 250 moves of work is rounded up.
    #[test]
    fn work_does_not_depend_on_where_the_time_is_cut() {
        for (rate, moves) in [(100, 250), (105, 239), (106, 236), (84, 298), (15, 1667)] {
            assert_eq!(need(250, 0, rate), moves);
        }
        let (whole, rest) = gain(0, 236, 106);
        for cut in 0..=236 {
            let (first, part) = gain(0, cut, 106);
            let (second, left) = gain(part, 236 - cut, 106);
            assert_eq!((first + second, left), (whole, rest));
            assert_eq!(cut + need(250 - first, part, 106), 236, "{cut}");
        }
    }
}
