//! Cargo lives outside carried/ground indexes. Detaching a single batch
//! preserves nested liquid, ammunition, age, damage and the instance id.
use super::{Outcome, World};
use crate::{Item, ItemInstance};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub fn cargo_item(&self, id: u64) -> Option<ItemInstance> {
        Some(self.items.cargo.get(&id)?.instance(id, false))
    }
    /// The kind of the rounds in a magazine that lies in cargo.
    pub(in crate::world) fn cargo_magazine_ammo(&self, id: u64) -> Option<Item> {
        let kind = self.items.cargo.get(&id)?.kind;
        self.map.catalog().magazine_stats(kind)?;
        Some(self.items.ammo.loads.get(&id)?.ammo)
    }
    /// The liquid in a stored vessel. [`World::contents`] looks only at items
    /// on the map and carried ones.
    pub fn cargo_contents(&self, id: u64) -> Option<super::LiquidStack> {
        self.items.cargo.get(&id)?.contents
    }
    pub(in crate::world) fn cargo_damage(&self, id: u64) -> Option<u32> {
        Some(self.items.cargo.get(&id)?.damage)
    }
    pub(in crate::world) fn set_cargo_damage(&mut self, id: u64, damage: u32) {
        self.items.cargo.get_mut(&id).expect("stored item").damage = damage;
    }
    /// A stored thing is gone for good. What it held falls on `at`.
    pub(in crate::world) fn destroy_cargo_item(&mut self, id: u64, at: crate::Point) {
        self.spill(id, at);
        let batch = self.items.cargo.remove(&id).expect("stored item");
        let quantities = self.items.quantities.get_mut(&batch.kind);
        quantities.expect("live item").total -= u32::from(batch.count);
        self.items.end_nested(id);
        self.items.forget(id);
    }
    pub(in crate::world) fn cargo_charge(&self, id: u64) -> Option<u32> {
        self.items.cargo.get(&id)?.stored_charges
    }

    pub(in crate::world) fn drain_cargo_cell(&mut self, id: u64, amount: u32) {
        let n = self
            .items
            .cargo
            .get_mut(&id)
            .and_then(|b| b.stored_charges.as_mut())
            .expect("installed battery");
        *n = n.saturating_sub(amount);
    }

    pub(in crate::world) fn cargo_size(&self, id: u64) -> Option<u64> {
        Some(self.cargo_dimensions(id)?.1)
    }
    pub(in crate::world) fn cargo_dimensions(&self, id: u64) -> Option<(u64, u64)> {
        let b = self.items.cargo.get(&id)?;
        Some(self.physical_dimensions(id, b.kind, b.count, b.contents))
    }
    pub(in crate::world) fn store_cargo(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.conjured_seconds(id).is_none(),
            "temporary item cannot enter vehicle cargo"
        );
        ensure!(!self.fuse_burning(id), "a burning fuse cannot be stowed");
        ensure!(
            !self.holds_standing_drink(id),
            "an open drink cannot be stowed"
        );
        let item = self.instance(id).context("unknown cargo")?;
        ensure!(
            !item.equipped && item.position.map_or(true, |p| self.can_access_items(p)),
            "inaccessible cargo"
        );
        self.shelve(id);
        Ok(())
    }
    /// The move of [`Self::store_cargo`] for a caller that has checked reach.
    pub(in crate::world) fn shelve(&mut self, id: u64) {
        let at = self.instance(id).and_then(|item| item.position);
        let at = at.unwrap_or(self.player);
        self.spill_bucket(id, at);
        if self.holds_standing_drink(id) {
            self.spill_drink(id, at);
        }
        self.shelve_upright(id);
    }
    /// [`Self::shelve`] into the hands of a resident, which spill nothing.
    pub(in crate::world) fn shelve_upright(&mut self, id: u64) {
        let went = self.leaving(id);
        self.items.isolate(id);
        let mut batch = self.items.remove_batch(id).expect("isolated batch");
        self.arrived(&went, None);
        if batch.position.take().is_none() {
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("item")
                .carried -= u32::from(batch.count);
        }
        let before_len = self.items.cargo.len();
        self.items.cargo.insert(id, batch);
        if !went.ages {
            self.items
                .keep_cargo_len(before_len, self.items.cargo.len());
        }
    }
    /// Preflight the same constraints for the selection and its execution.
    pub(in crate::world) fn validate_cargo_split(&self, id: u64, count: u16) -> Result<u16> {
        let (_, batch) = self.items.batch(id).context("missing supply")?;
        let available = self.pack_charges(id).context("not a counted pack")?;
        ensure!(
            batch.position.is_none()
                && count > 0
                && count < available
                && self.conjured_seconds(id).is_none(),
            "invalid cargo quantity"
        );
        ensure!(
            batch.contents.is_none()
                && batch.stored_charges.is_none()
                && batch.gas_mask.is_none()
                && !self.items.provenance.contains_key(&id),
            "cannot divide an individually modified item"
        );
        ensure!(self.items.last_id < u64::MAX, "item instance ids exhausted");
        ensure!(
            batch.kind == crate::Item::Bandage
                || self.items.quantities[&batch.kind].total < self.quantity_limit(),
            "too many packs"
        );
        Ok(available)
    }

    /// Split a carried pack straight into cargo without using a ground tile.
    /// The original id and its remaining charges stay together.
    pub(in crate::world) fn split_into_cargo(&mut self, id: u64, count: u16) -> Result<u64> {
        let available = self.validate_cargo_split(id, count)?;
        let new_id = self.items.last_id + 1;
        let mut batch = *self.items.isolate(id);
        // Bandage quantities count applications. Other kinds count physical
        // packs separately from the charges in each one.
        if batch.kind == crate::Item::Bandage {
            self.items.isolate(id).count -= count;
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("carried pack")
                .carried -= u32::from(count);
            batch.count = count;
        } else {
            let q = self
                .items
                .quantities
                .get_mut(&batch.kind)
                .expect("carried pack");
            q.total = q.total.checked_add(1).context("too many packs")?;
            self.items.portions.insert(id, available - count);
            self.items.portions.insert(new_id, count);
        }
        self.items.last_id = new_id;
        self.items.native.divide(id, new_id);
        self.items.cargo.insert(new_id, batch);
        Ok(new_id)
    }

    /// Reuse ordinary consumption to clear charges and provenance belonging
    /// to medicine the BN assignment explicitly removes from its giver.
    pub(in crate::world) fn discard_stored_medicine(&mut self, id: u64) -> Result<()> {
        let item = self.cargo_item(id).context("missing mission medicine")?;
        ensure!(
            matches!(self.item_id(item.kind), "inhaler" | "antibiotics"),
            "unexpected medicine"
        );
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, self.player, std::iter::once(id));
        for _ in 0..item.count {
            self.items.consume_one(id);
        }
        Ok(())
    }
    /// Run `f` with the mounted gun `id` among the carried items, so that the
    /// rules for a carried gun serve a turret. The gun returns to its mount.
    pub(in crate::world) fn with_mounted<T>(
        &mut self,
        id: u64,
        f: impl FnOnce(&mut Self) -> T,
    ) -> Result<T> {
        let batch = self.items.cargo.remove(&id).context("missing turret gun")?;
        self.items
            .quantities
            .get_mut(&batch.kind)
            .context("unknown turret gun")?
            .carried += u32::from(batch.count);
        self.items.insert_batch(id, batch);
        self.items.mounted = Some((id, batch.kind));
        let out = f(self);
        self.items.mounted = None;
        let batch = self.items.remove_batch(id).context("lost turret gun")?;
        self.items
            .quantities
            .get_mut(&batch.kind)
            .context("unknown turret gun")?
            .carried -= u32::from(batch.count);
        self.items.cargo.insert(id, batch);
        Ok(out)
    }

    /// End a stowed item with all that it holds.
    pub(in crate::world) fn discard_cargo_item(&mut self, id: u64) {
        let Some(batch) = self.items.cargo.remove(&id) else {
            return;
        };
        if let Some(q) = self.items.quantities.get_mut(&batch.kind) {
            q.total -= u32::from(batch.count);
        }
        self.items.forget(id);
    }

    /// Preview whether retrieving cargo item `id` fits carrying capacity
    /// without mutating world state (`#538`).
    pub fn cargo_pickup_outcome(&self, id: u64) -> Option<Outcome> {
        let mut probe = self.clone();
        let mut batch = probe.items.cargo.remove(&id)?;
        batch.position = Some(probe.player);
        probe.items.insert_batch(id, batch);
        Some(probe.pickup_preview(id))
    }
    pub(in crate::world) fn retrieve_cargo(&mut self, id: u64) -> Result<()> {
        let mut batch = self.items.cargo.remove(&id).context("missing cargo")?;
        batch.position = Some(self.player);
        self.items.insert_batch(id, batch);
        ensure!(
            matches!(self.pickup(id), Outcome::PickedUp(_)),
            "cannot carry cargo"
        );
        Ok(())
    }
    pub(in crate::world) fn transfer_cell(
        &mut self,
        id: u64,
        amount: u32,
        charge: bool,
    ) -> Result<()> {
        let cell = self.battery(id).context("unknown battery")?;
        ensure!(
            self.instance(id).is_some_and(|it| it.position.is_none()),
            "battery must be carried"
        );
        let level = if charge {
            ensure!(
                cell.rechargeable && amount <= cell.capacity - cell.charges,
                "incompatible battery"
            );
            cell.charges + amount
        } else {
            cell.charges.checked_sub(amount).context("battery empty")?
        };
        self.items.isolate(id).stored_charges = Some(level);
        Ok(())
    }
    pub(in crate::world) fn drain_vessel(&mut self, id: u64, n: u16) -> Result<()> {
        let it = self.instance(id).context("missing vessel")?;
        ensure!(
            it.position.map_or(true, |p| self.can_access_items(p)),
            "inaccessible vessel"
        );
        ensure!(
            n > 0 && self.contents(id).is_some_and(|s| n <= s.charges),
            "insufficient fuel"
        );
        self.open_vessel(id);
        let b = self.items.isolate(id);
        let stack = b.contents.as_mut().context("empty vessel")?;
        stack.charges = stack.charges.checked_sub(n).context("insufficient fuel")?;
        if stack.charges == 0 {
            b.contents = None;
            b.born_at = 0;
            b.rot_delta = 0;
        }
        Ok(())
    }
    /// Take `n` charges from an accessible loose solid-fuel stack (such as coal
    /// or charcoal) when loading a vehicle fuel bunker.
    pub(in crate::world) fn drain_solid_fuel(&mut self, id: u64, n: u16) -> Result<()> {
        let it = self.instance(id).context("missing fuel")?;
        ensure!(
            !it.equipped && it.position.map_or(true, |p| self.can_access_items(p)),
            "inaccessible fuel"
        );
        let available = self.pack_charges(id).context("not a solid fuel stack")?;
        ensure!(n > 0 && n <= available, "insufficient fuel");
        self.items.isolate(id);
        if n == available {
            self.items.consume_one(id);
        } else {
            self.items.portions.insert(id, available - n);
        }
        Ok(())
    }
}

