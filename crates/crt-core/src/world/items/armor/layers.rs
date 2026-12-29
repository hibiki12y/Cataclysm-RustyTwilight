//! The order in which worn armor takes a blow (BN `armor_layers`). Without a
//! change by the player it is the order of the layers, and nothing is saved.
//! A new garment goes under the first one of a higher layer, as BN's
//! `position_to_wear_new_item` places it.

use anyhow::{ensure, Result};

use super::World;
use crate::world::gates;
use crate::ArmorLayer;

impl World<'_> {
    pub fn armor_order_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_POWER_ARMOR)
    }

    fn layer_of(&self, id: u64) -> Option<ArmorLayer> {
        let kind = self.stored_item(id)?.kind;
        Some(self.armor_profile(kind)?.layer)
    }

    /// The worn armor, inner first. A blow meets the last one first.
    pub fn armor_order(&self) -> Vec<u64> {
        self.order_garments(self.worn_armor_ids(), self.items.worn.order())
    }

    /// New garments fit around an existing order in the same way for
    /// a survivor and a companion, including during a change of control.
    pub(in crate::world) fn order_garments(
        &self,
        worn: impl Iterator<Item = u64>,
        chosen: &[u64],
    ) -> Vec<u64> {
        let mut rest: Vec<_> = worn.filter(|id| !chosen.contains(id)).collect();
        rest.sort_by_key(|&id| self.layer_of(id));
        if chosen.is_empty() {
            return rest;
        }
        let mut order = chosen.to_vec();
        for id in rest {
            let layer = self.layer_of(id);
            let at = order.iter().position(|&old| self.layer_of(old) > layer);
            order.insert(at.unwrap_or(order.len()), id);
        }
        order
    }

    /// BN draws in worn order. After storage and fit have decided which
    /// holsters can be worn, order just their slots by layer. On the same
    /// layer the profession's earlier holster stays first.
    pub(in crate::world::items) fn order_starting_holsters(&mut self, pairs: &[(u64, u64)]) {
        if pairs.len() < 2 {
            return;
        }
        let layers = &self.items.worn.layers;
        let mut slots = Vec::new();
        for &(host, _) in pairs {
            // A harness with several guns has a pair for each of them.
            let at = layers.iter().position(|&id| id == host);
            slots.extend(at.filter(|at| !slots.contains(at)));
        }
        let ordered = self.order_garments(slots.iter().map(|&at| layers[at]), &[]);
        slots.sort_unstable();
        for (at, id) in slots.into_iter().zip(ordered) {
            self.items.worn.layers[at] = id;
        }
    }

    /// Sort the garments over one part, inner first.
    pub(in crate::world) fn sort_by_worn_order<T>(
        &self,
        rows: &mut [T],
        of: impl Fn(&T) -> (u64, ArmorLayer),
    ) {
        if self.items.worn.order().is_empty() {
            rows.sort_by_key(|row| of(row).1);
            return;
        }
        let order = self.armor_order();
        rows.sort_by_key(|row| order.iter().position(|&id| id == of(row).0));
    }

    /// Move a worn garment one place outward or inward. False if nothing
    /// changed.
    pub fn move_armor(&mut self, id: u64, outward: bool) -> bool {
        if !self.armor_order_enabled() {
            return false;
        }
        let mut order = self.armor_order();
        let Some(at) = order.iter().position(|&old| old == id) else {
            return false;
        };
        let to = if outward { at + 1 } else { at.wrapping_sub(1) };
        if to >= order.len() {
            return false;
        }
        order.swap(at, to);
        let mut plain: Vec<_> = self.worn_armor_ids().collect();
        plain.sort_by_key(|&id| self.layer_of(id));
        if plain == order {
            order.clear();
        }
        self.items.worn.set_order(order);
        true
    }

    pub(in crate::world) fn restore_layer_order(&mut self, saved: &[u64]) -> Result<()> {
        if saved.is_empty() {
            return Ok(());
        }
        ensure!(
            self.armor_order_enabled(),
            "clothing order before its rules"
        );
        let worn: Vec<_> = self.worn_armor_ids().collect();
        let mut seen = std::collections::BTreeSet::new();
        ensure!(
            saved.iter().all(|id| worn.contains(id) && seen.insert(id)),
            "invalid clothing order"
        );
        self.items.worn.set_order(saved.to_vec());
        Ok(())
    }
}
