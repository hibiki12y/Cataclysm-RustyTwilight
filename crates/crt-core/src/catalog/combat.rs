//! Damage units and the combat fields of a finalized BN monster type.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{items::assigned, weapon, ItemDefinition};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DamageType {
    Bash,
    Cut,
    Stab,
    Bullet,
    Acid,
    Heat,
    Cold,
    Electric,
    Biological,
    Dark,
    Light,
    #[serde(rename = "psionic")]
    Psi,
    True,
}

impl DamageType {
    pub const ALL: [Self; 13] = [
        Self::Bash,
        Self::Cut,
        Self::Stab,
        Self::Bullet,
        Self::Acid,
        Self::Heat,
        Self::Cold,
        Self::Electric,
        Self::Biological,
        Self::Dark,
        Self::Light,
        Self::Psi,
        Self::True,
    ];

    /// JSON ids from the damage type map in src/game/damage.cpp.
    pub fn id(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Cut => "cut",
            Self::Stab => "stab",
            Self::Bullet => "bullet",
            Self::Acid => "acid",
            Self::Heat => "heat",
            Self::Cold => "cold",
            Self::Electric => "electric",
            Self::Biological => "biological",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Psi => "psionic",
            Self::True => "true",
        }
    }
}

/// The base game's ordinary monster attacks use whole damage and flat penetration.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DamageUnit {
    #[serde(rename = "damage_type")]
    pub kind: DamageType,
    #[serde(default)]
    pub amount: u16,
    #[serde(default, rename = "armor_penetration")]
    pub penetration: u16,
}

impl DamageUnit {
    /// item::mitigate_damage spends penetration on the outer layer before the
    /// next layer is tested. Returns the actual damage prevented by this layer.
    pub fn mitigate(&mut self, resistance: u32) -> u16 {
        let penetration = u32::from(self.penetration);
        let blocked = resistance
            .saturating_sub(penetration)
            .min(u32::from(self.amount)) as u16;
        self.penetration = penetration.saturating_sub(resistance) as u16;
        self.amount -= blocked;
        blocked
    }
}

impl ItemDefinition {
    /// Item_factory::finalize_pre changes cutting into stabbing for STAB only.
    pub fn edge_type(&self) -> DamageType {
        if self.flags.contains("STAB") {
            DamageType::Stab
        } else {
            DamageType::Cut
        }
    }

    pub fn cutting_at_level(&self, level: u8) -> u16 {
        let raw = u64::from(self.cutting.max(0) as u32);
        let remaining = raw * u64::from(10 - level.min(4)) / 10;
        u16::try_from(remaining).unwrap_or(u16::MAX)
    }
}

/// Combat-only checkpoint data. The existing MonsterDefinition serialization
/// stays unchanged for encounters saved before typed damage was enabled.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct MonsterCombat {
    pub melee_skill: u16,
    pub dodge: u16,
    pub size_penalty: i16,
    pub melee_damage: Vec<DamageUnit>,
    /// Non-default effectiveness of remaining armor after penetration.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub melee_armor_percent: BTreeMap<DamageType, u16>,
    /// monster::on_hit rolls in the inclusive range 0..=100.
    pub zapback: Option<u8>,
    pub acid_splash: Option<u8>,
    #[serde(skip)]
    pub return_fire: Option<u8>,
    #[serde(skip)]
    pub revenge_aggro: Option<u8>,
    pub can_bleed: bool,
    /// The hazard rules have their own fingerprint. Earlier combat hashes
    /// deliberately omit the monster's inherited materials.
    #[serde(skip)]
    pub(crate) materials: BTreeSet<String>,
    resistance: [u32; DamageType::ALL.len()],
    immune: [bool; DamageType::ALL.len()],
}

impl MonsterCombat {
    pub(crate) fn add_pet_armor(&mut self, armor: &super::protection::PetArmor, damage: u32) {
        for kind in DamageType::ALL {
            let value = &mut self.resistance[kind as usize];
            *value = value.saturating_add(armor.resistance(kind, damage));
        }
    }

