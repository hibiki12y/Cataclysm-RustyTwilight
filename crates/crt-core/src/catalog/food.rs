//! Resolve the edible slots independently of medical COMESTIBLE items.
//! BN interprets numeric spoilage values in hours, and strings as durations.

mod details;
pub(crate) use details::DietTraits;
pub use details::FoodDetails;
pub(super) use details::Nutrition;

use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{
    items::{assigned, Members},
    Catalog, ItemDefinition, OptionFault, Wanted,
};
use crate::Item;

/// Only always-on, inline enchantments confer food immunity here.
pub(super) fn food_immunity(enchantments: &Value, name: &str) -> bool {
    enchantments.as_array().into_iter().flatten().any(|entry| {
        entry.get("condition").is_none()
            && entry.get("conditions").is_none()
            && entry["flags"]
                .as_array()
                .is_some_and(|flags| flags.iter().any(|flag| flag == name))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FoodStats {
    /// Template energy, before the raw food penalty.
    pub kcal: i32,
    pub quench: i32,
    pub portions: u16,
    /// Zero for shelf-stable food.
    pub spoils_seconds: u64,
    pub healthy: i32,
    pub stimulant: i32,
    pub fatigue_mod: i32,
    pub drink: bool,
    pub raw: bool,
    pub unsafe_to_eat: bool,
    pub parasites: u32,
    pub contamination: u8,
}

impl FoodStats {
    /// Character::compute_default_effective_kcal for an unmodified human.
    pub fn effective_kcal(&self) -> i32 {
        if self.raw {
            (self.kcal as f32 * 0.75) as i32
        } else {
            self.kcal
        }
    }
}

/// Oral treatments resolved from inherited COMESTIBLE use actions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Medicine {
    WeakAntibiotic,
    Antibiotic,
    StrongAntibiotic,
    Antiparasitic,
}

/// Per-five-minute rates from game_balance.jsonc. A multiplier of 1.0
/// consumes 2500 kcal per day and adds 12 thirst and fatigue per hour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct NeedsRates {
    pub hunger: f32,
    pub thirst: f32,
    pub fatigue: f32,
    pub sickness_min: u32,
    pub sickness_max: u32,
    pub health_threshold: i32,
}

impl Default for NeedsRates {
    fn default() -> Self {
        Self {
            hunger: 1.0,
            thirst: 1.0,
            fatigue: 1.0,
            sickness_min: 360,
            sickness_max: 3600,
            health_threshold: 100,
        }
    }
}

impl Catalog {
    pub fn food_stats(&self, item: Item) -> Option<&FoodStats> {
        self.items.food.get(&item)
    }

    pub fn needs_rates(&self) -> NeedsRates {
        self.needs
    }
}

pub(crate) fn duration(value: &Value) -> Option<i64> {
    if let Some(hours) = value.as_i64() {
        return hours.checked_mul(3600);
    }
    let mut rest = value.as_str()?.trim();
    let mut total = 0i64;
    let mut found = false;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit() && c != '-' && c != '+')?;
        let n = rest[..digits].parse::<i64>().ok()?;
        rest = rest[digits..].trim_start();
        let end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let (name, tail) = rest.split_at(end);
        rest = tail.trim_start();
        let unit = match name {
            "s" | "t" | "second" | "seconds" | "turn" | "turns" => 1,
            "m" | "minute" | "minutes" => 60,
            "h" | "hour" | "hours" => 3600,
            "d" | "day" | "days" => 86400,
            "w" | "week" | "weeks" => 604800,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(unit)?)?;
        found = true;
    }
    found.then_some(total)
}

#[derive(Default)]
pub(super) struct Options {
    pub(super) rates: NeedsRates,
}

impl Options {
    /// Read a disease_type. Only food poisoning matters here.
    pub(super) fn add(&mut self, record: &Value) -> Result<()> {
        if record["id"] != "bad_food" {
            return Ok(());
        }
        let seconds = |key: &str| -> Result<u32> {
            let v = &record[key];
            v.as_u64()
                .and_then(|n| n.try_into().ok())
                .or_else(|| u32::try_from(duration(v)?).ok())
                .with_context(|| format!("invalid bad_food {key}"))
        };
        self.rates.sickness_min = seconds("min_duration")?;
        self.rates.sickness_max = seconds("max_duration")?;
        ensure!(
            self.rates.sickness_min > 0 && self.rates.sickness_min <= self.rates.sickness_max,
            "invalid food poisoning duration"
        );
        self.rates.health_threshold = record.get("health_threshold").map_or(Ok(i32::MAX), |v| {
            i32::try_from(v.as_i64().context("invalid health_threshold")?)
                .context("invalid health_threshold")
        })?;
        Ok(())
    }

    pub(super) fn option(&mut self, name: &str, record: &Value) -> Result<(), OptionFault> {
        let rate = match name {
            "PLAYER_HUNGER_RATE" => &mut self.rates.hunger,
            "PLAYER_THIRST_RATE" => &mut self.rates.thirst,
            "PLAYER_FATIGUE_RATE" => &mut self.rates.fatigue,
            _ => return Ok(()),
        };
        if record["stype"] != "float" {
            return Err(OptionFault::Stype("float"));
        }
        *rate = record["value"]
            .as_f64()
            .map(|n| n as f32)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or(OptionFault::Value(Wanted::AtLeastZero))?;
        Ok(())
    }
}

