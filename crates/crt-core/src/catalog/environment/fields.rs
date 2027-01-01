//! Every BN field type except `fd_null`, and the parts of its definition that
//! drive it from data. Rule wave 1 brought all kinds after [`FieldKind::Milk`].

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

use super::FieldRules;
use crate::{catalog::duration, fingerprint::Fingerprint, Catalog};

macro_rules! field_kinds {
    ($($kind:ident = $id:literal,)*) => {
        #[derive(
            Clone, Copy, Debug, Eq, Hash, PartialEq, Ord, PartialOrd, Serialize, Deserialize,
        )]
        pub enum FieldKind {
            $(#[serde(rename = $id)] $kind,)*
            #[serde(rename = "fd_veil_darkness")] VeilDarkness,
            #[serde(rename = "fd_veil_light")] VeilLight,
            #[serde(rename = "fd_archon_rift")] ArchonRift,
        }

        impl FieldKind {
            /// All base-game kinds in saving order. Mod fields follow them.
            pub const ALL: &'static [Self] = &[$(Self::$kind,)*];

            /// The id in `field_type.json`.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$kind => $id,)*
                    Self::VeilDarkness => "fd_veil_darkness",
                    Self::VeilLight => "fd_veil_light",
                    Self::ArchonRift => "fd_archon_rift",
                }
            }
        }
    };
}

// Saves, checksums and random streams depend on this order. Append only.
field_kinds! {
    Fire = "fd_fire",
    Smoke = "fd_smoke",
    ToxicGas = "fd_toxic_gas",
    NuclearGas = "fd_nuke_gas",
    Web = "fd_web",
    FungalHaze = "fd_fungal_haze",
    Acid = "fd_acid",
    Electricity = "fd_electricity",
    Fog = "fd_fog",
    ColdAir = "fd_cold_air2",
    Water = "fd_water",
    FungicidalGas = "fd_fungicidal_gas",
    Bile = "fd_bile",
    Milk = "fd_milk",
    // Rule wave 1, in the order of field_type.json.
    PhysicalStatic = "fd_physical_static",
    Blood = "fd_blood",
    GibsFlesh = "fd_gibs_flesh",
    GibsVeggy = "fd_gibs_veggy",
    Slime = "fd_slime",
    AcidWater = "fd_acid_water",
    Sap = "fd_sap",
    Sludge = "fd_sludge",
    Foamcrete = "fd_foamcrete",
    TearGas = "fd_tear_gas",
    GasVent = "fd_gas_vent",
    TindalosRift = "fd_tindalos_rift",
    FireVent = "fd_fire_vent",
    Shadow = "fd_shadow",
    FlameBurst = "fd_flame_burst",
    PollenTriffid = "fd_pollen_triffid",
    Fatigue = "fd_fatigue",
    PushItems = "fd_push_items",
    ShockVent = "fd_shock_vent",
    AcidVent = "fd_acid_vent",
    Plasma = "fd_plasma",
    Laser = "fd_laser",
    Spotlight = "fd_spotlight",
    Dazzling = "fd_dazzling",
    BloodVeggy = "fd_blood_veggy",
    BloodInsect = "fd_blood_insect",
    BloodInvertebrate = "fd_blood_invertebrate",
    GibsInsect = "fd_gibs_insect",
    GibsInvertebrate = "fd_gibs_invertebrate",
    Cigsmoke = "fd_cigsmoke",
    Weedsmoke = "fd_weedsmoke",
    Bluntsmoke = "fd_bluntsmoke",
    Cracksmoke = "fd_cracksmoke",
    Methsmoke = "fd_methsmoke",
    TindalosGas = "fd_tindalos_gas",
    Bees = "fd_bees",
    Incendiary = "fd_incendiary",
    RelaxGas = "fd_relax_gas",
    SwampGas = "fd_swamp_gas",
    ColdAir1 = "fd_cold_air1",
    ColdAir3 = "fd_cold_air3",
    ColdAir4 = "fd_cold_air4",
    HotAir1 = "fd_hot_air1",
    HotAir2 = "fd_hot_air2",
    HotAir3 = "fd_hot_air3",
    HotAir4 = "fd_hot_air4",
    HotAirSauna = "fd_hot_air_sauna",
    MigoAtmosphere = "fd_migo_atmosphere",
    InsecticidalGas = "fd_insecticidal_gas",
    SmokeVent = "fd_smoke_vent",
    FogKraken = "fd_fog_kraken",
    SaltWater = "fd_salt_water",
    Tea = "fd_tea",
    Soda = "fd_soda",
    Syrup = "fd_syrup",
    Glue = "fd_glue",
    Mutagen = "fd_mutagen",
    Alcohol = "fd_alcohol",
    AlcoholStrong = "fd_alcohol_strong",
    PlutoniumSlurry = "fd_plutonium_slurry",
    Juice = "fd_juice",
    Oil = "fd_oil",
    CookingOil = "fd_cooking_oil",
    IndustrialLubricant = "fd_industrial_lubricant",
    Chemical = "fd_chemical",
    Condiment = "fd_condiment",
    Sewage = "fd_sewage",
    SoapyWater = "fd_soapy_water",
    Fuel = "fd_fuel",
    StickyFuel = "fd_sticky_fuel",
    GasRemover = "fd_gas_remover",
}

