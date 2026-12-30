//! Off tools use the same nested cell as an imported BN tool. Switching on
//! transfers it into the running power slot through the normal use action.
use anyhow::{ensure, Context, Result};

use super::{Item, World};
use crate::{gates, ItemInstance};

impl World<'_> {
    fn inactive_device(&self, tool: u64) -> Option<ItemInstance> {
        let item = self.instance(tool)?;
        let def = self.item_definition(item.kind)?;
        (self.in_wave(gates::ITEMS_NESTED_STORAGE_IMPORT)
            && !def.count_by_charges
            && !self.tool_running(tool)
            && !self.items.ammo.installed.contains_key(&tool)
            && self.holds_cell(tool))
        .then_some(item)
    }

    /// Scenario gear is still on the ground when it receives its cell.
    /// Check the slot independently of the player's reach and inventory.
    pub(in crate::world::items) fn empty_tool_cell_slot(&self, tool: u64) -> Option<ItemInstance> {
        self.inactive_device(tool).filter(|it| {
            !self.holds_items(tool)
                && self
                    .item_definition(it.kind)
                    .is_some_and(|d| !d.flags.contains("NO_RELOAD"))
        })
    }

    /// A tool with an empty detachable battery or tank slot. Embedded charge
    /// and the power source of a running tool use their own actions.
    pub fn can_load_tool_cell(&self, tool: u64) -> bool {
        self.empty_tool_cell_slot(tool)
            .is_some_and(|it| it.position.is_none() && self.in_reload_reach(it))
    }

    /// The remaining charge and raw insertion cost of this particular cell.
    pub fn tool_cell_offer(&self, tool: u64, cell: u64) -> Option<(u32, u32)> {
        let host = self.instance(tool)?;
        let item = self.instance(cell)?;
        if tool == cell
            || item.equipped
            || !self.in_reload_reach(item)
            || !self.can_load_tool_cell(tool)
            || !self.tool_takes(tool, item.kind)
            || self.holds_items(cell)
            || self.tool_running(cell)
            || self.fuse_burning(cell)
            || self.conjured_seconds(cell).is_some()
        {
            return None;
        }
        let charges = self
            .battery(cell)
            .map(|b| b.charges)
            .or_else(|| self.gas_level(cell))?;
        let (weight, _) = self.dimensions(item);
        if item.position.is_some()
            && self.limited_inventory()
            && !self.load().can_lift(weight, self.dangerous_pickups)
        {
            return None;
        }
        if self.weapon_instance() == Some(tool)
            && self.hands_restricted()
            && self.needs_two_hands(host, self.dimensions(host).0.saturating_add(weight))
        {
            return None;
        }
        let handling = self.handling_moves(item);
        let obtain = self.obtain_moves(item.position, handling.saturating_sub(100));
        let host_cost = if host.equipped {
            0
        } else {
            self.handling_moves(host)
        };
        Some((charges, host_cost + obtain + handling))
    }

    /// Install exactly the selected cell without draining or activating it.
    pub fn load_tool_cell(&mut self, tool: u64, cell: u64) -> Result<u32> {
        let (_, moves) = self
            .tool_cell_offer(tool, cell)
            .context("incompatible cell")?;
        let mut next = self.clone();
        next.nest(cell, tool);
        if self.limited_inventory() {
            let after = next.load();
            ensure!(
                after.volume_ml <= after.storage_ml.max(self.load().volume_ml),
                "no room for the loaded tool"
            );
        }
        next.invalidate_visibility();
        next.work(self.elapsed_cost(moves))?;
        *self = next;
        Ok(moves)
    }

    /// Charge and capacity of the battery inside a tool, also of one that runs.
    pub fn installed_charge(&self, tool: u64) -> Option<(u32, u32)> {
        let (cell, _) = self.inner_cells(tool).next()?;
        let battery = self.battery(cell)?;
        Some((battery.charges, battery.capacity))
    }

    /// The removable cell, its type and ejection cost on an inactive tool.
    pub fn removable_tool_cell(&self, tool: u64) -> Option<(u64, Item, u32)> {
        let host = self
            .inactive_device(tool)
            .filter(|it| self.in_reload_reach(*it))?;
        if self.item_definition(host.kind)?.flags.contains("NO_UNLOAD")
            || self.toolmods(tool).iter().any(|part| {
                self.map
                    .catalog()
                    .item_definition(&part.id)
                    .is_some_and(|d| d.flags.contains("NO_UNLOAD"))
            })
        {
            return None;
        }
        let (cell, _) = self.inner_cells(tool).next()?;
        if self.foreign_item(cell).is_some() {
            return None;
        }
        let kind = self.items.nested.get(cell)?.kind;
        let cost = self.take_out_preview(cell).ok()?.moves;
        Some((cell, kind, (cost / 2).max(1)))
    }

    /// Recover the actual cell, keeping its charge, marks and physical id.
    pub fn unload_tool_cell(&mut self, tool: u64) -> Result<u32> {
        let (cell, _, moves) = self
            .removable_tool_cell(tool)
            .context("no removable cell")?;
        let mut next = self.clone();
        next.unnest(cell)
            .map_err(|_| anyhow::anyhow!("no room for the cell"))?;
        next.invalidate_visibility();
        next.work(self.elapsed_cost(moves))?;
        *self = next;
        Ok(moves)
    }
}