#[derive(Clone, Default)]
pub(super) struct Slot {
    category: String,
    requires_tool: bool,
    kcal: i32,
    quench: i32,
    healthy: i32,
    pub(super) fun: i32,
    stimulant: i32,
    fatigue_mod: i32,
    parasites: i32,
    contamination: Option<u8>,
    spoilage: i64,
    // The rest only feeds `FoodDetails`.
    present: bool,
    addiction: Option<String>,
    addiction_potential: i32,
    /// None keeps BN's default of 2.
    monotony: Option<i32>,
    tool: Option<String>,
    vitamins: BTreeMap<String, i32>,
    /// A `relative` number raises every vitamin, also those not listed.
    vitamin_bonus: Option<i32>,
}

impl Slot {
    pub(super) fn apply(&mut self, record: Members) -> Result<()> {
        self.apply_details(&record);
        if let Some(tool) = record.get("tool") {
            self.requires_tool = !matches!(tool.as_str(), Some("null" | ""));
        }
        if let Some(kind) = record.get("comestible_type") {
            self.category = kind.as_str().context("invalid comestible_type")?.to_owned();
        }
        for (key, field) in [
            ("quench", &mut self.quench),
            ("stim", &mut self.stimulant),
            ("fatigue_mod", &mut self.fatigue_mod),
            ("healthy", &mut self.healthy),
            ("fun", &mut self.fun),
            ("parasites", &mut self.parasites),
        ] {
            if let Some(n) = assigned(&record, key, i64::from(*field), Value::as_i64)? {
                *field = i32::try_from(n).with_context(|| format!("invalid {key}"))?;
            }
        }
        ensure!(self.parasites >= 0, "negative parasites");
        if let Some(n) = assigned(&record, "spoils_in", self.spoilage, duration)? {
            ensure!(n >= 0, "negative shelf life");
            self.spoilage = n;
        }
        let kcal = if let Some(value) = record.get("calories") {
            Some(value.as_i64().context("invalid calories")?)
        } else {
            assigned(&record, "calories", i64::from(self.kcal), Value::as_i64)?
        };
        if let Some(n) = kcal {
            ensure!(
                record.get("nutrition").is_none(),
                "both calories and nutrition"
            );
            self.kcal = i32::try_from(n).context("invalid calories")?;
        } else if let Some(n) = record.get("nutrition") {
            self.kcal = (n.as_i64().context("invalid nutrition")? as f32 * (2500.0 / 288.0)) as i32;
        }
        if let Some(rows) = record.get("contamination") {
            for row in rows.as_array().context("invalid contamination")? {
                if row["disease"] == "bad_food" {
                    let chance = row["probability"]
                        .as_u64()
                        .filter(|&v| v <= 100)
                        .context("invalid contamination probability")?;
                    self.contamination.get_or_insert(chance as u8);
                }
            }
        }
        Ok(())
    }

    pub(super) fn smart_shot(&self) -> Option<super::items::SmartShot> {
        (self.category == "MED").then_some(super::items::SmartShot {
            health: self.healthy,
            stimulant: self.stimulant,
        })
    }

    pub(super) fn medicine(
        &self,
        def: &ItemDefinition,
        action: &Value,
    ) -> Option<(Medicine, FoodStats)> {
        if self.requires_tool
            || def.kind != "COMESTIBLE"
            || !matches!(self.category.as_str(), "MED" | "DRINK" | "FOOD")
        {
            return None;
        }
        // An arbitrary multi-action medicine could require another item or
        // expose a choice. Only an unambiguous oral action is supported.
        let action = match action.as_array().map(Vec::as_slice) {
            Some([only]) => only,
            Some(_) => return None,
            None => action,
        };
        let drug = match action.as_str().or_else(|| action["type"].as_str())? {
            "WEAK_ANTIBIOTIC" => Medicine::WeakAntibiotic,
            "ANTIBIOTIC" => Medicine::Antibiotic,
            "STRONG_ANTIBIOTIC" => Medicine::StrongAntibiotic,
            "ANTIPARASITIC" => Medicine::Antiparasitic,
            _ => return None,
        };
        Some((drug, self.serving(def)?))
    }

    pub(super) fn resolve(&self, def: &ItemDefinition) -> Option<FoodStats> {
        // Slots survive copy-from even when the child declares a different
        // type. In BN fungal_seeds is ammunition and still has a food slot.
        if !matches!(self.category.as_str(), "FOOD" | "DRINK") {
            return None;
        }
        self.serving(def)
    }

    pub(super) fn serving(&self, def: &ItemDefinition) -> Option<FoodStats> {
        let flags = &def.flags;
        if flags.contains("INEDIBLE") || flags.contains("NO_INGEST") {
            return None;
        }
        Some(self.stats(def))
    }

    /// The numbers of the slot, whether or not the item can be eaten.
    fn stats(&self, def: &ItemDefinition) -> FoodStats {
        let flags = &def.flags;
        FoodStats {
            kcal: self.kcal,
            quench: self.quench,
            portions: def.default_charges.max(1),
            spoils_seconds: self.spoilage as u64,
            healthy: self.healthy,
            stimulant: self.stimulant,
            fatigue_mod: self.fatigue_mod,
            drink: self.category == "DRINK" && !flags.contains("USE_EAT_VERB"),
            raw: flags.contains("RAW") && !flags.contains("COOKED"),
            unsafe_to_eat: flags.contains("UNSAFE_CONSUME"),
            parasites: if flags.contains("NO_PARASITES") {
                0
            } else {
                self.parasites as u32
            },
            contamination: self.contamination.unwrap_or(0),
        }
    }
}
