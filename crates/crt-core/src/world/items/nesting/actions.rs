//! Putting a solid into a container and taking it out again.
//!
//! BN has no command for a solid into a container, only reload, holsters and
//! spawned contents, and its `item::can_contain` has no volume check. The
//! volume limit, the cycle ban and the depth limit are rules of CRT. Taking
//! out follows `avatar_funcs::unload_item`. Every preview runs the action on a
//! copy of the world, so that it cannot differ from it.

use anyhow::{bail, Result};

use super::{is_bucket, refuses_solids, NestDenial, MAX_LEVEL};
use crate::{
    gates,
    world::items::{Item, ItemDrop},
    ItemInstance, Point,
};

use super::super::World;

/// One item inside another.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NestedItem {
    pub id: u64,
    pub parent: u64,
    /// 1 for an item directly in the item that was asked.
    pub depth: u8,
    pub kind: Item,
    pub count: u16,
}

/// What one action moved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NestReport {
    pub container: u64,
    /// The id, the type, and whether it went to the floor.
    pub items: Vec<(u64, Item, bool)>,
    /// BN movement points, before the speed of the survivor.
    pub moves: u32,
}

/// A world after an action that has not been committed.
type Done<'a> = Result<(World<'a>, NestReport), NestDenial>;

impl<'a> World<'a> {
    pub(in crate::world) fn is_nested(&self, id: u64) -> bool {
        self.items.nested.get(id).is_some()
    }

