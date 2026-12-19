//! Remaining durations from a BN save share the world clock. Compile a
//! schedule once at import, including delayed effects. Queries never consume a
//! turn, so menu previews, travel, long waits and snapshot replay all agree.
use super::{actors::BODY, Catalog, World};
use crate::{fingerprint::Fingerprint, ModifierRule, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    part: String,
    seconds: u32,
    intensity: u16,
}

impl Entry {
    fn poison(&self) -> bool {
        matches!(self.id.as_str(), "poison" | "badpoison")
    }

    fn valid(&self, rule: &ModifierRule) -> bool {
        (1..=rule.max_intensity).contains(&self.intensity)
            && (rule.max_duration == 0 || self.seconds <= rule.max_duration)
    }

    fn level(&self, rule: &ModifierRule, start: u64, age: u64) -> u16 {
        // BN deserializes the saved intensity verbatim. The first duration
        // change replaces it for effects with an intensity-duration factor.
        if age == 0 {
            return self.intensity;
        }
        if rule.intensity_period > 0 {
            let remaining = u64::from(self.seconds) - age;
            return (remaining / u64::from(rule.intensity_period) + 1)
                .min(u64::from(rule.max_intensity)) as u16;
        }
        if rule.decay_tick == 0 || self.intensity == 1 || rule.max_duration == 0 {
            return self.intensity;
        }
        // effect::decay checks for a full timer before its first decrement.
        let first = start + u64::from(self.seconds == rule.max_duration);
        let tick = u64::from(rule.decay_tick);
        let steps = (start + age) / tick - first / tick;
        (i64::from(self.intensity) + steps as i64 * i64::from(rule.decay_step))
            .clamp(1, i64::from(rule.max_intensity)) as u16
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
        self.symptoms = Some(Baseline {
            painkiller,
            health_target: target.clamp(-200., 200.) as i16,
        });
        self.turn = turn;
        self.entries
            .sort_unstable_by(|a, b| (&a.id, &a.part).cmp(&(&b.id, &b.part)));
        self.rules = self.compile(data)?.rules;
        Ok(self)
    }

    pub(super) fn validate(&self, turn: u32) -> Result<()> {
        let mut last = None;
        ensure!(
            self.turn == turn
                && self
                    .symptoms
                    .map_or(true, |s| (-200..=200).contains(&s.health_target))
                && self.entries.len() <= BODY.len() * crate::catalog::status::IDS.len(),
            "invalid BN modifier epoch or count"
        );
        for e in &self.entries {
            let key = (&e.id, &e.part);
            ensure!(
                crate::catalog::status::IDS.contains(&e.id.as_str())
                    && BODY.contains(&e.part.as_str())
                    && e.seconds <= i32::MAX as u32
                    && (e.seconds != 0 || e.poison())
                    && (1..=1000).contains(&e.intensity)
                    && last.map_or(true, |k| k < key),
                "invalid or duplicate BN modifier"
            );
            last = Some(key);
        }
        Ok(())
    }

    fn compile(&self, data: &Catalog) -> Result<Schedule> {
        let mut hash = Fingerprint::new();
        hash.record(&(self.turn, &self.entries))?;
        let mut used = BTreeSet::new();
        let mut spans = vec![];
        let mut followups = vec![];
        for e in &self.entries {
            let rule = data
                .modifier_rule(&e.id)
                .context("missing BN effect rules")?;
            ensure!(e.valid(rule), "invalid BN {} duration or intensity", e.id);
            used.insert(e.id.as_str());
            spans.push(Span {
                start: 0,
                replaced: None,
                entry: e.clone(),
            });
            if let Some((id, duration)) = &rule.after {
                used.insert(id.as_str());
                followups.push((e.seconds, id.as_str(), *duration));
            }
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
        // A second dose extends an existing whole-body comedown. Never
        // count overlapping doses twice or extend an expired interval.
        followups.sort_unstable();
        for (start, id, seconds) in followups {
            let rule = data.modifier_rule(id).expect("checked above");
            let cap = if rule.max_duration == 0 {
                u32::MAX
            } else {
                rule.max_duration
            };
            let mut duration = seconds.min(cap);
            if let Some(prior) = spans.iter_mut().rev().find(|s| {
                s.entry.id == id && s.entry.part == "num_bp" && s.active(u64::from(start), false)
            }) {
                // Keep the original remaining time visible up to this instant.
                prior.replaced = Some(start);
                let left = prior.entry.seconds - (start - prior.start);
                duration = duration.saturating_add(left).min(cap);
            }
            spans.push(Span {
                start,
                replaced: None,
                entry: Entry {
                    id: id.into(),
                    part: "num_bp".into(),
                    seconds: duration,
                    intensity: 1,
                },
            });
        }
        let symptom_end = spans
            .iter()
            .filter(|span| {
                data.modifier_rule(&span.entry.id)
                    .is_some_and(|r| !r.symptoms.is_empty())
            })
            .map(|span| span.end() + u64::from(span.entry.poison()))
            .max()
            .unwrap_or(0);
        Ok(Schedule {
            turn: self.turn,
            symptom_end,
            rules: hash.finish(),
            spans,
        })
    }

    pub(super) fn apply(&self, world: &mut World<'_>) -> Result<()> {
        let schedule = self.compile(world.map.catalog())?;
        ensure!(
            self.rules == schedule.rules,
            "changed BN modifiers or rules"
        );
        if let Some(s) = self.symptoms {
            world
                .needs
                .as_mut()
                .context("missing survivor needs")?
                .effect_symptoms = Some(crate::EffectSymptoms::new(
                world.combat.0,
                s.painkiller,
                s.health_target,
            ));
        }
        world.native_modifiers = Some(Arc::new(schedule));
        Ok(())
    }
}

#[derive(Debug)]
pub(in crate::world) struct Schedule {
    pub(in crate::world) turn: u32,
    pub(in crate::world) symptom_end: u64,
    pub(in crate::world) rules: u64,
    spans: Vec<Span>,
}

#[derive(Debug)]
struct Span {
    start: u32,
    replaced: Option<u32>,
    entry: Entry,
}

impl Span {
    fn end(&self) -> u64 {
        u64::from(self.start) + u64::from(self.entry.seconds)
    }

