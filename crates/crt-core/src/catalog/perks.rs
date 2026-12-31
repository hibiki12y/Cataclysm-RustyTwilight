//! BN's `perk` records (`data/json/perks.json`).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use super::optional::{self, Layers};

pub(crate) static RECORDS: optional::Selection = optional::all(&["perk"]);

/// One BN perk definition (`type: "perk"`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Perk {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    /// BN excludes hidden perks from the menu. They still grant their effects.
    pub hidden: bool,
    /// Flags aggregated from `enchantments[].flags`.
    pub flags: BTreeSet<String>,
}

/// All loaded BN perk definitions, keyed by id.
#[derive(Clone, Debug, Default)]
pub struct PerkCatalog {
    entries: BTreeMap<String, Perk>,
}

impl PerkCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base) = data.rows_and_base_len(&RECORDS)?;
        let mut catalog = Self::default();
        let mut seen = BTreeSet::new();
        for (at, row) in rows.iter().enumerate() {
            let id = optional::id(row)?.to_owned();
            ensure!(seen.insert(id.clone()) || at >= base, "duplicate perk {id}");
            let perk = parse_perk(row, id.clone()).with_context(|| format!("perk {id}"))?;
            catalog.entries.insert(id, perk);
        }
        Ok(catalog)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Perk> {
        self.entries.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Perk> {
        self.entries.values()
    }

    pub fn has_flag(&self, id: &str, flag: &str) -> bool {
        self.entries
            .get(id)
            .is_some_and(|perk| perk.flags.contains(flag))
    }
}

fn parse_perk(row: &Value, id: String) -> Result<Perk> {
    let name = parse_text(row.get("name").context("missing perk name")?)?;
    let description = match row.get("description") {
        Some(v) => Some(parse_text(v)?),
        None => None,
    };
    let category = match row.get("category") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => bail!("invalid perk category"),
        None => None,
    };
    let mut flags = BTreeSet::new();
    if let Some(Value::Array(enchs)) = row.get("enchantments") {
        for ench in enchs {
            if let Some(Value::Array(list)) = ench.get("flags") {
                for flag in list {
                    let f = flag.as_str().context("invalid perk enchantment flag")?;
                    flags.insert(f.to_owned());
                }
            }
        }
    }
    Ok(Perk {
        id,
        name,
        description,
        category,
        hidden: row["hidden"] == true,
        flags,
    })
}

fn parse_text(value: &Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Object(map) => match map.get("str") {
            Some(Value::String(s)) => Ok(s.clone()),
            _ => bail!("invalid translation object"),
        },
        _ => bail!("expected string or translation object"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Hiding a perk only changes the menu. Its flags must still be active.
    #[test]
    fn hidden_perks_keep_their_enchantments() {
        let mut row = json!({
            "name": "Favorite book", "category": "Reading",
            "enchantments": [{ "flags": ["NO_READING_COMPLEXITY_PENALTY"] }]
        });
        let shown = parse_perk(&row, "test".into()).unwrap();
        assert!(!shown.hidden);
        row["hidden"] = json!(true);
        let hidden = parse_perk(&row, "test".into()).unwrap();
        assert!(hidden.hidden);
        assert!(hidden.flags.contains("NO_READING_COMPLEXITY_PENALTY"));
        assert_eq!(hidden.flags, shown.flags);
    }
}
