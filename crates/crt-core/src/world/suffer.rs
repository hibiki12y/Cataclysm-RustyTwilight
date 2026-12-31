//! What traits, habits and shortages do to the survivor on their own. BN
//! checks all of this once a second in `Character::suffer`.
//!
//! A rule is one row of [`RULES`]. It rolls from a stream of its own, which
//! depends only on the game, the row and the second. A new row therefore never
//! changes what the others do, and a rule keeps no random state in the save.

mod bionics;
mod crowd;
mod exhaustion;
mod radiation;
pub use radiation::{rad_badge_color, RadiationStatMods};
mod sunlight;
pub(in crate::world) mod traits;

use super::{World, MOVES_PER_TURN};
use crate::random::Random;

const SECOND: u64 = MOVES_PER_TURN as u64;

pub(in crate::world) struct Suffering {
    /// Names the random stream. Never rename a row or use a name twice.
    pub(in crate::world) name: &'static str,
    /// The wave that added the rule.
    pub(in crate::world) wave: u16,
    /// Whether the rule can do anything now. It must not roll.
    pub(in crate::world) applies: fn(&World<'_>) -> bool,
    /// Gets the seconds since the start of the game and the rolls for this
    /// second. Add `World::effect_epoch` for the time on the calendar.
    pub(in crate::world) act: fn(&mut World<'_>, u64, Random),
}

/// Every rule, in the order in which BN checks them.
const RULES: &[Suffering] = &[
    Suffering {
        name: "datura",
        wave: super::gates::SM_MARLOSS,
        applies: |w| w.ailments_enabled() && w.has_modifier_span("datura"),
        act: |w, second, rolls| w.datura_second(second, rolls),
    },
    crowd::CRUSH,
    // The implants, in the order of BN.
    bionics::SCRUBBER,
    bionics::SCRATCH,
    bionics::DISCHARGE,
    bionics::TRIP,
    bionics::SPASM,
    bionics::SHAKES,
    bionics::ITCHY,
    bionics::GLOWY,
    super::carry::COLLAPSE,
    exhaustion::SYMPTOMS,
    super::hallucinations::TRIP,
    super::tactics::control::ATTENTION,
    super::consumption::SPASM,
    super::consumption::SHAKES,
    super::consumption::NAUSEA,
    super::consumption::BLACKOUT,
    super::consumption::FATIGUE,
    super::vitamins::ROOTS,
    sunlight::SUNLIGHT,
    traits::ASTHMA,
    traits::CHEMIMBALANCE,
    traits::SCHIZOPHRENIC,
    traits::NARCOLEPTIC,
    traits::JITTERY,
    traits::MOODSWINGS,
    traits::SHOUT1,
    traits::SHOUT2,
    traits::SHOUT3,
    traits::PER_SLIME,
    traits::PYROMANIA,
    traits::OUTDOOR_SLEEP,
    radiation::DAMAGE,
    radiation::SICKNESS,
    radiation::RADIOGENIC,
    super::items::relics::SUFFERING,
];

/// Precompute the stream tag for a rule name in `const` or runtime context.
pub(super) const fn stream_tag(name: &str) -> u64 {
    let bytes = name.as_bytes();
    let mut tag = 0x7375_6666_6572_u64;
    let mut i = 0;
    while i < bytes.len() {
        let mut z = (tag ^ bytes[i] as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        tag = z ^ (z >> 31);
        i += 1;
    }
    tag
}

/// Mix a precomputed stream tag with the world seed and second.
pub(super) fn stream_with_tag(seed: u64, tag: u64, second: u64) -> Random {
    Random(Random(Random(seed ^ tag).next() ^ second).next())
}

/// Hash the name, so that the place of a row in the list does not matter.
pub(super) fn stream(seed: u64, name: &str, second: u64) -> Random {
    stream_with_tag(seed, stream_tag(name), second)
}

fn mutation_only(name: &str) -> bool {
    matches!(
        name,
        "roots3"
            | "sunlight_traits"
            | "radiation_radiogenic"
            | "trait_asthma"
            | "trait_chemimbalance"
            | "trait_narcoleptic"
            | "trait_jittery"
            | "trait_moodswings"
            | "trait_shout1"
            | "trait_shout2"
            | "trait_shout3"
            | "trait_per_slime"
            | "trait_pyromania"
            | "trait_outdoor_sleep"
    )
}

impl World<'_> {
    /// True when any `suffer` rule could actually mutate world state on the
    /// next second (used to safely coalesce uneventful ticks and skip inert loops).
    pub(in crate::world) fn has_active_suffer(&self) -> bool {
        if self.environment.is_none() {
            return false;
        }
        let any_mut = self.has_any_mutation_source();
        RULES.iter().any(|rule| {
            !(mutation_only(rule.name) && !any_mut)
                && self.in_wave(rule.wave)
                && (rule.applies)(self)
        })
    }

    /// Run the rules for every second since `start`.
    pub(super) fn suffer(&mut self, start: u64) {
        if start / SECOND >= self.elapsed_moves / SECOND || !self.has_active_suffer() {
            return;
        }
        self.suffer_from(RULES, start);
    }

    fn suffer_from(&mut self, rules: &[Suffering], start: u64) {
        let Some(seed) = self.environment.as_ref().map(|e| e.seed) else {
            return;
        };
        let rules: Vec<(&Suffering, u64)> = rules
            .iter()
            .filter(|r| self.in_wave(r.wave))
            .map(|r| (r, stream_tag(r.name)))
            .collect();
        if rules.is_empty() {
            return;
        }
        for second in start / SECOND + 1..=self.elapsed_moves / SECOND {
            for &(rule, tag) in &rules {
                if self.hp == 0 {
                    return;
                }
                if (rule.applies)(self) {
                    (rule.act)(self, second, stream_with_tag(seed, tag, second));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calendar, Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;
    use std::{collections::BTreeSet, path::Path};

    // The rules below write what they did into numbers of the save that
    // nothing else changes while the survivor rests for a few seconds.
    const TIRE: Suffering = Suffering {
        name: "tire",
        wave: 2,
        applies: |w| w.needs().is_some(),
        act: |w, _, mut rolls| w.needs.as_mut().unwrap().fatigue += rolls.below(1000) as i32,
    };
    const PARCH: Suffering = Suffering {
        name: "parch",
        wave: 2,
        applies: |_| true,
        act: |w, _, mut rolls| w.needs.as_mut().unwrap().stimulant += rolls.below(1000) as i32,
    };
    const NEVER: Suffering = Suffering {
        name: "never",
        wave: 2,
        applies: |_| false,
        act: |_, _, _| unreachable!("the rule does not apply"),
    };

    fn data() -> Catalog {
        Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap()
    }

    fn world(data: &Catalog, wave: Wave) -> World<'_> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 0 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::default(), 42).unwrap();
        w.elapsed_moves = 10 * SECOND;
        w
    }

    fn state(w: &World<'_>) -> String {
        serde_json::to_string(&w.snapshot().unwrap()).unwrap()
    }

    /// Two rules must never share luck, and a new row must not change an old
    /// one. Run one rule alone, both, and both in the other order, and compare
    /// what each did. Splitting the time changes nothing either.
    #[test]
    fn every_rule_has_its_own_luck() {
        let data = data();
        let start = world(&data, Wave::CURRENT);
        let outcome = |rules: &[Suffering], parts: &[u64]| {
            let mut w = start.clone();
            for part in parts.windows(2) {
                w.elapsed_moves = part[1] * SECOND;
                w.suffer_from(rules, part[0] * SECOND);
            }
            let needs = w.needs().unwrap();
            (needs.fatigue, needs.stimulant)
        };
        let alone = outcome(&[TIRE], &[0, 10]);
        let both = outcome(&[TIRE, PARCH, NEVER], &[0, 10]);
        assert!(alone.0 > 0 && alone.1 == 0);
        assert_eq!(both.0, alone.0);
        assert_ne!(both.0, both.1);
        assert_eq!(both, outcome(&[PARCH, TIRE], &[0, 10]));
        assert_eq!(both, outcome(&[TIRE, PARCH], &[0, 3, 4, 10]));
    }

    /// The registered names have to differ, because the name is the stream.
    /// Without a rule for the game, time leaves no trace. That also holds for
    /// a game from before the wave of the rule.
    #[test]
    fn no_rule_means_no_change() {
        let names: BTreeSet<_> = RULES.iter().map(|r| r.name).collect();
        assert_eq!(names.len(), RULES.len());
        let data = data();
        let mut w = world(&data, Wave::CURRENT);
        let before = state(&w);
        w.suffer_from(&[], 0);
        w.suffer_from(&[NEVER], 0);
        assert_eq!(state(&w), before);
        let mut older = world(&data, Wave::of_release("0.208.0").unwrap());
        let before = state(&older);
        older.suffer_from(&[TIRE, PARCH], 0);
        older.suffer(0);
        assert_eq!(state(&older), before);
    }

    /// Nothing happens to the dead. The first rule kills, so the second one
    /// must not run, not even in the seconds that are left.
    #[test]
    fn a_death_ends_the_list() {
        const KILL: Suffering = Suffering {
            name: "kill",
            wave: 2,
            applies: |_| true,
            act: |w, second, _| {
                if second == 3 {
                    w.hp = 0;
                }
            },
        };
        let data = data();
        let start = world(&data, Wave::CURRENT);
        let mut w = start.clone();
        w.suffer_from(&[KILL, TIRE], 0);
        let mut short = start.clone();
        short.elapsed_moves = 2 * SECOND;
        short.suffer_from(&[TIRE], 0);
        assert_eq!(w.needs().unwrap().fatigue, short.needs().unwrap().fatigue);
    }

    /// What: `const fn stream_tag` and `stream_with_tag` produce the exact same RNG
    /// sequence as the legacy byte-fold `Random(tag ^ byte).next()` formula.
    /// Why: precomputing rule tags once per `suffer_from` must not alter any roll.
    /// How: compare `stream_with_tag` against the legacy loop for every row in `RULES`
    /// plus edge-case names across multiple seeds and seconds.
    #[test]
    fn stream_tag_matches_byte_fold_formula() {
        let legacy = |seed: u64, name: &str, second: u64| {
            let tag = name.bytes().fold(0x7375_6666_6572, |tag, byte| {
                Random(tag ^ u64::from(byte)).next()
            });
            Random(Random(Random(seed ^ tag).next() ^ second).next())
        };
        let names = RULES
            .iter()
            .map(|r| r.name)
            .chain(["", "a", "multi_byte_é"]);
        for name in names {
            let tag = stream_tag(name);
            for (seed, second) in [(0, 1), (7, 42), (u64::MAX, 28_800)] {
                let mut fast = stream_with_tag(seed, tag, second);
                let mut old = legacy(seed, name, second);
                assert_eq!(
                    (fast.next(), fast.next()),
                    (old.next(), old.next()),
                    "name={name:?} seed={seed} second={second}"
                );
            }
        }
    }
}
