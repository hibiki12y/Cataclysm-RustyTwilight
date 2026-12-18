//! Base melee stats for an undamaged, unmodified weapon, before character modifiers.

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{positive, string_set};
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

impl WeaponStats {
    pub(super) fn read(record: &Value) -> Result<Self> {
        let bashing = positive(record, "bashing")?;
        let (attack_cost, weight_mg) = match (record.get("weight"), record.get("volume")) {
            // Small terrain and combat fixtures can omit both measurements.
            (None, None) => (MOVES_PER_TURN, 0),
            (weight, volume) => {
                let mg = weight
                    .and_then(mass_mg)
                    .filter(|&n| n > 0)
                    .context("invalid or missing weight")?;
                let ml = volume
                    .and_then(volume_ml)
                    .filter(|&n| n > 0)
                    .context("invalid or missing volume")?;
                // item::attack_cost divides weight by 60 g using integer division. For a
                // single weapon the remaining volume / 62.5 ml term truncates separately.
                let cost = 65 + i128::from(mg) / 60_000 + i128::from(ml) * 2 / 125;
                // Enemies act for the full duration of each swing. Limit the work one
                // malformed weapon can trigger, while keeping the world's u32 move type.
                let moves =
                    u16::try_from(cost).context("weapon attack cost exceeds 65535 moves")?;
                (
                    u32::from(moves),
                    u32::try_from(mg).context("weight exceeds u32 milligrams")?,
                )
            }
        };
        // item::reach_range applies REACH3 only to weapons with REACH_ATTACK.
        let flags = record
            .get("flags")
            .map(string_set)
            .transpose()
            .context("invalid weapon flags")?
            .unwrap_or_default();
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
fn mass_mg(value: &Value) -> Option<i64> {
    if let Some(grams) = value.as_i64() {
        return grams.checked_mul(1000);
    }
    let mut text = value.as_str()?.trim();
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

fn volume_ml(value: &Value) -> Option<i64> {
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
