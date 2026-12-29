//! A BN tool takes power from the cell inside it. An imported tool keeps that
//! cell, so every rule that spends the charge of a tool looks there first.

use std::collections::BTreeSet;

use super::super::ammunition::Installed;
use crate::{gates, world::World, Outcome};

impl World<'_> {
    /// The charge of a battery or the gas of a welding tank.
    fn cell_level(&self, cell: u64) -> Option<u32> {
        let battery = self.battery(cell).map(|battery| battery.charges);
        battery.or_else(|| self.gas_level(cell))
    }

    /// The items of these types inside `tool` that hold power, with it.
    fn cells_inside<'b>(
        &'b self,
        tool: u64,
        types: Option<&'b BTreeSet<String>>,
    ) -> impl Iterator<Item = (u64, u32)> + 'b {
        let types = types.filter(|_| self.in_wave(gates::ITEMS_NESTED_STORAGE_IMPORT));
        types.into_iter().flat_map(move |types| {
            let children = self.items.nested.children(tool).iter();
            children.filter_map(move |&cell| {
                let kind = self.items.nested.get(cell)?.kind;
                let fits = types.contains(self.item_id(kind));
                Some((cell, self.cell_level(cell).filter(|_| fits)?))
            })
        })
    }

    /// The cells inside `tool` that fit it with its mods, with their charges.
    pub(in crate::world) fn inner_cells(&self, tool: u64) -> impl Iterator<Item = (u64, u32)> + '_ {
        self.cells_inside(tool, self.tool_cells(tool))
    }

    /// The first cell of these types inside `tool` that holds `need` charges,
    /// at least one, and its level.
    pub(in crate::world) fn inner_power(
        &self,
        tool: u64,
        types: &BTreeSet<String>,
        need: u32,
    ) -> Option<(u64, u32)> {
        let mut cells = self.cells_inside(tool, Some(types));
        cells.find(|c| c.1 >= need.max(1))
    }

    /// The first cell inside `tool` that holds `need` charges, at least one.
    pub(in crate::world) fn inner_cell(&self, tool: u64, need: u32) -> Option<u64> {
        Some(self.inner_power(tool, self.tool_cells(tool)?, need)?.0)
    }

    /// The cell that pays `need` charges for `tool`: its own one, else the
    /// first loose carried cell that fits.
    pub(in crate::world) fn cell_for(&self, tool: u64, need: u32) -> Option<u64> {
        self.inner_cell(tool, need).or_else(|| {
            let loose = self.instances().find(|cell| {
                cell.position.is_none()
                    && self.tool_takes(tool, cell.kind)
                    && self.battery(cell.id).is_some_and(|b| b.charges >= need)
            });
            loose.map(|cell| cell.id)
        })
    }

    /// Spend charges of a loose carried cell or tank or of one inside an item.
    pub(in crate::world) fn draw_cell(&mut self, cell: u64, charges: u32) -> bool {
        if let Some(level) = self.gas_level(cell) {
            let enough = level >= charges;
            if enough {
                self.set_gas_level(cell, level - charges);
            }
            return enough;
        }
        if !self.is_nested(cell) {
            return matches!(
                self.change_battery(cell, charges, false),
                Ok(Outcome::Discharged(_))
            );
        }
        let Some(left) = self
            .battery(cell)
            .and_then(|b| b.charges.checked_sub(charges))
        else {
            return false;
        };
        if let Some(batch) = self.items.nested.get_mut(cell) {
            batch.stored_charges = Some(left);
        }
        true
    }

    /// Set the charge of a loose carried cell or of one inside an item.
    pub(in crate::world) fn set_cell_level(&mut self, cell: u64, level: u32) {
        if !self.is_nested(cell) {
            self.items.isolate(cell).stored_charges = Some(level);
        } else if let Some(batch) = self.items.nested.get_mut(cell) {
            batch.stored_charges = Some(level);
        }
    }

    /// Put the cell that a tool is about to run on into its power slot.
    pub(in crate::world::items) fn install_cell(&mut self, tool: u64, cell: u64) {
        if !self.is_nested(cell) {
            return self.install_magazine(tool, cell);
        }
        let batch = self.items.nested.remove(cell);
        self.items
            .ammo
            .installed
            .insert(tool, Installed { id: cell, batch });
    }
}
