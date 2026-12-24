//! Numeric fields used by Character::process_one_effect. Each pair is the
//! ordinary and resisted column. Missing chance on a nonzero amount is a
//! guaranteed activation, while a cough or vomit needs an explicit chance.
use super::ModifierRule;
use crate::random::Random;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Symptom {
    HealthTarget,
    Health,
    Thirst,
    Fatigue,
    Pain,
    Damage,
    Sleep,
    Painkiller,
    Cough,
    Vomit,
    Stamina,
    Stimulant,
    Radiation,
}

use Symptom::*;

const CHANNELS: [(Symptom, &str); 13] = [
    (HealthTarget, "h_mod"),
    (Health, "health"),
    (Thirst, "thirst"),
    (Fatigue, "fatigue"),
    (Pain, "pain"),
    (Damage, "hurt"),
    (Sleep, "sleep"),
    (Painkiller, "pkill"),
    (Cough, "cough"),
    (Vomit, "vomit"),
    (Stamina, "stamina"),
    (Stimulant, "stim"),
    (Radiation, "rad"),
];

#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Parameter {
    base: [f64; 2],
    scale: [f64; 2],
}

impl Parameter {
    fn read(row: &Value, key: &str) -> Result<Self> {
        let pair = |block: &str| -> Result<[f64; 2]> {
            let Some(v) = row[block].get(key) else {
                return Ok([0.; 2]);
            };
            let fields = v.as_array().context("invalid timed effect values")?;
            ensure!(
                (1..=2).contains(&fields.len()),
                "expected one or two values for {key}"
            );
            let number = |v: &Value| -> Result<f64> {
                let n = v.as_f64().context("invalid timed effect value")?;
                ensure!(n.abs() <= 1_000_000., "excessive amount for {key}");
                Ok(n)
            };
            let first = number(&fields[0])?;
            Ok([first, fields.get(1).map_or(Ok(first), number)?])
        };
        Ok(Self {
            base: pair("base_mods")?,
            scale: pair("scaling_mods")?,
        })
    }

    fn value(self, level: Level) -> f64 {
        self.base[level.column] + self.scale[level.column] * level.extra
    }

    fn at(self, level: Level) -> i32 {
        self.value(level) as i32
    }

    // effect::activated converts the two chance components to integers
    // separately. A denominator that cancelled to zero is not an omitted one.
    fn chance(self, level: Level) -> (i32, bool) {
        let base = self.base[level.column] as i32;
        let scale = (self.scale[level.column] * level.extra) as i32;
        (base + scale, base != 0 || scale != 0)
    }
}

