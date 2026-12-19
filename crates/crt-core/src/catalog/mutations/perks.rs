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

/// Properties specific to the optional trait menu. Their fingerprint is
/// deliberately independent of the earlier class-only rules.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Selected {
    pub max_stamina_modifier: Option<f32>,
    pub stamina_regen_modifier: f32,
    pub fatigue_regen_modifier: f32,
    pub packmule_modifier: Option<f32>,
    pub scent_modifier: Option<f32>,
    pub bleed_resist: u16,
    pub falling_damage_multiplier: Option<f32>,
    pub mending_modifier: f32,
    pub construction_speed_modifier: Option<f32>,
    pub bodytemp_modifiers: [i16; 2],
    pub bash_dmg_bonus: u16,
    pub pierce_dmg_bonus: u16,
    #[serde(skip_deserializing)]
    pub elemental: [u16; 2],
}

impl Selected {
    pub(super) fn read(row: &Value) -> Result<Self> {
        let mut rules: Self = serde_json::from_value(row.clone())?;
        ensure!(
            [
                rules.max_stamina_modifier,
                rules.packmule_modifier,
                rules.scent_modifier,
                rules.falling_damage_multiplier,
                rules.construction_speed_modifier,
                Some(rules.mending_modifier),
                Some(rules.stamina_regen_modifier),
                Some(rules.fatigue_regen_modifier)
            ]
            .into_iter()
            .flatten()
            .all(|n| n.is_finite() && n >= 0.),
            "invalid RPG trait multiplier"
        );
        for layer in row["armor"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["parts"] == "ALL")
        {
            rules.elemental = ["acid", "heat"]
                .map(|id| layer[id].as_u64().unwrap_or(0).min(u64::from(u16::MAX)) as u16);
        }
        Ok(rules)
    }
}
impl Catalog {
    pub(crate) fn rpg_selection_rules(&self) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&self.rpg_trait_rules()?)?;
        for m in self.mutations().filter(|m| m.rpg_label.is_some()) {
            hash.record(&(&m.id, &m.rpg_label, &m.selection, &m.modifiers, &m.effects))?;
        }
        Ok(hash.finish())
    }
}