impl World<'_> {
    pub(in crate::world) fn packed_item_ids(&self) -> Result<std::collections::BTreeSet<u64>> {
        let mut ids = std::collections::BTreeSet::new();
        // A package is never inside another item, and nothing is inside it:
        // unfolding would not find the one and would consume the other. A BN
        // save brings folded vehicles that CRT has no vehicle for. Those are
        // ordinary items, which may be stacked or inside another one.
        let imported = self.items.native_inventory;
        ensure!(
            imported
                || !self
                    .items
                    .nested
                    .batches()
                    .any(|(_, b)| self.item_id(b.kind) == "generic_folded_vehicle"),
            "invalid vehicle package"
        );
        let parked = self
            .zones
            .parked
            .values()
            .flat_map(|z| z.ground.batches.iter());
        for (&id, batch) in self
            .items
            .batches
            .iter()
            .chain(parked)
            .chain(&self.items.cargo)
        {
            if self.item_id(batch.kind) == "generic_folded_vehicle" {
                if imported && batch.count > 1 {
                    continue;
                }
                ensure!(
                    batch.count == 1 && batch.contents.is_none() && !self.holds_solids(id),
                    "invalid vehicle package"
                );
                ensure!(ids.insert(id), "duplicate vehicle package");
            }
        }
        Ok(ids)
    }

    pub(in crate::world) fn consume_package(&mut self, id: u64) -> Result<()> {
        let item = self.instance(id).context("no folded vehicle")?;
        ensure!(
            self.item_id(item.kind) == "generic_folded_vehicle"
                && !item.equipped
                && item.position.map_or(true, |p| self.can_access_items(p)),
            "inaccessible folded vehicle"
        );
        self.items.isolate(id);
        self.items.consume_one(id);
        Ok(())
    }
}