impl FieldKind {
    pub(super) const MOD_FIELDS: &'static [Self] =
        &[Self::VeilDarkness, Self::VeilLight, Self::ArchonRift];

    /// Additional fields authored by a spell mod are reserved for its
    /// casting rules. They must not change old mapgen or emission lookups.
    pub(crate) fn spell_field(id: &str) -> Option<Self> {
        Self::from_id(id).or_else(|| Self::MOD_FIELDS.iter().copied().find(|k| k.id() == id))
    }

    /// The kind that a data file names. `fd_null` is no field.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.id() == id)
    }

    /// The fourteen kinds from before rule wave 1. They keep their own clock,
    /// random stream and fingerprints. All others follow `field_type.json`.
    pub fn classic(self) -> bool {
        self <= Self::Milk
    }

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

/// What a dangerous field attacks with. A creature that resists it may enter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum Threat {
    Fume,
    Acid,
    Fire,
    Electricity,
}

/// One row of `intensity_levels[].effects` in `field_type.json`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct FieldEffect {
    pub effect_id: String,
    pub body_part: Option<String>,
    pub intensity: u16,
    pub min_seconds: u32,
    pub max_seconds: u32,
    pub is_environmental: bool,
    pub immune_in_vehicle: bool,
    pub immune_inside_vehicle: bool,
    pub immune_outside_vehicle: bool,
    pub chance_in_vehicle: u32,
    pub chance_inside_vehicle: u32,
    pub chance_outside_vehicle: u32,
}

