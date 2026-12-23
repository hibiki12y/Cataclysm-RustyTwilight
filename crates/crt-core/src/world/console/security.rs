//! BN's numbers for one attempt to get past the security of a terminal
//! (`computer_session::hack_attempt`). Nothing here needs the world; the roll
//! is `World::computer_access`.

/// `computer_access` throws at most 255 dice, so 1530 points. S dice give at
/// least S: a security from here on is never beaten, and no edited save can
/// make the roll throw billions of dice.
pub(super) const UNBEATABLE: u64 = 1531;
const _: () = assert!(UNBEATABLE > 6 * 255);

/// The security that dice, time and lesson all use. Each alert counts twice
/// here and BN sets no upper limit.
pub(super) fn effective(security: i32, alerts: u32) -> u64 {
    (i64::from(security) + 2 * i64::from(alerts)).max(0) as u64
}

/// BN moves of one attempt, passed or not.
pub(super) fn cost(security: u64, skill: u8) -> u32 {
    let moves = security.saturating_mul(2).saturating_add(5);
    let moves = moves.saturating_mul(10) / (1 + u64::from(skill));
    moves.try_into().unwrap_or(u32::MAX)
}

/// Practice of the computer skill for one attempt.
pub(super) fn award(security: u64, passed: bool) -> u32 {
    if !passed {
        return 7;
    }
    let points = security.saturating_mul(3).saturating_add(15);
    points.try_into().unwrap_or(u32::MAX)
}

/// Even the best dice cannot reach the lowest roll of the security.
pub(super) fn hopeless(security: u64, skill: u8, intelligence: u8) -> bool {
    let dice = u64::from(skill) + u64::from(intelligence.saturating_sub(8));
    6 * dice < security
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BN charges `10 * (5 + 2S) / (skill + 1)` moves and teaches `15 + 3S` or
    /// 7 points, with alerts counted twice in S. Check rows of BN's formulas,
    /// and values too large for the narrow types of the record.
    #[test]
    fn cost_and_lesson_follow_bn() {
        for (skill, security, moves, won) in [
            (0, 1, 70, 18),
            (0, 3, 110, 24),
            (1, 3, 55, 24),
            (2, 3, 36, 24),
            (3, 3, 27, 24),
            (4, 5, 30, 30),
            (6, 1, 10, 18),
            (10, 10, 22, 45),
            (10, 255, 468, 780),
            (10, 256, 470, 783),
        ] {
            assert_eq!(cost(security, skill), moves, "{skill} {security}");
            assert_eq!(award(security, true), won);
            assert_eq!(award(security, false), 7);
        }
        for (security, alerts, expected) in [
            (5, 0, 5),
            (0, 2, 4),
            (3, 2, 7),
            (-100, 0, 0),
            (255, 1, 257),
            (i32::MAX, u32::MAX, 10_737_418_237),
        ] {
            assert_eq!(effective(security, alerts), expected);
        }
        assert_eq!(cost(u64::MAX, 0), u32::MAX);
        assert_eq!(award(u64::MAX, true), u32::MAX);
    }

    /// BN warns when the best roll (skill and the intelligence above 8, all
    /// sixes) is below the lowest roll of the security, which is S.
    #[test]
    fn the_warning_compares_the_best_dice_with_the_security() {
        for (security, skill, intelligence, expected) in [
            (1, 0, 8, true),
            (6, 1, 8, false),
            (7, 1, 8, true),
            (6, 0, 9, false),
            (0, 0, 6, false),
            (612, 10, 100, false),
            (613, 10, 100, true),
        ] {
            assert_eq!(
                hopeless(security, skill, intelligence),
                expected,
                "{security} {skill} {intelligence}"
            );
        }
    }
}
