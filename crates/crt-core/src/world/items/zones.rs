//! Active and parked maps share a single item id space. Ammunition and wear
//! refer to those ids, so moving between maps never requires re-equipping.

use std::collections::{BTreeMap, HashMap};

use anyhow::{ensure, Context, Result};

use super::{Batch, Item, Items};
use crate::Point;

#[derive(Clone, Debug)]
pub(in crate::world) struct Ground {
    pub(super) batches: BTreeMap<u64, Batch>,
    pub(super) stacks: HashMap<Point, Vec<(Item, u16)>>,
}

impl Items {
    /// A freshly generated map has only ground placements. Offset its id
    /// space once, including child liquids and all members of a batch.
    /// Keep totals global so later pickups in either map cannot overflow.
    pub(in crate::world) fn register_ground(&mut self, incoming: Self) -> Result<Ground> {
        let offset = self.last_id;
        let last = offset
            .checked_add(incoming.last_id)
            .context("item instance ids exhausted")?;
        let mut quantities = self.quantities.clone();
        for (kind, added) in incoming.quantities {
            ensure!(added.carried == 0, "a new zone must not have an inventory");
            let q = quantities.entry(kind).or_default();
            q.total = q
                .total
                .checked_add(added.total)
                .with_context(|| format!("too many {kind:?} items across zones"))?;
        }
        let batches = incoming
            .batches
            .into_iter()
            .map(|(first, mut batch)| {
                // Every id in this map is at most incoming.last_id, checked above.
                if let Some(liquid) = &mut batch.contents {
                    liquid.id += offset;
                }
                (first + offset, batch)
            })
            .collect();
        self.last_id = last;
        self.quantities = quantities;
        Ok(Ground {
            batches,
            stacks: incoming.ground,
        })
    }

    /// Keep all carried batches in the active index. The global id allocator,
    /// equipment, ammunition records and per-kind totals do not move.
    pub(in crate::world) fn change_ground(&mut self, next: Ground) -> Ground {
        let mut batches = std::mem::replace(&mut self.batches, next.batches);
        batches.retain(|&id, batch| {
            if batch.position.is_none() {
                self.batches.insert(id, *batch);
                false
            } else {
                true
            }
        });
        Ground {
            batches,
            stacks: std::mem::replace(&mut self.ground, next.stacks),
        }
    }
}

#[cfg(feature = "lua")]
impl Ground {
    pub(in crate::world) fn parked_kind(&self, id: u64) -> Option<Item> {
        let (&first, batch) = self.batches.range(..=id).next_back()?;
        (id - first < u64::from(batch.units())).then_some(batch.kind)
    }
}
