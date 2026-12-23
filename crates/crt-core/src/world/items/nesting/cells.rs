//! A BN tool takes power from the cell inside it. An imported tool keeps that
//! cell, so every rule that spends the charge of a tool looks there first.

use super::super::ammunition::Installed;
use crate::{gates, world::World, Outcome};

impl World<'_> {
    /// The cells inside `tool` that fit it, with their charges.
    pub(in crate::world) fn inner_cells(&self, tool: u64) -> impl Iterator<Item = (u64, u32)> + '_ {
        let def = self
            .in_wave(gates::ITEMS_NESTED_STORAGE_IMPORT)
            .then(|| self.item_definition(self.kind_anywhere(tool)?))
            .flatten();
        let inside = def.map(|def| (def, self.items.nested.children(tool)));
        inside.into_iter().flat_map(move |(def, children)| {
            children.iter().filter_map(move |&cell| {
                let kind = self.items.nested.get(cell)?.kind;
                let fits = def.tool_cells.contains(self.item_id(kind));
                Some((cell, self.battery(cell).filter(|_| fits)?.charges))
            })
        })
    }

    /// The first cell inside `tool` that holds `need` charges, at least one.
    pub(in crate::world) fn inner_cell(&self, tool: u64, need: u32) -> Option<u64> {
        let mut cells = self.inner_cells(tool);
        cells.find(|c| c.1 >= need.max(1)).map(|c| c.0)
    }

    /// The cell that pays `need` charges for `tool`: its own one, else the
    /// first loose carried cell that fits.
    pub(in crate::world) fn cell_for(&self, tool: u64, need: u32) -> Option<u64> {
        self.inner_cell(tool, need).or_else(|| {
            let def = self.item_definition(self.kind_anywhere(tool)?)?;
            let loose = self.instances().find(|cell| {
                cell.position.is_none()
                    && def.tool_cells.contains(self.item_id(cell.kind))
                    && self.battery(cell.id).is_some_and(|b| b.charges >= need)
            });
            loose.map(|cell| cell.id)
        })
    }

    /// Spend charges of a loose carried cell or of one inside an item.
    pub(in crate::world) fn draw_cell(&mut self, cell: u64, charges: u32) -> bool {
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
