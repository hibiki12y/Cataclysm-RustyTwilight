//! The five deterministic character modifiers used by Character::reset_stats
//! and recalc_speed_bonus. Random symptoms use separate effect callbacks.

pub(crate) mod symptoms;
use super::Catalog;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use symptoms::SymptomRule;

// Only effects with a countdown are eligible here. Wounds, food poisoning,
// temperature, grabs, spells and indefinite statuses already use other clocks.
pub(crate) const IDS: &[&str] = &[
    "dazed",
    "antitoxin",
    "poison",
    "badpoison",
    "tpollen",
    "paralyzepoison",
    "glare",
    "snow_glare",
    "smoke",
    "teargas",
    "spores",
    "visuals",
    "rat",
    "shakes",
    "motor_seizure",
    "slimed",
    "blisters",
    "formication",
    "sap",
    "jetinjector",
    "stimpack",
    "adrenaline",
    "adrenaline_comedown",
    "adrenaline_mycus",
    "meth",
    "cig",
    "cocaine_high",
    "weed_high",
    "drunk",
    "asthma",
    "relax_gas",
    "datura",
    "lack_sleep",
    "zapped",
    "panacea",
    "supercharged",
    "migo_atmosphere",
    "fetid_goop",
    "command_buff",
];
const STATS: [&str; 5] = ["str_mod", "dex_mod", "per_mod", "int_mod", "speed_mod"];

#[derive(Debug, Clone, Serialize)]
pub struct ModifierRule {
    pub max_intensity: u16,
    pub(crate) max_duration: u32,
    pub(crate) intensity_period: u32,
    pub(crate) decay_tick: u32,
    pub(crate) decay_step: i16,
    pub(crate) resist_traits: Vec<String>,
    pub(crate) resist_effects: Vec<String>,
    pub(crate) after: Option<(String, u32)>,
    pub(crate) has_symptoms: bool,
    // Included separately in the v0.106 fingerprint. The serialized rule
    // preceding it is part of the v0.101 save format.
    #[serde(skip)]
    pub(crate) symptoms: Vec<SymptomRule>,
    base: [[f64; 2]; 5],
    scaling: [[f64; 2]; 5],
}

fn seconds(raw: &Value) -> Result<u32> {
    let n = raw
        .as_i64()
        .or_else(|| super::duration(raw))
        .context("invalid effect duration")?;
    u32::try_from(n).context("effect duration out of range")
}

fn columns(raw: &Value) -> Result<[[f64; 2]; 5]> {
    let mut pairs = [[0.; 2]; 5];
    for (i, name) in STATS.iter().enumerate() {
        let Some(column) = raw.get(*name) else {
            continue;
        };
        let values = column.as_array().context("invalid effect modifier")?;
        ensure!(
            (1..=2).contains(&values.len()),
            "expected one or two values for {name}"
        );
        for (index, value) in values.iter().enumerate() {
            let amount = value.as_f64().context("non-numeric effect modifier")?;
            ensure!(amount.abs() <= 10_000., "excessive effect modifier");
            pairs[i][index] = amount;
        }
        if values.len() == 1 {
            pairs[i][1] = pairs[i][0];
        }
    }
    Ok(pairs)
}

impl ModifierRule {
    pub(super) fn load(table: &mut BTreeMap<String, Self>, raw: &Value) -> Result<()> {
        let Some(id) = raw["id"].as_str().filter(|id| IDS.contains(id)) else {
            return Ok(());
        };
        if raw["permanent"] == true {
            table.remove(id);
            return Ok(());
        }
        let max_intensity = raw
            .get("max_intensity")
            .map_or(Ok(1), |v| serde_json::from_value::<u16>(v.clone()))?;
        ensure!(
            (1..=1000).contains(&max_intensity),
            "invalid maximum effect intensity"
        );
        let duration = |key: &str| raw.get(key).map_or(Ok(0), seconds);
        let list = |key: &str| -> Result<Vec<String>> {
            Ok(raw
                .get(key)
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or_default())
        };
        let after = raw["effects_on_remove"]
            .as_array()
            .and_then(|a| a.first())
            .filter(|e| id == "adrenaline" && e["effect_type"] == "adrenaline_comedown")
            .map(|e| seconds(&e["duration"]).map(|n| ("adrenaline_comedown".to_owned(), n)))
            .transpose()?;
        let has_symptoms = ["base_mods", "scaling_mods"].iter().any(|name| {
            raw[*name]
                .as_object()
                .is_some_and(|obj| obj.keys().any(|key| !STATS.contains(&key.as_str())))
        });
        table.insert(
            id.into(),
            Self {
                max_intensity,
                max_duration: duration("max_duration")?,
                intensity_period: duration("int_dur_factor")?,
                decay_tick: duration("int_decay_tick")?,
                decay_step: raw
                    .get("int_decay_step")
                    .map_or(Ok(-1), |v| serde_json::from_value(v.clone()))?,
                resist_traits: list("resist_traits")?,
                resist_effects: list("resist_effects")?,
                after,
                has_symptoms,
                symptoms: SymptomRule::load(raw)?,
                base: columns(&raw["base_mods"])?,
                scaling: columns(&raw["scaling_mods"])?,
            },
        );
        Ok(())
    }

    /// Strength, dexterity, perception, intelligence and speed, in that order.
    /// As in effect::get_mod, truncate the sum once per effect and attribute.
    pub fn values(&self, intensity: u16, reduced: bool) -> [i32; 5] {
        let column = usize::from(reduced);
        let count = f64::from(intensity.clamp(1, self.max_intensity) - 1);
        std::array::from_fn(|index| {
            (self.base[index][column] + self.scaling[index][column] * count) as i32
        })
    }
}

impl Catalog {
    pub fn modifier_rule(&self, id: &str) -> Option<&ModifierRule> {
        self.status.get(id)
    }

    pub fn modifier_rules(&self) -> impl ExactSizeIterator<Item = (&str, &ModifierRule)> {
        self.status.iter().map(|(id, r)| (id.as_str(), r))
    }
}
