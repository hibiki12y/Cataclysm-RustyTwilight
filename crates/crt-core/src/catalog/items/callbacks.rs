//! The callback kit's stick is described by distinct near and reach attacks.
//! Keep its melee projection separate until all attack profiles are supported.
use super::{Catalog, DurabilityStats, ItemDefinition, WeaponStats};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

pub(super) fn near_stick(
    def: &ItemDefinition,
    attacks: &Value,
    durability: DurabilityStats,
) -> Option<Box<ItemDefinition>> {
    let near = attacks
        .as_array()?
        .iter()
        .find(|a| a["id"] == "BASH_NEAR" && a["max_range"] == 1)?;
    let [damage] = near["damage"]["values"].as_array()?.as_slice() else {
        return None;
    };
    if damage["damage_type"] != "bash" {
        return None;
    }
    let mut stick = def.clone();
    stick.bashing = damage["amount"].as_i64()?.try_into().ok()?;
    stick.to_hit = near["to_hit"].as_i64()?.try_into().ok()?;
    stick.durability = Some(durability);
    WeaponStats::read(&stick, false).ok()?;
    Some(Box::new(stick))
}

impl Catalog {
    pub(crate) fn callback_stick(&self) -> Option<&ItemDefinition> {
        self.items.callback_stick.as_deref()
    }
    /// Convert the original perpetual pseudo-fuel into joules per second.
    /// Both rates participate in the frozen rule fingerprint.
    pub(crate) fn test_generation(&self) -> Result<[u32; 2]> {
        let module = self
            .bionic("bio_perpetual_test")
            .context("missing generator")?;
        let fuel = self
            .item_definition("nonsensoleum")
            .context("missing generator fuel")?;
        ensure!(
            module.time == 1
                && module.fuel_options.contains(&fuel.id)
                && fuel.flags.contains("PERPETUAL")
                && fuel.fuel_j > 0,
            "invalid callback generator fuel"
        );
        let rates = [module.passive_fuel_efficiency, module.fuel_efficiency]
            .map(|n| (n * f64::from(fuel.fuel_j)).round() as u32);
        ensure!(
            rates.iter().all(|n| (1..=1_000_000).contains(n)),
            "invalid callback generator output"
        );
        Ok(rates)
    }
}
