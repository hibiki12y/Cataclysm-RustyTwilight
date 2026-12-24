//! Welding gas as a kind of power. A tank holds its gas as the load of a
//! magazine, not as the charge of a battery.

use std::collections::BTreeSet;

use anyhow::{ensure, Result};

use crate::{
    catalog::ItemDefinition,
    gates,
    world::{
        items::{ammunition::Load, Item},
        World,
    },
};

impl World<'_> {
    /// The cells that power a tool of this type: batteries, or from the wave
    /// of metal cutting on the welding tanks.
    pub(in crate::world) fn cells_of<'b>(&self, def: &'b ItemDefinition) -> &'b BTreeSet<String> {
        if def.tool_cells.is_empty() && self.in_wave(gates::ITEMS_METAL_CUTTING) {
            &def.gas_cells
        } else {
            &def.tool_cells
        }
    }

    /// The gas in the welding tank `id`. None if it is no tank.
    pub(in crate::world) fn gas_level(&self, id: u64) -> Option<u32> {
        if !self.in_wave(gates::ITEMS_METAL_CUTTING) {
            return None;
        }
        let kind = match self.items.batch(id) {
            Some((_, batch)) => batch.kind,
            None => {
                let mut installed = self.items.ammo.installed.values();
                let installed = installed.find(|cell| cell.id == id);
                match installed {
                    Some(cell) => cell.batch.kind,
                    None => self.items.nested.get(id)?.kind,
                }
            }
        };
        let tank = self.map.catalog().magazine_stats(kind)?;
        tank.ammo_types.contains("weldgas").then(|| {
            let load = self.items.ammo.loads.get(&id);
            load.map_or(0, |load| u32::from(load.rounds))
        })
    }

    /// Leave `level` charges in a tank that has gas. A save refuses a load of
    /// nothing, so an empty tank has none.
    pub(in crate::world) fn set_gas_level(&mut self, id: u64, level: u32) {
        if level == 0 {
            self.items.ammo.loads.remove(&id);
        } else if let Some(load) = self.items.ammo.loads.get_mut(&id) {
            load.rounds = load.rounds.min(u16::try_from(level).unwrap_or(u16::MAX));
        }
    }

    /// The saved gas of a tank in a running tool.
    pub(in crate::world) fn restore_gas(
        &mut self,
        id: u64,
        tank: Item,
        ammo: &str,
        rounds: u16,
    ) -> Result<()> {
        let data = self.map.catalog();
        let ammo = data.item_kind(ammo).filter(|&ammo| {
            let stats = data.magazine_stats(tank).zip(data.ammo_stats(ammo));
            stats.is_some_and(|(tank, round)| {
                tank.accepts_ammo(round) && (1..=tank.capacity).contains(&rounds)
            })
        });
        ensure!(ammo.is_some(), "invalid gas in a running tool");
        if let Some(ammo) = ammo {
            self.items.ammo.loads.insert(id, Load { ammo, rounds });
        }
        Ok(())
    }
}
