//! Compact bionic modules and the part-specific installation limits.

mod support;
pub use support::Extras;
pub(crate) use support::{added, Kind};

use super::Catalog;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
pub(super) struct Implants {
    #[serde(skip)]
    expanded: bool,
    slots: BTreeMap<String, u16>,
    definitions: BTreeMap<String, Bionic>,
    /// Raw `"enchantments"` entries keyed by bionic id; kept out of `Bionic`
    /// so released-wave `surgery_hash` fingerprints stay unchanged.
    #[serde(skip)]
    pub(super) enchantments_raw: BTreeMap<String, Vec<Value>>,
    /// `"learned_spells"` entries keyed by bionic id; kept out of `Bionic`
    /// so released-wave `surgery_hash` fingerprints stay unchanged.
    #[serde(skip)]
    learned_spells: BTreeMap<String, Vec<(String, u8)>>,
}

/// Earlier releases ignored this field. An entry that BN cannot read must not
/// stop their campaigns, so it does not protect.
fn seals<'de, D: Deserializer<'de>>(data: D) -> Result<Vec<(String, u16)>, D::Error> {
    let parts = Value::deserialize(data)?;
    let entries = parts.as_array().into_iter().flatten();
    Ok(entries
        .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
        .collect())
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Bionic {
    /// Only used to price a new survivor, never to fingerprint an installed CBM.
    #[serde(skip_serializing)]
    pub starting_bionic: bool,
    #[serde(skip_serializing)]
    pub points: i16,
    /// `FLASH_PROTECTION`. Only the rules of bombs fingerprint it.
    #[serde(skip)]
    pub(crate) flash: Vec<super::FlashRow>,
    /// Display text stays out of every fingerprint.
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub description_context: Option<String>,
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
    /// The switched on bionic shows warm creatures in the dark.
    #[serde(skip)]
    pub(crate) infrared: bool,
    /// Shows what a friendly eyebot marked.
    #[serde(skip)]
    pub(crate) drone_cam: bool,
    /// Shows what a friendly eyebot marked while switched on.
    #[serde(skip)]
    pub(crate) drone_cam_active: bool,
    #[serde(skip_deserializing)]
    pub speed_bonus: f32,
    #[serde(skip_deserializing)]
    pub swim_bonus: f32,
    pub time: u32,
    // Separate from the original implant fingerprint so old slots stay valid.
    #[serde(skip_serializing)]
    pub stat_bonus: Vec<(String, i16)>,
    #[serde(skip_serializing, deserialize_with = "seals")]
    pub env_protec: Vec<(String, u16)>,
    #[serde(skip_serializing)]
    pub fuel_options: BTreeSet<String>,
    #[serde(skip_serializing)]
    pub fuel_efficiency: f64,
    #[serde(skip_serializing)]
    pub(crate) passive_fuel_efficiency: f64,
    #[serde(skip_serializing)]
    pub fuel_capacity: u32,
    #[serde(skip_serializing)]
    pub fuel_multiplier: u32,
    #[serde(skip_serializing)]
    pub exothermic_power_gen: bool,
    #[serde(skip_serializing)]
    pub fake_item: Option<String>,
    #[serde(skip_serializing)]
    #[serde(rename = "kcal_trigger_cost")]
    pub kcal_trigger: u32,
    #[serde(skip_serializing)]
    pub can_uninstall: Option<bool>,
    #[serde(skip_serializing)]
    pub upgraded_bionic: Option<String>,
    #[serde(skip_serializing)]
    pub available_upgrades: BTreeSet<String>,
    #[serde(skip)]
    pub active_strength: i16,
    /// Active starter enchantments stay out of the older implant hashes.
    #[serde(skip)]
    pub(crate) active_focus: i16,
    #[serde(skip)]
    pub(crate) active_reading: f32,
    #[serde(skip)]
    pub(crate) active_encumbrance: i16,
    #[serde(skip)]
    pub(crate) active_eye_encumbrance: i16,
    #[serde(skip)]
    pub dispersion: f32,
    #[serde(skip)]
    pub noise: i16,
    #[serde(skip)]
    pub remote_j: u32,
    #[serde(skip)]
    pub(crate) food_poison_immune: bool,
    #[serde(skip)]
    pub(crate) social: [i16; 2],
    // Mission claims fingerprint lies separately from the older supply dialogue.
    #[serde(skip)]
    pub(crate) lie: i16,
    #[serde(skip)]
    pub(crate) food_parasite_immune: bool,
    #[serde(skip)]
    pub(crate) diet: super::DietTraits,
    #[serde(skip)]
    pub extras: Extras,
}
impl Bionic {
    /// Each social enchantment currently declared by BN is passive.
    pub fn passive_dialogue(&self) -> bool {
        self.social != [0, 0] && !self.flags.contains("BIONIC_TOGGLED")
    }

    /// The mouth implant charges per dose. Its switch costs no power
    /// between meals in the original data.
    pub fn taste_blocker(&self) -> bool {
        self.role(support::TASTE)
            && self.flags.contains("BIONIC_TOGGLED")
            && (self.upkeep_j == 0 || self.time == 1)
    }

    fn role(&self, mask: u16) -> bool {
        support::released(&self.id) & mask != 0
    }

    pub fn generator(&self) -> bool {
        self.role(support::GENERATOR)
            && self.flags.contains("BIONIC_POWER_SOURCE")
            && (self.time == 1 || self.id == "bio_torsionratchet")
            && self.fuel_efficiency > 0.0
            && !self.fuel_options.is_empty()
    }
    pub fn implant_weapon(&self) -> bool {
        self.role(support::WEAPON)
            && self.flags.contains("BIONIC_WEAPON")
            && self.fake_item.is_some()
    }
    pub(crate) fn advanced_switch(&self) -> bool {
        self.flags.contains("BIONIC_TOGGLED")
            && (self.generator() || self.implant_weapon() || self.role(support::ADVANCED))
    }

    pub fn switchable(&self) -> bool {
        self.flags.contains("BIONIC_TOGGLED")
            && (self.light > 0
                || self.night_vision > 0
                || self.swim_bonus != 0.
                || self.role(support::SWITCH))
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
            || self.role(support::SURGICAL)
    }
    pub fn supported(&self) -> bool {
        self.switchable()
            || self.capacity_j > 0
            || self.role(support::SUPPORTED)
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
        let name = &row["name"];
        b.name = [name, &name["str"], &name["str_sp"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or("")
            .to_owned();
        b.name_context = name["ctxt"].as_str().map(str::to_owned);
        let desc = &row["description"];
        b.description = [desc, &desc["str"], &desc["str_sp"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or("")
            .to_owned();
        b.description_context = desc["ctxt"].as_str().map(str::to_owned);
        b.capacity_j = joules(&row["capacity"])?;
        b.remote_j = joules(&row["remote_fuel_draw"])?;
        let food_enchantments = &row["bio_enchantments"];
        b.food_poison_immune = super::food::food_immunity(food_enchantments, "FOOD_POISON_IMMUNE");
        b.flash = super::flash_rows(food_enchantments);
        b.food_parasite_immune =
            super::food::food_immunity(food_enchantments, "FOOD_PARASITE_IMMUNE");
        b.diet = super::DietTraits::read(food_enchantments);
        b.activation_j = joules(&row["act_cost"])?;
        b.upkeep_j = joules(&row["react_cost"])?;
        b.trigger_j = joules(&row["trigger_cost"])?;
        if let Some(v) = row.get("weight_capacity_bonus") {
            b.lift_mg = u64::try_from(super::weapon::mass_mg(v).context("invalid bionic lift")?)?;
        }
        for e in row["bio_enchantments"].as_array().into_iter().flatten() {
            let active = e["condition"] == "ACTIVE"
                || e["conditions"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|r| r == "ACTIVE"));
            let vision = e["special_vision"].as_array();
            b.infrared |= active && vision.is_some_and(|v| v.iter().any(|v| v == "INFRARED"));
            if vision.is_some_and(|v| v.iter().any(|v| v == "DRONE_CAM")) {
                if active {
                    b.drone_cam_active = true;
                } else {
                    b.drone_cam = true;
                }
            }
            for v in e["values"].as_array().into_iter().flatten() {
                match (active, v["value"].as_str()) {
                    (false, Some(key @ ("LIE" | "PERSUADE" | "INTIMIDATE")))
                        if e.get("conditions").is_none() && v.get("add").is_some() =>
                    {
                        let modifier = match key {
                            "LIE" => &mut b.lie,
                            "PERSUADE" => &mut b.social[0],
                            _ => &mut b.social[1],
                        };
                        *modifier = modifier
                            .checked_add(serde_json::from_value(v["add"].clone())?)
                            .context("invalid social enchantment")?;
                    }
                    (true, Some("STRENGTH")) => {
                        b.active_strength = serde_json::from_value(v["add"].clone())?
                    }
                    (true, Some("EFFECTIVE_FOCUS")) if b.id == "bio_memory" => {
                        b.active_focus = serde_json::from_value(v["add"].clone())?
                    }
                    (true, Some("READING_SPEED")) if b.id == "bio_memory" => {
                        b.active_reading = serde_json::from_value(v["multiply"].clone())?
                    }
                    (true, Some("ENCUMBRANCE")) if b.id == "bio_shock_absorber" => {
                        b.active_encumbrance = serde_json::from_value(v["add"].clone())?
                    }
                    (true, Some("ENCUMBRANCE_EYES")) if b.id == "bio_shock_absorber" => {
                        b.active_eye_encumbrance = serde_json::from_value(v["add"].clone())?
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
        b.extras = Extras::read(&row);
        if let Some(entries) = row.get("enchantments").and_then(Value::as_array) {
            self.enchantments_raw.insert(b.id.clone(), entries.clone());
        } else {
            self.enchantments_raw.remove(&b.id);
        }
        let mut spells = Vec::new();
        for entry in row["learned_spells"].as_array().into_iter().flatten() {
            if let Some(pair) = entry.as_array() {
                if let (Some(id), Some(level)) = (
                    pair.first().and_then(Value::as_str),
                    pair.get(1)
                        .and_then(Value::as_u64)
                        .and_then(|n| u8::try_from(n).ok()),
                ) {
                    if !id.is_empty() {
                        spells.push((id.to_owned(), level));
                    }
                }
            }
        }
        if spells.is_empty() {
            self.learned_spells.remove(&b.id);
        } else {
            self.learned_spells.insert(b.id.clone(), spells);
        }
        self.definitions.insert(b.id.clone(), b);
        Ok(())
    }
}
impl Catalog {
    /// Opt in before loading a BN survivor or creating a new surgical world.
    pub fn enable_implant_rules(&mut self) {
        self.implants.expanded = true;
    }
    pub fn implant_rules(&self) -> bool {
        self.implants.expanded
    }
    pub fn surgical_bionic(&self, b: &Bionic) -> bool {
        b.surgical() || self.implant_rules() && (b.advanced_switch() || b.role(support::RULED))
    }
    pub(crate) fn surgical_switch(&self, b: &Bionic) -> bool {
        b.surgical_switch() || self.implant_rules() && b.advanced_switch()
    }

    pub fn bionic(&self, id: &str) -> Option<&Bionic> {
        self.implants.definitions.get(id)
    }
    pub fn bionic_learned_spells(&self, id: &str) -> &[(String, u8)] {
        self.implants
            .learned_spells
            .get(id)
            .map_or(&[], Vec::as_slice)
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
        for d in self.item_definitions() {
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
        if self.implant_rules() {
            h.record(&"implants-v61")?;
            for b in self.bionics() {
                h.record(&(
                    &b.id,
                    b.fuel_capacity,
                    b.fuel_multiplier,
                    b.exothermic_power_gen,
                    b.passive_fuel_efficiency,
                    &b.fake_item,
                    b.kcal_trigger,
                    self.surgical_bionic(b),
                    self.surgical_switch(b),
                    b.fake_item
                        .as_ref()
                        .and_then(|name| self.item_definition(name))
                        .map(|d| (d, &d.melee_attacks)),
                ))?;
            }
        }
        Ok(h.finish())
    }
}