impl FieldEffect {
    pub(super) fn read(row: &Value) -> Result<Self> {
        let effect_id = row["effect_id"]
            .as_str()
            .context("missing field effect_id")?
            .to_owned();
        let body_part = row["body_part"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "num_bp")
            .map(str::to_owned);
        let intensity = row
            .get("intensity")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or(1);
        let min_seconds = match row.get("min_duration") {
            Some(v) => u32::try_from(duration(v).context("invalid field effect min_duration")?)?,
            None => 1,
        };
        let max_seconds = match row.get("max_duration") {
            Some(v) => u32::try_from(duration(v).context("invalid field effect max_duration")?)?,
            None => min_seconds,
        };
        ensure!(min_seconds <= max_seconds, "invalid field effect duration");
        let flag = |key| {
            row.get(key)
                .map(|v| v.as_bool().with_context(|| format!("invalid {key}")))
                .transpose()
                .map(|v| v.unwrap_or(false))
        };
        let odds = |key| -> Result<u32> {
            match row.get(key) {
                Some(v) => Ok(serde_json::from_value::<u32>(v.clone())?.max(1)),
                None => Ok(1),
            }
        };
        Ok(Self {
            effect_id,
            body_part,
            intensity,
            min_seconds,
            max_seconds,
            is_environmental: row
                .get("is_environmental")
                .map(|v| v.as_bool().context("invalid field effect is_environmental"))
                .transpose()?
                .unwrap_or(true),
            immune_in_vehicle: flag("immune_in_vehicle")?,
            immune_inside_vehicle: flag("immune_inside_vehicle")?,
            immune_outside_vehicle: flag("immune_outside_vehicle")?,
            chance_in_vehicle: odds("chance_in_vehicle")?,
            chance_inside_vehicle: odds("chance_inside_vehicle")?,
            chance_outside_vehicle: odds("chance_outside_vehicle")?,
        })
    }
}

/// What a field does apart from hurting: how it moves, what it leaves and
/// whether BN draws it. The older fingerprints do not cover it.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Nature {
    /// Only a gas with a spread chance leaves its tile.
    pub gas: bool,
    /// BN draws the field with the highest priority on a tile.
    pub priority: i8,
    /// Hot air and vents have a name but no picture on the map.
    pub drawn: bool,
    /// `decay_amount_factor`: rain ages the field, divided by this number.
    pub rain_divisor: u16,
    /// `wandering_field`: the gas that a vent keeps up around itself.
    pub emits: Option<FieldKind>,
    pub flammable: bool,
    /// One in `.0` to gain a level whenever `.1` seconds have passed.
    pub growth: Vec<(u32, u32)>,
    /// `has_fume`, `has_acid`, `has_fire` or `has_elec`.
    pub threat: Option<Threat>,
    /// `immune_mtypes`: these monsters ignore a field without a threat.
    pub immune_monsters: Vec<String>,
}

impl Nature {
    /// Small test catalogs have terrain but no field definitions.
    pub(super) fn of(kind: FieldKind) -> Self {
        use FieldKind::*;
        let (gas, priority) = match kind {
            Fire => (false, 9),
            Smoke => (true, 7),
            ToxicGas | NuclearGas | FungalHaze | Fog | FungicidalGas => (true, 8),
            ColdAir => (true, -1),
            Electricity => (false, 4),
            Web | Acid => (false, 2),
            _ => (false, 0),
        };
        Self {
            gas,
            priority,
            drawn: true,
            ..Self::default()
        }
    }

    pub(super) fn read(&mut self, row: &Value) -> Result<()> {
        if let Some(phase) = row.get("phase") {
            self.gas = phase == "gas";
        }
        for (key, out) in [
            ("display_field", &mut self.drawn),
            ("flammable", &mut self.flammable),
        ] {
            if let Some(v) = row.get(key) {
                *out = v.as_bool().with_context(|| format!("invalid {key}"))?;
            }
        }
        if let Some(n) = row.get("priority") {
            self.priority = serde_json::from_value(n.clone())?;
        }
        if let Some(n) = row.get("decay_amount_factor") {
            self.rain_divisor = serde_json::from_value(n.clone())?;
        }
        // BN asks for fumes first, so the last match here wins.
        for (key, threat) in [
            ("has_elec", Threat::Electricity),
            ("has_fire", Threat::Fire),
            ("has_acid", Threat::Acid),
            ("has_fume", Threat::Fume),
        ] {
            if row.get(key) == Some(&Value::Bool(true)) {
                self.threat = Some(threat);
            }
        }
        if let Some(ids) = row.get("immune_mtypes") {
            self.immune_monsters = serde_json::from_value(ids.clone())?;
        }
        if let Some(id) = row.get("wandering_field") {
            self.emits = id.as_str().and_then(FieldKind::from_id);
        }
        if let Some(levels) = row["intensity_levels"].as_array() {
            self.growth.clear();
            let mut last = (0, 0);
            for level in levels {
                if let Some(n) = level.get("intensity_upgrade_chance") {
                    last.0 = serde_json::from_value(n.clone())?;
                }
                if let Some(v) = level.get("intensity_upgrade_duration") {
                    last.1 = duration(v)
                        .and_then(|n| u32::try_from(n).ok())
                        .context("invalid field upgrade time")?;
                }
                self.growth.push(last);
            }
        }
        Ok(())
    }
}

