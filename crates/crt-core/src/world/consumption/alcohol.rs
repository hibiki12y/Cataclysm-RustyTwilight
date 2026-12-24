//! Drunkenness duration from BN `iuse.cpp:alcohol`. Pure functions only.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Strength {
    Weak,
    Medium,
    Strong,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Tolerance {
    Usual,
    Metabolism,
    High,
    Low,
}

impl Tolerance {
    /// BN checks ALCMET, TOLERANCE and LIGHTWEIGHT in that order; they exclude
    /// one another.
    pub(super) fn of(has: impl Fn(&str) -> bool) -> Self {
        if has("ALCMET") {
            Self::Metabolism
        } else if has("TOLERANCE") {
            Self::High
        } else if has("LIGHTWEIGHT") {
            Self::Low
        } else {
            Self::Usual
        }
    }
}

/// Duration in seconds for one drink. May be zero or negative for strong
/// characters or ALCMET/TOLERANCE drinkers; BN adds it to an existing `drunk`.
pub(super) fn drunk_seconds(strength: Strength, str_max: i32, tolerance: Tolerance) -> i32 {
    let pick = |weak: i32, medium: i32, strong: i32| match strength {
        Strength::Weak => weak,
        Strength::Medium => medium,
        Strength::Strong => strong,
    };
    if tolerance == Tolerance::Metabolism {
        return pick(360, 840, 1080) - pick(36, 60, 60) * str_max;
    }
    let base = pick(1320, 2040, 2700) - pick(36, 60, 72) * str_max;
    match tolerance {
        Tolerance::Usual => base,
        Tolerance::High => base - pick(540, 960, 1440),
        Tolerance::Low => base + pick(540, 960, 1440),
        Tolerance::Metabolism => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Check all twelve BN table values at strength 8 and the zero/negative
    /// crossings for ALCMET and TOLERANCE.
    #[test]
    fn bn_drunk_durations() {
        use Strength::{Medium, Strong, Weak};
        use Tolerance::{High, Low, Metabolism, Usual};
        let table = [
            (Weak, Usual, 1032),
            (Medium, Usual, 1560),
            (Strong, Usual, 2124),
            (Weak, Metabolism, 72),
            (Medium, Metabolism, 360),
            (Strong, Metabolism, 600),
            (Weak, High, 492),
            (Medium, High, 600),
            (Strong, High, 684),
            (Weak, Low, 1572),
            (Medium, Low, 2520),
            (Strong, Low, 3564),
        ];
        for (strength, tol, expected) in table {
            assert_eq!(
                drunk_seconds(strength, 8, tol),
                expected,
                "{strength:?} {tol:?}"
            );
        }
        assert_eq!(drunk_seconds(Weak, 10, Metabolism), 0);
        assert_eq!(drunk_seconds(Medium, 18, High), 0);
        assert_eq!(drunk_seconds(Medium, 20, High), -120);
    }
}
