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
            .or_else(|| self.fuel_level(cell))?;
        let (weight, _) = self.dimensions(item);
        if item.position.is_some() && !self.takes_up(weight) {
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

    /// Show the charge and capacity of the installed cell, even when empty.
    pub fn installed_charge(&self, tool: u64) -> Option<(u32, u32)> {
        let (cell, charges) = self.inner_cells(tool).next()?;
        let capacity = if let Some(battery) = self.battery(cell) {
            battery.capacity
        } else {
            let kind = self.items.nested.get(cell)?.kind;
            u32::from(self.map.catalog().magazine_stats(kind)?.capacity)
        };
        Some((charges, capacity))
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

    /// Whether an inactive embedded-charge `TOOL` or `TOOL_ARMOR` accepts
    /// non-battery ammo directly into its built-in reserve (`#529`).
    pub fn can_reload_embedded_tool(&self, tool: u64) -> bool {
        if !self.in_wave(gates::ITEMS_EMBEDDED_TOOL_RELOAD)
            || !self.ranged_enabled()
            || self.hp == 0
        {
            return false;
        }
        let Some(item) = self.instance(tool) else {
            return false;
        };
        if !self.in_reload_reach(item)
            || self.tool_running(tool)
            || self.items.ammo.installed.contains_key(&tool)
        {
            return false;
        }
        let Some(def) = self.item_definition(item.kind) else {
            return false;
        };
        let data = self.map.catalog();
        if !matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
            || def.count_by_charges
            || def.flags.contains("NO_RELOAD")
            || data.gun_stats(item.kind).is_some()
            || data.magazine_stats(item.kind).is_some()
            || !def.tool_ammo.iter().any(|t| t != "battery")
        {
            return false;
        }
        let capacity = self.tool_capacity(tool);
        capacity > 0 && self.tool_charges(tool).is_some_and(|c| c < capacity)
    }

    /// `(available, max_load, moves)` for loading non-battery ammo or liquid
    /// fuel from `source` into embedded-charge tool `tool`.
    pub fn embedded_tool_offer(&self, tool: u64, source: u64) -> Option<(u16, u16, u32)> {
        if tool == source || !self.can_reload_embedded_tool(tool) {
            return None;
        }
        let host = self.instance(tool)?;
        let src = self.instance(source)?;
        if src.equipped
            || !self.in_reload_reach(src)
            || self.tool_running(source)
            || self.fuse_burning(source)
            || self.conjured_seconds(source).is_some()
        {
            return None;
        }
        let tool_def = self.item_definition(host.kind)?;
        let capacity = self.tool_capacity(tool);
        let current = self.tool_charges(tool)?;
        let room = u16::try_from(capacity.saturating_sub(current)).unwrap_or(u16::MAX);
        if room == 0 {
            return None;
        }
        let data = self.map.catalog();
        let available = if let Some(stack) = self.contents(source) {
            let stats = data.ammo_stats(stack.kind)?;
            if stats.ammo_type == "battery" || !tool_def.tool_ammo.contains(&stats.ammo_type) {
                return None;
            }
            stack.charges
        } else {
            if self.holds_items(source) {
                return None;
            }
            let stats = data.ammo_stats(src.kind)?;
            if stats.ammo_type == "battery" || !tool_def.tool_ammo.contains(&stats.ammo_type) {
                return None;
            }
            self.loose_rounds(source)?
        };
        if available == 0 {
            return None;
        }
        let max_load = room.min(available);
        let host_cost = if host.equipped {
            0
        } else {
            self.handling_moves(host)
        };
        let src_cost = self.handling_moves(src);
        let obtain = self.obtain_moves(src.position, src_cost.saturating_sub(100));
        Some((available, max_load, host_cost + obtain + src_cost))
    }

    /// Refill an embedded-charge non-battery tool or tool armor from a loose
    /// ammo stack or a watertight container holding matching liquid fuel.
    pub fn reload_embedded_tool(
        &mut self,
        tool: u64,
        source: u64,
        count: Option<u16>,
    ) -> Result<u32> {
        let (_, max_load, moves) = self
            .embedded_tool_offer(tool, source)
            .context("incompatible ammo")?;
        let qty = count.unwrap_or(max_load);
        ensure!((1..=max_load).contains(&qty), "invalid reload quantity");
        let current = self.tool_charges(tool).context("not an embedded tool")?;
        let capacity = self.tool_capacity(tool);
        let mut next = self.clone();
        if next.contents(source).is_some() {
            next.remove_liquid_portions(source, qty);
        } else {
            next.spend_loose(source, qty);
        }
        next.items.isolate(tool).stored_charges =
            Some(current.saturating_add(u32::from(qty)).min(capacity));
        next.invalidate_visibility();
        next.work(self.elapsed_cost(moves))?;
        *self = next;
        Ok(moves)
    }
}