    fn active(&self, second: u64, final_poison_turn: bool) -> bool {
        self.replaced.map_or(true, |end| second < u64::from(end))
            && u64::from(self.start) <= second
            && (second < self.end()
                || (final_poison_turn && second == self.end() && self.entry.poison()))
    }
}

/// One active effect from the native survivor, with its actual contribution
/// before the character's attribute and speed limits are applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct NativeModifier<'a> {
    pub id: &'a str,
    pub part: &'a str,
    pub remaining_moves: u64,
    pub intensity: u16,
    pub resisted: bool,
    pub strength: i32,
    pub dexterity: i32,
    pub perception: i32,
    pub intelligence: i32,
    pub speed: i32,
}

impl World<'_> {
    pub fn native_modifier_active(&self, id: &str) -> bool {
        self.native_modifier_active_at(id, self.elapsed_moves / u64::from(MOVES_PER_TURN))
    }

    /// Check a symptom tick within a longer action. Its time is measured in
    /// whole seconds since import, before the tick consumes the next second.
    pub(in crate::world) fn native_modifier_active_at(&self, id: &str, second: u64) -> bool {
        self.active_modifier(id, second, false)
    }

    pub(in crate::world) fn whole_body_modifier_active_at(&self, id: &str, second: u64) -> bool {
        self.active_modifier(id, second, true)
    }

    fn active_modifier(&self, id: &str, second: u64, whole_body: bool) -> bool {
        self.native_modifiers.as_ref().is_some_and(|s| {
            s.spans.iter().any(|span| {
                span.entry.id == id
                    && (!whole_body || span.entry.part == "num_bp")
                    && span.active(second, self.fungal_infections_enabled())
                    && !self.cleared_modifier_at(id, second)
            })
        })
    }

    pub fn native_modifiers(&self) -> impl Iterator<Item = NativeModifier<'_>> + '_ {
        self.modifiers_at(self.elapsed_moves)
    }

    pub(in crate::world) fn modifiers_at(
        &self,
        moves: u64,
    ) -> impl Iterator<Item = NativeModifier<'_>> + '_ {
        let m = u64::from(MOVES_PER_TURN);
        let second = moves / m;
        self.native_modifiers.iter().flat_map(move |schedule| {
            schedule
                .spans
                .iter()
                .filter(move |span| {
                    span.active(second, self.fungal_infections_enabled())
                        && !self.cleared_modifier_at(&span.entry.id, second)
                })
                .map(move |span| {
                    let e = &span.entry;
                    let rule = self
                        .map
                        .catalog()
                        .modifier_rule(&e.id)
                        .expect("validated BN modifier");
                    let resisted = self.resists_modifier(rule, second);
                    let start = u64::from(span.start);
                    let intensity = e.level(rule, u64::from(schedule.turn) + start, second - start);
                    let [strength, dexterity, perception, intelligence, speed] =
                        rule.values(intensity, resisted);
                    NativeModifier {
                        id: &e.id,
                        part: &e.part,
                        remaining_moves: (span.end() * m).saturating_sub(moves),
                        intensity,
                        resisted,
                        strength,
                        dexterity,
                        perception,
                        intelligence,
                        speed,
                    }
                })
        })
    }

    pub(in crate::world) fn resists_modifier(&self, rule: &ModifierRule, second: u64) -> bool {
        rule.resist_traits.iter().any(|id| self.has_mutation(id))
            || rule
                .resist_effects
                .iter()
                .any(|id| self.native_modifier_active_at(id, second))
    }

    pub(in crate::world) fn native_bonus(
        &self,
        attribute: impl Fn(NativeModifier<'_>) -> i32,
    ) -> i32 {
        self.native_modifiers()
            .chain(
                self.inhaled_modifiers_at(self.elapsed_moves)
                    .map(|(_, e)| e),
            )
            .map(attribute)
            .map(i64::from)
            .sum::<i64>()
            .clamp(-1_000_000, 1_000_000) as i32
    }
}
