//! Loose stacks and the survivor's inventory share the same units of consumption.

use std::collections::HashMap;

use anyhow::{ensure, Result};

use super::World;
use crate::{BandageStats, Cell, Point};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Item {
    Battery,
    Bandage,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Items {
    ground: HashMap<Point, (Item, u16)>,
    carried: HashMap<Item, u16>,
}

impl Items {
    pub(super) fn take_at(&mut self, pos: Point) -> Option<Item> {
        let (item, count) = self.ground.remove(&pos)?;
        // Placement guarantees that the combined stacks fit in the inventory.
        *self.carried.entry(item).or_default() += count;
        Some(item)
    }
}

impl World<'_> {
    /// Place one stack on a walkable square. The player picks up the entire stack on entry.
    pub fn place_item(&mut self, pos: Point, item: Item, count: u16) -> Result<()> {
        ensure!(count > 0, "empty item stack at {pos:?}");
        ensure!(
            self.map.at(pos).and_then(Cell::move_cost).is_some() && pos != self.player,
            "invalid item position {pos:?}"
        );
        ensure!(self.item_at(pos).is_none(), "item already at {pos:?}");
        ensure!(
            item != Item::Bandage || self.bandage_stats().is_some(),
            "missing bandages definition"
        );
        let mut room = u16::MAX - self.count(item);
        for &(kind, quantity) in self.items.ground.values() {
            if kind == item {
                room -= quantity;
            }
        }
        ensure!(count <= room, "too many {item:?} items");
        self.items.ground.insert(pos, (item, count));
        Ok(())
    }

    pub fn item_at(&self, pos: Point) -> Option<Item> {
        self.items.ground.get(&pos).map(|&(item, _)| item)
    }

    pub fn count(&self, item: Item) -> u16 {
        self.items.carried.get(&item).copied().unwrap_or_default()
    }

    /// Remove one carried unit, for example when installing a battery at the relay.
    pub fn consume(&mut self, item: Item) -> bool {
        let Some(count) = self.items.carried.get_mut(&item) else {
            return false;
        };
        if self.hp == 0 || *count == 0 {
            return false;
        }
        *count -= 1;
        true
    }

    pub fn last_pickup(&self) -> Option<Item> {
        self.last_pickup
    }

    /// Actual HP restored before enemies acted, independent of any damage taken that turn.
    pub fn healed(&self) -> u16 {
        self.healed
    }

    pub fn bandage_stats(&self) -> Option<BandageStats> {
        self.map.catalog().bandage()
    }

    pub fn battery_capacity(&self) -> Option<u16> {
        self.map.catalog().battery_capacity()
    }
}
