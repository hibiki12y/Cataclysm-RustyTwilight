//! BN material averages, coverage and protection at different wear levels.

mod portions;

pub(super) use portions::{inherit, is_sided, Portions};
pub use portions::{CoverPart, SplitArmor};

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{ArmorStats, BodyPart, DamageType, ItemDefinition, Side};

/// In ascending order from the body to the outermost layer.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ArmorLayer {
    Personal,
    Underwear,
    Regular,
    Waist,
    Outer,
    Belted,
    Aura,
}

impl ArmorLayer {
    pub(crate) fn from_flags(has: impl Fn(&str) -> bool) -> Self {
        for (flag, layer) in [
            ("PERSONAL", Self::Personal),
            ("SKINTIGHT", Self::Underwear),
            ("WAIST", Self::Waist),
            ("OUTER", Self::Outer),
            ("BELTED", Self::Belted),
            ("AURA", Self::Aura),
        ] {
            if has(flag) {
                return layer;
            }
        }
        Self::Regular
    }

    fn read(flags: &BTreeSet<String>) -> Self {
        Self::from_flags(|flag| flags.contains(flag))
    }
}

const RESISTS: [&str; 5] = [
    "bash_resist",
    "cut_resist",
    "bullet_resist",
    "acid_resist",
    "fire_resist",
];

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Material {
    pub(super) chip: i32,
    pub(super) conductive: bool,
    pub(super) soft: bool,
    pub(super) rotting: bool,
    pub(super) reinforces: bool,
    pub(super) wind_resist: Option<u8>,
    pub(super) wet_loss: Option<u8>,
    values: [u16; RESISTS.len()],
}

pub(super) struct MaterialEdit {
    chip: Option<i32>,
    conductive: Option<bool>,
    soft: Option<bool>,
    rotting: Option<bool>,
    reinforces: Option<bool>,
    wind_resist: Option<u8>,
    wet_loss: Option<u8>,
    values: [Option<u16>; RESISTS.len()],
}

impl MaterialEdit {
    pub(super) fn read(record: &Value, id: &str) -> Result<Self> {
        let chip = record
            .get("chip_resist")
            .map(|n| {
                n.as_i64()
                    .and_then(|v| i32::try_from(v).ok())
                    .with_context(|| format!("invalid chip_resist for material {id}"))
            })
            .transpose()?;
        let mut values = [None; RESISTS.len()];
        for (key, slot) in RESISTS.into_iter().zip(&mut values) {
            if let Some(n) = record.get(key) {
                *slot = Some(
                    n.as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .with_context(|| format!("invalid {key} for material {id}"))?,
                );
            }
        }
        let conductive = record
            .get("elec_resist")
            .map(|n| {
                n.as_i64()
                    .map(|v| v <= 1)
                    .with_context(|| format!("invalid elec_resist for material {id}"))
            })
            .transpose()?;
        Ok(Self {
            chip,
            conductive,
            soft: record.get("soft").and_then(Value::as_bool),
            rotting: record
                .get("rotting")
                .map(|v| {
                    v.as_bool()
                        .with_context(|| format!("invalid rotting flag for material {id}"))
                })
                .transpose()?,
            reinforces: record.get("reinforces").and_then(Value::as_bool),
            wind_resist: record["wind_resist"].as_u64().map(|n| n.min(100) as u8),
            wet_loss: record["warmth_when_wet"]
                .as_f64()
                .map(|f| (100. * f.clamp(0., 1.)).round() as u8),
            values,
        })
    }

    pub(super) fn root(self, id: &str) -> Result<Material> {
        ensure!(self.chip.is_some(), "missing chip_resist for material {id}");
        Ok(self.apply(Material::default()))
    }

    pub(super) fn apply(self, mut base: Material) -> Material {
        base.chip = self.chip.unwrap_or(base.chip);
        base.conductive = self.conductive.unwrap_or(base.conductive);
        base.soft = self.soft.unwrap_or(base.soft);
        base.rotting = self.rotting.unwrap_or(base.rotting);
        base.reinforces = self.reinforces.unwrap_or(base.reinforces);
        base.wind_resist = self.wind_resist.or(base.wind_resist);
        base.wet_loss = self.wet_loss.or(base.wet_loss);
        for (slot, value) in base.values.iter_mut().zip(self.values) {
            if let Some(value) = value {
                *slot = value;
            }
        }
        base
    }
}

