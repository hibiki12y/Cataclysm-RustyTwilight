//! damage_instance assignment and combination in src/utils/assign.cpp
//! and src/game/damage.cpp. Relative edits and adding ammo are distinct.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{DamageType, DamageUnit};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Impact {
    pub(super) kind: DamageType,
    pub(super) amount: f32,
    pub(super) penetration: f32,
    pub(super) armor_multiplier: f32,
    pub(super) damage_multiplier: f32,
}

impl Impact {
    pub(super) fn noise(&self) -> f32 {
        self.amount * 2. + self.penetration
    }

    fn new(kind: DamageType) -> Self {
        Self {
            kind,
            amount: 0.0,
            penetration: 0.0,
            armor_multiplier: 1.0,
            damage_multiplier: 1.0,
        }
    }

    pub(super) fn after_armor(&self, armor: u32) -> u16 {
        let blocked = (armor as f32 - self.penetration).max(0.0) * self.armor_multiplier;
        ((self.amount - blocked) * self.damage_multiplier) as u16
    }

    /// Amount times the damage multiplier, without rounding.
    pub(super) fn total(&self) -> f64 {
        f64::from(self.amount) * f64::from(self.damage_multiplier)
    }

    /// DamageUnit already includes the projectile's damage multiplier.
    /// Translate the resistance still to subtract into the same units.
    pub(super) fn armor_percent(&self) -> u16 {
        (100.0 * self.armor_multiplier * self.damage_multiplier).round() as u16
    }

    pub(super) fn apply_wear(&mut self, level: u8) {
        if self.amount > 1.0 {
            self.amount = (self.amount - 2.0 * f32::from(level)).max(1.0);
        }
    }

    pub(super) fn unit(&self) -> DamageUnit {
        DamageUnit {
            kind: self.kind,
            amount: self.after_armor(0),
            penetration: self.penetration as u16,
        }
    }

    pub(super) fn thrown_bash(amount: u16) -> Self {
        Self {
            amount: f32::from(amount),
            ..Self::new(DamageType::Bash)
        }
    }

    fn add(&mut self, other: Self) {
        self.amount += other.amount;
        self.penetration += other.penetration;
        self.armor_multiplier *= other.armor_multiplier;
        self.damage_multiplier *= other.damage_multiplier;
    }
}

pub(super) fn combine(gun: &[Impact], ammo: &[Impact], draw: f32) -> Vec<Impact> {
    let mut shot = gun.to_vec();
    for &unit in ammo {
        if let Some(existing) = shot.iter_mut().find(|v| v.kind == unit.kind) {
            existing.add(unit);
        } else {
            shot.push(unit);
        }
    }
    for unit in &mut shot {
        unit.damage_multiplier *= draw;
    }
    shot
}

#[derive(Deserialize)]
struct Edit {
    damage_type: DamageType,
    amount: Option<f32>,
    armor_penetration: Option<f32>,
    armor_multiplier: Option<f32>,
    damage_multiplier: Option<f32>,
}

/// Only damage types present in both the parent and a relative/proportional
/// edit survive that operation. Direct overrides inherit omitted components.
pub(super) fn assign(record: &Value, key: &str, current: &mut Vec<Impact>) -> Result<()> {
    let (edit, operation) = if let Some(v) = record["relative"].get(key) {
        (v, "relative")
    } else if let Some(v) = record["proportional"].get(key) {
        (v, "proportional")
    } else if let Some(v) = record.get(key) {
        (v, "direct")
    } else {
        if current.is_empty() {
            current.push(Impact::new(DamageType::Bullet));
        }
        return Ok(());
    };
    // BN's legacy scalar damage_modifier is a stab unit, even on guns.
    // Expand only the outer scalar. An array of numbers is still malformed.
    let legacy;
    let edit = if key == "damage_modifier" && edit.is_number() {
        let fields = if operation == "direct" {
            record
        } else {
            &record[operation]
        };
        legacy = serde_json::json!({
            "damage_type": "stab",
            "amount": edit,
            "armor_penetration": fields.get("pierce").unwrap_or(&Value::from(0)),
            "armor_multiplier": 1.0,
            "damage_multiplier": 1.0,
        });
        &legacy
    } else {
        edit.get("values").unwrap_or(edit)
    };
    let edits = edit
        .as_array()
        .map_or(std::slice::from_ref(edit), Vec::as_slice);
    let mut result = Vec::new();
    for value in edits {
        let edit =
            Edit::deserialize(value).with_context(|| format!("invalid {operation} {key}"))?;
        let kind = edit.damage_type;
        let old = current.iter().find(|v| v.kind == kind).copied();
        if operation != "direct" && old.is_none() {
            continue;
        }
        let mut unit = old.unwrap_or_else(|| Impact::new(kind));
        for (field, value, default) in [
            (&mut unit.amount, edit.amount, 0.0),
            (&mut unit.penetration, edit.armor_penetration, 0.0),
            (&mut unit.armor_multiplier, edit.armor_multiplier, 1.0),
            (&mut unit.damage_multiplier, edit.damage_multiplier, 1.0),
        ] {
            if let Some(n) = value {
                match operation {
                    "direct" => *field = n,
                    _ if n == default => (),
                    "relative" => *field += n,
                    _ => {
                        ensure!(n > 0.0 && n != 1.0, "invalid proportional {key}");
                        *field *= n;
                    }
                }
            }
            let min = if matches!(key, "ranged_damage" | "damage_modifier") {
                -20.0
            } else {
                0.0
            };
            ensure!(field.is_finite() && *field >= min, "invalid {key} value");
        }
        ensure!(
            !result.iter().any(|v: &Impact| v.kind == kind),
            "duplicate {key} type"
        );
        result.push(unit);
    }
    if result.is_empty() {
        result.push(Impact::new(DamageType::Bullet));
    }
    *current = result;
    Ok(())
}

