//! Base melee stats and the material resistance used when a weapon takes wear.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::ItemDefinition;
use crate::MOVES_PER_TURN;

/// The maximum number of damage increments a weapon survives and the
/// resistance of its toughest material, as used by Character::handle_melee_wear.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct DurabilityStats {
    pub max_damage: u32,
    pub chip_resistance: u32,
}

impl ItemDefinition {
    /// item::damage_melee truncates the remaining damage, then halves it
    /// for REDUCED_BASHING. Only supported weapons have bounded base damage.
    pub(crate) fn bashing_at_level(&self, level: u8) -> u16 {
        let mut bashing = self.bashing as u32 * u32::from(10 - level) / 10;
        if self.flags.contains("REDUCED_BASHING") {
            bashing /= 2;
        }
        bashing as u16
    }
}

/// Material definitions can appear after the items referencing them. The
/// mandatory chip_resist field can also be inherited from a material template.
#[derive(Default)]
pub(super) struct Materials {
    values: BTreeMap<String, i32>,
    deferred: Vec<MaterialCopy>,
}

struct MaterialCopy {
    id: String,
    parent: String,
    chips: Option<i32>,
}

impl Materials {
    pub(super) fn add(&mut self, record: &Value) -> Result<()> {
        let id = match (record.get("id"), record.get("abstract")) {
            (Some(id), None) | (None, Some(id)) => id,
            _ => bail!("expected exactly one material id or abstract"),
        }
        .as_str()
        .filter(|id| !id.is_empty())
        .context("invalid material id")?;
        let chips = record
            .get("chip_resist")
            .map(|chips| {
                chips
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .with_context(|| format!("invalid chip_resist for material {id}"))
            })
            .transpose()?;
        if let Some(parent) = record.get("copy-from") {
            let parent = parent
                .as_str()
                .filter(|name| !name.is_empty())
                .with_context(|| format!("invalid copy-from for material {id}"))?;
            self.copy(MaterialCopy {
                id: id.to_owned(),
                parent: parent.to_owned(),
                chips,
            });
        } else {
            let chips = chips.with_context(|| format!("missing chip_resist for material {id}"))?;
            self.values.insert(id.to_owned(), chips);
        }
        Ok(())
    }

    // A material inherits the parent's value at load time. Later overrides
    // must not retroactively change children already loaded.
    fn copy(&mut self, source: MaterialCopy) {
        if let Some(&parent) = self.values.get(&source.parent) {
            self.values
                .insert(source.id, source.chips.unwrap_or(parent));
        } else {
            self.deferred.push(source);
        }
    }

    pub(super) fn resolve(mut self) -> Result<BTreeMap<String, i32>> {
        while !self.deferred.is_empty() {
            let pending = std::mem::take(&mut self.deferred);
            let count = pending.len();
            for source in pending {
                self.copy(source);
            }
            if self.deferred.len() == count {
                let ids: BTreeSet<_> = self.deferred.iter().map(|s| &s.id).collect();
                for source in &self.deferred {
                    ensure!(
                        ids.contains(&source.parent),
                        "material {} missing parent {}",
                        source.id,
                        source.parent
                    );
                }
                bail!("material inheritance cycle among {ids:?}");
            }
        }
        Ok(self.values)
    }
}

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
