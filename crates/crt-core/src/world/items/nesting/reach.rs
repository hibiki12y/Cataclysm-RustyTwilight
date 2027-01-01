//! Reachable container contents for crafting, lighting, and whole-container
//! trading. Follows BN's `visitable.cpp`, `character.cpp::active_light`, and
//! `item::price`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};

use super::super::{Batch, Item, World};
use crate::{gates, ItemDefinition, Point};

/// Whether BN's `visit_internal` descends into an item of this kind.
/// Contents of guns and magazines are accessible only via their accessors.
pub(in crate::world::items) fn visits_contents(world: &World<'_>, kind: Item) -> bool {
    let data = world.map.catalog();
    if data.gun_stats(kind).is_some() || data.magazine_stats(kind).is_some() {
        return false;
    }
    world
        .item_definition(kind)
        .map_or(true, |def| def.battery.is_none())
}

/// Price of a single item record following BN `item::price(true)`.
fn unit_price(def: &ItemDefinition, count: u16, damage: u32, liquid: bool) -> i64 {
    let mut child = def.price_postapoc.unwrap_or(def.price) as f64;
    if damage > 0 {
        // BN reduces value by up to 40% across 4 damage levels.
        let level = (damage.min(4000) / 1000).min(4);
        child -= child * f64::from(level) / 10.0;
    }
    if def.count_by_charges || liquid {
        let stack = f64::from(def.default_charges.max(1));
        child *= f64::from(count) / stack;
    }
    child.round() as i64
}

