//! The item of a set fish trap, on this floor or on a parked one. Its bait is
//! the charge of the item.

use super::{Batch, World};
use crate::{Item, Point};
use std::collections::BTreeMap;

impl World<'_> {
    fn floor_batches(&self, zone: &str) -> Option<&BTreeMap<u64, Batch>> {
        if self.active_zone() == zone {
            Some(&self.items.batches)
        } else {
            Some(&self.zones.parked.get(zone)?.ground.batches)
        }
    }

    /// The kind and the charges of the item `id`, if it lies at `at` on the
    /// floor of `zone`.
    pub(in crate::world) fn floor_tool(
        &self,
        zone: &str,
        id: u64,
        at: Point,
    ) -> Option<(Item, u32)> {
        let (&first, batch) = self.floor_batches(zone)?.range(..=id).next_back()?;
        if id - first >= u64::from(batch.units()) || batch.position != Some(at) {
            return None;
        }
        let def = self.item_definition(batch.kind)?;
        let stored = batch
            .stored_charges
            .unwrap_or(def.tool_initial.min(def.tool_capacity));
        Some((batch.kind, stored))
    }

    /// Give the carried item `id` a batch of its own, so that it keeps its id
    /// when it is put down.
    pub(in crate::world) fn isolate_item(&mut self, id: u64) {
        self.items.isolate(id);
    }

    /// Set the charges of the one item `id` that lies on the floor of `zone`.
    pub(in crate::world) fn set_floor_charges(&mut self, zone: &str, id: u64, charges: u32) {
        if self.active_zone() == zone {
            self.items.isolate(id).stored_charges = Some(charges);
            return;
        }
        let Some(floor) = self.zones.parked.get_mut(zone) else {
            return;
        };
        let batches = &mut std::sync::Arc::make_mut(floor).ground.batches;
        let Some((&first, &batch)) = batches.range(..=id).next_back() else {
            return;
        };
        // As `Items::isolate`, so that the other items of the stack keep theirs.
        let before = (id - first) as u16;
        if before >= batch.units() {
            return;
        }
        let after = batch.units() - before - 1;
        let segment = |count| Batch { count, ..batch };
        if batch.units() > 1 {
            if before > 0 {
                batches.insert(first, segment(before));
            }
            if after > 0 {
                batches.insert(id + 1, segment(after));
            }
            batches.insert(id, segment(1));
        }
        batches.get_mut(&id).expect("isolated item").stored_charges = Some(charges);
    }
}
