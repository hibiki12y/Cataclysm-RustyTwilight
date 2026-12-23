//! Move one physical item between squares and vehicle cargo without a
//! character in reach of either. The caller has checked reach and time.
use std::collections::HashMap;

use anyhow::{Context, Result};

use super::{has_flag, ItemDrop, World};
use crate::Point;

const MOST_ON_SQUARE: usize = 4096;

fn ensure_fleet(world: &World<'_>) -> Result<()> {
    anyhow::ensure!(world.vehicles_enabled(), "no fleet");
    Ok(())
}

/// Where an item lies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Spot {
    Ground(Point),
    Cargo { vehicle: u32, part: usize },
}

/// The cargo part on a square.
#[derive(Clone, Debug)]
pub(in crate::world) struct Hold {
    pub vehicle: u32,
    pub part: usize,
    pub working: bool,
    pub free_ml: u64,
    pub items: Vec<u64>,
}

/// Volume and number of items on the ground of every square, from one pass.
pub(in crate::world) struct Room(HashMap<Point, (u64, usize)>);

impl Room {
    /// Whether BN would choose this square for a stack of this volume.
    pub fn takes(&self, world: &World<'_>, at: Point, volume_ml: u64) -> bool {
        let Some(cell) = world.map().at(at) else {
            return false;
        };
        if has_flag(cell, "NOITEM") || has_flag(cell, "SEALED") {
            return false;
        }
        let (stored, count) = self.0.get(&at).copied().unwrap_or_default();
        if count >= MOST_ON_SQUARE {
            return false;
        }
        if let Some(hold) = world.hold_at(at) {
            return volume_ml <= hold.free_ml;
        }
        cell.furniture
            .unwrap_or(cell.terrain)
            .max_volume_ml
            .is_some_and(|max| volume_ml <= max.saturating_sub(stored))
    }
}

