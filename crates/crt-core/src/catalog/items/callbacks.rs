//! Keep the pre-0.54 callback kit's equipment view and source fingerprint.
//! New campaigns read the same attack through the normal weapon rules.
use super::{Catalog, ItemDefinition, WeaponStats};
use anyhow::{ensure, Context, Result};

pub(super) fn near_stick(def: &ItemDefinition) -> Option<Box<ItemDefinition>> {
    let near = def.melee_attacks.get("BASH_NEAR")?;
    let [damage] = near.damage.as_slice() else {
        return None;
    };
    if near.max_range != Some(1) || damage.kind != crate::DamageType::Bash {
        return None;
    }
    let mut stick = def.clone();
    stick.bashing = i32::from(damage.amount);
    stick.to_hit = near.to_hit;
    stick.durability = Some(def.profiled_weapon?.1);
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
