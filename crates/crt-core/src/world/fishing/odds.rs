//! BN's numbers of fishing: the grade of a water, the bite on a hook and the
//! catch of a trap. Nothing here knows the world.

use crate::random::Random;

/// BN's flood fill looks this far around the hook or the trap.
pub(super) const REACH: u16 = 60;
/// BN's trap works when its age is strictly more than three hours.
pub(super) const TRAP_SECONDS: u64 = 3 * 3600 + 1;
/// One in so many is the denominator of a bite.
const BITE: u64 = 600_000;

/// BN's `iuse::good_fishing_spot` from the number of connected fishable
/// squares. Zero is a water too small to catch anything.
pub(super) fn grade(squares: usize) -> u8 {
    match squares {
        0..=99 => 0,
        100..=2599 => 1,
        2600..=5199 => 2,
        5200..=7799 => 3,
        7800..=10399 => 4,
        _ => 5,
    }
}

/// The number of fishable squares that touch `start` by their sides, itself
/// included, within [`REACH`] of it. `water` says which squares are.
pub(super) fn connected(
    (width, height): (u16, u16),
    (x, y): (u16, u16),
    water: impl Fn(u16, u16) -> bool,
) -> usize {
    let left = x.saturating_sub(REACH);
    let top = y.saturating_sub(REACH);
    let right = x.saturating_add(REACH).min(width.saturating_sub(1));
    let bottom = y.saturating_add(REACH).min(height.saturating_sub(1));
    if x > right || y > bottom {
        return 0;
    }
    let across = usize::from(right - left) + 1;
    let mut seen = vec![false; across * (usize::from(bottom - top) + 1)];
    let mut open = vec![(x, y)];
    let mut count = 0;
    while let Some((x, y)) = open.pop() {
        let place = usize::from(y - top) * across + usize::from(x - left);
        if seen[place] {
            continue;
        }
        seen[place] = true;
        if !water(x, y) {
            continue;
        }
        count += 1;
        if x > left {
            open.push((x - 1, y));
        }
        if x < right {
            open.push((x + 1, y));
        }
        if y > top {
            open.push((x, y - 1));
        }
        if y < bottom {
            open.push((x, y + 1));
        }
    }
    count
}

/// BN's `dice(number, sides)`.
fn dice(number: u32, sides: u64, rolls: &mut Random) -> u32 {
    (0..number).map(|_| 1 + rolls.below(sides) as u32).sum()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Rod {
    Plain,
    /// `FISH_POOR`.
    Poor,
    /// `FISH_GOOD`.
    Good,
}

/// The chance of one cast out of 600,000: `min(20m, 1 + m * grade)`.
pub(super) fn hook_chance(skill: u32, grade: u8) -> u32 {
    (skill * 20).min(1 + skill * u32::from(grade))
}

/// One second of fishing: the dice of the rod, then BN's `x_in_y`.
pub(super) fn cast(rod: Rod, survival: u8, grade: u8, rolls: &mut Random) -> bool {
    let skill = u32::from(survival)
        + match rod {
            Rod::Poor => dice(1, 8, rolls),
            Rod::Good => dice(3, 6, rolls),
            Rod::Plain => 0,
        };
    rolls.below(BITE) < u64::from(hook_chance(skill, grade))
}

/// BN's `success_chance::fish_trap`.
pub(super) fn trap_score(grade: u8, bait: u32, survival: u8) -> i32 {
    let (grade, bait) = (i32::from(grade), bait.min(1000) as i32);
    -250 + 15 * grade + bait * (i32::from(survival) + 2 * grade)
}

/// How many fish a trap with this score holds.
pub(super) fn trap_catch(score: i32, rolls: &mut Random) -> u8 {
    let (least, most) = match score {
        200.. => (2, 4),
        100.. => (1, 2),
        50.. => (0, 2),
        0.. => (0, 1),
        _ => return 0,
    };
    least + rolls.below(u64::from(most - least + 1)) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why: acceptance line 1. The grade depends on the size of the water
    /// alone. How: each limit of BN's table from both sides.
    #[test]
    fn a_grade_needs_as_many_squares_as_in_bn() {
        for (squares, expected) in [
            (0, 0),
            (99, 0),
            (100, 1),
            (2599, 1),
            (2600, 2),
            (5199, 2),
            (5200, 3),
            (7799, 3),
            (7800, 4),
            (10399, 4),
            (10400, 5),
            (14641, 5),
        ] {
            assert_eq!(grade(squares), expected, "{squares}");
        }
    }

    /// Why: BN's flood fill has four neighbours and stops 60 squares away.
    /// How: a diagonal touch, a hole and the window of an all-water map.
    #[test]
    fn the_water_is_filled_by_sides_within_reach() {
        let lake = |x: u16, y: u16| x < 10 && y < 10;
        assert_eq!(connected((30, 30), (0, 0), lake), 100);
        let holed = |x: u16, y: u16| lake(x, y) && (x, y) != (5, 5);
        assert_eq!(connected((30, 30), (0, 0), holed), 99);
        let touching = |x: u16, y: u16| (x < 10 && y < 9) || ((10..20).contains(&x) && y >= 9);
        assert_eq!(connected((30, 30), (0, 0), touching), 90);
        assert_eq!(connected((30, 30), (20, 20), lake), 0);
        let all = |_, _| true;
        assert_eq!(connected((120, 120), (0, 0), all), 61 * 61);
        assert_eq!(connected((120, 120), (60, 60), all), 120 * 120);
        assert_eq!(connected((200, 200), (100, 100), all), 121 * 121);
    }

    /// Why: acceptance line 2, the chance of a bite. How: values of
    /// `min(20m, 1 + m * grade)`, and no bite without any skill.
    #[test]
    fn a_bite_has_bn_chance() {
        for (skill, grade, chance) in [
            (0, 5, 0),
            (1, 1, 2),
            (1, 5, 6),
            (11, 1, 12),
            (16, 5, 81),
            (28, 5, 141),
        ] {
            assert_eq!(hook_chance(skill, grade), chance);
        }
        let mut rolls = Random(1);
        assert!(!(0..10_000).any(|_| cast(Rod::Plain, 0, 5, &mut rolls)));
    }

    /// Why: acceptance line 3, the score of BN and its classes of catch.
    /// How: BN's formula at the borders, then every count that a thousand
    /// seeds give, and no draw below zero.
    #[test]
    fn a_trap_catches_by_its_score() {
        assert_eq!(trap_score(1, 20, 0), -195);
        assert_eq!(trap_score(5, 20, 0), 25);
        assert_eq!(trap_score(5, 17, 0), -5);
        assert_eq!(trap_score(5, 18, 0), 5);
        assert_eq!(trap_score(1, 20, 10), 5);
        assert_eq!(trap_score(1, 19, 10), -7);
        for (score, counts) in [
            (200, vec![2, 3, 4]),
            (199, vec![1, 2]),
            (100, vec![1, 2]),
            (99, vec![0, 1, 2]),
            (50, vec![0, 1, 2]),
            (49, vec![0, 1]),
            (0, vec![0, 1]),
            (-1, vec![0]),
        ] {
            let found: std::collections::BTreeSet<_> = (0..1000)
                .map(|seed| trap_catch(score, &mut Random(seed)))
                .collect();
            assert_eq!(found.into_iter().collect::<Vec<_>>(), counts, "{score}");
        }
        let mut rolls = Random(7);
        trap_catch(-1, &mut rolls);
        assert_eq!(rolls, Random(7));
    }
}
