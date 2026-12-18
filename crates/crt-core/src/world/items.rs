//! Stable item identities and their aggregate views on the ground and in inventory.

use std::collections::{BTreeMap, HashMap};

use anyhow::{ensure, Context, Result};

use super::{Outcome, World, PLAYER_DAMAGE};
use crate::{ArmorStats, BandageStats, Cell, ItemDefinition, Point, Spawn, SpawnKind, WeaponStats};

/// The objective has priority, followed by medicine and then gear.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Item {
    Battery,
    Bandage,
    Bat,
    Cudgel,
    Flail,
    Jacket,
    Kevlar,
    /// A concrete definition in a specific catalog. Persist the BN id via World::item_id.
    Dynamic(u32),
}

impl Item {
    pub const WEAPONS: [Self; 3] = [Self::Bat, Self::Cudgel, Self::Flail];
    pub const ARMORS: [Self; 2] = [Self::Jacket, Self::Kevlar];
    /// The seven built-in mission kinds, independent of optional data.
    pub const ALL: [Self; 7] = [
        Self::Battery,
        Self::Bandage,
        Self::Bat,
        Self::Cudgel,
        Self::Flail,
        Self::Jacket,
        Self::Kevlar,
    ];

    /// Only built-in kinds have ids that are independent of the current catalog.
    pub fn builtin_id(self) -> Option<&'static str> {
        Some(match self {
            Self::Battery => "medium_battery_cell",
            Self::Bandage => "bandages",
            Self::Bat => "bat",
            Self::Cudgel => "cudgel",
            Self::Flail => "2h_flail_wood",
            Self::Jacket => "jacket_leather",
            Self::Kevlar => "kevlar",
            Self::Dynamic(_) => return None,
        })
    }
}

/// One physical item, identified independently of its type and location.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ItemInstance {
    /// Assigned in placement order, starting at one. Consumed ids are never reused.
    pub id: u64,
    pub kind: Item,
    /// A square on the ground, or None while carried, including equipped items.
    pub position: Option<Point>,
    pub equipped: bool,
    /// Remaining applications for a pack of bandages, one for other items.
    pub count: u16,
}

/// One placement reserves consecutive ids without allocating per unit. Equipping
/// selects the first unit in a batch, and consuming a spare removes the last.
#[derive(Clone, Debug)]
struct Batch {
    kind: Item,
    position: Option<Point>,
    count: u16,
}

impl Batch {
    fn units(&self) -> u16 {
        if self.kind == Item::Bandage {
            1
        } else {
            self.count
        }
    }

    fn carried(&self, item: Item) -> bool {
        self.position.is_none() && self.kind == item
    }
}

#[derive(Clone, Debug, Default)]
struct Quantities {
    /// The placement limit applies across all squares and the inventory together.
    total: u16,
    carried: u16,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Items {
    /// First instance id to batch. As items move, only their location changes.
    batches: BTreeMap<u64, Batch>,
    last_id: u64,
    /// Cached totals for rendering each visible square.
    ground: HashMap<Point, Vec<(Item, u16)>>,
    /// Repeated mapgen placements can add thousands of batches of one kind.
    quantities: BTreeMap<Item, Quantities>,
    weapon: Option<u64>,
    armor: Option<u64>,
}

impl Items {
    pub(super) fn take_at(&mut self, pos: Point) -> Vec<(Item, u16)> {
        let Some(stacks) = self.ground.remove(&pos) else {
            return Vec::new();
        };
        for batch in self.batches.values_mut() {
            if batch.position == Some(pos) {
                batch.position = None;
            }
        }
        for &(kind, count) in &stacks {
            self.quantities.get_mut(&kind).expect("placed item").carried += count;
        }
        stacks
    }

    fn equipped(&self, id: u64) -> bool {
        self.weapon == Some(id) || self.armor == Some(id)
    }
}

impl World<'_> {
    /// The stable BN id used in mapgen, replays and checkpoint comparisons.
    pub fn item_id(&self, item: Item) -> &str {
        self.map.catalog().item_id(item)
    }

    pub fn item_definition(&self, item: Item) -> Option<&ItemDefinition> {
        self.map.catalog().definition_for_item(item)
    }

    /// Transfer one item placement, using its local coordinates and raw quantity.
    /// A monster can have the same string id as an item in a separate namespace.
    pub fn place_spawn(&mut self, spawn: &Spawn) -> Result<()> {
        ensure!(spawn.kind == SpawnKind::Item, "expected an item placement");
        self.place_item_by_id(spawn.position, &spawn.id, spawn.count)
    }