impl FieldRules {
    /// A kind without a definition stays where it is and does nothing.
    pub(super) fn inert(kind: FieldKind) -> Self {
        const LEVELS: usize = 3;
        Self {
            half_life: 0,
            outdoor_age: 0,
            underwater_age: 0,
            convection: vec![0; LEVELS],
            eye_protection: 0,
            gas_absorption: 0,
            dangerous: vec![false; LEVELS],
            immune_traits: Vec::new(),
            nature: Nature {
                drawn: kind.classic(),
                ..Nature::default()
            },
            fault: None,
            spread: 0,
            protection: 0,
            opaque: vec![false; LEVELS],
            light: vec![0; LEVELS],
            veil: vec![1.; LEVELS],
            shade: vec![None; LEVELS],
            radiation: vec![0; LEVELS],
            burns: vec![(0, 0); LEVELS],
            effects: vec![Vec::new(); LEVELS],
            effects_loaded: false,
        }
    }

    /// Whether any intensity level defines JSON `effects` rows.
    pub fn has_effects(&self) -> bool {
        self.effects.iter().any(|rows| !rows.is_empty())
    }

    /// Most fields have three intensities, but some have one or two.
    pub fn levels(&self) -> u8 {
        self.dangerous.len() as u8
    }

    /// Whether a creature should keep out of this intensity.
    pub fn harms(&self, intensity: u8) -> bool {
        self.gas_absorption > 0 || self.dangerous[usize::from(intensity - 1)]
    }

    /// Fit every list to the levels of a new definition.
    pub(super) fn resize(&mut self, levels: usize) -> Result<()> {
        ensure!(
            (1..=usize::from(u8::MAX)).contains(&levels),
            "invalid number of field intensities"
        );
        self.convection = vec![0; levels];
        self.dangerous = vec![false; levels];
        self.opaque = vec![false; levels];
        self.light = vec![0; levels];
        self.veil = vec![1.; levels];
        self.shade = vec![None; levels];
        self.radiation = vec![0; levels];
        self.burns = vec![(0, 0); levels];
        self.effects = vec![Vec::new(); levels];
        Ok(())
    }
}

impl Catalog {
    /// A game with the rules of wave 1 uses every field, so it needs all of
    /// their definitions.
    pub(crate) fn check_field_types(&self) -> Result<()> {
        for (kind, rules) in &self.climate.fields {
            if let Some(fault) = &rules.fault {
                bail!("field {}: {fault}", kind.id());
            }
        }
        Ok(())
    }

    /// The rules of every kind that rule wave 1 added, and of the classic
    /// kinds in `held`.
    pub(crate) fn field_kinds_hash(&self, held: &BTreeSet<FieldKind>) -> Result<u64> {
        let mut hash = Fingerprint::new();
        let bound = |kind: &FieldKind| {
            held.contains(kind) || !kind.classic() && !FieldKind::MOD_FIELDS.contains(kind)
        };
        for (kind, rules) in self.climate.fields.iter().filter(|(k, _)| bound(k)) {
            hash.record(&(
                kind,
                rules,
                rules.underwater_age,
                &rules.convection,
                rules.eye_protection,
                rules.gas_absorption,
                &rules.dangerous,
                &rules.immune_traits,
                &rules.nature,
            ))?;
        }
        Ok(hash.finish())
    }
}