    /// A body of medium size that only has armor, as the debug monsters of
    /// BN that weapons are compared against.
    pub(crate) fn armored(dodge: u16, armor: &[(DamageType, u32)]) -> Self {
        let mut body = Self {
            dodge,
            ..Self::default()
        };
        for &(kind, value) in armor {
            body.resistance[kind as usize] = value;
        }
        body
    }

    pub fn resistance(&self, kind: DamageType) -> u32 {
        self.resistance[kind as usize]
    }

    pub fn immune(&self, kind: DamageType) -> bool {
        self.immune[kind as usize]
    }

    /// Immunities cancel even fully penetrating hits. Innate armor can exceed
    /// the maximum hit size, as on the invulnerable training targets.
    pub fn mitigate(&self, unit: &mut DamageUnit) -> u16 {
        if self.immune(unit.kind) {
            return std::mem::take(&mut unit.amount);
        }
        unit.mitigate(self.resistance(unit.kind))
    }
}

/// Keep -1 until all copy-from, relative and proportional changes have run.
/// Derived stab and acid armor must use the child's final cutting resistance.
#[derive(Clone)]
pub(super) struct MonsterSource {
    combat: MonsterCombat,
    armor: [i32; DamageType::ALL.len()],
    pub(super) volume_ml: i64,
    materials: BTreeSet<String>,
}

impl Default for MonsterSource {
    fn default() -> Self {
        Self {
            combat: MonsterCombat::default(),
            armor: [-1; DamageType::ALL.len()],
            volume_ml: 62_499,
            // The JSON reader clears the constructor's material for a new type.
            // mon_player_blob is warm but has no material and cannot bleed.
            materials: BTreeSet::new(),
        }
    }
}

impl MonsterSource {
    /// mtype::load truncates twice. The local melee_cut bonus and the
    /// unfinalized armor defaults (-1) are significant even for descendants.
    pub(super) fn difficulty(&self, m: &super::MonsterDefinition, cut: i64, extra: usize) -> i32 {
        let score = (f64::from(self.combat.melee_skill) + 1.)
            * f64::from(m.melee_dice)
            * (cut as f64 + f64::from(m.melee_dice_sides))
            * 0.04
            + (f64::from(self.combat.dodge) + 1.)
                * (3.
                    + f64::from(self.armor[DamageType::Bash as usize])
                    + f64::from(self.armor[DamageType::Cut as usize]))
                * 0.04
            + (f64::from(m.difficulty_base) + extra as f64);
        let factor = (f64::from(m.hp) + f64::from(m.speed) - f64::from(m.attack_cost)
            + (f64::from(m.morale) + f64::from(m.aggression)) * 0.1)
            * 0.01
            + (f64::from(m.vision_day) + 2. * f64::from(m.vision_night)) * 0.01;
        (f64::from(score as i32) * factor) as i32
    }
    pub(super) fn apply(&mut self, record: &Value) -> Result<()> {
        for (key, slot) in [
            ("melee_skill", &mut self.combat.melee_skill),
            ("dodge", &mut self.combat.dodge),
        ] {
            if let Some(n) = assigned(record, key, i64::from(*slot), Value::as_i64)? {
                *slot = u16::try_from(n).with_context(|| format!("invalid {key}"))?;
            }
        }
        if let Some(volume) = assigned(record, "volume", self.volume_ml, weapon::volume_ml)? {
            ensure!(volume >= 0, "negative monster volume");
            self.volume_ml = volume;
        }
        for (kind, key) in [
            (DamageType::Bash, "armor_bash"),
            (DamageType::Cut, "armor_cut"),
            (DamageType::Stab, "armor_stab"),
            (DamageType::Bullet, "armor_bullet"),
            (DamageType::Acid, "armor_acid"),
            (DamageType::Heat, "armor_fire"),
            (DamageType::Cold, "armor_cold"),
            (DamageType::Electric, "armor_electric"),
            (DamageType::Dark, "armor_dark"),
            (DamageType::Light, "armor_light"),
            (DamageType::Psi, "armor_psi"),
        ] {
            let slot = &mut self.armor[kind as usize];
            if let Some(n) = assigned(record, key, i64::from(*slot), Value::as_i64)? {
                ensure!(n >= 0, "negative {key}");
                *slot = i32::try_from(n).with_context(|| format!("invalid {key}"))?;
            }
        }
        super::items::tags(record, "material", &mut self.materials)?;
        if let Some(defense) = record.get("special_when_hit") {
            let (action, chance): (&str, u8) =
                Deserialize::deserialize(defense).context("invalid special_when_hit")?;
            ensure!(chance <= 100, "special_when_hit chance exceeds 100");
            self.combat.zapback = (action == "ZAPBACK").then_some(chance);
            self.combat.acid_splash = (action == "ACIDSPLASH").then_some(chance);
            self.combat.return_fire = (action == "RETURN_FIRE").then_some(chance);
            self.combat.revenge_aggro = (action == "REVENGE_AGGRO").then_some(chance);
        }
        let damage = &mut self.combat.melee_damage;
        if let Some(value) = record.get("melee_damage") {
            damage.clear();
            self.combat.melee_armor_percent.clear();
            let entries = value
                .as_array()
                .map_or(std::slice::from_ref(value), Vec::as_slice);
            for entry in entries {
                for key in [
                    "damage_multiplier",
                    "constant_armor_multiplier",
                    "constant_damage_multiplier",
                ] {
                    if let Some(scale) = entry.get(key) {
                        ensure!(
                            scale.as_f64() == Some(1.0),
                            "unsupported melee_damage {key}"
                        );
                    }
                }
                let unit: DamageUnit =
                    serde_json::from_value(entry.clone()).context("invalid melee_damage")?;
                if let Some(value) = entry.get("armor_multiplier") {
                    let factor = value
                        .as_f64()
                        .filter(|n| (0.0..=100.0).contains(n))
                        .context("invalid melee armor_multiplier")?;
                    let percent = (factor * 100.0).round() as u16;
                    if percent != 100 {
                        self.combat.melee_armor_percent.insert(unit.kind, percent);
                    }
                }
                damage.push(unit);
            }
        }
        // mtype::load uses a direct integer, not assign(), for melee_cut. A
        // child adds it to inherited damage even when the parent already cut.
        if let Some(cut) = record.get("melee_cut") {
            let amount = cut
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .context("invalid melee_cut")?;
            if let Some(unit) = damage.iter_mut().find(|u| u.kind == DamageType::Cut) {
                unit.amount = unit
                    .amount
                    .checked_add(amount)
                    .context("melee_cut overflow")?;
            } else if amount > 0 {
                damage.push(DamageUnit {
                    kind: DamageType::Cut,
                    amount,
                    penetration: 0,
                });
            }
        }
        Ok(())
    }

