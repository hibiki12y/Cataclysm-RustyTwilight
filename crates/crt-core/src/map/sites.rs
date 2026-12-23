//! Constructions that BN had begun when it saved the map.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::character::StartingItem;

/// `partial_con::counter` of a finished construction. BN writes it only with a rest of 0 or near 0.
pub(crate) const DONE: u32 = 10_000_000;

/// What BN saved of one square. It never changes while the game runs.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedSite {
    /// None for the number that old BN versions wrote instead of an id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    pub counter: u32,
    /// What BN had already taken for it, item by item.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<StartingItem>,
    /// Strength of the poison in loose water, by the index in `parts`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub poison: BTreeMap<u16, u8>,
    /// Exact rest of an activity that was running when BN saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Rest>,
}

/// `moves_left` and `moves_total` of a BN construction activity.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rest {
    pub left: u32,
    pub total: u32,
}

impl SavedSite {
    /// Moves of work left at the import. The total of BN can contain helpers
    /// and tools that CRT does not count, so an exact rest is scaled.
    pub(crate) fn moves_left(&self, total: u32) -> u32 {
        match self.rest {
            None => from_counter(self.counter, total),
            Some(rest) if rest.total == total => rest.left,
            Some(rest) => {
                (u64::from(rest.left) * u64::from(total) / u64::from(rest.total.max(1))) as u32
            }
        }
    }
}

/// Moves of work left, as `construction_activity_actor::start` computes them.
/// Keep the order of the operations: whole numbers differ in rare cases.
fn from_counter(counter: u32, total: u32) -> u32 {
    if counter == 0 {
        total
    } else {
        (f64::from(total) - f64::from(counter) / f64::from(DONE) * f64::from(total)) as u32
    }
}

/// The counter that BN would show with this rest: `simple_task::to_counter`.
pub(crate) fn counter(left: u32, total: u32) -> u32 {
    (f64::from(DONE) / f64::from(total) * f64::from(total.saturating_sub(left))).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(counter: u32, rest: Option<Rest>) -> SavedSite {
        SavedSite {
            plan: None,
            counter,
            parts: vec![],
            poison: BTreeMap::new(),
            rest,
        }
    }

    /// The rest of a site must be the double expression of BN, truncated.
    /// Each row is computed from the BN formula. The last one differs by one
    /// move with whole-number division.
    #[test]
    fn the_rest_follows_the_bn_expression() {
        for (total, counter, left) in [
            (270_000, 0, 270_000),
            (270_000, 2_592_593, 199_999),
            (270_000, 3_333_333, 180_000),
            (270_000, 5_000_000, 135_000),
            (180_000, 1, 179_999),
            (180_000, 9_999_999, 0),
            (270_000, DONE, 0),
            (30_000, 2_500_000, 22_500),
            (8_640_000, 8_848_375, 995_003),
        ] {
            assert_eq!(site(counter, None).moves_left(total), left, "{counter}");
        }
        assert_eq!(counter(200_000, 270_000), 2_592_593);
    }

    /// A running activity keeps its exact rest, which the rounded counter
    /// loses. With another total, such as with a helper in BN, the rest is
    /// scaled to the total of CRT.
    #[test]
    fn an_exact_rest_wins_over_the_counter() {
        let exact = Rest {
            left: 200_000,
            total: 270_000,
        };
        assert_eq!(
            site(2_592_593, Some(exact)).moves_left(270_000),
            200_000
        );
        let helped = Rest {
            left: 100_000,
            total: 135_000,
        };
        assert_eq!(site(0, Some(helped)).moves_left(270_000), 200_000);
    }
}
