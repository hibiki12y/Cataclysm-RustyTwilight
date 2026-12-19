//! BN trap definitions and the two distinct item lists used by disarm and trigger.
use super::{optional, Catalog};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize, Serialize)]
pub struct Trap {
    pub id: String,
    pub name: String,
    pub symbol: char,
    pub action: String,
    pub visibility: i32,
    pub avoidance: u32,
    pub difficulty: u16,
    #[serde(default)]
    pub benign: bool,
    #[serde(default)]
    pub always_invisible: bool,
    #[serde(default)]
    pub remove_on_trigger: bool,
    #[serde(default)]
    pub trap_radius: u8,
    #[serde(default, deserialize_with = "drops")]
    pub drops: Vec<TrapDrop>,
    #[serde(default, deserialize_with = "drops")]
    pub trigger_items: Vec<TrapDrop>,
    #[serde(default)]
    pub spell_data: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrapDrop {
    pub item: String,
    #[serde(default = "one")]
    pub quantity: u16,
    #[serde(default = "one")]
    pub charges: u16,
}

fn one() -> u16 {
    1
}

fn drops<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Vec<TrapDrop>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Id(String),
        Full(TrapDrop),
    }
    let rows = Vec::<Entry>::deserialize(de)?;
    let mut remaining = 256_u16;
    rows.into_iter()
        .map(|row| {
            let drop = match row {
                Entry::Id(item) => TrapDrop {
                    item,
                    quantity: 1,
                    charges: 1,
                },
                Entry::Full(d) => d,
            };
            if drop.quantity == 0 || drop.charges == 0 || !valid(&drop.item) {
                return Err(serde::de::Error::custom("invalid trap component"));
            }
            remaining = remaining
                .checked_sub(drop.quantity)
                .ok_or_else(|| serde::de::Error::custom("too many trap components"))?;
            Ok(drop)
        })
        .collect()
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

pub(super) fn resolve(rows: BTreeMap<String, Value>) -> Result<BTreeMap<String, Trap>> {
    let mut traps = BTreeMap::new();
    for (id, mut row) in optional::inherit(rows, optional::fill_missing)? {
        if row.get("abstract").is_some() {
            continue;
        }
        if let Some(name) = row["name"].get("str").or_else(|| row["name"].get("str_sp")) {
            row["name"] = name.clone();
        }
        let trap: Trap = serde_json::from_value(row).with_context(|| format!("trap {id}"))?;
        ensure!(
            valid(&id)
                && valid(&trap.action)
                && !trap.symbol.is_control()
                && (-1..=100_000).contains(&trap.visibility)
                && trap.avoidance <= 100_000
                && trap.trap_radius <= 12,
            "invalid trap {id}"
        );
        traps.insert(id, trap);
    }
    Ok(traps)
}

impl Catalog {
    pub fn trap(&self, id: &str) -> Option<&Trap> {
        self.traps.get(id)
    }

    pub fn traps(&self) -> impl ExactSizeIterator<Item = &Trap> {
        self.traps.values()
    }
}
