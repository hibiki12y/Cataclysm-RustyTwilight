//! Effects that a BN save brings and for which CRT has no behaviour yet. The
//! import keeps them as entries of the one effect store, `ailments`. Only
//! their time passes: they run out like in BN, and permanent ones stay. An
//! effect that play can start has a rule, so it becomes a row of the store.

use super::ailments::{Fading, Span};
use super::{bn_save::BODY, World, MOVES_PER_TURN};
use crate::{fingerprint::Fingerprint, Catalog};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

/// BN makes these again every turn from the painkiller, the morale, the
/// radiation, the stimulant, the thirst and the lack of sleep of the survivor
/// (Character::reset_stats). CRT reads those values instead of a row.
const DERIVED: [&str; 9] = [
    "pkill",
    "happy",
    "sad",
    "irradiated",
    "stim",
    "depressants",
    "stim_overdose",
    "thirsty",
    "sleep_deprived",
];
/// BN makes these from the body temperature and the frostbite timers. CRT does
/// not import those and begins with its own.
const THERMAL: [&str; 5] = [
    "cold",
    "hot",
    "hot_speed",
    "frostbite",
    "frostbite_recovery",
];
/// The most effect ids that the import reads.
const MOST_IDS: usize = 1024;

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

    pub(in crate::world) fn thermal(id: &str) -> bool {
        THERMAL.contains(&id)
    }

    /// Whether BN would load the effect. It drops an id that no effect type
    /// has. Martial arts add the types of their buffs themselves.
    pub(in crate::world) fn defined(data: &Catalog, id: &str) -> bool {
        data.effect_type(id).is_some() || id.starts_with("mabuff:")
    }

    /// An id that a screen and a save can hold.
    pub(in crate::world) fn plain_id(id: &str) -> bool {
        !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
    }

    /// The seconds that are left `now` seconds after the save, or nothing
    /// when the effect is over. A permanent effect has no time. As in BN an
    /// effect still acts in the second in which its time runs out.
    pub(in crate::world) fn left(&self, now: u64) -> Option<Option<u32>> {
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
                && !Self::derived(&e.id)
                && !Self::thermal(&e.id)
        }) && list.iter().map(|e| &e.id).collect::<BTreeSet<_>>().len() <= MOST_IDS
            && list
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
    /// BN shows no effect whose level has no name.
    pub hidden: bool,
}

impl World<'_> {
    /// The effects of the survivor that have no behaviour here.
    pub fn dormant_effects(&self) -> impl Iterator<Item = DormantEffect<'_>> {
        let data = self.map.catalog();
        let now = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        let epoch = self.effect_epoch();
        let list = self.native_modifiers.as_deref().map(|s| &s.dormant);
        (1..)
            .zip(list.into_iter().flatten())
            .filter_map(move |(key, e)| {
                if self.filtered_out(&e.id) {
                    return None;
                }
                let remaining_seconds = e.left(now)?;
                let kind = data.effect_type(&e.id);
                // As BN, the level follows the time that passes. A permanent
                // effect keeps its time, and at its longest it does not fade.
                let intensity = kind.map_or(e.intensity, |kind| {
                    let full = e.permanent && e.seconds >= kind.max_duration;
                    let fading = Fading {
                        intensity_period: if e.permanent {
                            0
                        } else {
                            kind.intensity_period
                        },
                        decay_tick: if full { 0 } else { kind.decay_tick },
                        decay_step: kind.decay_step,
                        max_intensity: kind.max_intensity,
                        max_duration: kind.max_duration,
                    };
                    fading.level((e.seconds, e.intensity), epoch, now)
                });
                let name = kind.and_then(|kind| {
                    let last = kind.names.len().checked_sub(1)?;
                    let level = usize::from(intensity).saturating_sub(1);
                    kind.names.get(level.min(last))
                });
                let name = name.map(String::as_str).filter(|n| !n.is_empty());
                Some(DormantEffect {
                    key,
                    id: &e.id,
                    part: &e.part,
                    intensity,
                    remaining_seconds,
                    name,
                    hidden: kind.is_some() && name.is_none(),
                })
            })
            .chain(self.vitamin_effects())
    }

    /// Hand the entries of an import to the effect store. Refuse an entry that
    /// the import would have put elsewhere.
    pub(super) fn keep_dormant(&mut self, list: &[Dormant]) -> Result<()> {
        if list.is_empty() {
            return Ok(());
        }
        let wave = self.wave();
        let data = self.map.catalog();
        let mut played = Vec::new();
        let mut dormant = Vec::new();
        for e in list {
            let modifier = data
                .modifier_rule(&e.id)
                .filter(|r| wave.is_some_and(|w| w.reaches(r.wave)));
            ensure!(
                Dormant::defined(data, &e.id)
                    && (e.permanent || !data.effect_type(&e.id).is_some_and(|k| k.permanent))
                    // A sap coating without combat rules stays here.
                    && (e.permanent || e.id == "sap" || modifier.is_none()),
                "invalid BN effect without behaviour {}",
                e.id
            );
            match data
                .imported_effect_rule(&e.id)
                .filter(|r| wave.is_some_and(|w| w.reaches(r.wave)))
            {
                Some(rule) if !e.permanent && modifier.is_none() => {
                    let seconds = match rule.max_duration {
                        0 => e.seconds,
                        most => e.seconds.min(most),
                    };
                    let level = e.intensity.min(rule.max_intensity);
                    played.push(Span::new(&e.id, &e.part, 0, (seconds, level)));
                }
                _ => dormant.push(e.clone()),
            }
        }
        if let Some(schedule) = &mut self.native_modifiers {
            let schedule = Arc::make_mut(schedule);
            // A snapshot must not load on an import with other entries.
            let mut hash = Fingerprint::new();
            hash.record(&(schedule.rules, list))?;
            schedule.rules = Some(hash.finish());
            schedule.dormant = dormant;
            schedule.keep(data, played);
        }
        Ok(())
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

    /// What: `keep_dormant` keeps a wave-3 effect (`hallu`) dormant on a
    /// `0.209.0` world and plays it on `Wave::CURRENT`. Why: filtering
    /// `effect_rule` by `in_wave(r.wave)` stops future playable effects from
    /// altering earlier imported saves. How: load `data/json` and call
    /// `keep_dormant` under both waves.
    #[test]
    fn keep_dormant_checks_rule_wave() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, _) = crate::Catalog::load_with_maps(&root).unwrap();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["."],
            "terrain": { ".": "t_dirt" }
        }))
        .unwrap();
        let make = |wave| {
            let mut w =
                World::new(spec.build(&data).unwrap(), crate::Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.native_modifiers = Some(std::sync::Arc::new(
                crate::world::ailments::Schedule::imported(&data, 0, 0, Vec::new(), false),
            ));
            w
        };
        let list = [entry("hallu", "num_bp", 30, false)];
        let mut old = make(crate::Wave::of_release("0.209.0").unwrap());
        old.keep_dormant(&list).unwrap();
        assert_eq!(old.native_modifiers.as_ref().unwrap().dormant.len(), 1);
        let mut cur = make(crate::Wave::CURRENT);
        cur.keep_dormant(&list).unwrap();
        assert!(cur.native_modifiers.as_ref().unwrap().dormant.is_empty());
    }
}