    /// Everything inside `id`, parents first.
    pub fn nested(&self, id: u64) -> impl Iterator<Item = NestedItem> + '_ {
        let tree = self.items.nested.tree(id);
        tree.into_iter().filter_map(move |(child, depth)| {
            let batch = self.items.nested.get(child)?;
            Some(NestedItem {
                id: child,
                parent: self.items.nested.parent(child)?,
                depth: u8::try_from(depth).unwrap_or(u8::MAX),
                kind: batch.kind,
                count: self.nested_instance(child)?.count,
            })
        })
    }

    /// Liquid or solids inside.
    pub fn holds_items(&self, id: u64) -> bool {
        self.holds_solids(id) || self.liquid_in(id).is_some()
    }

    pub(in crate::world) fn holds_solids(&self, id: u64) -> bool {
        !self.items.nested.children(id).is_empty()
    }

    /// The liquid in an item at any place in the table of items.
    fn liquid_in(&self, id: u64) -> Option<crate::LiquidStack> {
        self.contents(id)
            .or_else(|| self.items.nested.get(id).and_then(|b| b.contents))
    }

    /// The type of a physical item that lies anywhere but in a gun.
    pub(in crate::world) fn kind_anywhere(&self, id: u64) -> Option<Item> {
        self.instance(id)
            .or_else(|| self.cargo_item(id))
            .map(|it| it.kind)
            .or_else(|| self.items.nested.get(id).map(|b| b.kind))
            .or_else(|| {
                self.zones
                    .parked
                    .values()
                    .find_map(|z| z.ground.parked_kind(id))
            })
    }

    /// An item inside another one as an instance, which [`World::instance`]
    /// does not give.
    fn nested_instance(&self, id: u64) -> Option<ItemInstance> {
        let batch = self.items.nested.get(id)?;
        Some(batch.instance(id, false))
    }

    /// Weight in mg and volume in ml of a nested item with its contents.
    pub fn nested_dimensions(&self, id: u64) -> Option<(u64, u64)> {
        let batch = self.items.nested.get(id)?;
        let count = self.nested_instance(id)?.count;
        Some(self.physical_dimensions(id, batch.kind, count, batch.contents))
    }

    /// The kind of an outer or nested item.
    fn item_kind_here(&self, id: u64) -> Option<Item> {
        self.instance(id)
            .map(|it| it.kind)
            .or_else(|| self.items.nested.get(id).map(|b| b.kind))
    }

    /// The volume of the direct solid children in ml.
    fn filled_ml(&self, container: u64) -> u64 {
        let children = self.items.nested.children(container).iter();
        children
            .filter_map(|&id| self.nested_dimensions(id))
            .fold(0, |sum, (_, volume)| sum.saturating_add(volume))
    }

    /// Volume used by solids and capacity of a container, in ml.
    pub fn container_room(&self, id: u64) -> Option<(u64, u64)> {
        let def = self.item_definition(self.item_kind_here(id)?)?;
        Some((self.filled_ml(id), def.container?.capacity_ml))
    }

    fn can_nest_now(&self) -> bool {
        self.in_wave(gates::ITEMS_NESTED_STORAGE_CORE)
            && self.hp > 0
            && !self.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && self.animal_work.is_none()
            && self.pet_stash_activity().is_none()
    }

    /// An outer item within reach, or the outer item around a nested one.
    fn reachable(&self, id: u64) -> Result<ItemInstance, NestDenial> {
        let root = self.items.nested.root(id);
        let it = self.instance(root).ok_or_else(|| {
            if self.kind_anywhere(id).is_some() {
                NestDenial::OutOfReach
            } else {
                NestDenial::Gone
            }
        })?;
        if it.position.is_some_and(|p| !self.can_access_items(p)) {
            return Err(NestDenial::OutOfReach);
        }
        Ok(it)
    }

    /// Every check of a put that needs no copy of the world.
    fn check_put(&self, item: u64, into: u64) -> Result<(), NestDenial> {
        if !self.can_nest_now() {
            return Err(NestDenial::Busy);
        }
        if item == into {
            return Err(NestDenial::Inside);
        }
        if self.is_nested(item) {
            // It is taken out first. There is no move between containers.
            return Err(NestDenial::Gone);
        }
        let child = self.reachable(item)?;
        self.reachable(into)?;
        if self.items.nested.holds(item, into) {
            return Err(NestDenial::Inside);
        }
        let parent = self.item_kind_here(into).ok_or(NestDenial::Gone)?;
        let parent = self.item_definition(parent).ok_or(NestDenial::Gone)?;
        let def = self.item_definition(child.kind).ok_or(NestDenial::Gone)?;
        let wielded = self.weapon_instance() == Some(item);
        if child.equipped && !wielded {
            return Err(NestDenial::Worn);
        }
        if def.flags.contains("DIGITAL") {
            return Err(NestDenial::Digital);
        }
        if def.liquid && def.count_by_charges {
            return Err(NestDenial::Liquid);
        }
        if def.flags.contains("NO_DROP") {
            return Err(NestDenial::CannotDrop);
        }
        if wielded && def.flags.contains("NO_UNWIELD") {
            return Err(NestDenial::CannotUnwield);
        }
        if self.fuse_burning(item) {
            return Err(NestDenial::Lit);
        }
        if self.conjured_seconds(item).is_some() || self.conjured_seconds(into).is_some() {
            return Err(NestDenial::Conjured);
        }
        if self.caged_cat(item).is_some() {
            return Err(NestDenial::Occupied);
        }
        if self.vehicle_assembly_enabled() && self.item_id(child.kind) == "generic_folded_vehicle" {
            return Err(NestDenial::Vehicle);
        }
        if let Some(reason) = refuses_solids(parent) {
            return Err(reason);
        }
        if self.liquid_in(into).is_some() {
            return Err(NestDenial::HoldsLiquid);
        }
        let nested = &self.items.nested;
        if nested.level(into) + 1 + nested.height(item) >= MAX_LEVEL {
            return Err(NestDenial::TooDeep);
        }
        Ok(())
    }

    /// The volume limit of the changed container and of each container that
    /// grows with it, up to the first rigid one.
    fn check_capacity(&self, next: &World<'a>, into: u64) -> Result<(), NestDenial> {
        let mut container = into;
        loop {
            let def = next
                .item_kind_here(container)
                .and_then(|kind| next.item_definition(kind));
            let Some(slot) = def.and_then(|d| d.container) else {
                return Ok(());
            };
            let (before, after) = (self.filled_ml(container), next.filled_ml(container));
            if after > before && after > slot.capacity_ml {
                return Err(NestDenial::Full {
                    free_ml: slot.capacity_ml.saturating_sub(before),
                    needs_ml: after - before,
                });
            }
            match next.items.nested.parent(container) {
                Some(parent) if !slot.rigid => container = parent,
                _ => return Ok(()),
            }
        }
    }

    /// Move an outer item into the table below `into`.
    fn nest(&mut self, item: u64, into: u64) {
        if self.items.weapon == Some(item) {
            self.items.equip_weapon(None);
        }
        self.items.isolate(item);
        let mut batch = self.items.batches.remove(&item).expect("isolated item");
        match batch.position.take() {
            Some(at) => self.items.remove_ground(at, batch.kind, batch.count),
            None => {
                self.items
                    .quantities
                    .get_mut(&batch.kind)
                    .expect("carried item")
                    .carried -= batch.count;
            }
        }
        let root = self.items.nested.root(into);
        self.items.isolate(root);
        self.items.nested.insert(into, item, batch);
    }

    fn attempt_put(&self, item: u64, into: u64) -> Done<'a> {
        self.check_put(item, into)?;
        let child = self.instance(item).expect("checked item");
        let (weight, volume) = self.dimensions(child);
        let moves = self.handling_cost_for_size(child, weight, volume);
        let mut next = self.clone();
        next.nest(item, into);
        self.check_capacity(&next, into)?;
        let root = next.items.nested.root(into);
        let outer = next.instance(root).expect("outer item");
        if self.limited_inventory() && outer.position.is_none() {
            let (before, after) = (self.load(), next.load());
            if child.position.is_some() && !before.can_lift(weight, self.dangerous_pickups) {
                return Err(NestDenial::TooHeavy);
            }
            let excess = |l: crate::Load| l.volume_ml.saturating_sub(l.storage_ml);
            if excess(after) > excess(before) {
                return Err(NestDenial::NoRoom);
            }
        }
        if next.weapon_instance() == Some(root) && next.hands_restricted() {
            let was = self
                .instance(root)
                .is_some_and(|it| self.needs_two_hands(it, self.dimensions(it).0));
            if !was && next.needs_two_hands(outer, next.dimensions(outer).0) {
                return Err(NestDenial::HandsBusy);
            }
        }
        let report = NestReport {
            container: into,
            items: vec![(item, child.kind, false)],
            moves,
        };
        Ok((next, report))
    }

    /// Put the children of `item` down around `at` as BN spills the contents
    /// of a container that ends. Contents of the children stay inside them.
    /// Answer whether every child found a square.
    pub(in crate::world) fn spill(&mut self, item: u64, at: Point) -> bool {
        let children = self.items.nested.children(item).to_vec();
        if children.is_empty() {
            return true;
        }
        let mut all = true;
        for child in children {
            let mut batch = self.items.nested.remove(child);
            batch.position = Some(at);
            self.items.add_ground(at, batch.kind, batch.count);
            self.items.batches.insert(child, batch);
            let drop = self.settle_overflowing(at, &[child], false);
            all &= !matches!(drop, ItemDrop::Refused | ItemDrop::Destroyed);
        }
        self.invalidate_visibility();
        all
    }

    /// The square on which the contents of `item` land if it ends.
    pub(in crate::world) fn spill_at_item(&mut self, item: u64) {
        let at = self
            .instance(item)
            .and_then(|it| it.position)
            .unwrap_or(self.player);
        self.spill(item, at);
    }

    /// Move one nested item out on `self`. Answer whether it went to the floor.
    fn unnest(&mut self, item: u64) -> Result<bool, NestDenial> {
        let parent = self.items.nested.parent(item).ok_or(NestDenial::Gone)?;
        let child = self.nested_instance(item).ok_or(NestDenial::Gone)?;
        // The first withdrawal breaks the seal of a package for good.
        let opened = self
            .item_kind_here(parent)
            .and_then(|kind| self.item_definition(kind))
            .and_then(|def| def.unseals_into.as_deref())
            .and_then(|name| self.map.catalog().item_kind(name));
        if let Some(opened) = opened {
            if self.items.quantities.get(&opened).map_or(0, |q| q.total) == u16::MAX {
                return Err(NestDenial::TooMany);
            }
            self.open_vessel(parent);
        }
        let batch = self.items.nested.remove(item);
        let (weight, volume) =
            self.physical_dimensions(item, batch.kind, child.count, batch.contents);
        let pack = !self.limited_inventory()
            || self
                .load()
                .can_store(weight, volume, self.dangerous_pickups);
        let at = self.player;
        let def = self.item_definition(batch.kind);
        let bucket = def.is_some_and(is_bucket);
        if pack {
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("nested item")
                .carried += batch.count;
            self.items.batches.insert(item, batch);
            // A bucket spills when it is picked up.
            if bucket && self.holds_solids(item) && (!self.can_drop_at(at) || !self.spill(item, at))
            {
                return Err(NestDenial::NoPlace);
            }
            return Ok(false);
        }
        if !self.can_drop_at(at) || self.needs_container(batch.kind) {
            return Err(NestDenial::NoPlace);
        }
        let mut batch = batch;
        batch.position = Some(at);
        self.items.add_ground(at, batch.kind, batch.count);
        self.items.batches.insert(item, batch);
        Ok(true)
    }

    /// Take the items out of their containers, all or nothing.
    fn attempt_out(&self, container: u64, items: &[u64]) -> Done<'a> {
        if !self.can_nest_now() {
            return Err(NestDenial::Busy);
        }
        let outer = self.reachable(container)?;
        let mut next = self.clone();
        let mut report = NestReport {
            container,
            items: Vec::new(),
            moves: 0,
        };
        for &item in items {
            let child = self.nested_instance(item).ok_or(NestDenial::Gone)?;
            let (weight, volume) = self.nested_dimensions(item).ok_or(NestDenial::Gone)?;
            report.moves += self.handling_cost_for_size(child, weight, volume);
            let floor = next.unnest(item)?;
            report.items.push((item, child.kind, floor));
        }
        if outer.position.is_some() {
            let taken: Vec<_> = report
                .items
                .iter()
                .filter(|&&(_, _, floor)| !floor)
                .map(|&(id, ..)| id)
                .collect();
            next.note_own_pickups(taken);
        }
        Ok((next, report))
    }

    fn attempt_take(&self, item: u64) -> Done<'a> {
        let parent = self.items.nested.parent(item).ok_or(NestDenial::Gone)?;
        self.attempt_out(parent, &[item])
    }

    fn attempt_empty(&self, container: u64) -> Done<'a> {
        if !self.can_nest_now() {
            return Err(NestDenial::Busy);
        }
        self.reachable(container)?;
        let items = self.items.nested.children(container);
        if items.is_empty() {
            return Err(if self.liquid_in(container).is_some() {
                NestDenial::HoldsLiquid
            } else {
                NestDenial::Empty
            });
        }
        self.attempt_out(container, items)
    }

    /// The moves of putting `item` into `into`, or why it cannot go there.
    pub fn put_in_preview(&self, item: u64, into: u64) -> Result<u32, NestDenial> {
        self.attempt_put(item, into).map(|(_, r)| r.moves)
    }

    /// Why a put cannot succeed, without the checks that copy the world.
    /// Why the player never puts a solid item into `id`, whatever the item:
    /// a bucket, a package that does not close again or a digital medium.
    pub fn never_takes_solids(&self, id: u64) -> Option<NestDenial> {
        use NestDenial::{Bucket, Digital, Unsealable};
        let def = self.item_definition(self.item_kind_here(id)?)?;
        refuses_solids(def).filter(|r| matches!(r, Bucket | Unsealable | Digital))
    }

    pub fn put_in_obstacle(&self, item: u64, into: u64) -> Option<NestDenial> {
        self.check_put(item, into).err()
    }

    pub fn take_out_preview(&self, item: u64) -> Result<NestReport, NestDenial> {
        self.attempt_take(item).map(|(_, r)| r)
    }

    pub fn empty_preview(&self, container: u64) -> Result<NestReport, NestDenial> {
        self.attempt_empty(container).map(|(_, r)| r)
    }

    /// The time passes with the speed from before the action.
    fn commit(&mut self, done: Done<'a>) -> Result<NestReport> {
        let (mut next, report) = match done {
            Ok(done) => done,
            Err(reason) => bail!("the items cannot be moved: {reason:?}"),
        };
        let moves = self.elapsed_cost(report.moves);
        next.invalidate_visibility();
        next.work(moves)?;
        *self = next;
        Ok(report)
    }

    pub fn put_in(&mut self, item: u64, into: u64) -> Result<NestReport> {
        let done = self.attempt_put(item, into);
        self.commit(done)
    }

    pub fn take_out(&mut self, item: u64) -> Result<NestReport> {
        let done = self.attempt_take(item);
        self.commit(done)
    }

    pub fn empty_container(&mut self, container: u64) -> Result<NestReport> {
        let done = self.attempt_empty(container);
        self.commit(done)
    }
}

