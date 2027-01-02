//! Keep the active subset separate from passive mutation fingerprints.
//! An actor is usable only when its costs and effect can both be resolved.
use super::Catalog;
use crate::FieldKind;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationAction {
    Light(u16),
    Wings(f32),
    Shell {
        bash: u16,
        cut: u16,
        bullet: u16,
        storage: u64,
    },
    Web,
    Produce(String),
    Bloom,
    Vomit,
    Thermal,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct MutationCost {
    pub cost: u16,
    /// BN's time field is the number of turns between maintenance payments.
    pub time: u32,
    pub hunger: bool,
    pub thirst: bool,
    pub fatigue: bool,
    pub stamina: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct MutationPower {
    pub action: MutationAction,
    pub cost: MutationCost,
}

impl MutationPower {
    pub fn toggle(&self) -> bool {
        matches!(
            self.action,
            MutationAction::Light(_)
                | MutationAction::Wings(_)
                | MutationAction::Shell { .. }
                | MutationAction::Web
                | MutationAction::Thermal
        )
    }
    pub fn kcal(&self) -> i32 {
        if self.cost.hunger {
            6 * i32::from(self.cost.cost)
        } else {
            0
        }
    }
    /// BN converts 288 nutrition units into the daily 2500 kcal reserve.
    pub fn upkeep_kcal(&self) -> i32 {
        if self.cost.hunger && self.cost.time > 0 {
            (i32::from(self.cost.cost) * 2500 + 144) / 288
        } else {
            0
        }
    }
    pub fn moves(&self) -> u32 {
        if self.action == MutationAction::Vomit {
            crate::MOVES_PER_TURN
        } else {
            0
        }
    }
    pub(super) fn read(
        row: &Value,
        enchantments: &BTreeMap<String, Value>,
    ) -> Result<Option<Self>> {
        if row["active"] != true
            || ["mana", "pain", "health", "bionic"]
                .iter()
                .any(|key| row[*key] == true)
            || row.get("transform").is_some()
        {
            return Ok(None);
        }
        let action = if let Some(id) = row["spawn_item"]["type"].as_str() {
            MutationAction::Produce(id.into())
        } else if let Some(parts) = row["lumination"].as_array() {
            let mut light = 0u16;
            for part in parts {
                light = light.saturating_add(serde_json::from_value(part[1].clone())?);
            }
            ensure!(light > 0, "invalid mutation light");
            MutationAction::Light(light)
        } else {
            match row["id"].as_str() {
                Some("WEB_WEAVER") => MutationAction::Web,
                Some("M_BLOOM") => MutationAction::Bloom,
                Some("NAUSEA" | "VOMITOUS") => MutationAction::Vomit,
                Some("MIGO_HEAT_RESIST") => MutationAction::Thermal,
                Some("WINGS_INSECT") => {
                    let Some(multiplier) = row["enchantments"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|id| enchantments.get(id.as_str()?))
                        .filter(|e| {
                            e["conditions"]
                                .as_array()
                                .is_some_and(|a| a.iter().any(|c| c == "ACTIVE"))
                        })
                        .flat_map(|e| e["values"].as_array().into_iter().flatten())
                        .find(|v| v["value"] == "MOVE_COST")
                        .and_then(|v| v["multiply"].as_f64())
                    else {
                        return Ok(None);
                    };
                    let factor = 1. + multiplier as f32;
                    ensure!(
                        factor > 0. && factor.is_finite(),
                        "invalid wing movement modifier"
                    );
                    MutationAction::Wings(factor)
                }
                Some("SHELL2") => {
                    let Some(armor) = row["armor"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|v| v["parts"] == "torso")
                    else {
                        return Ok(None);
                    };
                    let storage = row["mut_enchantments"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|e| {
                            e["conditions"]
                                .as_array()
                                .is_some_and(|a| a.iter().any(|c| c == "INACTIVE"))
                        })
                        .flat_map(|e| e["values"].as_array().into_iter().flatten())
                        .find(|v| v["value"] == "CARRY_STORAGE")
                        .and_then(|v| v["add"].as_u64())
                        .unwrap_or_default();
                    let resistance = |kind: &str| -> Result<u16> {
                        serde_json::from_value(armor[kind].clone())
                            .context("invalid shell protection")
                    };
                    MutationAction::Shell {
                        bash: resistance("bash")?,
                        cut: resistance("cut")?,
                        bullet: resistance("bullet")?,
                        storage,
                    }
                }
                _ => return Ok(None),
            }
        };
        let cost = serde_json::from_value(row.clone())?;
        Ok(Some(Self { action, cost }))
    }
}

impl Catalog {
    pub(crate) fn mutation_power_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.progression_hash()?)?;
        for m in self.mutations() {
            if let Some(power) = &m.power {
                h.record(&(&m.id, power))?;
                if let MutationAction::Produce(id) = &power.action {
                    h.record(&self.item_definition(id))?;
                }
            }
        }
        for key in [FieldKind::Web, FieldKind::FungalHaze] {
            h.record(&self.climate.fields[&key])?;
        }
        Ok(h.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Active thermal mutation `MIGO_HEAT_RESIST` parses as a toggleable
    /// `MutationAction::Thermal` ability so players can switch it in `0A`.
    #[test]
    fn migo_heat_resist_parses_as_toggleable_thermal_power() {
        let row = json!({
            "type": "mutation",
            "id": "MIGO_HEAT_RESIST",
            "name": "Mi-go acclimatization",
            "active": true,
            "bodytemp_modifiers": [-6500, -2500]
        });
        let power = MutationPower::read(&row, &BTreeMap::new())
            .unwrap()
            .expect("active mutation power");
        assert_eq!(power.action, MutationAction::Thermal);
        assert!(power.toggle());
    }
}
