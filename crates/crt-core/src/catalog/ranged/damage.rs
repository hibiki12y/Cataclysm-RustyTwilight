//! damage_instance assignment and combination in src/utils/assign.cpp
//! and src/game/damage.cpp. Relative edits and adding ammo are distinct.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{DamageType, DamageUnit};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub(super) struct Impact {
    pub(super) kind: DamageType,
    amount: f32,
    penetration: f32,
    armor_multiplier: f32,
    damage_multiplier: f32,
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
}

impl ShotPart {
    fn of(impacts: &[Impact]) -> Self {
        impacts.first().map_or(
            Self {
                factor: 1.0,
                ..Self::default()
            },
            |unit| Self {
                damage: unit.amount,
                penetration: unit.penetration,
                factor: unit.damage_multiplier,
            },
        )
    }
}

impl super::GunStats {
    /// The part of the gun in a shot.
    pub(crate) fn shot_part(&self) -> ShotPart {
        ShotPart::of(&self.projectile.damage)
    }
}

impl super::AmmoStats {
    /// The part of the round in a shot.
    pub(crate) fn shot_part(&self) -> ShotPart {
        ShotPart::of(&self.projectile.damage)
    }
}
