//! Solid items inside other items.
//!
//! The outermost item is in the pocket, on a floor or in a vehicle. Everything
//! below it is only here, so a nested id resolves in no other index. When the
//! outer item moves, nothing in this table changes.

use std::collections::BTreeMap;

use super::{Batch, World};
use crate::{gates, ItemDefinition, Point};

mod actions;
mod cells;
mod import;
mod reach;

pub use actions::{NestReport, NestedItem};
pub(in crate::world) use import::stays_inside;
pub(in crate::world::items) use reach::visits_contents;

/// Every item inside another is below this level. The outermost item is at 0.
pub(in crate::world::items) const MAX_LEVEL: usize = 24;

/// Why a solid item cannot go into or out of a container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NestDenial {
    Gone,
    OutOfReach,
    NotContainer,
    /// BN spills an open watertight vessel when it is picked up.
    Bucket,
    /// A package that opens for good.
    Unsealable,
    /// A medium that holds only files, or a file.
    Digital,
    /// The item itself or something inside it.
    Inside,
    /// The child is a loose liquid.
    Liquid,
    HoldsLiquid,
    CannotDrop,
    CannotUnwield,
    Lit,
    /// A switched-on tool. Time passes only for the outermost item.
    Running,
    TooDeep,
    Worn,
    Conjured,
    /// A carrier with an animal.
    Occupied,
    /// A folded vehicle.
    Vehicle,
    Full {
        free_ml: u64,
        needs_ml: u64,
    },
    NoRoom,
    TooHeavy,
    HandsBusy,
    NoPlace,
    Empty,
    /// The opened package type has no room for one more item.
    TooMany,
    /// Belongs to another faction and theft was not approved.
    Theirs,
    Busy,
}

/// Why a player can never put a solid into this item. A save may hold one
/// there all the same, so restoration does not ask.
pub(super) fn refuses_solids(def: &ItemDefinition) -> Option<NestDenial> {
    if def.flags.contains("DIGITAL_STORAGE") {
        return Some(NestDenial::Digital);
    }
    let Some(slot) = def.container.filter(|_| !def.count_by_charges) else {
        return Some(NestDenial::NotContainer);
    };
    if def.unseals_into.is_some() {
        Some(NestDenial::Unsealable)
    } else if slot.watertight && !slot.seals {
        Some(NestDenial::Bucket)
    } else {
        None
    }
}

/// A bucket spills its contents when somebody picks it up.
pub(super) fn is_bucket(def: &ItemDefinition) -> bool {
    def.container.is_some_and(|s| s.watertight && !s.seals) && def.unseals_into.is_none()
}

