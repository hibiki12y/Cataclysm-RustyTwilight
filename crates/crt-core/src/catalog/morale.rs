//! The mood entries of morale_types.json and the effects that hold a mood.
//! BN names an entry after its type and, for food and books, after an item.
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{duration, Catalog};

/// One record of morale_types.json.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MoraleType {
    /// The English text. `%s` stands for the item of the entry.
    pub text: String,
    /// Such an entry stays until its cause ends. All others wear off.
    pub permanent: bool,
}

/// The mood that an effect holds while it lasts. JSON may use fractions, so
/// the amounts are thousandths. BN drops the rest of the sum.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EffectMood {
    pub kind: String,
    base: i32,
    scaling: i32,
    /// The intensity follows the remaining time in steps of this many seconds.
    period: u32,
    max_intensity: u16,
    max_effective: u16,
}

impl EffectMood {
    pub(crate) fn points(&self, intensity: u16) -> i32 {
        let level = match self.max_effective {
            0 => intensity,
            max => intensity.min(max),
        };
        let sum = i64::from(self.base) + i64::from(self.scaling) * (i64::from(level) - 1);
        (sum / 1000).clamp(i32::MIN.into(), i32::MAX.into()) as i32
    }

    /// effect::set_duration recomputes the intensity with every new time.
    pub(crate) fn intensity(&self, remaining: u32, current: u16) -> u16 {
        match self.period {
            0 => current,
            period => (remaining / period + 1).min(u32::from(self.max_intensity)) as u16,
        }
    }

    fn read(record: &Value) -> Result<Option<Self>> {
        let Some(kind) = record["morale"].as_str() else {
            return Ok(None);
        };
        // The second number applies to a survivor who resists the effect.
        let amount = |table: &str| -> Result<i32> {
            let Some(value) = record[table]["morale"].get(0) else {
                return Ok(0);
            };
            let n = value.as_f64().context("non-numeric effect mood")?;
            ensure!(n.abs() <= 10_000., "excessive effect mood");
            Ok((n * 1000.).round() as i32)
        };
        let intensity = |key: &str, missing: u16| -> Result<u16> {
            record.get(key).map_or(Ok(missing), |n| {
                u16::deserialize(n).context("invalid effect intensity")
            })
        };
        let period = record.get("int_dur_factor").map_or(Ok(0), |raw| {
            raw.as_i64()
                .or_else(|| duration(raw))
                .and_then(|n| u32::try_from(n).ok())
                .context("invalid effect intensity period")
        })?;
        Ok(Some(Self {
            kind: kind.to_owned(),
            base: amount("base_mods")?,
            scaling: amount("scaling_mods")?,
            period,
            max_intensity: intensity("max_intensity", 1)?.max(1),
            max_effective: intensity("max_effective_intensity", 0)?,
        }))
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Moods {
    types: BTreeMap<String, MoraleType>,
    /// Abstract types. They only serve as parents.
    templates: BTreeMap<String, MoraleType>,
    effects: BTreeMap<String, EffectMood>,
}

impl Moods {
    /// A later mod replaces the type of an earlier one. As in BN's generic
    /// factory, a copy takes from its parent what it does not say itself.
    pub(super) fn add_type(&mut self, text: &str) -> Result<()> {
        let row: Value = serde_json::from_str(text)?;
        let word = |key: &str| row[key].as_str().filter(|word| !word.is_empty());
        let id = word("id")
            .or_else(|| word("abstract"))
            .context("missing morale type id")?;
        let parent = word("copy-from").and_then(|parent| {
            self.types
                .get(parent)
                .or_else(|| self.templates.get(parent))
        });
        let name = &row["text"];
        let name = name.as_str().or_else(|| name["str"].as_str());
        let text = name
            .map(str::to_owned)
            .or_else(|| parent.as_ref().map(|p| p.text.clone()))
            .context("missing morale type text")?;
        let permanent = row["permanent"]
            .as_bool()
            .unwrap_or_else(|| parent.is_some_and(|p| p.permanent));
        let table = match word("id") {
            Some(_) => &mut self.types,
            None => &mut self.templates,
        };
        table.insert(id.to_owned(), MoraleType { text, permanent });
        Ok(())
    }

    pub(super) fn add_effect(&mut self, record: &Value) -> Result<()> {
        let Some(id) = record["id"].as_str() else {
            return Ok(());
        };
        match EffectMood::read(record)? {
            Some(mood) => self.effects.insert(id.to_owned(), mood),
            None => self.effects.remove(id),
        };
        Ok(())
    }
}

impl Catalog {
    pub fn morale_type(&self, id: &str) -> Option<&MoraleType> {
        self.moods.types.get(id)
    }

    /// Every type with its id, in the order of the ids.
    pub fn morale_types(&self) -> impl Iterator<Item = (&str, &MoraleType)> {
        self.moods
            .types
            .iter()
            .map(|(id, kind)| (id.as_str(), kind))
    }

    pub(crate) fn effect_mood(&self, effect: &str) -> Option<&EffectMood> {
        self.moods.effects.get(effect)
    }
}