impl World<'_> {
    /// A resident can starve on a parked floor. Transfer each existing id to
    /// that floor directly, retaining charges, age, wear and installed magazines.
    pub(in crate::world) fn drop_stored_items(
        &mut self,
        zone: &str,
        position: crate::Point,
        ids: impl Iterator<Item = u64>,
    ) {
        let active = self.active_zone() == zone;
        let before_rev = self.items.batches.revision();
        let before_len = self.items.cargo.len();
        let before_stamp = active.then(|| self.stamp());
        let mut any_ages = false;
        let mut added = super::sums::Sum::default();
        let mut taken = Vec::new();
        for id in ids {
            let mut batch = self.items.cargo.remove(&id).expect("resident gear");
            if !any_ages && self.items.food_clock.is_some() {
                any_ages = self.food_in(id, &batch);
            }
            if active {
                let (weight_mg, volume_ml) =
                    self.physical_dimensions(id, batch.kind, batch.count, batch.contents);
                added.weight_mg = added.weight_mg.saturating_add(weight_mg);
                added.volume_ml = added.volume_ml.saturating_add(volume_ml);
                added.units += 1;
            }
            batch.position = Some(position);
            taken.push((id, batch));
        }
        let parked = (!active).then(|| {
            let floor = self.zones.parked.get_mut(zone).expect("resident floor");
            &mut std::sync::Arc::make_mut(floor).ground
        });
        let (batches, stacks) = match parked {
            Some(floor) => (&mut floor.batches, &mut floor.stacks),
            None => (&mut self.items.batches, &mut self.items.ground),
        };
        for (id, batch) in taken {
            let tile = stacks.entry(position).or_default();
            tile.insert_batch(id, batch.kind, u32::from(batch.count));
            batches.insert(id, batch);
            tile.ensure_by_kind(batches);
        }
        if let Some(before) = before_stamp {
            let now = self.stamp();
            self.items.sums.replace_on_square(
                before,
                now,
                position,
                super::sums::Sum::default(),
                added,
            );
        }
        if !any_ages {
            self.items
                .keep_cargo_len(before_len, self.items.cargo.len());
            if active {
                self.items
                    .keep_food_clock(before_rev, self.items.batches.revision());
            }
        }
    }
}

