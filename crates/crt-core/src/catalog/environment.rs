//! Weather and fields used by the local simulation.

mod forecast;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::duration;
use crate::{fingerprint::Fingerprint, Calendar, Catalog};
pub use forecast::Weather;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum FieldKind {
    #[serde(rename = "fd_fire")]
    Fire,
    #[serde(rename = "fd_smoke")]
    Smoke,
    #[serde(rename = "fd_toxic_gas")]
    ToxicGas,
    #[serde(rename = "fd_nuke_gas")]
    NuclearGas,
    #[serde(rename = "fd_web")]
    Web,
    #[serde(rename = "fd_fungal_haze")]
    FungalHaze,
    #[serde(rename = "fd_acid")]
    Acid,
    #[serde(rename = "fd_electricity")]
    Electricity,
    #[serde(rename = "fd_fog")]
    Fog,
    #[serde(rename = "fd_cold_air2")]
    ColdAir,
    #[serde(rename = "fd_water")]
    Water,
    // Append to keep the previous field roll streams stable.
    #[serde(rename = "fd_fungicidal_gas")]
    FungicidalGas,
    #[serde(rename = "fd_bile")]
    Bile,
    #[serde(rename = "fd_milk")]
    Milk,
}

impl FieldKind {
    pub(crate) fn companion_field(self) -> bool {
        matches!(self, Self::Bile | Self::Milk)
    }

