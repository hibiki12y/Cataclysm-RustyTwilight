//! Cargo lives outside carried/ground indexes. Detaching a single batch
//! preserves nested liquid, ammunition, age, damage and the instance id.
use super::{Outcome, World};
use crate::ItemInstance;
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub fn cargo_item(&self, id: u64) -> Option<ItemInstance> {
        Some(self.items.cargo.get(&id)?.instance(id, false))
    }
    pub(in crate::world) fn cargo_damage(&self, id: u64) -> Option<u32> {
        Some(self.items.cargo.get(&id)?.damage)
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
            self.conjuration(id).is_none(),
            "temporary item cannot enter vehicle cargo"
        );
        let item = self.instance(id).context("unknown cargo")?;
        ensure!(
            !item.equipped && item.position.map_or(true, |p| self.can_access_items(p)),
            "inaccessible cargo"
        );
        let mut batch = *self.items.isolate(id);
        self.items.batches.remove(&id);
        if let Some(p) = batch.position.take() {
            self.items.remove_ground(p, batch.kind, batch.count);
        } else {
            self.items
                .quantities
                .get_mut(&batch.kind)
                .expect("item")
                .carried -= batch.count;
        }
        self.items.cargo.insert(id, batch);
        Ok(())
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
    pub(in crate::world) fn retrieve_cargo(&mut self, id: u64) -> Result<()> {
        let mut batch = self.items.cargo.remove(&id).context("missing cargo")?;
        batch.position = Some(self.player);
        self.items.add_ground(self.player, batch.kind, batch.count);
        self.items.batches.insert(id, batch);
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
}

impl World<'_> {
    pub(in crate::world) fn packed_item_ids(&self) -> Result<std::collections::HashSet<u64>> {
        let mut ids = std::collections::HashSet::new();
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
                ensure!(
                    batch.count == 1 && batch.contents.is_none(),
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
        let parked = (self.active_zone() != zone).then(|| {
            let floor = self.zones.parked.get_mut(zone).expect("resident floor");
            &mut std::sync::Arc::make_mut(floor).ground
        });
        let (batches, stacks) = match parked {
            Some(floor) => (&mut floor.batches, &mut floor.stacks),
            None => (&mut self.items.batches, &mut self.items.ground),
        };
        for id in ids {
            let mut batch = self.items.cargo.remove(&id).expect("resident gear");
            batch.position = Some(position);
            super::Items::add_to_stacks(
                stacks.entry(position).or_default(),
                batch.kind,
                batch.count,
            );
            batches.insert(id, batch);
        }
    }
}
