//! Effects that a BN save brings and for which CRT has no behaviour yet. The
//! import keeps them as entries of the one effect store, `ailments`. Only
//! their time passes: they run out like in BN, and permanent ones stay.

use super::{bn_save::BODY, World, MOVES_PER_TURN};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// BN makes these again every turn from the painkiller, the mood and the
/// mutagen of the survivor. CRT reads those values instead of a row.
const DERIVED: [&str; 3] = ["pkill", "happy", "accumulated_mutagen"];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Dormant {
    pub(in crate::world) id: String,
    /// The BN name of a body part, or `num_bp` for the whole body.
    pub(in crate::world) part: String,
    pub(in crate::world) intensity: u16,
    /// What was left at the time of the save.
    pub(in crate::world) seconds: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(in crate::world) permanent: bool,
}

impl Dormant {
    pub(in crate::world) fn derived(id: &str) -> bool {
        DERIVED.contains(&id)
    }

    /// An id that a screen and a save can hold.
    pub(in crate::world) fn plain_id(id: &str) -> bool {
        !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
    }

    /// The seconds that are left `now` seconds after the save, or nothing
    /// when the effect is over. A permanent effect has no time. As in BN an
    /// effect still acts in the second in which its time runs out.
    fn left(&self, now: u64) -> Option<Option<u32>> {
        if self.permanent {
            return Some(None);
        }
        let left = u64::from(self.seconds).checked_sub(now)?;
        Some(Some(left as u32))
    }

    /// Whether a stored list can come from an import.
    pub(in crate::world) fn valid_list(list: &[Self]) -> bool {
        list.iter().all(|e| {
            Self::plain_id(&e.id)
                && BODY.contains(&e.part.as_str())
                && e.intensity > 0
                && e.seconds <= i32::MAX as u32
        }) && list
            .windows(2)
            .all(|w| (&w[0].id, &w[0].part) < (&w[1].id, &w[1].part))
    }
}

/// One effect without behaviour, as a status screen lists it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DormantEffect<'a> {
    /// A number from 1 that stays while the effect does.
    pub key: u64,
    pub id: &'a str,
    pub part: &'a str,
    pub intensity: u16,
    /// Nothing for a permanent effect.
    pub remaining_seconds: Option<u32>,
    /// BN's English name of this level, when it has one.
    pub name: Option<&'a str>,
}

impl World<'_> {
    /// The effects of the survivor that have no behaviour here.
    pub fn dormant_effects(&self) -> impl Iterator<Item = DormantEffect<'_>> {
        let data = self.map.catalog();
        let now = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let list = self.native_modifiers.as_deref().map(|s| &s.dormant);
        (1..)
            .zip(list.into_iter().flatten())
            .filter_map(move |(key, e)| {
                let remaining_seconds = e.left(now)?;
                let name = data.effect_type(&e.id).and_then(|kind| {
                    let last = kind.names.len().checked_sub(1)?;
                    let level = usize::from(e.intensity).saturating_sub(1);
                    kind.names.get(level.min(last))
                });
                Some(DormantEffect {
                    key,
                    id: &e.id,
                    part: &e.part,
                    intensity: e.intensity,
                    remaining_seconds,
                    name: name.map(String::as_str).filter(|n| !n.is_empty()),
                })
            })
    }

    /// Hand the entries of an import to the effect store.
    pub(super) fn keep_dormant(&mut self, list: &[Dormant]) {
        if let Some(schedule) = &mut self.native_modifiers {
            if !list.is_empty() {
                Arc::make_mut(schedule).dormant = list.to_vec();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, part: &str, seconds: u32, permanent: bool) -> Dormant {
        Dormant {
            id: id.into(),
            part: part.into(),
            intensity: 1,
            seconds,
            permanent,
        }
    }

    /// BN keeps an effect of N turns through turn N and drops it on the next
    /// one. Count the time of a plain and a permanent entry by hand.
    #[test]
    fn time_runs_out_one_second_after_it_reaches_zero() {
        let plain = entry("hallu", "num_bp", 30, false);
        assert_eq!(plain.left(10), Some(Some(20)));
        assert_eq!(plain.left(30), Some(Some(0)));
        assert_eq!(plain.left(31), None);
        let permanent = entry("beartrap", "leg_l", 1, true);
        assert_eq!(permanent.left(u64::MAX), Some(None));
    }

    /// A stored list is refused when no import could have written it.
    #[test]
    fn a_damaged_list_is_refused() {
        let good = [entry("a", "arm_l", 1, false), entry("a", "torso", 0, false)];
        assert!(Dormant::valid_list(&good));
        let swapped = [good[1].clone(), good[0].clone()];
        let twice = [good[0].clone(), good[0].clone()];
        assert!(!Dormant::valid_list(&swapped) && !Dormant::valid_list(&twice));
        for bad in [
            entry("", "torso", 1, false),
            entry("a\n", "torso", 1, false),
            entry("a", "tail", 1, false),
            entry("a", "torso", u32::MAX, false),
            Dormant {
                intensity: 0,
                ..entry("a", "torso", 1, false)
            },
        ] {
            assert!(!Dormant::valid_list(std::slice::from_ref(&bad)), "{bad:?}");
        }
    }
}