pub(super) fn chip_resistance(materials: &[Material], best: bool) -> u32 {
    let values = materials.iter().map(|material| material.chip);
    match if best { values.max() } else { values.min() } {
        None | Some(i32::MIN | i32::MAX) => 2,
        Some(value) => value.max(0) as u32,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ArmorProfile {
    pub layer: ArmorLayer,
    pub covered_parts: u8,
    pub chip_resistance: u32,
    /// A parry uses the strongest material even when the armor is not STURDY.
    #[serde(skip)]
    pub guard_chip_resistance: u32,
    pub max_damage: u32,
    pub sturdy: bool,
    pub fragile: bool,
    pub unbreakable: bool,
    thickness: u16,
    physical: [u16; 3],
    environmental: u16,
    acid_heat_sum: [u32; 2],
    material_count: u32,
    acid_heat_override: [Option<u16>; 2],
}

impl ArmorProfile {
    /// BN wearable firearm without `islot_armor` (e.g. a gun fitted with an
    /// `IS_ARMOR` sling): sits on the inherited layer and offers zero
    /// protection.
    pub(crate) fn slung_gun(layer: ArmorLayer, max_damage: u32) -> Self {
        Self {
            layer,
            covered_parts: 1,
            chip_resistance: 2,
            guard_chip_resistance: 2,
            max_damage,
            sturdy: false,
            fragile: false,
            unbreakable: false,
            thickness: 0,
            physical: [0, 0, 0],
            environmental: 0,
            acid_heat_sum: [0, 0],
            material_count: 1,
            acid_heat_override: [None, None],
        }
    }

    pub(super) fn read(
        stats: ArmorStats,
        def: &ItemDefinition,
        slot: &Value,
        materials: &[Material],
        max_damage: u32,
    ) -> Result<Self> {
        // Item_factory::finalize_pre rounds physical protection once at full
        // thickness. phys_resist scales that rounded value again after wear.
        let mut sums = [0_u32; RESISTS.len()];
        for material in materials {
            for (sum, value) in sums.iter_mut().zip(material.values) {
                *sum = sum
                    .checked_add(u32::from(value))
                    .context("material resistance overflow")?;
            }
        }
        let count = materials.len().max(1) as u32;
        if materials.is_empty() {
            // Older standalone scenarios supply thickness without materials.
            sums[..3].fill(1);
        }
        let resistance = &slot["resistance"];
        ensure!(
            resistance.is_null() || resistance.is_object(),
            "invalid armor resistance"
        );
        let override_for = |key: &str| {
            let group = if matches!(key, "acid" | "heat") {
                "non_physical"
            } else {
                "physical"
            };
            resistance
                .get(key)
                .or_else(|| resistance.get(group))
                .or_else(|| resistance.get("all"))
                .map(|value| {
                    value
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .with_context(|| format!("invalid resistance.{key}"))
                })
                .transpose()
        };
        let physical = |key, index: usize| -> Result<u16> {
            if let Some(value) = override_for(key)? {
                return Ok(value);
            }
            let average = sums[index] as f32 / count as f32;
            let base = (average * f32::from(stats.protection)).round();
            ensure!(base <= f32::from(u16::MAX), "excessive {key} resistance");
            Ok(base as u16)
        };
        let single = BodyPart::ALL
            .into_iter()
            .filter(|&part| stats.covers_on(part, Some(Side::Left)))
            .count()
            + [Side::Left, Side::Right]
                .into_iter()
                .filter(|&hand| stats.covers_hand(hand, Some(Side::Left)))
                .count()
            + [Side::Left, Side::Right]
                .into_iter()
                .filter(|&foot| stats.covers_foot(foot))
                .count();
        // A split item counts the parts of all portions, the mouth too.
        let covered_parts = stats.portion_count().map_or(single, usize::from);
        let sturdy = def.has_flag("STURDY");
        Ok(Self {
            layer: ArmorLayer::read(&def.flags),
            covered_parts: covered_parts as u8,
            chip_resistance: chip_resistance(materials, sturdy),
            guard_chip_resistance: chip_resistance(materials, true),
            max_damage,
            sturdy,
            fragile: def.has_flag("FRAGILE"),
            unbreakable: def.has_flag("UNBREAKABLE"),
            thickness: stats.protection,
            physical: [
                physical("bash", 0)?,
                physical("cut", 1)?,
                physical("bullet", 2)?,
            ],
            environmental: match slot.get("environmental_protection") {
                Some(value) => value
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .context("invalid environmental_protection")?,
                None => 0,
            },
            acid_heat_sum: [sums[3], sums[4]],
            material_count: count,
            acid_heat_override: [override_for("acid")?, override_for("heat")?],
        })
    }

    /// Whole wear increments use the same thousandth-point thresholds as weapons.
    pub fn damage_level(self, damage: u32) -> u8 {
        super::damage_level(damage, self.max_damage)
    }

    pub fn environmental_protection(self, damage: u32) -> u16 {
        self.environmental_protection_with(damage, 0)
    }

    pub(crate) fn environmental_protection_with(self, damage: u32, filter: u16) -> u16 {
        let max = self.max_damage as f32 * 1000. + 1.;
        (f32::from(self.environmental.max(filter))
            * (max - damage.min(self.max_damage) as f32 * 1000.)
            / max)
            .round() as u16
    }
    pub fn resistance(self, kind: DamageType, damage: u32) -> u16 {
        let damage = damage.min(self.max_damage);
        match kind {
            DamageType::Bash | DamageType::Cut | DamageType::Stab | DamageType::Bullet => {
                let thickness = self
                    .thickness
                    .saturating_sub(u16::from(self.damage_level(damage)))
                    .max(1);
                self.physical_resistance(kind, u32::from(thickness))
            }
            DamageType::Acid | DamageType::Heat => {
                let index = usize::from(kind == DamageType::Heat);
                if let Some(resist) = self.acid_heat_override[index] {
                    return resist;
                }
                let max = self.max_damage as f32 * 1000.0 + 1.0;
                let health = (max - damage as f32 * 1000.0) / max;
                let env = (f32::from(self.environmental) * health).round().min(10.0);
                let average = self.acid_heat_sum[index] as f32 / self.material_count as f32;
                (average * (env / 10.0)).round() as u16
            }
            _ => 0,
        }
    }

    fn physical_resistance(self, kind: DamageType, thickness: u32) -> u16 {
        let index = match kind {
            DamageType::Bash => 0,
            DamageType::Cut | DamageType::Stab => 1,
            DamageType::Bullet => 2,
            _ => return u16::MAX,
        };
        if self.thickness == 0 {
            return 0;
        }
        let base = (f32::from(self.physical[index]) * thickness as f32 / f32::from(self.thickness))
            .round() as u16;
        if kind == DamageType::Stab {
            (0.8 * f32::from(base)) as u16
        } else {
            base
        }
    }

    /// The negative wear step adds one thickness for the cloth itself.
    /// Other elements use separate systems such as burning in BN.
    pub fn garment_resistance(self, kind: DamageType, reinforced: bool) -> u16 {
        self.physical_resistance(kind, u32::from(self.thickness) + u32::from(reinforced))
    }

    pub fn own_resistance(self, kind: DamageType) -> u16 {
        self.garment_resistance(kind, false)
    }
}

/// BN loads a separate slot for animal armor. Physical resistance is
/// rounded after applying the worn thickness to the material average.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct PetArmor {
    bodytype: String,
    min_ml: u64,
    max_ml: u64,
    thickness: u16,
    environmental: u16,
    materials: [u32; RESISTS.len()],
    count: u32,
    pub(crate) max_damage: u32,
}

impl PetArmor {
    pub(super) fn read(
        slot: &Value,
        cloth: impl Iterator<Item = Material>,
        max_damage: u32,
    ) -> Result<Self> {
        let mut materials = [0u32; RESISTS.len()];
        let mut count = 0;
        for material in cloth {
            for (sum, v) in materials.iter_mut().zip(material.values) {
                *sum = sum
                    .checked_add(u32::from(v))
                    .context("pet armor resistance overflow")?;
            }
            count += 1;
        }
        let number = |key: &str| -> Result<u16> {
            slot.get(key)
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .with_context(|| format!("invalid {key}"))
                .map(Option::unwrap_or_default)
        };
        Ok(Self {
            bodytype: slot
                .get("pet_bodytype")
                .map(|v| v.as_str().context("invalid pet bodytype"))
                .transpose()?
                .unwrap_or("none")
                .into(),
            min_ml: slot["min_pet_vol"].as_u64().unwrap_or_default(),
            max_ml: slot["max_pet_vol"].as_u64().unwrap_or_default(),
            thickness: number("material_thickness")?,
            environmental: number("environmental_protection")?,
            materials,
            count: count.max(1),
            max_damage,
        })
    }

    pub(crate) fn fits(&self, pet: &super::MonsterDefinition) -> bool {
        self.bodytype == pet.bodytype && (self.min_ml..self.max_ml).contains(&pet.volume_ml)
    }

    pub(crate) fn resistance(&self, kind: DamageType, damage: u32) -> u32 {
        let damage = damage.min(self.max_damage);
        let average = |i: usize| self.materials[i] as f32 / self.count as f32;
        match kind {
            DamageType::Bash | DamageType::Cut | DamageType::Stab | DamageType::Bullet => {
                let index = match kind {
                    DamageType::Bash => 0,
                    DamageType::Bullet => 2,
                    _ => 1,
                };
                let level = super::damage_level(damage, self.max_damage);
                let thickness = self.thickness.saturating_sub(u16::from(level)).max(1);
                let base = (average(index) * f32::from(thickness)).round();
                if kind == DamageType::Stab {
                    (base * 0.8) as u32
                } else {
                    base as u32
                }
            }
            DamageType::Heat | DamageType::Acid => {
                let index = 3 + usize::from(kind == DamageType::Heat);
                let max = self.max_damage as f32 * 1000.0 + 1.0;
                let health = (max - damage as f32 * 1000.0) / max;
                let env = (f32::from(self.environmental) * health).round().min(10.0);
                (average(index) * (env / 10.0)).round() as u32
            }
            _ => 0,
        }
    }
}