    /// Accept a mapgen quantity only if every unit can be represented in play.
    pub fn place_item_by_id(&mut self, pos: Point, id: &str, count: u32) -> Result<()> {
        let item = self
            .map
            .catalog()
            .item_kind(id)
            .with_context(|| format!("unknown item {id}"))?;
        let count = u16::try_from(count).with_context(|| format!("too many {id} items"))?;
        self.place_item(pos, item, count)
    }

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
            Item::Bat | Item::Cudgel | Item::Flail => ensure!(
                self.weapon_stats(item).is_some(),
                "missing {} definition",
                self.item_id(item)
            ),
            Item::Jacket | Item::Kevlar => ensure!(
                self.armor_protection(item).is_some(),
                "missing {} definition",
                self.item_id(item)
            ),
            Item::Dynamic(_) => ensure!(
                self.item_definition(item).is_some(),
                "unknown item {item:?}"
            ),
        }
        let batch = Batch {
            kind: item,
            position: Some(pos),
            count,
        };
        let last = self
            .items
            .last_id
            .checked_add(u64::from(batch.units()))
            .context("item instance ids exhausted")?;
        let quantities = self.items.quantities.entry(item).or_default();
        quantities.total = quantities
            .total
            .checked_add(count)
            .with_context(|| format!("too many {item:?} items"))?;
        self.items.batches.insert(self.items.last_id + 1, batch);
        self.items.last_id = last;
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

    /// Live items in placement order, regardless of the order they were collected.
    pub fn instances(&self) -> impl Iterator<Item = ItemInstance> + '_ {
        let items = &self.items;
        items.batches.iter().flat_map(move |(&first, batch)| {
            (0..batch.units()).map(move |index| {
                let id = first + u64::from(index);
                ItemInstance {
                    id,
                    kind: batch.kind,
                    position: batch.position,
                    equipped: items.equipped(id),
                    count: if batch.kind == Item::Bandage {
                        batch.count
                    } else {
                        1
                    },
                }
            })
        })
    }

    /// Carried totals including equipment, in the same order as the ground stacks.
    pub fn inventory(&self) -> impl Iterator<Item = (Item, u16)> + '_ {
        self.items
            .quantities
            .iter()
            .filter(|(_, q)| q.carried > 0)
            .map(|(&kind, q)| (kind, q.carried))
    }

    /// Includes the equipped unit, if any.
    pub fn count(&self, item: Item) -> u16 {
        self.items.quantities.get(&item).map_or(0, |q| q.carried)
    }

    /// Remove one unequipped unit, for example when installing a battery at the relay.
    pub fn consume(&mut self, item: Item) -> bool {
        if self.hp == 0 {
            return false;
        }
        let Some((&first, _)) = self
            .items
            .batches
            .iter()
            .find(|(&id, b)| b.carried(item) && (b.count > 1 || !self.items.equipped(id)))
        else {
            return false;
        };
        let batch = self.items.batches.get_mut(&first).expect("selected item");
        let quantities = self.items.quantities.get_mut(&item).expect("carried item");
        quantities.carried -= 1;
        quantities.total -= 1;
        batch.count -= 1;
        if batch.count == 0 {
            self.items.batches.remove(&first);
        }
        true
    }

    /// A second toggle stows the same physical item, even if a lower id was
    /// collected in the meantime. A swap happens before enemy retaliation.
    pub(super) fn toggle_gear(&mut self, item: Item) -> Outcome {
        let (slot, equip, unequip) = match item {
            Item::Battery | Item::Bandage => return Outcome::Blocked,
            Item::Dynamic(_) if self.weapon_stats(item).is_none() => return Outcome::Blocked,
            Item::Bat | Item::Cudgel | Item::Flail | Item::Dynamic(_) => (
                &mut self.items.weapon,
                Outcome::Wielded(item),
                Outcome::Stowed(item),
            ),
            Item::Jacket | Item::Kevlar => (
                &mut self.items.armor,
                Outcome::Worn(item),
                Outcome::Removed(item),
            ),
        };
        if slot.is_some_and(|id| self.items.batches[&id].kind == item) {
            *slot = None;
            return unequip;
        }
        let Some((&first, _)) = self.items.batches.iter().find(|(_, b)| b.carried(item)) else {
            return Outcome::MissingGear(item);
        };
        *slot = Some(first);
        equip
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

    pub fn weapon_instance(&self) -> Option<u64> {
        self.items.weapon
    }

    pub fn armor_instance(&self) -> Option<u64> {
        self.items.armor
    }

    pub fn weapon(&self) -> Option<Item> {
        self.weapon_instance()
            .map(|id| self.items.batches[&id].kind)
    }

    pub fn armor(&self) -> Option<Item> {
        self.armor_instance().map(|id| self.items.batches[&id].kind)
    }

    pub fn weapon_stats(&self, item: Item) -> Option<WeaponStats> {
        self.map.catalog().weapon_stats(item)
    }

    pub fn armor_protection(&self, item: Item) -> Option<u16> {
        self.map.catalog().armor_protection(item)
    }

    pub fn armor_stats(&self, item: Item) -> Option<ArmorStats> {
        self.map.catalog().armor_stats(item)
    }

    pub fn bat_equipped(&self) -> bool {
        self.weapon() == Some(Item::Bat)
    }

    pub fn jacket_equipped(&self) -> bool {
        self.armor() == Some(Item::Jacket)
    }

    pub fn bat_damage(&self) -> Option<u16> {
        self.map.catalog().bat_damage()
    }

    pub fn jacket_protection(&self) -> Option<u16> {
        self.map.catalog().jacket_protection()
    }

    fn equipped_weapon_stats(&self) -> Option<WeaponStats> {
        self.weapon().map(|item| {
            self.weapon_stats(item)
                .expect("placed weapon requires stats")
        })
    }

    /// Damage per strike before limiting the hit to the target's remaining HP.
    pub fn attack_damage(&self) -> u16 {
        let bonus = self
            .equipped_weapon_stats()
            .map_or(0, |stats| stats.bashing);
        PLAYER_DAMAGE.saturating_add(bonus)
    }

    /// Maximum number of squares along a straight melee attack.
    pub fn reach(&self) -> u8 {
        self.equipped_weapon_stats().map_or(1, |stats| stats.reach)
    }

    /// Maximum damage prevented when a hit lands on covered armor.
    pub fn protection(&self) -> u16 {
        self.armor().map_or(0, |item| {
            self.armor_protection(item)
                .expect("placed armor requires stats")
        })
    }
}
