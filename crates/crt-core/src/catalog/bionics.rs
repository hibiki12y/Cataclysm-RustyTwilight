//! Compact bionic modules and the part-specific installation limits.

use super::Catalog;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
pub(super) struct Implants {
    slots: BTreeMap<String, u16>,
    definitions: BTreeMap<String, Bionic>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Bionic {
    pub id: String,
    pub flags: BTreeSet<String>,
    pub occupied_bodyparts: Vec<(String, u16)>,
    pub required_bionics: BTreeSet<String>,
    pub bash_protec: Vec<(String, u16)>,
    pub cut_protec: Vec<(String, u16)>,
    pub bullet_protec: Vec<(String, u16)>,
    #[serde(skip_deserializing)]
    pub capacity_j: u32,
    #[serde(skip_deserializing)]
    pub activation_j: u32,
    #[serde(skip_deserializing)]
    pub upkeep_j: u32,
    #[serde(skip_deserializing)]
    pub trigger_j: u32,
    #[serde(skip_deserializing)]
    pub lift_mg: u64,
    #[serde(skip_deserializing)]
    pub storage_ml: u64,
    #[serde(skip_deserializing)]
    pub light: u16,
    #[serde(skip_deserializing)]
    pub night_vision: u16,
    #[serde(skip_deserializing)]
    pub speed_bonus: f32,
    #[serde(skip_deserializing)]
    pub swim_bonus: f32,
    pub time: u32,
    // Separate from the original implant fingerprint so old slots stay valid.
    #[serde(skip_serializing)]
    pub stat_bonus: Vec<(String, i16)>,
    #[serde(skip_serializing)]
    pub fuel_options: BTreeSet<String>,
    #[serde(skip_serializing)]
    pub fuel_efficiency: f64,
    #[cfg(feature = "lua")]
    #[serde(skip_serializing)]
    pub(crate) passive_fuel_efficiency: f64,
    #[serde(skip_serializing)]
    pub can_uninstall: Option<bool>,
    #[serde(skip_serializing)]
    pub upgraded_bionic: Option<String>,
    #[serde(skip_serializing)]
    pub available_upgrades: BTreeSet<String>,
    #[serde(skip)]
    pub active_strength: i16,
    #[serde(skip)]
    pub dispersion: f32,
    #[serde(skip)]
    pub noise: i16,
    #[serde(skip)]
    pub remote_j: u32,
}
impl Bionic {
    pub fn switchable(&self) -> bool {
        self.flags.contains("BIONIC_TOGGLED")
            && (self.light > 0
                || self.night_vision > 0
                || self.swim_bonus != 0.
                || self.id == "bio_jointservo")
            && (self.upkeep_j == 0 || self.time == 1)
    }
    pub fn surgical_switch(&self) -> bool {
        self.switchable()
            || (self.active_strength != 0
                && self.flags.contains("BIONIC_TOGGLED")
                && self.time == 1)
    }
    pub fn surgical(&self) -> bool {
        self.supported()
            || self.surgical_switch()
            || self.remote_j >= 1000
            || !self.stat_bonus.is_empty()
            || self.dispersion != 0.
            || matches!(
                self.id.as_str(),
                "bio_ethanol"
                    | "bio_fuel_cell_gasoline"
                    | "bio_painkiller"
                    | "bio_ankles"
                    | "bio_power_weakness"
                    | "bio_drain"
            )
    }
    pub fn supported(&self) -> bool {
        self.switchable()
            || self.capacity_j > 0
            || matches!(self.id.as_str(), "bio_batteries" | "bio_geiger")
            || self.lift_mg > 0
            || self.storage_ml > 0
            || self.speed_bonus != 0.
            || !self.bash_protec.is_empty()
            || !self.cut_protec.is_empty()
            || !self.bullet_protec.is_empty()
    }
}
pub(crate) fn joules(v: &Value) -> Result<u32> {
    if v.is_null() {
        return Ok(0);
    }
    let (amount, unit) = v
        .as_str()
        .and_then(|s| s.split_once(' '))
        .context("expected energy in J or kJ")?;
    let factor = match unit {
        "kJ" => 1000,
        "J" => 1,
        _ => anyhow::bail!("unsupported power unit {unit}"),
    };
    amount
        .parse::<u32>()?
        .checked_mul(factor)
        .context("energy overflow")
}

impl Implants {
    pub(super) fn add_slot(&mut self, row: &Value) -> Result<()> {
        if let Some(n) = row.get("bionic_slots") {
            self.slots.insert(
                super::optional::id(row)?.to_owned(),
                serde_json::from_value(n.clone())?,
            );
        }
        Ok(())
    }
    pub(super) fn add(&mut self, text: &str) -> Result<()> {
        let row: Value = serde_json::from_str(text)?;
        let mut b: Bionic = serde_json::from_value(row.clone())?;
        ensure!(!b.id.is_empty(), "missing bionic id");
        b.capacity_j = joules(&row["capacity"])?;
        b.remote_j = joules(&row["remote_fuel_draw"])?;
        b.activation_j = joules(&row["act_cost"])?;
        b.upkeep_j = joules(&row["react_cost"])?;
        b.trigger_j = joules(&row["trigger_cost"])?;
        if let Some(v) = row.get("weight_capacity_bonus") {
            b.lift_mg = u64::try_from(super::weapon::mass_mg(v).context("invalid bionic lift")?)?;
        }
        for e in row["bio_enchantments"].as_array().into_iter().flatten() {
            let active = e["conditions"]
                .as_array()
                .is_some_and(|c| c.iter().any(|r| r == "ACTIVE"));
            for v in e["values"].as_array().into_iter().flatten() {
                match (active, v["value"].as_str()) {
                    (true, Some("STRENGTH")) => {
                        b.active_strength = serde_json::from_value(v["add"].clone())?
                    }
                    (false, Some("RANGED_DISPERSION")) => {
                        b.dispersion = serde_json::from_value(v["multiply"].clone())?
                    }
                    (false, Some("NOISE")) => b.noise = serde_json::from_value(v["add"].clone())?,
                    (true, Some("LUMINATION")) => {
                        b.light = serde_json::from_value(v["max"].clone())?
                    }
                    (true, Some("NIGHT_VISION")) => {
                        b.night_vision = serde_json::from_value(v["max"].clone())?
                    }
                    (true, Some("SWIM_MOVE_COST")) => {
                        b.swim_bonus = serde_json::from_value(v["multiply"].clone())?
                    }
                    (false, Some("SPEED")) => {
                        b.speed_bonus = serde_json::from_value(v["multiply"].clone())?
                    }
                    (false, Some("CARRY_STORAGE")) => {
                        b.storage_ml = serde_json::from_value(v["add"].clone())?
                    }
                    _ => {}
                }
            }
        }
        self.definitions.insert(b.id.clone(), b);
        Ok(())
    }
}
impl Catalog {
    pub fn bionic(&self, id: &str) -> Option<&Bionic> {
        self.implants.definitions.get(id)
    }
    pub fn bionics(&self) -> impl ExactSizeIterator<Item = &Bionic> {
        self.implants.definitions.values()
    }
    pub fn bionic_slots(&self, part: &str) -> u16 {
        self.implants.slots.get(part).copied().unwrap_or(0)
    }
    pub(crate) fn surgery_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        for b in self.bionics() {
            h.record(&(
                &b.id,
                &b.stat_bonus,
                &b.fuel_options,
                b.fuel_efficiency,
                b.can_uninstall,
                &b.upgraded_bionic,
                &b.available_upgrades,
                b.active_strength,
                b.dispersion,
                b.noise,
                b.remote_j,
            ))?;
        }
        for d in self.item_ids().filter_map(|id| self.item_definition(id)) {
            if d.kind == "BIONIC_ITEM" || d.fuel_j != 0 || d.id == "anesthetic_kit" {
                h.record(&(
                    &d.id,
                    d.cbm_difficulty,
                    &d.cbm_id,
                    d.cbm_upgrade,
                    d.fuel_j,
                    d.tool_initial,
                    d.tool_capacity,
                ))?;
            }
        }
        Ok(h.finish())
    }
    pub(crate) fn bionic_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.implants)?;
        Ok(h.finish())
    }
}