impl World<'_> {
    /// The first id of each pile of identical items in reach, with the
    /// next id if there are two or more.
    pub fn nest_piles(&self) -> Vec<(u64, Option<u64>)> {
        self.items
            .batches()
            .filter(|(_, b)| b.position.map_or(true, |p| self.can_access_items(p)))
            .map(|(first, b)| (first, (b.units() > 1).then(|| first + 1)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{character::NativeItemState, MapSpec, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };

    fn game() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    fn give(w: &mut World, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    }

    /// BN collects the contents of armour that a blow destroys and puts them
    /// on the square. Destroy a filled jerrypack: the hammer and the bag lie
    /// there, the screwdriver is still in the bag and no id of the pack is left.
    #[test]
    fn destroyed_armor_spills_its_contents() {
        let mut w = game();
        let pack = give(&mut w, "jerrypack");
        // Which systems make a jerrypack wearable does not matter here.
        w.items.worn = w.wearing(pack, crate::ArmorStats::badge());
        let hammer = give(&mut w, "hammer");
        let bag = give(&mut w, "bag_canvas");
        let driver = give(&mut w, "screwdriver");
        w.put_in(driver, bag).unwrap();
        w.put_in(hammer, pack).unwrap();
        w.put_in(bag, pack).unwrap();
        w.destroy_armor(pack);
        assert!(w.instance(pack).is_none());
        for id in [hammer, bag] {
            assert_eq!(w.instance(id).unwrap().position, Some(HERE));
        }
        assert_eq!(w.nested(bag).map(|n| n.id).collect::<Vec<_>>(), [driver]);
        let total = |w: &World, id| {
            let kind = w.map.catalog().item_kind(id).unwrap();
            w.items.quantities[&kind].total
        };
        assert_eq!([total(&w, "jerrypack"), total(&w, "screwdriver")], [0, 1]);
        w.snapshot().unwrap();
    }

    /// A container with something in it is not sold or handed in as an empty
    /// one (BN item::allow_crafting_component and trade of contents), and its
    /// contents end with it: dismiss it and no id of the tree is left.
    #[test]
    fn a_filled_container_is_not_sold_and_ends_with_its_contents() {
        let mut w = game();
        let small = give(&mut w, "box_small");
        let hammer = give(&mut w, "screwdriver");
        assert_eq!(w.trader_item(small), Some("box_small"));
        w.put_in(hammer, small).unwrap();
        assert_eq!(w.trader_item(small), None);
        assert!(!w.can_hand_in_object("box_small"));
        w.dismiss_item(small);
        assert!(w.items.nested.is_empty());
        let kind = w.map.catalog().item_kind("screwdriver").unwrap();
        assert_eq!(w.items.quantities[&kind].total, 0);
        w.snapshot().unwrap();
    }

    /// A conjured item inside another one ends on its turn, and only the
    /// carrier is told. The container and its other items stay.
    #[test]
    fn a_conjured_item_ends_inside_its_container() {
        let mut w = game();
        let small = give(&mut w, "box_small");
        let driver = give(&mut w, "screwdriver");
        let rock = give(&mut w, "rock");
        w.put_in(driver, small).unwrap();
        w.put_in(rock, small).unwrap();
        w.update_item_state(rock, |s| {
            *s = NativeItemState {
                conjured: Some(10),
                ..Default::default()
            };
        })
        .unwrap();
        w.advance_time(2000).unwrap();
        assert_eq!(w.nested(small).map(|n| n.id).collect::<Vec<_>>(), [driver]);
        assert_eq!(w.faded_items().len(), 1);
        w.snapshot().unwrap();
    }
}