impl World<'_> {
    pub(in crate::world) fn room(&self) -> Room {
        let mut load: HashMap<Point, (u64, usize)> = HashMap::new();
        for item in self.instances() {
            if let Some(at) = item.position {
                let entry = load.entry(at).or_default();
                entry.0 = entry.0.saturating_add(self.dimensions(item).1);
                entry.1 += 1;
            }
        }
        Room(load)
    }

    pub(in crate::world) fn hold_at(&self, at: Point) -> Option<Hold> {
        let vehicle = self.vehicle_at(at)?;
        let id = vehicle.id;
        self.cargo_holds(id)
            .into_iter()
            .find(|hold| vehicle.position(vehicle.parts[hold.part].offset) == Some(at))
            .map(|hold| Hold {
                vehicle: id,
                part: hold.part,
                working: hold.working,
                free_ml: hold.capacity_ml.saturating_sub(hold.used_ml),
                items: hold.items,
            })
    }

    /// The cargo part that can take this item now.
    fn shelf_for(&self, id: u64, at: Point, volume_ml: u64) -> Option<Hold> {
        let hold = self.hold_at(at)?;
        let open_vessel = self
            .contents(id)
            .or_else(|| self.items.cargo.get(&id)?.contents);
        let spills = open_vessel.is_some()
            && self
                .instance(id)
                .or_else(|| self.cargo_item(id))
                .and_then(|item| self.item_definition(item.kind))
                .is_some_and(|def| !def.container.is_some_and(|c| c.seals));
        (hold.working
            && hold.free_ml >= volume_ml
            && !spills
            && !self.fuse_burning(id)
            && self.conjured_seconds(id).is_none())
        .then_some(hold)
    }

    fn unshelve(&mut self, id: u64, vehicle: u32) -> Result<()> {
        ensure_fleet(self)?;
        let v = self.vehicle_mut(vehicle);
        let index = v
            .cargo
            .iter()
            .position(|&other| other == id)
            .context("item not in the cargo")?;
        v.cargo.remove(index);
        v.cargo_parts.remove(index);
        Ok(())
    }

    fn push_shelf(&mut self, id: u64, hold: &Hold) {
        let v = self.vehicle_mut(hold.vehicle);
        v.cargo.push(id);
        v.cargo_parts.push(hold.part);
    }

    fn settle_at(&mut self, id: u64, to: Point) -> Option<u64> {
        match self.settle_overflowing(to, &[id], false) {
            ItemDrop::Placed { ids, .. } => ids.first().copied(),
            ItemDrop::Merged { into, .. } => Some(into),
            ItemDrop::Destroyed | ItemDrop::Refused => None,
        }
    }

    fn move_on_ground(&mut self, id: u64, to: Point) -> Option<u64> {
        let batch = self.items.isolate(id);
        let (kind, count) = (batch.kind, batch.count);
        let from = batch.position.replace(to).expect("item on the ground");
        self.items.remove_ground(from, kind, count);
        self.items.add_ground(to, kind, count);
        self.invalidate_visibility();
        self.settle_at(id, to)
    }

    /// Move one item or pack to a square, into its cargo part or onto its
    /// ground. Returns the id that now holds it, or None if it was lost as
    /// in BN.
    pub(in crate::world) fn relocate(
        &mut self,
        id: u64,
        from: Spot,
        to: Point,
    ) -> Result<Option<u64>> {
        match from {
            Spot::Ground(_) => {
                let item = self.instance(id).context("no item to move")?;
                let volume = self.dimensions(item).1;
                if let Some(hold) = self.shelf_for(id, to, volume) {
                    self.items.isolate(id);
                    self.shelve(id);
                    self.push_shelf(id, &hold);
                    self.invalidate_visibility();
                    return Ok(Some(id));
                }
                Ok(self.move_on_ground(id, to))
            }
            Spot::Cargo { vehicle, .. } => {
                let volume = self.cargo_size(id).context("no cargo to move")?;
                let shelf = self.shelf_for(id, to, volume);
                self.unshelve(id, vehicle)?;
                if let Some(hold) = shelf {
                    self.push_shelf(id, &hold);
                    return Ok(Some(id));
                }
                let zone = self.active_zone().to_owned();
                self.drop_stored_items(&zone, to, std::iter::once(id));
                self.invalidate_visibility();
                Ok(self.settle_at(id, to))
            }
        }
    }

    /// Put a carried item of the survivor on a square for free.
    pub(in crate::world) fn lay_down(&mut self, id: u64, at: Point) -> bool {
        let Some(count) = self.instance(id).map(|item| item.count) else {
            return false;
        };
        matches!(self.drop_item(id, count, at), crate::Outcome::Dropped(_))
    }

    /// Take `count` charges off a pack on the ground as a new pack on the
    /// same square.
    pub(in crate::world) fn divide_ground_pack(&mut self, id: u64, count: u16) -> Result<u64> {
        let have = self.pack_charges(id).context("not a pack")?;
        anyhow::ensure!(count > 0 && count < have, "impossible split");
        let new = self
            .items
            .last_id
            .checked_add(1)
            .context("too many items")?;
        let kind = self.items.isolate(id).kind;
        let at = self
            .items
            .isolate(id)
            .position
            .context("not on the ground")?;
        let batch = *self.items.isolate(id);
        self.items.last_id = new;
        self.items.native.divide(id, new);
        // A pack of bandages counts its charges in the batch itself.
        let units = if kind == super::Item::Bandage {
            self.items.isolate(id).count -= count;
            count
        } else {
            self.items.portions.insert(id, have - count);
            self.items.portions.insert(new, count);
            let quantity = self.items.quantities.entry(kind).or_default();
            quantity.total = quantity.total.saturating_add(1);
            self.items.add_ground(at, kind, 1);
            1
        };
        self.items.batches.insert(
            new,
            super::Batch {
                count: units,
                ..batch
            },
        );
        Ok(new)
    }
}
