//! Loose stacks and the survivor's inventory share the same units of consumption.

use std::collections::HashMap;

use anyhow::{ensure, Result};

use super::{World, PLAYER_DAMAGE};
use crate::{BandageStats, Cell, Point};

/// The objective has priority, followed by medicine and then gear.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Item {
    Battery,
    Bandage,
    Bat,
    Jacket,
}

impl Item {
    pub const ALL: [Self; 4] = [Self::Battery, Self::Bandage, Self::Bat, Self::Jacket];

    /// The same ids identify playable items in BN data, loot tables and replays.
    pub fn id(self) -> &'static str {
        match self {
            Self::Battery => "medium_battery_cell",
            Self::Bandage => "bandages",
            Self::Bat => "bat",
            Self::Jacket => "jacket_leather",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Items {
    ground: HashMap<Point, Vec<(Item, u16)>>,
    carried: HashMap<Item, u16>,
    pub(super) bat_equipped: bool,
    pub(super) jacket_equipped: bool,
}

impl Items {
    pub(super) fn take_at(&mut self, pos: Point) -> Vec<(Item, u16)> {
        let stacks = self.ground.remove(&pos).unwrap_or_default();
        // Placement guarantees that the combined stacks fit in the inventory.
        for &(item, count) in &stacks {
            *self.carried.entry(item).or_default() += count;
        }
        stacks
    }
}

impl World<'_> {
    /// Merge equal items on a walkable square. Entering the square takes every stack at once.
    pub fn place_item(&mut self, pos: Point, item: Item, count: u16) -> Result<()> {
        ensure!(count > 0, "empty item stack at {pos:?}");
        ensure!(
            self.map.at(pos).and_then(Cell::move_cost).is_some() && pos != self.player,
            "invalid item position {pos:?}"
        );
        match item {
            Item::Battery => {}
            Item::Bandage => ensure!(
                self.bandage_stats().is_some(),
                "missing bandages definition"
            ),
            Item::Bat => ensure!(self.bat_damage().is_some(), "missing bat definition"),
            Item::Jacket => ensure!(
                self.jacket_protection().is_some(),
                "missing jacket_leather definition"
            ),
        }
        let mut room = u16::MAX - self.count(item);
        for &(kind, quantity) in self.items.ground.values().flatten() {
            if kind == item {
                room -= quantity;
            }
        }
        ensure!(count <= room, "too many {item:?} items");
        let stacks = self.items.ground.entry(pos).or_default();
        match stacks.binary_search_by_key(&item, |&(kind, _)| kind) {
            Ok(index) => stacks[index].1 += count,
            Err(index) => stacks.insert(index, (item, count)),
        }
        Ok(())
    }

    /// At most one stack per kind, in objective-first order regardless of placement order.
    pub fn items_at(&self, pos: Point) -> &[(Item, u16)] {
        self.items.ground.get(&pos).map_or(&[], Vec::as_slice)
    }

    /// The highest-priority item on the square, if any.
    pub fn item_at(&self, pos: Point) -> Option<Item> {
        self.items_at(pos).first().map(|&(item, _)| item)
    }

    /// Includes the equipped unit, if any.
    pub fn count(&self, item: Item) -> u16 {
        self.items.carried.get(&item).copied().unwrap_or_default()
    }

    /// Remove one unequipped unit, for example when installing a battery at the relay.
    pub fn consume(&mut self, item: Item) -> bool {
        let equipped = match item {
            Item::Bat => self.bat_equipped(),
            Item::Jacket => self.jacket_equipped(),
            Item::Battery | Item::Bandage => false,
        };
        let Some(count) = self.items.carried.get_mut(&item) else {
            return false;
        };
        if self.hp == 0 || *count <= u16::from(equipped) {
            return false;
        }
        *count -= 1;
        true
    }

    /// Quantities transferred by the last action, independent of any items already carried.
    pub fn last_pickups(&self) -> &[(Item, u16)] {
        &self.last_pickups
    }

    /// The highest-priority item picked up on the last action, if any.
    pub fn last_pickup(&self) -> Option<Item> {
        self.last_pickups.first().map(|&(item, _)| item)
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

    pub fn bat_equipped(&self) -> bool {
        self.items.bat_equipped
    }

    pub fn jacket_equipped(&self) -> bool {
        self.items.jacket_equipped
    }

    pub fn bat_damage(&self) -> Option<u16> {
        self.map.catalog().bat_damage()
    }

    pub fn jacket_protection(&self) -> Option<u16> {
        self.map.catalog().jacket_protection()
    }

    /// Damage per strike before limiting the hit to the target's remaining HP.
    pub fn attack_damage(&self) -> u16 {
        if self.bat_equipped() {
            PLAYER_DAMAGE.saturating_add(self.bat_damage().expect("placed bat requires stats"))
        } else {
            PLAYER_DAMAGE
        }
    }

    /// Damage prevented per hit, applied separately to each enemy attack.
    pub fn protection(&self) -> u16 {
        if self.jacket_equipped() {
            self.jacket_protection()
                .expect("placed jacket requires stats")
        } else {
            0
        }
    }
}
