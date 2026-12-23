//! BN firearm faults use the same physical materials, alternatives and tool
//! qualities as recipes, but change the original item instead of creating one.
use super::{recipe, RecipeCatalog, Requirements};
use crate::GunCondition;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum GunMaintenance {
    #[serde(rename = "mend_fault_gun_chamber_spent_eject")]
    Eject,
    #[serde(rename = "mend_fault_gun_dirt_clean")]
    Clean,
    #[serde(rename = "mend_fault_gun_dirt_clean_and_lube")]
    CleanAndLube,
    #[serde(rename = "mend_fault_gun_blackpowder_clean")]
    CleanBlackpowder,
    #[serde(rename = "mend_fault_gun_blackpowder_clean_and_lube")]
    CleanBlackpowderAndLube,
    #[serde(rename = "mend_fault_gun_unlubricated")]
    Lubricate,
    /// Wipe off BN's obsolete "Dusty". It stays last: the order is the menu
    /// order, and recorded commands hold the menu index.
    #[serde(rename = "mend_fault_gun_clogged")]
    Wipe,
}

impl GunMaintenance {
    fn fault(self) -> &'static str {
        match self {
            Self::Eject => "fault_gun_chamber_spent",
            Self::Clean | Self::CleanAndLube => "fault_gun_dirt",
            Self::CleanBlackpowder | Self::CleanBlackpowderAndLube => "fault_gun_blackpowder",
            Self::Lubricate => "fault_gun_unlubricated",
            Self::Wipe => "fault_gun_clogged",
        }
    }

    pub fn applies(self, condition: GunCondition) -> bool {
        match self {
            Self::Eject => condition.spent,
            Self::Clean | Self::CleanAndLube => condition.dirt > 0 && !condition.blackpowder,
            Self::CleanBlackpowder | Self::CleanBlackpowderAndLube => condition.blackpowder,
            Self::Lubricate => condition.unlubricated,
            // No condition holds it. See World::dusty.
            Self::Wipe => false,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct GunService {
    pub moves: u32,
    pub skills: BTreeMap<String, u8>,
    pub requirements: Requirements,
    pub turns_unlubricated: bool,
    pub also_lubricates: bool,
}

impl RecipeCatalog {
    pub(super) fn load_gun_methods(&mut self, fault: Value) -> Result<()> {
        for row in fault["mending_methods"].as_array().into_iter().flatten() {
            let Ok(method) = serde_json::from_value::<GunMaintenance>(row["id"].clone()) else {
                continue;
            };
            ensure!(
                fault["id"] == method.fault(),
                "incorrect gun fault for method"
            );
            let moves = recipe::moves(&row["time"])?;
            ensure!(moves > 0, "empty maintenance duration");
            let mut skills = BTreeMap::new();
            for skill in row["skills"]
                .as_array()
                .context("missing maintenance skills")?
            {
                let name = skill["id"].as_str().context("invalid maintenance skill")?;
                let level = serde_json::from_value(skill["level"].clone())?;
                ensure!(
                    level > 0 && !name.is_empty(),
                    "invalid maintenance skill level"
                );
                skills.insert(name.to_owned(), level);
            }
            let requirements = match &row["requirements"] {
                Value::String(id) => self
                    .requirements(id)
                    .context("unknown maintenance requirement")?
                    .clone(),
                req => self.resolve(req)?,
            };
            let lube = |key: &str| -> Result<bool> {
                ensure!(
                    row[key].is_null() || row[key] == "fault_gun_unlubricated",
                    "unknown maintenance effect"
                );
                Ok(!row[key].is_null())
            };
            self.gun_methods.insert(
                method,
                GunService {
                    moves,
                    skills,
                    requirements,
                    turns_unlubricated: lube("turns_into")?,
                    also_lubricates: lube("also_mends")?,
                },
            );
        }
        Ok(())
    }

    pub fn gun_service(&self, method: GunMaintenance) -> Option<&GunService> {
        self.gun_methods.get(&method)
    }
}
