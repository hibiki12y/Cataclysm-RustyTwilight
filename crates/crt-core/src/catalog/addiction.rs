//! BN `data/json/addiction_types.json`: the 13 addiction type definitions.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::Catalog;

/// Default BN `sated_time` (`2_hours`).
pub(crate) const DEFAULT_SATED_TIME_SECS: i64 = 2 * 3600;

/// One `addiction_type` entry from BN data.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AddictionType {
    pub id: String,
    pub name: String,
    pub withdrawal_name: String,
    pub description: String,
    pub craving_morale: Option<String>,
    pub sated_time_secs: i64,
    pub withdrawal_interval_secs: i64,
}

#[derive(Debug, Default)]
pub(super) struct AddictionTypes(BTreeMap<String, AddictionType>);

impl AddictionTypes {
    pub(super) fn add_type(&mut self, row: &Value) -> Result<()> {
        let id = row["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("addiction_type without id")?
            .to_owned();
        let text = |key: &str| {
            let v = &row[key];
            v.as_str()
                .or_else(|| v["str"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let duration_secs = |key: &str, default: i64| -> Result<i64> {
            match row.get(key) {
                None => Ok(default),
                Some(v) => super::duration(v).with_context(|| format!("invalid {key} in {id}")),
            }
        };
        let name = text("name");
        let withdrawal_name = {
            let w = text("withdrawal_name");
            if w.is_empty() {
                name.clone()
            } else {
                w
            }
        };
        let craving_morale = row["craving_morale"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let sated_time_secs = duration_secs("sated_time", DEFAULT_SATED_TIME_SECS)?;
        let withdrawal_interval_secs = duration_secs("withdrawal_interval", 0)?;
        self.0.insert(
            id.clone(),
            AddictionType {
                id,
                name,
                withdrawal_name,
                description: text("description"),
                craving_morale,
                sated_time_secs,
                withdrawal_interval_secs,
            },
        );
        Ok(())
    }

    pub(super) fn get(&self, id: &str) -> Option<&AddictionType> {
        self.0.get(id)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &AddictionType> {
        self.0.values()
    }
}

impl Catalog {
    /// Look up one BN `addiction_type` by id (e.g. `"caffeine"`).
    pub fn addiction_type(&self, id: &str) -> Option<&AddictionType> {
        self.addictions.get(id)
    }

    /// Every loaded BN `addiction_type` in deterministic id order.
    pub fn addiction_types(&self) -> impl Iterator<Item = &AddictionType> {
        self.addictions.iter()
    }
}
