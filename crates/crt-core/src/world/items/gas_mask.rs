//! BN gas-mask preparation and the partially spent charge belong to one mask.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Item, World};
use crate::{ArmorProfile, ArmorStats, Catalog};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GasMask {
    pub active: bool,
    /// Gas absorbed towards the next charge. BN discards any excess at 100.
    pub absorbed: u8,
}

impl GasMask {
    pub(in crate::world) fn valid(self) -> bool {
        self.absorbed < 100 && (self.active || self.absorbed > 0)
    }

    pub(super) fn valid_charge(self, charges: u32, cost: u32) -> bool {
        self.valid() && (!self.active || charges > 0 || cost > 0)
    }
}

impl Catalog {
    pub(crate) fn respirator(&self, kind: Item) -> Option<(ArmorStats, ArmorProfile, u16)> {
        self.mask(kind).or_else(|| self.filter_hood(kind))
    }

    pub(crate) fn gas_mask_filter(&self, kind: Item) -> Option<u16> {
        let (_, _, filter) = self.respirator(kind)?;
        let def = self.definition_for_item(kind)?;
        (filter > 0 && def.tool_capacity > 0 && def.use_actions.contains("GASMASK"))
            .then_some(filter)
    }
}

impl World<'_> {
    /// Select head-covering respirators before issuing a native or profession outfit.
    pub fn prepare_filter_gear(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && !self.filter_gear,
            "prepare filters before issuing gear"
        );
        self.filter_gear = true;
        Ok(())
    }

    pub(in crate::world) fn respirator(
        &self,
        kind: Item,
    ) -> Option<(ArmorStats, ArmorProfile, u16)> {
        let data = self.map.catalog();
        if self.filter_gear {
            data.respirator(kind)
        } else {
            data.mask(kind)
        }
    }

    /// The state of one loose mask or of one that a craft holds.
    pub(super) fn check_gas_mask(
        &self,
        kind: Item,
        mask: GasMask,
        charges: Option<u32>,
    ) -> Result<()> {
        ensure!(
            self.fungal_infections_enabled()
                && self.map.catalog().gas_mask_filter(kind).is_some()
                && self.item_definition(kind).is_some_and(
                    |d| mask.valid_charge(charges.unwrap_or(d.tool_initial), d.charges_per_use)
                ),
            "invalid gas mask state"
        );
        Ok(())
    }

    /// Prepared and idle masks are both inspectable, including dropped copies.
    pub fn gas_mask(&self, id: u64) -> Option<GasMask> {
        if !self.fungal_infections_enabled() {
            return None;
        }
        let (_, batch) = self.items.batch(id)?;
        self.map.catalog().gas_mask_filter(batch.kind)?;
        Some(batch.gas_mask.unwrap_or_default())
    }

    fn preparation_cost(&self, id: u64) -> Option<u32> {
        let item = self.instance(id)?;
        if self.hp == 0 || item.position.is_some() || self.gas_mask(id)?.active {
            return None;
        }
        let cost = self.item_definition(item.kind)?.charges_per_use;
        (self.tool_charges(id)? >= cost.max(1)).then_some(cost)
    }

    pub fn can_prepare_gas_mask(&self, id: u64) -> bool {
        self.preparation_cost(id).is_some()
    }

    /// Character::invoke_item also consumes charges_per_use on a scavenger cowl.
    /// Ordinary masks cost neither time nor a charge to prepare.
    pub fn prepare_gas_mask(&mut self, id: u64) -> Result<()> {
        let cost = self
            .preparation_cost(id)
            .context("cannot prepare gas mask")?;
        if cost > 0 {
            self.spend_tool_charges(id, cost);
            if self.tool_charges(id) == Some(0) {
                self.items.expiring_filters.push(id);
            }
        }
        self.items
            .isolate(id)
            .gas_mask
            .get_or_insert_with(GasMask::default)
            .active = true;
        Ok(())
    }

    /// Invocation spends the last charge after setting the resistance.
    /// The next one-second item tick clears the override, even in clean air.
    pub(in crate::world) fn expire_filters(&mut self) {
        for id in std::mem::take(&mut self.items.expiring_filters) {
            let batch = self
                .items
                .batches
                .get_mut(&id)
                .or_else(|| self.items.cargo.get_mut(&id))
                .or_else(|| self.items.nested.get_mut(id))
                .or_else(|| {
                    let parked = self
                        .zones
                        .parked
                        .values_mut()
                        .find(|zone| zone.ground.batches.contains_key(&id))?;
                    std::sync::Arc::make_mut(parked).ground.batches.get_mut(&id)
                });
            if let Some(batch) = batch {
                if let Some(mask) = &mut batch.gas_mask {
                    mask.active = false;
                    if mask.absorbed == 0 {
                        batch.gas_mask = None;
                    }
                }
            }
        }
    }

    pub(in crate::world) fn absorb_gas(&mut self, id: u64, amount: u32) {
        if amount == 0 {
            return;
        }
        let Some(mut mask) = self.gas_mask(id).filter(|m| m.active) else {
            return;
        };
        let total = u32::from(mask.absorbed) + amount;
        if total >= 100 {
            if self.tool_charges(id) != Some(0) {
                self.spend_tool_charges(id, 1);
            }
            mask.absorbed = 0;
            mask.active = self.tool_charges(id) != Some(0);
        } else {
            mask.absorbed = total as u8;
        }
        self.items.isolate(id).gas_mask = mask.active.then_some(mask);
    }
}
