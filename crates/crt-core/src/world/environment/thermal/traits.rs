//! Non-Lua mutation climate traits: `bodytemp_modifiers` (legacy 2 mC units
//! converted to `centi_c`) and `wet_protection` per body site.

use crate::{BodySite, Mutation, WetProtection};

/// Sum active mutations' `bodytemp_modifiers` in `centi_c` (10 mC).
/// BN stores legacy body-temperature units of 2 mC, so dividing by 5 converts
/// directly to `centi_c`. The lower offset always applies; the upper offset
/// only pulls the target toward 37.00 C.
pub(super) fn bodytemp_offsets<'a>(mutations: impl IntoIterator<Item = &'a Mutation>) -> [i32; 2] {
    mutations
        .into_iter()
        .map(|m| m.traits.bodytemp_modifiers)
        .fold([0, 0], |[lo, hi], [a, b]| {
            [lo + a.min(b) / 5, hi + a.max(b) / 5]
        })
}

/// Sum active mutations' `wet_protection` for one body site.
#[allow(dead_code)]
pub(super) fn wet_protection<'a>(
    mutations: impl IntoIterator<Item = &'a Mutation>,
    site: BodySite,
) -> WetProtection {
    mutations
        .into_iter()
        .filter_map(|m| m.traits.wet_protection.get(&site))
        .fold(
            WetProtection {
                ignored: 0,
                neutral: 0,
                good: 0,
            },
            |acc, w| WetProtection {
                ignored: acc.ignored.saturating_add(w.ignored),
                neutral: acc.neutral.saturating_add(w.neutral),
                good: acc.good.saturating_add(w.good),
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Catalog;
    use serde_json::json;

    /// What: `bodytemp_offsets` and `wet_protection` read mutation JSON fields
    /// directly without Lua. Why: BN ships 42 `wet_protection` and 28
    /// `bodytemp_modifiers` traits. How: build a tiny catalog with one of each
    /// and verify unit conversion and summation.
    #[test]
    fn reads_bodytemp_and_wet_protection_without_lua() {
        let data = Catalog::from_json(
            &json!([
                {
                    "type": "terrain",
                    "id": "t_dirt",
                    "name": "dirt",
                    "move_cost": 2,
                    "symbol": "."
                },
                {
                    "type": "mutation",
                    "id": "WARM_TEST",
                    "name": "Warm Test",
                    "points": 1,
                    "description": "test",
                    "bodytemp_modifiers": [50, 100],
                    "wet_protection": [{"part": "torso", "ignored": 3, "neutral": 6, "good": 2}]
                },
                {
                    "type": "mutation",
                    "id": "COLD_TEST",
                    "name": "Cold Test",
                    "points": 1,
                    "description": "test",
                    "bodytemp_modifiers": [-25, 50],
                    "wet_protection": [{"part": "torso", "neutral": 4}]
                }
            ])
            .to_string(),
        )
        .unwrap();
        let muts: Vec<&Mutation> = ["WARM_TEST", "COLD_TEST"]
            .into_iter()
            .map(|id| data.mutation(id).unwrap())
            .collect();
        assert_eq!(bodytemp_offsets(muts.iter().copied()), [5, 30]);
        assert_eq!(
            wet_protection(muts, BodySite::Torso),
            WetProtection {
                ignored: 3,
                neutral: 10,
                good: 2
            }
        );
    }
}