    /// Fields gated by the expanded spell rules in the base catalog.
    /// Hazard campaigns and saved BN sparks have separate sources.
    pub fn requires_arcana(self) -> bool {
        matches!(
            self,
            Self::Acid | Self::Electricity | Self::Fog | Self::ColdAir
        )
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct FieldRules {
    pub half_life: u32,
    pub outdoor_age: u32,
    #[serde(skip)]
    pub underwater_age: u32,
    #[serde(skip)]
    pub convection: [i16; 3],
    #[serde(skip)]
    pub eye_protection: u16,
    // Included only in the opt-in fungal campaign fingerprint.
    #[serde(skip)]
    pub gas_absorption: u16,
    #[serde(skip)]
    pub dangerous: [bool; 3],
    #[serde(skip)]
    pub immune_traits: Vec<String>,
    pub spread: u8,
    pub protection: u16,
    pub opaque: [bool; 3],
    pub light: [u8; 3],
    pub radiation: [u16; 3],
    pub burns: [(u16, u16); 3],
}

impl FieldRules {
    fn defaults(kind: FieldKind) -> Self {
        use FieldKind::*;
        // Small test catalogs may include terrain without BN field definitions.
        let (minutes, outdoor_age, spread, protection, opaque) = match kind {
            Fire => (30, 0, 0, 0, [false; 3]),
            Smoke => (2, 0, 10, 7, [false, true, true]),
            ToxicGas => (10, 180, 30, 15, [false, true, true]),
            NuclearGas => (100, 60, 15, 0, [false, false, true]),
            Web => (u32::MAX / 60, 0, 0, 0, [false, false, true]),
            FungalHaze => (4, 5, 13, 15, [false, false, true]),
            Acid => (2, 0, 0, 0, [false; 3]),
            Electricity => (0, 0, 0, 0, [false; 3]),
            Fog => (50, 300, 55, 0, [true; 3]),
            ColdAir => (5, 6000, 100, 0, [false; 3]),
            Water => (30, 0, 0, 0, [false; 3]),
            FungicidalGas => (30, 60, 100, 15, [false, false, true]),
            Bile => (1440, 0, 0, 0, [false; 3]),
            Milk => (45, 0, 0, 0, [false; 3]),
        };
        Self {
            half_life: if kind == Electricity { 2 } else { minutes * 60 },
            outdoor_age,
            underwater_age: match kind {
                Acid => 120,
                NuclearGas => 1800,
                FungicidalGas => 3000,
                Bile => 1500,
                Milk => 600,
                ColdAir => 60,
                _ => 0,
            },
            convection: match kind {
                ColdAir => [-6, -16, -20],
                Fire => [300; 3],
                _ => [0; 3],
            },
            dangerous: [!matches!(kind, ColdAir | Fog | Web | Milk | Bile); 3],
            eye_protection: if kind == FungalHaze { 15 } else { 0 },
            gas_absorption: match kind {
                Smoke => 12,
                ToxicGas | FungalHaze | FungicidalGas => 15,
                Fog => 5,
                _ => 0,
            },
            immune_traits: match kind {
                Acid => vec!["ACIDPROOF".into()],
                FungalHaze => vec!["M_IMMUNE".into()],
                _ => Vec::new(),
            },
            spread,
            protection,
            opaque,
            light: match kind {
                Fire => [20, 60, 160],
                Electricity => [0, 4, 20],
                _ => [0; 3],
            },
            radiation: if kind == NuclearGas {
                [1, 2, 3]
            } else {
                [0; 3]
            },
            burns: if kind == NuclearGas {
                [(0, 0), (0, 0), (1, 3)]
            } else {
                [(0, 0); 3]
            },
        }
    }

    fn read(&mut self, row: &Value) -> Result<()> {
        for (key, out) in [
            ("half_life", &mut self.half_life),
            ("outdoor_age_speedup", &mut self.outdoor_age),
            ("underwater_age_speedup", &mut self.underwater_age),
        ] {
            if let Some(v) = row.get(key) {
                *out = duration(v)
                    .and_then(|x| u32::try_from(x).ok())
                    .with_context(|| format!("invalid {key}"))?;
            }
        }
        ensure!(self.half_life > 0, "zero field half-life");
        if let Some(n) = row.get("gas_absorption_factor") {
            self.gas_absorption = serde_json::from_value(n.clone())?;
        }
        if let Some(n) = row.get("percent_spread") {
            self.spread = serde_json::from_value(n.clone())?;
            ensure!(self.spread <= 100, "invalid field spread");
        }
        if let Some(traits) = row["immunity_data"].get("traits") {
            self.immune_traits = serde_json::from_value(traits.clone())?;
        }
        if let Some(entries) = row["immunity_data"]["body_part_env_resistance"].as_array() {
            for entry in entries {
                if entry[0] == "mouth" {
                    self.protection = serde_json::from_value(entry[1].clone())?;
                } else if entry[0] == "eyes" {
                    self.eye_protection = serde_json::from_value(entry[1].clone())?;
                }
            }
        }
        if let Some(levels) = row.get("intensity_levels") {
            let levels = levels.as_array().context("invalid field intensities")?;
            ensure!(levels.len() == 3, "expected three intensity levels");
            let mut opaque = false;
            let mut light = 0;
            for (i, level) in levels.iter().enumerate() {
                if let Some(dangerous) = level.get("dangerous") {
                    self.dangerous[i] = serde_json::from_value(dangerous.clone())?;
                } else if i > 0 {
                    self.dangerous[i] = self.dangerous[i - 1];
                }
                if let Some(n) = level.get("convection_temperature_mod") {
                    self.convection[i] = serde_json::from_value(n.clone())?;
                } else if i > 0 {
                    self.convection[i] = self.convection[i - 1];
                }
                if let Some(n) = level.get("transparent") {
                    opaque = !serde_json::from_value::<bool>(n.clone())?;
                }
                if let Some(n) = level.get("light_emitted") {
                    // An isolated BN spark emits 0.01 units, below CRT's integer precision.
                    let value = n.as_f64().context("invalid field light")?;
                    ensure!((0.0..=255.0).contains(&value), "invalid field light");
                    light = value.round() as u8;
                }
                self.opaque[i] = opaque;
                self.light[i] = light;
                for (key, out) in [
                    ("extra_radiation_max", &mut self.radiation[i]),
                    ("radiation_hurt_damage_min", &mut self.burns[i].0),
                    ("radiation_hurt_damage_max", &mut self.burns[i].1),
                ] {
                    if let Some(n) = level.get(key) {
                        *out = serde_json::from_value(n.clone())?;
                    }
                }
                ensure!(
                    self.burns[i].0 <= self.burns[i].1,
                    "invalid radiation damage"
                );
            }
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Climate {
    base: forecast::Base,
    // Mod JSON already participates in the mod fingerprint. Keep the v35
    // environment hash stable for previously ignored region overlays.
    #[serde(skip)]
    pub(super) extra_weather: Vec<String>,
    types: BTreeMap<String, forecast::Condition>,
    #[serde(serialize_with = "legacy_fields")]
    pub fields: BTreeMap<FieldKind, FieldRules>,
    // Native saves can use the original numeric ids. Only the resolved
    // kind is kept after import.
    #[serde(skip)]
    pub legacy: BTreeMap<u32, FieldKind>,
}

// Mutation fields and arcane fields have separate, opt-in fingerprints.
fn legacy_fields<S: serde::Serializer>(
    fields: &BTreeMap<FieldKind, FieldRules>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    fields
        .iter()
        .filter(|(key, _)| {
            !matches!(
                key,
                FieldKind::Web
                    | FieldKind::FungalHaze
                    | FieldKind::Water
                    | FieldKind::FungicidalGas
            ) && !key.companion_field()
                && !key.requires_arcana()
        })
        .collect::<BTreeMap<_, _>>()
        .serialize(serializer)
}

impl Default for Climate {
    fn default() -> Self {
        use FieldKind::*;
        Self {
            base: forecast::Base::default(),
            extra_weather: Vec::new(),
            legacy: BTreeMap::new(),
            types: BTreeMap::new(),
            fields: [
                Fire,
                Smoke,
                ToxicGas,
                NuclearGas,
                Web,
                FungalHaze,
                Acid,
                Electricity,
                Fog,
                ColdAir,
                Water,
                FungicidalGas,
                Bile,
                Milk,
            ]
            .into_iter()
            .map(|k| (k, FieldRules::defaults(k)))
            .collect(),
        }
    }
}

impl Climate {
    /// Region overlays may select a named extension of the default list.
    pub(super) fn overlay(&mut self, row: &Value) -> Result<()> {
        ensure!(
            row["copy-from"] == "default"
                && row["extend"]["weather_types"].is_array()
                && row.get("weather_types").is_none()
                && row.get("delete").is_none(),
            "unsupported regional weather override"
        );
        let ids = serde_json::from_value::<Vec<String>>(row["extend"]["weather_types"].clone())?;
        for id in &ids {
            ensure!(self.types.contains_key(id), "unknown regional weather {id}");
        }
        self.extra_weather = ids;
        Ok(())
    }

    pub(super) fn add(&mut self, kind: &str, text: &str) -> Result<()> {
        let row: Value = serde_json::from_str(text)?;
        let id = row["id"].as_str().context("missing environment id")?;
        match kind {
            "base_weather" if id == "default" => self.base = forecast::Base::read(&row)?,
            "weather_type" => {
                self.types
                    .insert(id.into(), forecast::Condition::read(row)?);
            }
            "field_type" => {
                if let Ok(key) = serde_json::from_value::<FieldKind>(row["id"].clone()) {
                    self.fields.get_mut(&key).expect("known field").read(&row)?;
                    if let Some(code) = row
                        .get("legacy_enum_id")
                        .and_then(Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok())
                    {
                        self.legacy.insert(code, key);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Catalog {
    pub(crate) fn hazard_fields_hash(&self, include_water: bool) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for (kind, rules) in &self.climate.fields {
            // Fungicidal gas has its own opt-in lifecycle fingerprint.
            if kind.companion_field()
                || *kind == FieldKind::FungicidalGas
                || *kind == FieldKind::Water && !include_water
            {
                continue;
            }
            hash.record(&(
                kind,
                rules,
                rules.underwater_age,
                rules.convection,
                rules.eye_protection,
                rules.dangerous,
                &rules.immune_traits,
            ))?;
        }
        for id in self.item_ids() {
            let Some(item) = self.item_kind(id) else {
                continue;
            };
            if let Some((stats, profile)) = self.radiation_suit(item) {
                hash.record(&(id, stats.suit_contact, profile))?;
            }
            if let Some(def) = self
                .item_definition(id)
                .filter(|d| d.use_actions.contains("ANTIFUNGAL"))
            {
                hash.record(&(id, def.default_charges))?;
            }
        }
        for m in self.monster_definitions() {
            hash.record(&(&m.id, &m.flags, &m.combat, &m.combat.materials))?;
        }
        Ok(hash.finish())
    }

    pub(crate) fn thermal_hash(&self, legacy: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&legacy)?;
        for id in self.item_ids() {
            let Some(item) = self.item_kind(id) else {
                continue;
            };
            let Some(def) = self.item_definition(id) else {
                continue;
            };
            if self.combat_armor_stats(item).is_some()
                || self.mask(item).is_some()
                || self.extremity_gear(item).is_some()
            {
                hash.record(&(
                    id,
                    def.wet_loss,
                    def.wind_resist,
                    &def.flags,
                    self.extremity_gear(item),
                ))?;
            }
        }
        Ok(hash.finish())
    }

    pub(crate) fn environment_hash(&self, calendar: Calendar, seed: u64) -> Result<u64> {
        let mut out = Fingerprint::new();
        out.record(&(calendar, seed, &self.climate))?;
        for id in self.item_ids() {
            if let Some(mask) = self.item_kind(id).and_then(|i| self.mask(i)) {
                out.record(&(id, mask))?;
            }
            if let Some(def) = self.item_definition(id) {
                if def.firestarter_moves.is_some() || def.flags.contains("FIREWOOD") {
                    out.record(&(id, def.firestarter_moves, def.charges_per_use, &def.flags))?;
                }
                if def.warmth != 0 {
                    out.record(&(id, def.warmth))?;
                }
            }
        }
        for (id, t) in &self.terrain.entries {
            out.record(&(id, &t.roof))?;
        }
        Ok(out.finish())
    }
}