#[derive(Clone, Copy)]
struct Level {
    column: usize,
    extra: f64,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SymptomRule {
    pub(crate) kind: Symptom,
    min: Parameter,
    max: Parameter,
    lower: Parameter,
    upper: Parameter,
    top: Parameter,
    bottom: Parameter,
    tick: Parameter,
    pub(crate) sizing: bool,
    pub(crate) harmful: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Pulse {
    pub(crate) kind: Symptom,
    pub(crate) min: i32,
    pub(crate) max: i32,
    pub(crate) lower: i32,
    pub(crate) upper: i32,
    numerator: i32,
    denominator: i32,
    tick: i32,
    pub(crate) sizing: bool,
    pub(crate) harmful: bool,
}

impl SymptomRule {
    pub(super) fn load(raw: &Value) -> Result<Vec<Self>> {
        let mut rules = Vec::new();
        for (kind, prefix) in CHANNELS {
            let key = |suffix: &str| format!("{prefix}_{suffix}");
            let start = key(if matches!(kind, Cough | Vomit) {
                "chance"
            } else {
                "min"
            });
            let max = key("max");
            if !["base_mods", "scaling_mods"]
                .iter()
                .any(|block| raw[*block].get(&start).is_some() || raw[*block].get(&max).is_some())
            {
                continue;
            }
            let field = |suffix: &str| Parameter::read(raw, &key(suffix));
            let flag = |name: &str| {
                raw.get(name).map_or(Ok(false), |v| {
                    v.as_bool().context("invalid timed effect flag")
                })
            };
            rules.push(Self {
                kind,
                min: field("min")?,
                max: field("max")?,
                lower: field("min_val")?,
                upper: field("max_val")?,
                top: field("chance")?,
                bottom: field("chance_bot")?,
                tick: field("tick")?,
                sizing: matches!(kind, Pain | Damage) && flag(&key("sizing"))?,
                harmful: kind == Cough && flag("harmful_cough")?,
            });
        }
        Ok(rules)
    }

    /// What a new effect changes once, before its first turn. The amount
    /// needs no luck, but the limits of the channel still hold.
    pub(super) fn onset(raw: &Value) -> Result<Vec<Self>> {
        let mut rules = Vec::new();
        for (kind, prefix) in CHANNELS {
            let amount = format!("{prefix}_amount");
            if ["base_mods", "scaling_mods"]
                .iter()
                .all(|block| raw[*block].get(&amount).is_none())
            {
                continue;
            }
            let field = |suffix: &str| Parameter::read(raw, &format!("{prefix}_{suffix}"));
            rules.push(Self {
                kind,
                min: field("amount")?,
                max: Parameter::default(),
                lower: field("min_val")?,
                upper: field("max_val")?,
                top: Parameter::default(),
                bottom: Parameter::default(),
                tick: Parameter::default(),
                sizing: false,
                harmful: false,
            });
        }
        Ok(rules)
    }

    pub(crate) fn at(&self, intensity: u16, resisted: bool) -> Pulse {
        let level = Level {
            column: usize::from(resisted),
            extra: f64::from(intensity.saturating_sub(1)),
        };
        let (top, _) = self.top.chance(level);
        let (bottom, has_bottom) = self.bottom.chance(level);
        let tick = self.tick.chance(level).0;
        let (numerator, denominator) = if matches!(self.kind, Cough | Vomit) && top <= 0 {
            (0, 1)
        } else if has_bottom {
            (top, bottom)
        } else {
            (1, if top == 0 { 1 } else { top })
        };
        Pulse {
            kind: self.kind,
            min: self.min.at(level),
            max: self.max.at(level),
            lower: self.lower.at(level),
            upper: self.upper.at(level),
            numerator,
            denominator,
            tick: if tick == 0 { 1 } else { tick },
            sizing: self.sizing,
            harmful: self.harmful,
        }
    }
}

impl ModifierRule {
    /// Compare the BN data table without drawing a random value. Each row is
    /// average amount, lower and upper bounds, explicitly configured odds
    /// per million turns, body size adjustment and harmful cough flag.
    /// get_percentage uses a zero amount, so a guaranteed numeric change
    /// with no explicit chance has a zero in the odds column.
    pub fn symptom_profiles(&self, intensity: u16, resisted: bool) -> BTreeMap<String, [i64; 6]> {
        let intensity = intensity.clamp(1, self.max_intensity);
        let level = Level {
            column: usize::from(resisted),
            extra: f64::from(intensity - 1),
        };
        self.symptoms
            .iter()
            .filter_map(|r| {
                let pulse = r.at(intensity, resisted);
                let avg = if pulse.max == 0 {
                    pulse.min
                } else {
                    ((r.min.value(level) + r.max.value(level)) / 2.) as i32
                };
                let odds = if r.top.chance(level).0 <= 0 || pulse.denominator == 0 {
                    0
                } else {
                    let percentage =
                        100. * f64::from(pulse.numerator) / f64::from(pulse.denominator);
                    (percentage / f64::from(pulse.tick.max(1)) * 10_000.).round() as i64
                };
                let values = [
                    i64::from(avg),
                    i64::from(pulse.lower),
                    i64::from(pulse.upper),
                    odds,
                    i64::from(pulse.sizing),
                    i64::from(pulse.harmful),
                ];
                let (_, name) = CHANNELS.iter().find(|(kind, _)| *kind == r.kind)?;
                (values != [0; 6]).then(|| (name.to_ascii_uppercase(), values))
            })
            .collect()
    }
}

impl Pulse {
    pub(crate) fn possible(self) -> bool {
        self.tick > 0
            && self.denominator > 0
            && self.numerator > 0
            && (self.min != 0 || self.max != 0 || matches!(self.kind, Cough | Vomit))
    }

    /// Draw only when the effect is due. No random state is used by a preview.
    pub(crate) fn draw(self, when: u64, multiplier: f64, rng: &mut Random) -> Option<i32> {
        if !self.possible() || when % self.tick as u64 != 0 {
            return None;
        }
        let amount = if self.max == 0 || self.min == self.max {
            self.min
        } else {
            let low = self.min.min(self.max);
            let n = u64::from(self.min.abs_diff(self.max)) + 1;
            (i64::from(low) + rng.below(n) as i64) as i32
        };
        if amount == 0 && !matches!(self.kind, Cough | Vomit) {
            return None;
        }
        let chance = f64::from(self.numerator) * multiplier / f64::from(self.denominator);
        (chance >= 1. || (chance > 0. && rng.uniform() <= chance)).then_some(amount)
    }

    /// BN's bound_mod_to_vals only limits an increase or decrease. A cap
    /// below the current value must not lower that value.
    pub(crate) fn bounded(self, current: i32, delta: i32) -> i32 {
        if self.upper != 0 && current.saturating_add(delta) > self.upper {
            self.upper.saturating_sub(current).max(0)
        } else if self.lower != 0 && current.saturating_add(delta) < self.lower {
            self.lower.saturating_sub(current).min(0)
        } else {
            delta
        }
    }
}
