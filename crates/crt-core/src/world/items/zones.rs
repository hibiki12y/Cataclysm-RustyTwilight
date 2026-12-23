//! Active and parked maps share a single item id space. Ammunition and wear
//! refer to those ids, so moving between maps never requires re-equipping.

use std::collections::{BTreeMap, HashMap};

use anyhow::{ensure, Context, Result};

use super::{Batch, Item, Items, World};
use crate::Point;

#[derive(Clone, Debug)]
pub(in crate::world) struct Ground {
    pub(super) batches: BTreeMap<u64, Batch>,
    pub(super) stacks: HashMap<Point, Vec<(Item, u32)>>,
}

impl Items {
    /// A freshly generated map has only ground placements. Offset its id
    /// space once, including child liquids and all members of a batch.
    /// Keep totals global so later pickups in either map cannot overflow.
    pub(in crate::world) fn register_ground(
        &mut self,
        incoming: Self,
        limit: u32,
    ) -> Result<Ground> {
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
                .filter(|&total| total <= limit)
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
        // Generated ammunition, magazines and factory parts belong to the
        // incoming ground ids and must be shifted exactly once with them.
        self.ammo.import_ground(incoming.ammo, offset);
        self.portions.extend(
            incoming
                .portions
                .into_iter()
                .map(|(id, n)| (id + offset, n)),
        );
        self.expiring_filters
            .extend(incoming.expiring_filters.into_iter().map(|id| id + offset));
        self.alterations.extend(
            incoming
                .alterations
                .into_iter()
                .map(|(id, a)| (id + offset, a)),
        );
        self.robot_items.extend(
            incoming
                .robot_items
                .into_iter()
                .map(|(id, state)| (id + offset, state)),
        );
        self.native.import_ground(incoming.native, offset);
        self.native_tags.extend(
            incoming
                .native_tags
                .into_iter()
                .map(|(id, tag)| (id + offset, tag)),
        );
        if let (Some(all), Some(files)) = (&mut self.analysis_files, incoming.analysis_files) {
            all.extend(files.into_iter().map(|(id, data)| (id + offset, data)));
        }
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

impl Ground {
    fn empty() -> Self {
        Self {
            batches: BTreeMap::new(),
            stacks: HashMap::new(),
        }
    }

    pub(in crate::world) fn parked_kind(&self, id: u64) -> Option<Item> {
        let (&first, batch) = self.batches.range(..=id).next_back()?;
        (id - first < u64::from(batch.units())).then_some(batch.kind)
    }
}

impl World<'_> {
    /// Allocate from the shared id space and move the new stack to its
    /// actual map before it can appear on the active ground. Each charge
    /// left by natural decay is a single unit, even for multi-serving food.
    pub(in crate::world) fn place_remains(
        &mut self,
        zone: &str,
        pos: Point,
        kind: Item,
        count: u16,
        age: u64,
    ) {
        // Totals across all maps have a limit (16 bits in an earlier game). As
        // with ordinary death loot, skip a pile that would pass it.
        let Ok(first) = self.insert_items(kind, count, Some(pos)) else {
            return;
        };
        if self.needs.is_some() {
            self.items
                .batches
                .get_mut(&first)
                .expect("new pile")
                .born_at -= i128::from(age) * i128::from(crate::MOVES_PER_TURN);
        }
        // Only the products themselves may move to ground. Factory gun
        // parts have their own later ids and stay installed on each gun.
        let units = if kind == Item::Bandage { 1 } else { count };
        let last = first + (u64::from(units) - 1);
        let singles = self
            .item_definition(kind)
            .is_some_and(|d| kind != Item::Bandage && d.count_by_charges && d.default_charges > 1);
        if singles {
            for id in first..=last {
                self.items.isolate(id);
                self.items.portions.insert(id, 1);
            }
        }
        if zone != self.active_zone() {
            self.send_to_zone(zone, first..=last);
        }
    }

    /// Move new items from this floor to the same squares of a parked map.
    /// Name every item of a pile, because piles move whole.
    pub(super) fn send_to_zone(&mut self, zone: &str, ids: impl IntoIterator<Item = u64>) {
        let floor = self.zones.parked.get_mut(zone).expect("visited zone");
        let ground = &mut std::sync::Arc::make_mut(floor).ground;
        for id in ids {
            // Only the first number of a pile finds it.
            let Some(batch) = self.items.batches.remove(&id) else {
                continue;
            };
            let pos = batch.position.expect("batch on the floor");
            self.items
                .remove_ground(pos, batch.kind, u32::from(batch.count));
            Items::add_to_stacks(
                ground.stacks.entry(pos).or_default(),
                batch.kind,
                u32::from(batch.count),
            );
            ground.batches.insert(id, batch);
        }
    }
}

/// The items of one floor, by id and by square.
type Piles<'g> = (
    &'g mut BTreeMap<u64, Batch>,
    &'g mut HashMap<Point, Vec<(Item, u32)>>,
);

impl World<'_> {
    /// Run `place` with a visited floor as the active map and ground, so that
    /// every rule of item placement holds there too.
    pub(in crate::world) fn on_floor<T>(
        &mut self,
        zone: &str,
        place: impl FnOnce(&mut Self) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        if zone == self.active_zone() {
            return place(self);
        }
        let mut floor = self.zones.parked.remove(zone).context("visited floor")?;
        let parked = std::sync::Arc::make_mut(&mut floor);
        std::mem::swap(&mut self.map, &mut parked.map);
        let ground = std::mem::replace(&mut parked.ground, Ground::empty());
        let active = self.items.change_ground(ground);
        let name = self.zones.active.replace(zone.to_owned());
        let result = place(self);
        self.zones.active = name;
        let parked = std::sync::Arc::make_mut(&mut floor);
        parked.ground = self.items.change_ground(active);
        std::mem::swap(&mut self.map, &mut parked.map);
        self.zones.parked.insert(zone.to_owned(), floor);
        result
    }

    /// Everything on a square falls to a square of another visited map. The
    /// items keep their ids, contents, age and wear.
    pub(in crate::world) fn drop_ground(
        &mut self,
        (from, at): (&str, Point),
        (to, landing): (&str, Point),
    ) {
        let mut fallen = Ground {
            batches: BTreeMap::new(),
            stacks: HashMap::new(),
        };
        let (batches, stacks) = self.ground_of(from);
        if stacks.remove(&at).is_none() {
            return;
        }
        batches.retain(|&id, batch| {
            let falls = batch.position == Some(at);
            if falls {
                fallen.batches.insert(id, *batch);
            }
            !falls
        });
        if to == self.active_zone() {
            self.resume_food_temperature(&mut fallen);
        }
        let (batches, stacks) = self.ground_of(to);
        for (id, mut batch) in fallen.batches {
            batch.position = Some(landing);
            let pile = stacks.entry(landing).or_default();
            Items::add_to_stacks(pile, batch.kind, u32::from(batch.count));
            batches.insert(id, batch);
        }
    }

    fn ground_of(&mut self, zone: &str) -> Piles<'_> {
        if zone == self.active_zone() {
            return (&mut self.items.batches, &mut self.items.ground);
        }
        let floor = self.zones.parked.get_mut(zone).expect("visited floor");
        let ground = &mut std::sync::Arc::make_mut(floor).ground;
        (&mut ground.batches, &mut ground.stacks)
    }
}

impl Ground {
    pub(in crate::world) fn has_object(&self, id: u64) -> bool {
        self.batches
            .range(..=id)
            .next_back()
            .is_some_and(|(&first, b)| id - first < u64::from(b.units()))
    }
}
