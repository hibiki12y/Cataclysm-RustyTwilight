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
    pub(in crate::world) fn filled_ml(&self, container: u64) -> u64 {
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

    /// Volume used by direct liquid contents of a container, in ml.
    pub fn container_liquid_ml(&self, id: u64) -> u64 {
        let Some(stack) = self.contents(id) else {
            return 0;
        };
        self.item_definition(stack.kind)
            .map_or(0, |def| def.volume_for(stack.charges))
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
        if self.foreign_item(item).is_some() && !self.theft_allowed() {
            return Err(NestDenial::Theirs);
        }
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
        if wielded && (def.flags.contains("NO_UNWIELD") || self.cuffs_locked() == Some(item)) {
            return Err(NestDenial::CannotUnwield);
        }
        // An imported item may be lit before its deadline is registered.
        if self.fuse_burning(item) || self.item_state(item).is_some_and(|s| s.fuse.is_some()) {
            return Err(NestDenial::Lit);
        }
        if self.tool_running(item) {
            return Err(NestDenial::Running);
        }
        if self.conjured_seconds(item).is_some() || self.conjured_seconds(into).is_some() {
            return Err(NestDenial::Conjured);
        }
        if self.holds_animal(item) {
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
    /// grows with it, up to the first rigid one. A flexible container grows by
    /// the volume of the new item, so this needs no copy of the world.
    fn check_capacity(&self, into: u64, volume: u64) -> Result<(), NestDenial> {
        let mut container = into;
        loop {
            let def = self
                .item_kind_here(container)
                .and_then(|kind| self.item_definition(kind));
            let Some(slot) = def.and_then(|d| d.container) else {
                return Ok(());
            };
            let before = self.filled_ml(container);
            if volume > 0 && before.saturating_add(volume) > slot.capacity_ml {
                return Err(NestDenial::Full {
                    free_ml: slot.capacity_ml.saturating_sub(before),
                    needs_ml: volume,
                });
            }
            match self.items.nested.parent(container) {
                Some(parent) if !slot.rigid => container = parent,
                _ => return Ok(()),
            }
        }
    }

    /// Move an outer item into the table below `into`.
    pub(in crate::world) fn nest(&mut self, item: u64, into: u64) {
        if self.items.weapon == Some(item) {
            self.items.equip_weapon(None);
        }
        self.items.isolate(item);
        let mut batch = self.items.batches.remove(&item).expect("isolated item");
        match batch.position.take() {
            Some(at) => self
                .items
                .remove_ground(at, batch.kind, u32::from(batch.count)),
            None => {
                self.items
                    .quantities
                    .get_mut(&batch.kind)
                    .expect("carried item")
                    .carried -= u32::from(batch.count);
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
        // The checks that need no copy of the world come first: the client
        // asks for every pair of item and container.
        self.check_capacity(into, volume)?;
        let root = self.items.nested.root(into);
        let carried = self.instance(root).is_some_and(|it| it.position.is_none());
        let limited = self.limited_inventory() && carried;
        if limited
            && child.position.is_some()
            && !self.load().can_lift(weight, self.dangerous_pickups)
        {
            return Err(NestDenial::TooHeavy);
        }
        let mut next = self.clone();
        next.nest(item, into);
        let outer = next.instance(root).expect("outer item");
        if limited {
            let (before, after) = (self.load(), next.load());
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
            self.unwrap_item(child, at);
            all &= self.settle_unwrapped(child, at);
        }
        self.invalidate_visibility();
        all
    }

    fn thaw_batch(&self, frozen: bool, batch: &mut super::Batch) {
        if frozen && !batch.preserved(self) {
            let edible = batch.contents.map_or(batch.kind, |l| l.kind);
            if self
                .map
                .catalog()
                .food_stats(edible)
                .is_some_and(|s| s.spoils_seconds > 0)
            {
                batch.born_at += i128::from(self.elapsed_moves);
            }
        }
    }

    /// Put one nested item on the square `at`, whatever lies there already.
    /// [`World::settle_unwrapped`] then finds its place.
    pub(in crate::world) fn unwrap_item(&mut self, child: u64, at: Point) {
        let frozen = self.in_preserving_container(child);
        let mut batch = self.items.nested.remove(child);
        self.thaw_batch(frozen, &mut batch);
        batch.position = Some(at);
        self.items
            .add_ground(at, batch.kind, u32::from(batch.count));
        self.items.batches.insert(child, batch);
    }

    /// Answer whether the item found a square. Without one it is gone.
    pub(in crate::world) fn settle_unwrapped(&mut self, child: u64, at: Point) -> bool {
        let drop = self.settle_overflowing(at, &[child], false);
        if !matches!(drop, ItemDrop::Refused | ItemDrop::Destroyed) {
            return true;
        }
        // A refused pack goes as a whole. One dismissal of a bandage pack
        // removes one application.
        while self.instance(child).is_some() {
            self.dismiss_item(child);
        }
        false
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
    pub(in crate::world) fn unnest(&mut self, item: u64) -> Result<bool, NestDenial> {
        let parent = self.items.nested.parent(item).ok_or(NestDenial::Gone)?;
        let child = self.nested_instance(item).ok_or(NestDenial::Gone)?;
        // The first withdrawal breaks the seal of a package for good.
        let opened = self
            .item_kind_here(parent)
            .and_then(|kind| self.item_definition(kind))
            .and_then(|def| def.unseals_into.as_deref())
            .and_then(|name| self.map.catalog().item_kind(name));
        if let Some(opened) = opened {
            if self.items.quantities.get(&opened).map_or(0, |q| q.total) >= self.quantity_limit() {
                return Err(NestDenial::TooMany);
            }
            self.open_vessel(parent);
        }
        let frozen = self.in_preserving_container(item);
        let mut batch = self.items.nested.remove(item);
        self.thaw_batch(frozen, &mut batch);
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
                .carried += u32::from(batch.count);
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
        batch.position = Some(at);
        self.items
            .add_ground(at, batch.kind, u32::from(batch.count));
        self.items.batches.insert(item, batch);
        Ok(true)
    }

    /// Take the items out of their containers, all or nothing.
    fn attempt_out(&self, container: u64, items: &[u64]) -> Done<'a> {
        if !self.can_nest_now() {
            return Err(NestDenial::Busy);
        }
        self.reachable(container)?;
        if (self.foreign_item(container).is_some()
            || items.iter().any(|&id| self.foreign_item(id).is_some()))
            && !self.theft_allowed()
        {
            return Err(NestDenial::Theirs);
        }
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

    /// Why the player never puts a solid item into `id`, whatever the item:
    /// a bucket, a package that does not close again or a digital medium.
    pub fn never_takes_solids(&self, id: u64) -> Option<NestDenial> {
        use NestDenial::{Bucket, Digital, Unsealable};
        let def = self.item_definition(self.item_kind_here(id)?)?;
        refuses_solids(def).filter(|r| matches!(r, Bucket | Unsealable | Digital))
    }

    /// Why a put cannot succeed, without the checks of volume and weight.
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
            .map(|(first, b)| (first, (b.units() > 1).then_some(first + 1)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{character::NativeItemState, Catalog, MapSpec, Survivor, Wave};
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

    fn kind_total(w: &World, id: &str) -> u32 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.items.quantities.get(&kind).map_or(0, |q| q.total)
    }

    /// Move a carried item to the floor under the survivor, as a drop does.
    fn lay(w: &mut World, id: u64) {
        let drop = crate::Action::Drop {
            id,
            count: 1,
            position: HERE,
        };
        w.apply(drop);
        assert_eq!(w.instance(id).unwrap().position, Some(HERE), "{id}");
    }

    fn away(w: &mut World<'static>) {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let data = crate::catalog::checkout::data();
        let there = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enter_zone("forest", Some(there)).unwrap();
    }

    /// A package that opens becomes another type. No opened package fits while
    /// the count of that type is full, and the refusal changes nothing. Fill
    /// the count by hand, because the limit is 32 bits in new games.
    #[test]
    fn no_package_opens_into_a_full_count() {
        let mut w = game();
        let sack = give(&mut w, "bag_canvas");
        let pack = give(&mut w, "plastic_bag_vac");
        let hammer = give(&mut w, "hammer");
        w.nest(hammer, pack);
        w.nest(pack, sack);
        let opened = w.map.catalog().item_kind("bag_plastic").unwrap();
        let limit = w.quantity_limit();
        let fill = |w: &mut World, total| {
            w.items.quantities.entry(opened).or_default().total = total;
        };
        let state = |w: &World| serde_json::to_value(w.snapshot().unwrap()).unwrap();
        fill(&mut w, limit);
        let unchanged = state(&w);
        assert_eq!(w.empty_preview(pack), Err(NestDenial::TooMany));
        assert_eq!(w.take_out_preview(hammer), Err(NestDenial::TooMany));
        assert!(w.empty_container(pack).is_err());
        assert_eq!(state(&w), unchanged);
        assert_eq!(w.items.quantities[&opened].total, limit);
        // Room for one more is enough.
        fill(&mut w, limit - 1);
        w.empty_container(pack).unwrap();
        assert_eq!(w.nested(sack).map(|n| n.kind).collect::<Vec<_>>(), [opened]);
        assert_eq!(w.items.quantities[&opened].total, limit);
    }

    /// A self-charging cell in a sack is processed like a loose cell in the
    /// same place (BN src/item.cpp:10961-10974): in the pocket, on the floor,
    /// in vehicle cargo and on a parked floor. Each pair of cells starts
    /// empty, and after each wait both have the same charge and BN clock.
    #[test]
    fn nested_cells_charge_like_loose_ones() {
        let mut w = game();
        // Only the battery rules of the companions matter here. A native
        // campaign with mounts is not needed to reach them.
        w.mounts = serde_json::from_value(
            json!({"rules":0,"height":0,"companions":1,"companion_actions":1}),
        )
        .unwrap();
        assert!(w.native_companion_actions_enabled());
        let data = w.map.catalog();
        let (cell, interval) = data.timed_cells()[0];
        let name = data.definition_for_item(cell).unwrap().id.clone();
        let step = u32::try_from(interval * 100).unwrap();
        let pair = |w: &mut World| {
            let sack = give(w, "bag_canvas");
            let inner = give(w, &name);
            let loose = give(w, &name);
            for id in [inner, loose] {
                w.items.isolate(id).stored_charges = Some(0);
            }
            w.nest(inner, sack);
            (sack, inner, loose)
        };
        let state = |w: &World, id: u64| {
            let batch = w
                .items
                .nested
                .get(id)
                .copied()
                .or_else(|| w.items.batch(id).map(|(_, b)| b))
                .or_else(|| w.items.cargo.get(&id).copied())
                .or_else(|| {
                    let mut zones = w.zones.parked.values();
                    zones.find_map(|z| z.ground.batches.get(&id).copied())
                })
                .expect("cell");
            (batch.stored_charges, batch.relic_turn)
        };
        let pairs = [pair(&mut w), pair(&mut w), pair(&mut w)];
        let [carried, floor, stowed] = pairs;
        // No time passes, so both cells of a pair were never processed.
        for id in [floor.0, floor.2] {
            let batch = w.items.isolate(id);
            batch.position = Some(HERE);
            let (kind, count) = (batch.kind, u32::from(batch.count));
            w.items.quantities.get_mut(&kind).unwrap().carried -= count;
            w.items.add_ground(HERE, kind, count);
        }
        for id in [stowed.0, stowed.2] {
            w.store_cargo(id).unwrap();
        }
        // Short steps, all shorter than the interval, then one long wait.
        for wait in [step / 3, step / 3, step / 3, step / 3, step * 3] {
            w.advance_time(wait).unwrap();
            for (_, inner, loose) in pairs {
                assert_eq!(state(&w, inner), state(&w, loose), "{inner} {loose}");
            }
        }
        assert_ne!(state(&w, carried.1).0, Some(0), "the cell never charged");
        away(&mut w);
        w.advance_time(step * 3).unwrap();
        assert_eq!(state(&w, floor.1), state(&w, floor.2), "parked");
    }

    /// Only the mask that spent its last charge ends at the next second, also
    /// inside a sack and after a save directly before that second.
    #[test]
    fn a_depleted_mask_in_a_sack_ends() {
        // Mask state is saved with the rules of fungal infections.
        let start = || {
            let calendar = crate::Calendar::new(45, 12, 30).unwrap();
            let mut w = game();
            w.seed_combat(42);
            w.enable_injuries().unwrap();
            w.enable_needs().unwrap();
            w.enable_disease_progression().unwrap();
            w.enable_parasites().unwrap();
            w.enable_combat().unwrap();
            w.enable_monster_tactics().unwrap();
            w.enable_advanced_tactics().unwrap();
            w.enable_combat_effects().unwrap();
            w.enable_lifecycle(81).unwrap();
            w.enable_environment(calendar, 29).unwrap();
            w.enable_thermoregulation().unwrap();
            w.enable_hazard_fields().unwrap();
            w.enable_fungal_monsters().unwrap();
            w.enable_fungal_infections().unwrap();
            w
        };
        let mut w = start();
        let sack = give(&mut w, "bag_canvas");
        // A scavenger cowl spends a charge when it is prepared, so it can be
        // active with none left.
        let masks = [
            give(&mut w, "helmet_scavenger"),
            give(&mut w, "helmet_scavenger"),
        ];
        for (mask, charges) in masks.into_iter().zip([50, 0]) {
            let batch = w.items.isolate(mask);
            batch.stored_charges = Some(charges);
            batch.gas_mask = Some(crate::GasMask {
                active: true,
                absorbed: 0,
            });
            w.nest(mask, sack);
        }
        w.items.expiring_filters.push(masks[1]);
        let before = masks.map(|id| w.items.nested.get(id).unwrap().gas_mask);
        assert!(
            before.iter().all(|m| m.is_some_and(|m| m.active)),
            "{before:?} {masks:?}"
        );
        let saved = w.snapshot().unwrap();
        let mut copy = start();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let data = crate::catalog::checkout::data();
        copy.restore_snapshot(&saved, |_| World::new(spec.build(data).unwrap(), HERE))
            .unwrap();
        for w in [&mut w, &mut copy] {
            w.advance_time(100).unwrap();
            let active = masks.map(|id| {
                let mask = w.items.nested.get(id).unwrap().gas_mask;
                mask.is_some_and(|m| m.active)
            });
            let saved = masks.map(|id| w.items.nested.get(id).unwrap().gas_mask);
            assert_eq!(active, [true, false], "{saved:?} at {}", w.elapsed_moves);
        }
    }

    /// BN ends a conjured item at any depth on its turn. On a parked floor and
    /// in vehicle cargo it goes without a message, and the sack stays.
    #[test]
    fn conjured_items_end_in_parked_and_cargo_containers() {
        let mut w = game();
        let mut stowed = Vec::new();
        for _ in 0..2 {
            let sack = give(&mut w, "bag_canvas");
            let rock = give(&mut w, "rock");
            w.update_item_state(rock, |s| s.conjured = Some(10))
                .unwrap();
            w.nest(rock, sack);
            stowed.push((sack, rock));
        }
        lay(&mut w, stowed[0].0);
        w.store_cargo(stowed[1].0).unwrap();
        away(&mut w);
        w.advance_time(2000).unwrap();
        assert!(w.items.nested.is_empty());
        assert_eq!(kind_total(&w, "rock"), 0);
        assert_eq!(kind_total(&w, "bag_canvas"), 2);
        assert!(w.faded_items().is_empty());
    }

    /// A conjured box ends on turn 3 and a conjured item in it on turn 5. One
    /// long step and two short ones leave the same record: the content goes
    /// with the box. On one turn the content is recorded before the box.
    #[test]
    fn conjured_trees_fade_in_the_order_of_their_turns() {
        for (inner, entries) in [(5, 1), (3, 2)] {
            let mut w = game();
            let small = give(&mut w, "box_small");
            let rock = give(&mut w, "rock");
            w.nest(rock, small);
            for (id, turns) in [(small, 3), (rock, inner)] {
                w.update_item_state(id, |s| s.conjured = Some(turns))
                    .unwrap();
            }
            let mut steps = w.clone();
            w.advance_time(600).unwrap();
            steps.advance_time(300).unwrap();
            steps.advance_time(300).unwrap();
            assert_eq!(w.faded_items().len(), entries);
            assert_eq!(w.faded_items(), steps.faded_items());
        }
    }

    /// BN removes a spilled item that finds no square as a whole. A bandage
    /// pack counts its uses in one id, so none of them may stay.
    #[test]
    fn a_bandage_pack_that_finds_no_square_goes_as_a_whole() {
        let data = Catalog::from_json(&json!([
            {"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2},
            {"type":"terrain","id":"void","copy-from":"floor","flags":["NOITEM"]},
            {"type":"CONTAINER","id":"box","weight":"1 g","volume":"1 L","contains":"1 L","seals":true},
            {"type":"COMESTIBLE","id":"bandages","comestible_type":"MED","charges":6,"stack_size":20,
             "weight":"1 g","volume":"250 ml","use_action":{"type":"heal","bandages_power":4,"move_cost":100}}
        ]).to_string())
        .unwrap();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"void"})).unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), HERE).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(&data)).unwrap();
        let small = give(&mut w, "box");
        // Six uses in one pack.
        let pack = w.insert_items(crate::Item::Bandage, 6, None).unwrap();
        assert!(w.instance(pack).unwrap().count > 1);
        w.nest(pack, small);
        assert!(!w.spill(small, HERE));
        assert!(w.instance(pack).is_none());
        assert_eq!(kind_total(&w, "bandages"), 0);
        w.snapshot().unwrap();
    }

    /// A save or an import can put a solid into a part. Installation would
    /// move the part to a list that keeps no contents, so it is not chosen.
    #[test]
    fn a_part_with_solids_is_not_installed() {
        let mut w = game();
        w.seed_combat(42);
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.prepare_gun_mods().unwrap();
        let gun = give(&mut w, "glock_19");
        let magazine = give(&mut w, "glockmag");
        give(&mut w, "9mm");
        let part = give(&mut w, "holo_sight");
        let drivers = [give(&mut w, "screwdriver"), give(&mut w, "screwdriver")];
        w.apply(crate::Action::ToggleInstance(gun));
        assert_eq!(w.weapon_instance(), Some(gun));
        let mut fit = w.clone();
        assert!(w.reload_cost().is_some());
        assert!(fit.change_gun_mod(part, false, None).is_ok());
        w.nest(drivers[0], magazine);
        assert!(w.reload_cost().is_none());
        w.nest(drivers[1], part);
        assert!(w.change_gun_mod(part, false, None).is_err());
    }

    /// A folded vehicle package inside an item, or with an item inside, would
    /// escape the check that each package has its vehicle.
    #[test]
    fn a_vehicle_package_takes_no_part_in_a_tree() {
        for inside in [true, false] {
            let mut w = game();
            let sack = give(&mut w, "bag_canvas");
            let package = give(&mut w, "generic_folded_vehicle");
            let driver = give(&mut w, "screwdriver");
            assert_eq!(w.packed_item_ids().unwrap().len(), 1);
            if inside {
                w.nest(package, sack);
            } else {
                w.nest(driver, package);
            }
            assert!(w.packed_item_ids().is_err(), "{inside}");
        }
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

    /// A container with something in it is not sold as an empty one. BN hands
    /// it in (mission::is_complete counts it). Its contents end with it when
    /// it is dismissed: no id of the tree is left.
    #[test]
    fn a_filled_container_is_not_sold_and_ends_with_its_contents() {
        let mut w = game();
        let small = give(&mut w, "box_small");
        let hammer = give(&mut w, "screwdriver");
        assert_eq!(w.trader_item(small), Some("box_small"));
        w.put_in(hammer, small).unwrap();
        assert_eq!(w.trader_item(small), None);
        assert!(w.can_hand_in_object("box_small"));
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
