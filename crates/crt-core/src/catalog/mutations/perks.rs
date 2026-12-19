//! Additional mutation properties used by the approved RPG session. Keep
//! their fingerprint separate from pre-existing mutation and magic rules.
use super::Catalog;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Perks {
    pub mana_modifier: i32,
    pub mana_multiplier: Option<f32>,
    pub mana_regen_multiplier: Option<f32>,
    pub stealth_modifier: f32,
    pub reading_speed_multiplier: Option<f32>,
    pub crafting_speed_modifier: Option<f32>,
    pub craft_skill_bonus: Vec<(String, i16)>,
    #[serde(skip_deserializing)]
    pub physical: [f32; 4],
}

impl Perks {
    pub(super) fn read(row: &Value) -> Result<Self> {
        let mut rules: Self = serde_json::from_value(row.clone())?;
        ensure!(
            rules.stealth_modifier.is_finite()
                && [
                    rules.mana_multiplier,
                    rules.mana_regen_multiplier,
                    rules.reading_speed_multiplier,
                    rules.crafting_speed_modifier,
                ]
                .into_iter()
                .flatten()
                .all(|n| n.is_finite() && n >= 0.),
            "invalid RPG mutation multiplier"
        );
        // The common physical value is a fallback. A per-type entry
        // replaces it within the same layer, before combining mutations.
        for layer in row["armor"].as_array().into_iter().flatten() {
            if layer["parts"] == "ALL"
                || layer["parts"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|id| id == "ALL"))
            {
                rules.physical = ["bash", "cut", "stab", "bullet"].map(|name| {
                    layer
                        .get(name)
                        .or_else(|| layer.get("physical"))
                        .or_else(|| layer.get("all"))
                        .and_then(Value::as_f64)
                        .unwrap_or(0.) as f32
                });
                ensure!(
                    rules.physical.iter().all(|n| n.is_finite()),
                    "invalid physical armor"
                );
            }
        }
        Ok(rules)
    }
}

impl Catalog {
    pub(crate) fn rpg_trait_rules(&self) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        for m in self
            .mutations()
            .filter(|m| m.perks != Perks::default() || m.id.starts_with("RPG_"))
        {
            hash.record(&(&m.id, &m.perks, m.modifiers.hearing_modifier))?;
        }
        Ok(hash.finish())
    }
}