impl World<'_> {
    /// BN `item::is_bucket_nonempty`, for the contents that a pickup spills.
    pub(in crate::world) fn filled_bucket(&self, id: u64) -> bool {
        self.holds_standing_drink(id)
            || (self.holds_solids(id)
                && self.in_wave(gates::ITEMS_NESTED_STORAGE_MOVES)
                && (self.instance(id))
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(is_bucket))
    }

    /// BN spills the solids of a bucket when it is picked up or loaded
    /// (item::on_pickup, vehicle::add_item).
    pub(in crate::world) fn spill_bucket(&mut self, id: u64, at: Point) {
        let bucket = (self.instance(id))
            .and_then(|it| self.item_definition(it.kind))
            .is_some_and(is_bucket);
        if bucket && self.in_wave(gates::ITEMS_NESTED_STORAGE_MOVES) {
            self.spill(id, at);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Nested {
    parent: u64,
    batch: Batch,
}

/// Each nested item is one physical unit.
#[derive(Clone, Debug, Default)]
pub(super) struct Nests {
    items: BTreeMap<u64, Nested>,
    /// Parent to children in the order of BN. No empty lists.
    inside: BTreeMap<u64, Vec<u64>>,
    /// Structural revision bumped on every mutation except `add_rot_delta`.
    rev: u64,
}

impl Nests {
    pub(super) fn rev(&self) -> u64 {
        self.rev
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(super) fn get(&self, id: u64) -> Option<&Batch> {
        self.items.get(&id).map(|n| &n.batch)
    }

    pub(super) fn get_mut(&mut self, id: u64) -> Option<&mut Batch> {
        self.rev = self.rev.wrapping_add(1);
        self.items.get_mut(&id).map(|n| &mut n.batch)
    }

    /// Update only `rot_delta` on an existing nested item without bumping `rev`.
    pub(super) fn add_rot_delta(&mut self, id: u64, delta: i128) {
        self.items
            .get_mut(&id)
            .expect("nested food")
            .batch
            .rot_delta += delta;
    }

    pub(super) fn parent(&self, id: u64) -> Option<u64> {
        self.items.get(&id).map(|n| n.parent)
    }

    pub(super) fn children(&self, parent: u64) -> &[u64] {
        self.inside.get(&parent).map_or(&[], Vec::as_slice)
    }

    /// Everything inside `id` with its level below it, parents first.
    pub(super) fn tree(&self, id: u64) -> Vec<(u64, usize)> {
        let mut found = Vec::new();
        let mut next: Vec<_> = self.children(id).iter().rev().map(|&c| (c, 1)).collect();
        while let Some((id, level)) = next.pop() {
            found.push((id, level));
            next.extend(self.children(id).iter().rev().map(|&c| (c, level + 1)));
        }
        found
    }

    pub(super) fn descendants(&self, id: u64) -> Vec<u64> {
        self.tree(id).into_iter().map(|(id, _)| id).collect()
    }

    /// The outermost item, which is `id` itself if it is not nested.
    pub(super) fn root(&self, mut id: u64) -> u64 {
        while let Some(parent) = self.parent(id) {
            id = parent;
        }
        id
    }

    /// How many items are around `id`.
    pub(super) fn level(&self, mut id: u64) -> usize {
        let mut level = 0;
        while let Some(parent) = self.parent(id) {
            id = parent;
            level += 1;
        }
        level
    }

    /// The number of levels below `id`.
    pub(super) fn height(&self, id: u64) -> usize {
        self.tree(id).iter().map(|&(_, l)| l).max().unwrap_or(0)
    }

    /// Whether `id` is `ancestor` or somewhere inside it.
    pub(super) fn holds(&self, ancestor: u64, mut id: u64) -> bool {
        loop {
            if id == ancestor {
                return true;
            }
            match self.parent(id) {
                Some(parent) => id = parent,
                None => return false,
            }
        }
    }

    /// The same table for items whose ids all rose by `offset`: the items,
    /// their parents and the liquid in each nested vessel.
    pub(super) fn shifted(mut self, offset: u64) -> Self {
        let raise = |(id, mut nested): (u64, Nested)| {
            nested.parent += offset;
            if let Some(liquid) = &mut nested.batch.contents {
                liquid.id += offset;
            }
            (id + offset, nested)
        };
        self.items = self.items.into_iter().map(raise).collect();
        self.inside = (self.inside.into_iter())
            .map(|(parent, list)| (parent + offset, list.iter().map(|id| id + offset).collect()))
            .collect();
        self.rev = self.rev.wrapping_add(1);
        self
    }

    /// Take over the table of another map. The ids of the two are disjoint.
    pub(super) fn extend(&mut self, other: Self) {
        if !other.items.is_empty() {
            self.rev = self.rev.wrapping_add(1);
        }
        self.items.extend(other.items);
        self.inside.extend(other.inside);
    }

    pub(super) fn batches(&self) -> impl Iterator<Item = (u64, &Batch)> {
        self.items.iter().map(|(&id, n)| (id, &n.batch))
    }

    /// At the end of the list of `parent`.
    pub(super) fn insert(&mut self, parent: u64, id: u64, batch: Batch) {
        debug_assert!(batch.position.is_none() && batch.units() == 1);
        self.rev = self.rev.wrapping_add(1);
        self.items.insert(id, Nested { parent, batch });
        self.inside.entry(parent).or_default().push(id);
    }

    /// Take `id` out of its parent. Its own children stay inside it.
    pub(super) fn remove(&mut self, id: u64) -> Batch {
        self.rev = self.rev.wrapping_add(1);
        let nested = self.items.remove(&id).expect("nested item");
        if let Some(list) = self.inside.get_mut(&nested.parent) {
            list.retain(|&c| c != id);
            if list.is_empty() {
                self.inside.remove(&nested.parent);
            }
        }
        nested.batch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, Item};
    use serde_json::json;

    fn batch() -> Batch {
        Batch {
            kind: Item::Bat,
            position: None,
            count: 1,
            contents: None,
            stored_charges: None,
            relic_turn: None,
            gas_mask: None,
            born_at: 0,
            rot_delta: 0,
            damage: 0,
        }
    }

    /// The table alone: insert a small tree, read its order, root, levels and
    /// cycle test, and take a middle node out with its own contents. The order
    /// is the order of insertion, as BN keeps it.
    #[test]
    fn the_tree_keeps_order_levels_and_ancestors() {
        let mut t = Nests::default();
        for (parent, id) in [(1, 2), (1, 3), (3, 4), (4, 5), (1, 6)] {
            t.insert(parent, id, batch());
        }
        assert_eq!(t.descendants(1), [2, 3, 4, 5, 6]);
        assert_eq!(t.children(1), [2, 3, 6]);
        assert_eq!((t.root(5), t.level(5), t.height(1)), (1, 3, 3));
        assert!(t.holds(3, 5) && t.holds(3, 3) && !t.holds(5, 3) && !t.holds(2, 4));
        t.remove(3);
        assert_eq!(t.children(1), [2, 6]);
        assert_eq!((t.root(5), t.level(5)), (3, 2));
        for id in [2, 5, 4, 6] {
            t.remove(id);
        }
        assert!(t.is_empty() && t.inside.is_empty());
    }

    /// Which item types a player can fill with solids, from the slot fields
    /// of BN: a lid, a package that opens for good, a bucket, a medium.
    #[test]
    fn player_containers_are_closed_and_resealable() {
        let data = Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"CONTAINER","id":"box","weight":"1 g","volume":"1 L","contains":"1 L","seals":true},
            {"type":"CONTAINER","id":"wet","copy-from":"box","watertight":true},
            {"type":"CONTAINER","id":"sack","copy-from":"box","seals":false},
            {"type":"CONTAINER","id":"pail","copy-from":"wet","seals":false},
            {"type":"CONTAINER","id":"pouch","copy-from":"wet","seals":false,"unseals_into":"sack"},
            {"type":"CONTAINER","id":"disk","copy-from":"box","flags":["DIGITAL_STORAGE"]},
            {"type":"GENERIC","id":"rock","weight":"1 g","volume":"1 L"}
        ]).to_string())
        .unwrap();
        let why = |id| refuses_solids(data.item_definition(id).unwrap());
        assert_eq!([why("box"), why("wet"), why("sack")], [None, None, None]);
        assert_eq!(why("pail"), Some(NestDenial::Bucket));
        assert_eq!(why("pouch"), Some(NestDenial::Unsealable));
        assert_eq!(why("disk"), Some(NestDenial::Digital));
        assert_eq!(why("rock"), Some(NestDenial::NotContainer));
        assert!(is_bucket(data.item_definition("pail").unwrap()));
        assert!(!is_bucket(data.item_definition("pouch").unwrap()));
    }
}
