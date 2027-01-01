//! Welding tanks and mana crystals hold fuel in a magazine load.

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
    /// Earlier campaigns only recognise the fuel sources of their wave.
    pub(in crate::world) fn cells_of<'b>(&self, def: &'b ItemDefinition) -> &'b BTreeSet<String> {
        if !def.tool_cells.is_empty() {
            &def.tool_cells
        } else if self.in_wave(gates::ITEMS_SPELL_TARGETS) && !def.mana_cells.is_empty() {
            &def.mana_cells
        } else if self.in_wave(gates::ITEMS_METAL_CUTTING) {
            &def.gas_cells
        } else {
            &def.tool_cells
        }
    }

    /// A cutting job can only keep a welding tank as its fuel source.
    pub(in crate::world) fn gas_level(&self, id: u64) -> Option<u32> {
        self.fuel_level_for(id, "weldgas", gates::ITEMS_METAL_CUTTING)
    }

    /// Fuel in a tool magazine, including a discharged one.
    pub(in crate::world) fn fuel_level(&self, id: u64) -> Option<u32> {
        self.gas_level(id)
            .or_else(|| self.fuel_level_for(id, "crystallized_mana", gates::ITEMS_SPELL_TARGETS))
    }

    fn fuel_level_for(&self, id: u64, ammo: &str, since: u16) -> Option<u32> {
        if !self.in_wave(since) {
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
        tank.ammo_types.contains(ammo).then(|| {
            let load = self.items.ammo.loads.get(&id);
            load.map_or(0, |load| u32::from(load.rounds))
        })
    }

    /// A save refuses a load of nothing, so an empty cell has none.
    pub(in crate::world) fn set_fuel_level(&mut self, id: u64, level: u32) {
        if level == 0 {
            self.items.ammo.loads.remove(&id);
        } else if let Some(load) = self.items.ammo.loads.get_mut(&id) {
            load.rounds = load.rounds.min(u16::try_from(level).unwrap_or(u16::MAX));
        }
    }

    /// The saved fuel in a running tool’s magazine.
    pub(in crate::world) fn restore_fuel(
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
        ensure!(ammo.is_some(), "invalid fuel in a running tool");
        if let Some(ammo) = ammo {
            self.items.ammo.loads.insert(id, Load { ammo, rounds });
        }
        Ok(())
    }
}