    pub(super) fn finish(mut self, flags: &BTreeSet<String>) -> MonsterCombat {
        let result = &mut self.combat;
        result.can_bleed = flags.contains("WARM") && self.materials.contains("flesh");
        result.materials = self.materials;
        result.size_penalty = match self.volume_ml {
            ..=7500 => 30,
            7501..=46250 => 15,
            46251..=77500 => 0,
            77501..=483750 => -10,
            _ => -20,
        };
        result.resistance = self.armor.map(|n| n.max(0) as u32);
        let cut = result.resistance(DamageType::Cut);
        if self.armor[DamageType::Stab as usize] < 0 {
            result.resistance[DamageType::Stab as usize] = (u64::from(cut) * 4 / 5) as u32;
        }
        if self.armor[DamageType::Acid as usize] < 0 {
            result.resistance[DamageType::Acid as usize] = cut / 2;
        }
        for (kind, flag) in [
            (DamageType::Acid, "ACIDPROOF"),
            (DamageType::Heat, "FIREPROOF"),
            (DamageType::Cold, "COLDPROOF"),
            (DamageType::Biological, "BIOPROOF"),
            (DamageType::Dark, "DARKPROOF"),
            (DamageType::Light, "LIGHTPROOF"),
            (DamageType::Psi, "PSIPROOF"),
        ] {
            result.immune[kind as usize] = flags.contains(flag);
        }
        result.immune[DamageType::Electric as usize] = result.zapback.is_some()
            || flags.contains("ELECTRIC")
            || flags.contains("ELECTRIC_FIELD");
        result
            .melee_damage
            .retain(|unit| unit.amount != 0 || unit.penetration != 0);
        self.combat
    }
}
