//! The timed effects in a BN save. The import keeps the rows of the save. In
//! the world they become the first spans of the one effect timeline, which
//! `ailments` owns.
use super::{actors::BODY, effects::decimal, Catalog, World};
use crate::world::{
    ailments::{Schedule, Span},
    SaveFault,
};
use crate::{fingerprint::Fingerprint, ModifierRule};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    part: String,
    seconds: u32,
    intensity: u16,
}

impl Entry {
    fn valid(&self, rule: &ModifierRule) -> bool {
        (1..=rule.max_intensity).contains(&self.intensity)
            && (rule.max_duration == 0 || self.seconds <= rule.max_duration)
    }

    fn span(&self) -> Span {
        Span::new(&self.id, &self.part, 0, (self.seconds, self.intensity))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Modifiers {
    turn: u32,
    entries: Vec<Entry>,
    rules: u64,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    symptoms: Option<Baseline>,
}

/// Values already present at save time. Never reapply an effect's
/// one-shot amount to an imported survivor.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    painkiller: u16,
    health_target: i16,
    /// The part of the target below one point, in ten thousandths.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    target_fraction: Option<i32>,
}

impl Modifiers {
    pub(super) fn includes_symptoms(&self) -> bool {
        self.symptoms.is_some()
    }

    pub(super) fn push(&mut self, id: &str, part: &str, seconds: u32, intensity: u16) {
        self.entries.push(Entry {
            id: id.into(),
            part: part.into(),
            seconds,
            intensity,
        });
    }

    pub(super) fn finish(
        mut self,
        turn: u32,
        data: &Catalog,
        painkiller: u16,
        target: f32,
    ) -> Result<Self> {
        ensure!(target.is_finite(), "invalid BN health target");
        let (points, target_fraction) = decimal(target.clamp(-200., 200.));
        self.symptoms = Some(Baseline {
            painkiller,
            health_target: points as i16,
            target_fraction,
        });
        self.turn = turn;
        self.entries
            .sort_unstable_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        self.rules = self.fingerprint(data)?;
        Ok(self)
    }

    /// From wave 2 a row may be in its last turn, which has no seconds left.
    pub(super) fn validate(&self, turn: u32, last_turn: bool) -> Result<()> {
        let mut last = None;
        ensure!(
            self.turn == turn
                && self
                    .symptoms
                    .map_or(true, |s| (-200..=200).contains(&s.health_target)
                        && s.target_fraction
                            .map_or(true, |n| n.unsigned_abs() < 10_000))
                && self.entries.len() <= BODY.len() * crate::catalog::status::IDS.len(),
            "invalid BN modifier epoch or count"
        );
        for e in &self.entries {
            let key = (&e.id, &e.part);
            ensure!(
                crate::catalog::status::IDS.contains(&e.id.as_str())
                    && BODY.contains(&e.part.as_str())
                    && e.seconds <= i32::MAX as u32
                    && (e.seconds != 0
                        || last_turn
                        || matches!(e.id.as_str(), "poison" | "badpoison"))
                    && (1..=1000).contains(&e.intensity)
                    && last.map_or(true, |k| k < key),
                "invalid or duplicate BN modifier"
            );
            last = Some(key);
        }
        Ok(())
    }

    /// Bind the saved rows to the rules that will play them.
    fn fingerprint(&self, data: &Catalog) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&(self.turn, &self.entries))?;
        let mut used = BTreeSet::new();
        for e in &self.entries {
            let rule = data
                .modifier_rule(&e.id)
                .context("missing BN effect rules")?;
            ensure!(e.valid(rule), SaveFault::EffectDose(e.id.clone()));
            used.insert(e.id.as_str());
            used.extend(rule.after.as_ref().map(|(id, _)| id.as_str()));
        }
        if let Some(initial) = self.symptoms {
            hash.record(&initial)?;
        }
        for id in used {
            let rules = data
                .modifier_rule(id)
                .context("missing BN follow-up effect")?;
            hash.record(&(id, rules))?;
            if self.includes_symptoms() {
                hash.record(&rules.symptoms)?;
            }
        }
        Ok(hash.finish())
    }

    pub(super) fn apply(&self, world: &mut World<'_>) -> Result<()> {
        let data = world.map.catalog();
        ensure!(
            self.rules == self.fingerprint(data)?,
            "changed BN modifiers or rules"
        );
        let spans = self.entries.iter().map(Entry::span).collect();
        let schedule = Schedule::imported(
            data,
            u64::from(self.turn),
            self.rules,
            spans,
            world.in_wave(2),
        );
        if let Some(s) = self.symptoms {
            let illness = world.imported_effects.and_then(|e| e.illness);
            world
                .needs
                .as_mut()
                .context("missing survivor needs")?
                .effect_symptoms = Some(
                crate::EffectSymptoms::new(world.combat.0, s.painkiller, s.health_target)
                    .with_fractions(
                        s.target_fraction.unwrap_or(0),
                        illness.and_then(|i| i.health_fraction).unwrap_or(0),
                    ),
            );
        }
        world.native_modifiers = Some(schedule.into());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `target_fraction = Some(i32::MIN)` fails validation cleanly.
    /// Why: `i32::MIN.abs()` panics in debug and wraps negative in release.
    /// How: validate a modifier snapshot with `target_fraction: Some(i32::MIN)`.
    #[test]
    fn min_i32_target_fraction_is_rejected() {
        let saved = Modifiers {
            turn: 0,
            entries: Vec::new(),
            rules: 0,
            symptoms: Some(Baseline {
                painkiller: 0,
                health_target: 0,
                target_fraction: Some(i32::MIN),
            }),
        };
        assert!(saved.validate(0, false).is_err());
    }
}
