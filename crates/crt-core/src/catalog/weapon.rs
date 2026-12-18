//! Base melee stats for an undamaged, unmodified weapon, before character modifiers.

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::ItemDefinition;
use crate::MOVES_PER_TURN;

/// Base bashing damage, movement points and maximum reach in squares.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WeaponStats {
    pub bashing: u16,
    pub attack_cost: u32,
    pub reach: u8,
    pub weight_mg: u32,
    pub always_two_handed: bool,
}

/// BN's item::attack_cost truncates the weight and volume terms separately.
fn attack_moves(weight_mg: u64, volume_ml: u64) -> Option<u16> {
    let cost = 65 + u128::from(weight_mg) / 60_000 + u128::from(volume_ml) * 2 / 125;
    u16::try_from(cost).ok()
}

impl WeaponStats {
    /// An already wielded container can grow beyond the catalog's swing
    /// limits when filled. Saturate both fields instead of wrapping them.
    pub(crate) fn with_dimensions(self, weight_mg: u64, volume_ml: u64) -> Self {
        Self {
            attack_cost: u32::from(attack_moves(weight_mg, volume_ml).unwrap_or(u16::MAX)),
            weight_mg: u32::try_from(weight_mg).unwrap_or(u32::MAX),
            ..self
        }
    }

    pub(super) fn read(item: &ItemDefinition, dimensionless: bool) -> Result<Self> {
        let bashing = u16::try_from(item.bashing).context("bashing exceeds 65535")?;
        ensure!(bashing > 0, "expected positive bashing");
        let (attack_cost, weight_mg) = if dimensionless {
            // Small terrain and combat fixtures can omit both measurements.
            (MOVES_PER_TURN, 0)
        } else {
            ensure!(item.weight_mg > 0, "invalid or missing weight");
            ensure!(item.volume_ml > 0, "invalid or missing volume");
            let moves = attack_moves(item.weight_mg as u64, item.volume_ml as u64)
                .context("weapon attack cost exceeds 65535 moves")?;
            (
                u32::from(moves),
                u32::try_from(item.weight_mg).context("weight exceeds u32 milligrams")?,
            )
        };
        // item::reach_range applies REACH3 only to weapons with REACH_ATTACK.
        let flags = &item.flags;
        let reach = if flags.contains("REACH_ATTACK") {
            if flags.contains("REACH3") {
                3
            } else {
                2
            }
        } else {
            1
        };
        Ok(Self {
            bashing,
            attack_cost,
            reach,
            weight_mg,
            always_two_handed: flags.contains("ALWAYS_TWOHAND"),
        })
    }
}

// src/utils/assign.cpp accepts legacy gram and quarter-liter integers. Current mass
// strings can combine signed terms such as "1 kg 133 g" (src/units_serde.h).
pub(super) fn mass_mg(value: &Value) -> Option<i64> {
    if let Some(grams) = value.as_i64() {
        return grams.checked_mul(1000);
    }
    let mut text = value.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let mut total = 0_i64;
    while !text.is_empty() {
        let split = text.find(|c: char| c.is_ascii_alphabetic())?;
        let amount = text[..split].trim_end().parse::<i64>().ok()?;
        let (scale, rest) = [("mg", 1), ("g", 1000), ("kg", 1_000_000)]
            .into_iter()
            .find_map(|(unit, scale)| text[split..].strip_prefix(unit).map(|s| (scale, s)))?;
        total = total.checked_add(amount.checked_mul(scale)?)?;
        text = rest.trim_start();
    }
    Some(total)
}

pub(super) fn volume_ml(value: &Value) -> Option<i64> {
    if let Some(units) = value.as_i64() {
        return units.checked_mul(250);
    }
    let text = value.as_str()?.trim();
    if let Some(ml) = text.strip_suffix("ml") {
        ml.trim_end().parse().ok()
    } else {
        text.strip_suffix('L')?
            .trim_end()
            .parse::<i64>()
            .ok()?
            .checked_mul(1000)
    }
}