impl World<'_> {
    pub(in crate::world) fn ground_damage(&self, id: u64) -> u32 {
        self.items.batch(id).map_or(0, |(_, b)| b.damage)
    }

    /// Physical `(weight_g, volume_ml)` of a ground or carried item.
    pub(in crate::world) fn ground_item_dimensions(&self, id: u64) -> Option<(u64, u64)> {
        let b = self.items.batches.get(&id)?;
        Some(self.physical_dimensions(id, b.kind, b.count, b.contents))
    }

    /// Apply one step of non-destructive bash wear to a ground item.
    pub(in crate::world) fn scoop_damage_item(&mut self, id: u64) {
        let Some((kind, damage)) = self.items.batches.get(&id).map(|b| (b.kind, b.damage)) else {
            return;
        };
        let max = self.damage_limit(kind);
        if max > 0 && damage < max {
            self.set_wear_units(id, damage + 1);
        }
    }

    /// Consume one unit/charge from a cargo item. Returns `true` if the item
    /// still has remaining units in cargo, or `false` if it was exhausted and removed.
    pub(in crate::world) fn consume_cargo_portion(&mut self, id: u64) -> bool {
        let Some(batch) = self.items.cargo.get_mut(&id) else {
            return false;
        };
        let kind = batch.kind;
        if batch.count > 1 {
            batch.count -= 1;
            self.items
                .quantities
                .get_mut(&kind)
                .expect("live cargo item")
                .total -= 1;
            return true;
        }
        let removed = self.items.cargo.remove(&id).expect("cargo item");
        self.items
            .quantities
            .get_mut(&removed.kind)
            .expect("live cargo item")
            .total -= u32::from(removed.count);
        self.items.end_nested(id);
        self.items.forget(id);
        false
    }

    /// Use one charge or portion of a thing that a resident carries, without
    /// asking for the access of the player. `food` names the portion of a
    /// meal. Returns whether the thing still exists.
    pub(in crate::world) fn spend_stored(
        &mut self,
        id: u64,
        food: Option<super::food::FoodState>,
    ) -> bool {
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, self.player, std::iter::once(id));
        match food {
            Some(food) => self.remove_portion(id, food),
            None if self.contents(id).is_some() => {
                self.open_vessel(id);
                let batch = self.items.isolate(id);
                if let Some(mut stack) = batch.contents {
                    stack.charges -= 1;
                    batch.contents = (stack.charges > 0).then_some(stack);
                    if stack.charges == 0 {
                        batch.born_at = 0;
                        batch.rot_delta = 0;
                    }
                }
            }
            None => self.consume_material(id, 1),
        }
        let kept = self.instance(id).is_some();
        if kept {
            self.shelve(id);
        }
        kept
    }
}