/// Amount, armor penetration and damage multiplier of the first damage unit
/// of a projectile, before a gun and its round are combined. BN shows these.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ShotPart {
    pub damage: f32,
    pub penetration: f32,
    pub factor: f32,
    /// The multiplier of the armor that the penetration leaves.
    pub armor: f32,
}

impl ShotPart {
    fn of(impacts: &[Impact]) -> Self {
        impacts.first().map_or(
            Self {
                factor: 1.0,
                armor: 1.0,
                ..Self::default()
            },
            |unit| Self {
                damage: unit.amount,
                penetration: unit.penetration,
                factor: unit.damage_multiplier,
                armor: unit.armor_multiplier,
            },
        )
    }
}

impl super::GunStats {
    /// The part of the gun in a shot.
    pub(crate) fn shot_part(&self) -> ShotPart {
        ShotPart::of(&self.projectile.damage)
    }

    /// The damage of the gun after its wear, as `item::gun_damage` takes it.
    pub(crate) fn worn_damage(&self, amount: f32) -> f32 {
        if amount > 1.0 {
            (amount - 2.0 * f32::from(self.wear_level)).max(1.0)
        } else {
            amount
        }
    }

    /// `item::gun_dispersion` without scaling.
    pub(crate) fn raw_dispersion(&self, ammo: Option<&super::AmmoStats>) -> i32 {
        let wear = self
            .wear_dispersion
            .saturating_mul(i32::from(self.wear_level));
        self.projectile
            .dispersion
            .saturating_add(wear)
            .max(0)
            .saturating_add(ammo.map_or(0, super::AmmoStats::dispersion))
    }
}

/// What BN shows of a round by itself.
pub(crate) struct RoundPart {
    pub shot: ShotPart,
    /// Every unit with its multiplier, `damage_instance::total_damage`.
    pub total: f32,
    pub range: i32,
    pub dispersion: i32,
    pub recoil: i32,
    pub pellets: u16,
}

impl super::AmmoStats {
    /// The part of the round in a shot.
    pub(crate) fn shot_part(&self) -> ShotPart {
        ShotPart::of(&self.projectile.damage)
    }

    pub(crate) fn dispersion(&self) -> i32 {
        self.projectile.dispersion
    }

    /// None for a round without damage, of which BN shows nothing.
    pub(crate) fn round_part(&self) -> Option<RoundPart> {
        let damage = &self.projectile.damage;
        (!damage.is_empty()).then(|| RoundPart {
            shot: self.shot_part(),
            total: damage
                .iter()
                .map(|unit| unit.amount * unit.damage_multiplier)
                .sum(),
            range: self.projectile.range,
            dispersion: self.dispersion(),
            recoil: self.projectile.recoil,
            pellets: self.pellets,
        })
    }
}

#[cfg(test)]
mod look_tests {
    /// BN takes 2 off the damage of a gun for each damage level, down to 1,
    /// and leaves a damage of 1 or less alone.
    #[test]
    fn a_worn_gun_shows_less_damage() {
        let rows = serde_json::json!([
            {"type":"GUN","id":"pistol","weight":"1 kg","volume":"1 L","ammo":"test","clip_size":4,"skill":"pistol","ranged_damage":{"damage_type":"bullet","amount":10}}
        ]);
        let data = crate::Catalog::from_json(&rows.to_string()).unwrap();
        let mut gun = data
            .gun_stats(data.item_kind("pistol").unwrap())
            .unwrap()
            .clone();
        gun.wear_level = 2;
        assert_eq!(gun.worn_damage(10.0), 6.0);
        assert_eq!(gun.worn_damage(3.0), 1.0);
        assert_eq!(gun.worn_damage(1.0), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The carcass limit needs the damage before rounding: 16 with multiplier
    /// 0.4 is 6.4, where the damage unit is cut to 6.
    #[test]
    fn total_keeps_the_fraction_that_a_unit_cuts() {
        let mut hit = Impact::thrown_bash(16);
        hit.damage_multiplier = 0.4;
        assert!((hit.total() - 6.4).abs() < 1e-6);
        assert_eq!(hit.unit().amount, 6);
    }
}
