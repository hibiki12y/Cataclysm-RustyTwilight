//! BN `clothing_mod` definitions and `clothing_mod::get_mod_val` scaling.
//! Loaded from `data/json/clothing_mods.json` (14 entries).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stat modified by a [`ClothingMod`], matching BN `clothing_mod_type`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClothingModType {
    Acid,
    Fire,
    Bash,
    Cut,
    Bullet,
    Encumbrance,
    Warmth,
    Storage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModValue {
    #[serde(rename = "type")]
    pub kind: ClothingModType,
    pub value: f32,
    #[serde(default)]
    pub round_up: bool,
    #[serde(default)]
    pub proportion: Vec<String>,
}

impl ModValue {
    /// BN `clothing_mod::get_mod_val` contribution for one `mod_value` entry.
    pub fn scaled(&self, thickness: f32, avg_coverage: f32, base_volume_ml: f32) -> f32 {
        let mut tmp = self.value;
        for prop in &self.proportion {
            match prop.as_str() {
                "thickness" => tmp *= thickness,
                "volume" => tmp *= base_volume_ml / 1000.0,
                "coverage" => tmp *= avg_coverage / 100.0,
                _ => {}
            }
        }
        if self.round_up {
            tmp = tmp.ceil();
        }
        tmp
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClothingMod {
    pub id: String,
    pub flag: String,
    pub item: String,
    #[serde(default)]
    pub implement_prompt: String,
    #[serde(default)]
    pub destroy_prompt: String,
    #[serde(default)]
    pub restricted: bool,
    #[serde(default)]
    pub use_base_material: bool,
    #[serde(default)]
    pub mod_value: Vec<ModValue>,
}

impl ClothingMod {
    /// Total modifier for `kind`, matching BN `clothing_mod::get_mod_val`.
    pub fn delta(
        &self,
        kind: ClothingModType,
        thickness: f32,
        avg_coverage: f32,
        base_volume_ml: f32,
    ) -> f32 {
        self.mod_value
            .iter()
            .filter(|mv| mv.kind == kind)
            .map(|mv| mv.scaled(thickness, avg_coverage, base_volume_ml))
            .sum()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClothingMods {
    pub(crate) by_id: BTreeMap<String, ClothingMod>,
    pub(crate) by_flag: BTreeMap<String, String>,
}

impl ClothingMods {
    pub fn get(&self, id: &str) -> Option<&ClothingMod> {
        self.by_id
            .get(id)
            .or_else(|| self.by_flag.get(id).and_then(|k| self.by_id.get(k)))
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &ClothingMod> {
        self.by_id.values()
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Loader {
    by_id: BTreeMap<String, ClothingMod>,
    by_flag: BTreeMap<String, String>,
}

impl Loader {
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        let m: ClothingMod =
            serde_json::from_str(text).context("invalid clothing_mod definition")?;
        self.by_flag.insert(m.flag.clone(), m.id.clone());
        self.by_id.insert(m.id.clone(), m);
        Ok(())
    }

    pub(crate) fn finish(self) -> ClothingMods {
        ClothingMods {
            by_id: self.by_id,
            by_flag: self.by_flag,
        }
    }
}