impl World<'_> {
    /// Remaining fuel of a nested integral tool.
    pub(in crate::world::items) fn nested_tool_charges(&self, id: u64) -> Option<u32> {
        let batch = self.items.nested.get(id)?;
        let def = self.item_definition(batch.kind)?;
        let capacity = self.tool_capacity(id);
        (capacity > 0).then(|| {
            batch
                .stored_charges
                .unwrap_or(def.tool_initial.min(capacity))
        })
    }

    /// Whether a nested item (or the liquid inside it) has spoiled.
    pub(in crate::world::items) fn nested_item_rotten(&self, id: u64, batch: Batch) -> bool {
        let kind = batch.contents.map_or(batch.kind, |liquid| liquid.kind);
        let clock = if batch.preserved(self) || self.in_preserving_container(id) {
            0
        } else {
            self.elapsed_moves
        };
        self.serving_stats(kind, false)
            .is_some_and(|s| s.spoils_seconds > 0 && batch.food_age(clock) > s.spoils_seconds)
    }

    /// Nested items reachable from `root` for crafting, in BN DFS order.
    /// Does not descend into guns or magazines (matching `visitable.cpp`), and
    /// skips cells already exposed by `inner_cells` so they are never counted
    /// twice.
    pub(in crate::world::items) fn crafting_nested(&self, root: u64) -> Vec<(u64, Batch)> {
        if !self.in_wave(gates::ITEMS_NESTED_STORAGE_USE) {
            return Vec::new();
        }
        let mut found = Vec::new();
        let root_cells: BTreeSet<u64> = self.inner_cells(root).map(|(id, _)| id).collect();
        let mut stack: Vec<u64> = self
            .items
            .nested
            .children(root)
            .iter()
            .rev()
            .copied()
            .filter(|id| !root_cells.contains(id))
            .collect();
        while let Some(id) = stack.pop() {
            let Some(&batch) = self.items.nested.get(id) else {
                continue;
            };
            found.push((id, batch));
            if visits_contents(self, batch.kind) {
                let cells: BTreeSet<u64> = self.inner_cells(id).map(|(cid, _)| cid).collect();
                stack.extend(
                    self.items
                        .nested
                        .children(id)
                        .iter()
                        .rev()
                        .copied()
                        .filter(|cid| !cells.contains(cid)),
                );
            }
        }
        found
    }

    /// Remove `portions` of liquid from a nested vessel, opening its seal.
    pub(in crate::world::items) fn remove_nested_liquid(&mut self, id: u64, portions: u16) {
        self.open_vessel(id);
        let batch = self.items.nested.get_mut(id).expect("reserved vessel");
        let stack = batch.contents.as_mut().expect("reserved liquid");
        stack.charges -= portions;
        if stack.charges == 0 {
            batch.contents = None;
            batch.born_at = 0;
            batch.rot_delta = 0;
        }
    }

    /// Consume `count` units/charges of a nested component, opening its
    /// parent's seal when removing from a sealed container.
    pub(in crate::world::items) fn consume_nested_material(&mut self, id: u64, count: u16) {
        let batch = *self.items.nested.get(id).expect("reserved nested item");
        let remaining = self
            .pack_charges_for(batch.instance(id, false))
            .unwrap_or(1)
            - count;
        if let Some(parent) = self.items.nested.parent(id) {
            self.open_vessel(parent);
        }
        if batch.kind == Item::Bandage {
            if remaining == 0 {
                self.items.end_one_nested(id);
            } else {
                self.items.nested.get_mut(id).expect("live nested").count -= count;
                self.items
                    .quantities
                    .get_mut(&batch.kind)
                    .expect("live kind")
                    .total -= u32::from(count);
            }
        } else if remaining == 0 {
            self.items.end_one_nested(id);
        } else {
            self.items.portions.insert(id, remaining);
        }
    }

    /// Drain charges from a nested battery cell, gas tank, or integral tool.
    pub(in crate::world::items) fn drain_nested_tool(&mut self, id: u64, charges: u32) -> bool {
        if self.draw_cell(id, charges) {
            return true;
        }
        let Some(current) = self
            .nested_tool_charges(id)
            .or_else(|| self.items.nested.get(id).and_then(|b| b.stored_charges))
        else {
            return false;
        };
        if let Some(left) = current.checked_sub(charges) {
            if let Some(batch) = self.items.nested.get_mut(id) {
                batch.stored_charges = Some(left);
                return true;
            }
        }
        false
    }

    /// Brightest carried nested light and all ground/uncovered-cargo nested
    /// lights matching `kinds`, obeying BN's `visit_internal` rule.
    pub(in crate::world) fn nested_lights(
        &self,
        kinds: &BTreeMap<Item, u16>,
    ) -> (u16, Vec<(Point, u16)>) {
        if !self.in_wave(gates::ITEMS_NESTED_STORAGE_USE) || self.items.nested.is_empty() {
            return (0, Vec::new());
        }
        let mut carried = 0_u16;
        let mut ground = Vec::new();
        let mut scan_root = |root: u64, at: Option<Point>| {
            let Some(root_kind) = self
                .instance(root)
                .or_else(|| self.cargo_item(root))
                .map(|it| it.kind)
            else {
                return;
            };
            if !visits_contents(self, root_kind) {
                return;
            }
            let mut stack: Vec<u64> = self
                .items
                .nested
                .children(root)
                .iter()
                .rev()
                .copied()
                .collect();
            while let Some(id) = stack.pop() {
                let Some(batch) = self.items.nested.get(id) else {
                    continue;
                };
                if let Some(&power) = kinds.get(&batch.kind) {
                    match at {
                        None => carried = carried.max(power),
                        Some(pos) => ground.push((pos, power)),
                    }
                }
                if visits_contents(self, batch.kind) {
                    stack.extend(self.items.nested.children(id).iter().rev().copied());
                }
            }
        };
        for (first, batch) in self.items.batches() {
            if self.items.nested.children(first).is_empty() {
                continue;
            }
            scan_root(first, batch.position);
        }
        for &id in self.items.cargo.keys() {
            if self.items.nested.children(id).is_empty() {
                continue;
            }
            if let Some((at, false)) = self.cargo_tile(id) {
                scan_root(id, Some(at));
            }
        }
        (carried, ground)
    }

    /// BN's pre- and post-cataclysm prices in cents for the examined
    /// physical item. No trader's preferences or sale restrictions apply.
    pub fn item_prices(&self, id: u64) -> Option<[i64; 2]> {
        let batch = self
            .items
            .batch(id)
            .map(|(_, b)| b)
            .or_else(|| self.items.cargo.get(&id).copied())
            .or_else(|| self.items.nested.get(id).copied())?;
        let mut totals = [0.0_f32; 2];
        self.add_item_prices(id, batch, &mut totals);
        Some(totals.map(|cents| cents as i64))
    }

    /// As in BN, round to float at each item and truncate only the sum.
    /// Packed solids have a bounded nesting depth, and liquids are leaves.
    fn add_item_prices(&self, id: u64, batch: Batch, totals: &mut [f32; 2]) {
        let Some(def) = self.item_definition(batch.kind) else {
            return;
        };
        let mut add = |def: &ItemDefinition, ratio: f64, wear: u8| {
            let prices = [def.price, def.price_postapoc.unwrap_or(def.price)];
            for (sum, cents) in totals.iter_mut().zip(prices) {
                let adjusted = (cents as f64 * (1.0 - f64::from(wear) / 10.0)) as f32;
                *sum += (f64::from(adjusted) * ratio) as f32;
            }
        };
        let rotten = self.nested_item_rotten(id, batch);
        if batch.contents.is_some() || !rotten {
            let count = self.pack_charges_for(batch.instance(id, false));
            let ratio = if let Some(n) = count {
                f64::from(n) / f64::from(def.stack_size.max(1))
            } else if def.tool_capacity > 0 && def.tool_ammo.is_empty() && !def.battery_powered {
                f64::from(batch.stored_charges.unwrap_or(def.tool_initial))
                    / f64::from(def.tool_initial.max(1))
            } else {
                1.0
            };
            let damage = if batch.damage == 0 {
                0
            } else {
                crate::catalog::damage_level(batch.damage, self.marked_limit(batch.kind))
            };
            add(def, ratio, damage);
            // An integral gun holds a stack of rounds without a separate
            // magazine. Detached magazines and gun mods are not visited.
            if let Some(load) = self
                .items
                .ammo
                .loads
                .get(&id)
                .filter(|_| self.map.catalog().gun_stats(batch.kind).is_some())
            {
                if let Some(ammo) = self.item_definition(load.ammo) {
                    add(
                        ammo,
                        f64::from(load.rounds) / f64::from(ammo.stack_size.max(1)),
                        0,
                    );
                }
            }
        }
        if !rotten {
            if let Some(stack) = batch.contents {
                if let Some(liquid) = self.item_definition(stack.kind) {
                    add(
                        liquid,
                        f64::from(stack.charges) / f64::from(liquid.stack_size.max(1)),
                        0,
                    );
                }
            }
        }
        if visits_contents(self, batch.kind) {
            for &child in self.items.nested.children(id) {
                if let Some(&inside) = self.items.nested.get(child) {
                    self.add_item_prices(child, inside, totals);
                }
            }
        }
    }

    /// BN `item::price(true)` for a container (in carried/ground batches or
    /// cargo) and everything inside it, including liquids.
    pub(in crate::world) fn container_tree_price(&self, id: u64) -> Option<i32> {
        let outer = self
            .items
            .batch(id)
            .map(|(_, b)| b)
            .or_else(|| self.items.cargo.get(&id).copied())?;
        let outer_def = self.item_definition(outer.kind)?;
        if outer_def.flags.contains("NO_DROP") || outer_def.flags.contains("TRADER_AVOID") {
            return None;
        }
        let mut total = 0_i64;
        let outer_rotten = outer.contents.is_none()
            && self
                .food_for_npc(id)
                .is_some_and(|f| f.id == id && f.freshness == crate::Freshness::Rotten);
        if !outer_rotten {
            let count = self
                .pack_charges_for(outer.instance(id, false))
                .unwrap_or(1);
            total = total.saturating_add(unit_price(outer_def, count, outer.damage, false));
        }
        let add_liquid = |item_id: u64, batch: Batch, sum: &mut i64| {
            if let Some(liquid) = batch.contents {
                if !self.nested_item_rotten(item_id, batch) {
                    if let Some(def) = self.item_definition(liquid.kind) {
                        *sum = sum.saturating_add(unit_price(def, liquid.charges, 0, true));
                    }
                }
            }
        };
        add_liquid(id, outer, &mut total);
        for child in self.items.nested.descendants(id) {
            let Some(&batch) = self.items.nested.get(child) else {
                continue;
            };
            let Some(def) = self.item_definition(batch.kind) else {
                continue;
            };
            let child_rotten = batch.contents.is_none() && self.nested_item_rotten(child, batch);
            if !child_rotten {
                let count = self
                    .pack_charges_for(batch.instance(child, false))
                    .unwrap_or(1);
                total = total.saturating_add(unit_price(def, count, batch.damage, false));
            }
            add_liquid(child, batch, &mut total);
        }
        let cents = i32::try_from(total.max(0)).ok()?;
        (cents > 0).then_some(cents)
    }

    /// Ensure every stocked item id belongs to exactly one NPC and lives
    /// in `self.items.cargo`, and reject them on earlier waves.
    pub(in crate::world) fn validate_stocked_items(&self, cargo: &mut BTreeSet<u64>) -> Result<()> {
        for npc in self.npcs() {
            if !npc.stocked_items.is_empty() {
                ensure!(
                    self.in_wave(gates::ITEMS_NESTED_STORAGE_USE),
                    "stocked containers require newer rules"
                );
            }
            for &id in &npc.stocked_items {
                ensure!(
                    cargo.insert(id) && self.items.cargo.contains_key(&id),
                    "invalid stocked container"
                );
            }
        }
        Ok(())
    }
}
