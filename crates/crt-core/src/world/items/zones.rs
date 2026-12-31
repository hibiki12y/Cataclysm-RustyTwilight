//! Active and parked maps share a single item id space. Ammunition and wear
//! refer to those ids, so moving between maps never requires re-equipping.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};

use super::{batch_index::BatchIndex, Batch, Item, Items, World};
use crate::Point;

/// Build per-kind batch sets once a tile exceeds this many distinct batches.
const BY_KIND_THRESHOLD: usize = 16;

/// Cached totals and sorted batch start ids for one ground square.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct GroundTile {
    pub(super) stacks: Vec<(Item, u32)>,
    pub(super) batches: BTreeSet<u64>,
    /// Lazy per-kind index maintained once `batches.len() > BY_KIND_THRESHOLD`.
    by_kind: Option<BTreeMap<Item, BTreeSet<u64>>>,
}

impl GroundTile {
    pub(super) fn from_parts(
        stacks: Vec<(Item, u32)>,
        batches: BTreeSet<u64>,
        index: &BatchIndex,
    ) -> Self {
        let mut tile = Self {
            stacks,
            batches,
            by_kind: None,
        };
        tile.ensure_by_kind(index);
        tile
    }

    pub(super) fn is_empty(&self) -> bool {
        self.stacks.is_empty() && self.batches.is_empty()
    }

    pub(super) fn add_stack(&mut self, item: Item, count: u32) {
        Items::add_to_stacks(&mut self.stacks, item, count);
    }

    pub(super) fn remove_stack(&mut self, item: Item, count: u32) {
        let index = self
            .stacks
            .binary_search_by_key(&item, |&(kind, _)| kind)
            .expect("ground stack");
        self.stacks[index].1 -= count;
        if self.stacks[index].1 == 0 {
            self.stacks.remove(index);
        }
    }

    pub(super) fn insert_id(&mut self, id: u64, item: Item) {
        self.batches.insert(id);
        if let Some(map) = &mut self.by_kind {
            map.entry(item).or_default().insert(id);
        }
    }

    pub(super) fn remove_id(&mut self, id: u64, item: Item) {
        self.batches.remove(&id);
        if let Some(map) = &mut self.by_kind {
            if let Some(ids) = map.get_mut(&item) {
                ids.remove(&id);
                if ids.is_empty() {
                    map.remove(&item);
                }
            }
        }
    }

    pub(super) fn ensure_by_kind(&mut self, batches: &BatchIndex) {
        if self.by_kind.is_none() && self.batches.len() > BY_KIND_THRESHOLD {
            let mut map: BTreeMap<Item, BTreeSet<u64>> = BTreeMap::new();
            for &id in &self.batches {
                let kind = batches[&id].kind;
                map.entry(kind).or_default().insert(id);
            }
            self.by_kind = Some(map);
        }
    }

    pub(super) fn batches_of(&self, item: Item) -> Option<&BTreeSet<u64>> {
        self.by_kind.as_ref().map(|map| {
            static EMPTY: BTreeSet<u64> = BTreeSet::new();
            map.get(&item).unwrap_or(&EMPTY)
        })
    }

    pub(super) fn total_of(&self, item: Item) -> u32 {
        self.stacks
            .binary_search_by_key(&item, |&(kind, _)| kind)
            .map_or(0, |index| self.stacks[index].1)
    }

    pub(super) fn insert_batch(&mut self, id: u64, item: Item, count: u32) {
        self.add_stack(item, count);
        self.insert_id(id, item);
    }

    pub(super) fn remove_batch(&mut self, id: u64, item: Item, count: u32) {
        self.remove_stack(item, count);
        self.remove_id(id, item);
    }
}

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct Ground {
    pub(super) batches: BatchIndex,
    pub(super) stacks: BTreeMap<Point, GroundTile>,
}

impl Ground {
    /// Occupied squares and their visible stack order on a parked map.
    pub(in crate::world) fn piles(&self) -> impl Iterator<Item = (Point, &[(Item, u32)])> {
        self.stacks
            .iter()
            .map(|(&p, tile)| (p, tile.stacks.as_slice()))
    }

    pub(in crate::world) fn stack(&self, p: Point) -> Option<&Vec<(Item, u32)>> {
        self.stacks.get(&p).map(|tile| &tile.stacks)
    }

    pub(super) fn insert_batch(&mut self, id: u64, batch: Batch) {
        let pos = batch.position.expect("ground batch position");
        let previous = self.batches.insert(id, batch);
        debug_assert!(previous.is_none(), "duplicate parked batch id {id}");
        let tile = self.stacks.entry(pos).or_default();
        tile.insert_batch(id, batch.kind, u32::from(batch.count));
        tile.ensure_by_kind(&self.batches);
    }

    pub(super) fn remove_batch(&mut self, id: u64) -> Option<Batch> {
        let batch = self.batches.remove(&id)?;
        let pos = batch.position.expect("ground batch position");
        let tile = self.stacks.get_mut(&pos).expect("parked stack");
        tile.remove_batch(id, batch.kind, u32::from(batch.count));
        if tile.is_empty() {
            self.stacks.remove(&pos);
        }
        Some(batch)
    }

    pub(super) fn isolate(&mut self, id: u64) -> Option<&mut Batch> {
        let (&first, &batch) = self.batches.range(..=id).next_back()?;
        let before = (id - first) as u16;
        if before >= batch.units() {
            return None;
        }
        if batch.units() > 1 {
            let after = batch.units() - before - 1;
            let segment = |count| Batch { count, ..batch };
            let mut tile = batch
                .position
                .map(|pos| self.stacks.entry(pos).or_default());
            if before > 0 {
                self.batches.insert(first, segment(before));
            } else if let Some(tile) = tile.as_deref_mut() {
                tile.remove_id(first, batch.kind);
            }
            if after > 0 {
                self.batches.insert(id + 1, segment(after));
                if let Some(tile) = tile.as_deref_mut() {
                    tile.insert_id(id + 1, batch.kind);
                }
            }
            self.batches.insert(id, segment(1));
            if let Some(tile) = tile {
                tile.insert_id(id, batch.kind);
                tile.ensure_by_kind(&self.batches);
            }
        }
        self.batches.get_mut(&id)
    }

    pub(in crate::world) fn has_single(&self, id: u64) -> bool {
        self.batches.get(&id).is_some_and(|b| b.units() == 1)
    }

    /// True if any parked ground batch satisfies `pred`.
    pub(in crate::world) fn has_ground_batch(&self, pred: impl Fn(&Batch) -> bool) -> bool {
        self.batches.values().any(pred)
    }

    /// Make each unit on the chosen squares a batch of its own, and name them.
    pub(in crate::world) fn set_apart_within(
        &mut self,
        inside: impl Fn(Point) -> bool,
    ) -> Vec<(u64, Item)> {
        let packs: Vec<_> = (self.batches.iter())
            .filter(|(_, b)| b.position.is_some_and(&inside))
            .map(|(&first, &b)| (first, b))
            .collect();
        let mut found = Vec::new();
        for (first, batch) in packs {
            let mut tile = batch
                .position
                .map(|pos| self.stacks.entry(pos).or_default());
            for id in first..first + u64::from(batch.units()) {
                if batch.units() > 1 {
                    self.batches.insert(id, Batch { count: 1, ..batch });
                    if let Some(tile) = tile.as_deref_mut() {
                        tile.insert_id(id, batch.kind);
                    }
                }
                found.push((id, batch.kind));
            }
            if let Some(tile) = tile {
                tile.ensure_by_kind(&self.batches);
            }
        }
        found
    }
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
        self.ammo.import_ground(incoming.ammo.into_inner(), offset);
        self.portions.extend(
            incoming
                .portions
                .into_inner()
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
        self.native
            .import_ground(incoming.native.into_inner(), offset);
        self.nested.extend(incoming.nested.shifted(offset));
        self.native_tags.extend(
            incoming
                .native_tags
                .into_iter()
                .map(|(id, tag)| (id + offset, tag)),
        );
        if let (Some(all), Some(files)) = (&mut self.analysis_files, incoming.analysis_files) {
            all.extend(files.into_iter().map(|(id, data)| (id + offset, data)));
        }
        self.pending_carriers
            .extend(incoming.pending_carriers.into_iter().map(|mut p| {
                p.instance += offset;
                p
            }));
        debug_assert!(
            incoming.carried.is_empty(),
            "a new zone must not have carried batches"
        );
        let stacks = incoming
            .ground
            .into_iter()
            .map(|(pos, tile)| {
                let batches = tile.batches.into_iter().map(|id| id + offset).collect();
                let by_kind = tile.by_kind.map(|map| {
                    map.into_iter()
                        .map(|(kind, ids)| (kind, ids.into_iter().map(|id| id + offset).collect()))
                        .collect()
                });
                (
                    pos,
                    GroundTile {
                        stacks: tile.stacks,
                        batches,
                        by_kind,
                    },
                )
            })
            .collect();
        self.last_id = last;
        self.quantities = quantities;
        let ground_id = self.next_ground_id();
        Ok(Ground {
            batches: BatchIndex::from_map(batches, ground_id),
            stacks,
        })
    }

    /// Keep all carried batches in the active index. The global id allocator,
    /// equipment, ammunition records and per-kind totals do not move.
    pub(in crate::world) fn change_ground(&mut self, next: Ground) -> Ground {
        let next_active_id = self.next_ground_id();
        let next_parked_id = self.next_ground_id();
        // Moving carried items between indices does not alter either floor's
        // ground batches; keep each floor's local `rev` while bumping `ground_id`.
        let active_rev = next.batches.revision().1;
        let parked_rev = self.batches.revision().1;
        let mut batches = std::mem::replace(&mut self.batches, next.batches);
        self.batches.stamp(next_active_id);
        for id in self.carried.ids() {
            let batch = batches.remove(&id).expect("carried batch");
            self.batches.insert(id, batch);
        }
        self.batches.restore_revision((next_active_id, active_rev));
        batches.restore_revision((next_parked_id, parked_rev));
        Ground {
            batches,
            stacks: std::mem::replace(&mut self.ground, next.stacks),
        }
    }
}

/// What was known about both floors before a short look at the other one.
pub(in crate::world) struct Visit {
    home: (u64, u64),
    sums: super::Sums,
    parked: (u64, u64),
    during: (u64, u64),
}

impl Items {
    /// [`Items::change_ground`] for an operation that comes back at once.
    pub(in crate::world) fn visit_ground(&mut self, next: Ground) -> (Ground, Visit) {
        let home = self.batches.revision();
        let parked = next.batches.revision();
        let sums = std::mem::take(&mut self.sums);
        let ground = self.change_ground(next);
        let during = self.batches.revision();
        let visit = Visit {
            home,
            sums,
            parked,
            during,
        };
        (ground, visit)
    }

    /// Come back. After a visit that changed no item both floors keep their
    /// revisions, so nothing about them is counted again.
    pub(in crate::world) fn leave_ground(&mut self, home: Ground, visit: Visit) -> Ground {
        let same = self.batches.revision() == visit.during;
        let mut parked = self.change_ground(home);
        if same {
            self.batches.restore_revision(visit.home);
            self.sums = visit.sums;
            parked.batches.restore_revision(visit.parked);
        }
        parked
    }
}

impl Ground {
    pub(in crate::world) fn empty() -> Self {
        Self {
            batches: BatchIndex::default(),
            stacks: BTreeMap::new(),
        }
    }

    pub(in crate::world) fn is_empty(&self) -> bool {
        self.batches.is_empty() && self.stacks.is_empty()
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
            let Some(batch) = self.items.remove_batch(id) else {
                continue;
            };
            ground.insert_batch(id, batch);
        }
    }
}

/// The items of one floor, by id and by square.
type Piles<'g> = (&'g mut BatchIndex, &'g mut BTreeMap<Point, GroundTile>);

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
        let mut fallen = Ground::empty();
        let (batches, stacks) = self.ground_of(from);
        let Some(tile) = stacks.remove(&at) else {
            return;
        };
        for id in tile.batches {
            let batch = batches.remove(&id).expect("indexed ground batch");
            fallen.batches.insert(id, batch);
        }
        if to == self.active_zone() {
            self.resume_food_temperature(&mut fallen);
        }
        let (batches, stacks) = self.ground_of(to);
        let dest = stacks.entry(landing).or_default();
        for (id, mut batch) in fallen.batches {
            batch.position = Some(landing);
            dest.insert_batch(id, batch.kind, u32::from(batch.count));
            batches.insert(id, batch);
        }
    }

    /// Everything on two squares changes places. The squares can lie in
    /// different visited areas.
    pub(in crate::world) fn swap_ground(&mut self, a: (&str, Point), b: (&str, Point)) {
        if a.0 == b.0 && a.0 == self.active_zone() {
            self.swap_ground_items(a.1, b.1);
            return;
        }
        let [first, second] = [a, b].map(|(zone, at)| {
            let (batches, stacks) = self.ground_of(zone);
            let mut lifted = Ground::empty();
            for id in stacks
                .remove(&at)
                .map(|tile| tile.batches)
                .into_iter()
                .flatten()
            {
                let batch = batches.remove(&id).expect("indexed ground batch");
                lifted.batches.insert(id, batch);
            }
            lifted
        });
        for (mut lifted, (zone, at)) in [(first, b), (second, a)] {
            if lifted.batches.is_empty() {
                continue;
            }
            if zone == self.active_zone() {
                self.resume_food_temperature(&mut lifted);
            }
            let (batches, stacks) = self.ground_of(zone);
            let tile = stacks.entry(at).or_default();
            for (id, mut batch) in lifted.batches {
                batch.position = Some(at);
                tile.insert_batch(id, batch.kind, u32::from(batch.count));
                batches.insert(id, batch);
            }
        }
        self.invalidate_visibility();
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
    #[cfg(test)]
    pub(super) fn assert_partition(&self) {
        let mut seen = BTreeSet::new();
        for (&pos, tile) in &self.stacks {
            assert!(!tile.is_empty(), "empty parked ground tile at {pos:?}");
            let mut expected = Vec::new();
            for &id in &tile.batches {
                let batch = self.batches.get(&id).expect("parked ground batch exists");
                assert_eq!(batch.position, Some(pos), "parked batch {id} mismatch");
                assert!(seen.insert(id), "duplicate parked batch {id}");
                Items::add_to_stacks(&mut expected, batch.kind, u32::from(batch.count));
            }
            assert_eq!(tile.stacks, expected, "parked stacks mismatch at {pos:?}");
            if let Some(by_kind) = &tile.by_kind {
                let mut rebuilt: BTreeMap<Item, BTreeSet<u64>> = BTreeMap::new();
                for &id in &tile.batches {
                    rebuilt
                        .entry(self.batches[&id].kind)
                        .or_default()
                        .insert(id);
                }
                assert_eq!(by_kind, &rebuilt, "by_kind mismatch at {pos:?}");
            }
        }
        assert_eq!(seen.len(), self.batches.len(), "parked partition missed");
    }

    pub(in crate::world) fn has_object(&self, id: u64) -> bool {
        self.batches
            .range(..=id)
            .next_back()
            .is_some_and(|(&first, b)| id - first < u64::from(b.units()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::{json, Value};

    const HERE: Point = Point { x: 1, y: 0 };
    const EAST: Point = Point { x: 2, y: 0 };
    const FAR: Point = Point { x: 3, y: 0 };

    fn floor<'a>(data: &'a Catalog, fill: &str) -> World<'a> {
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":fill})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w
    }

    fn game() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let mut w = floor(data, "t_floor");
        w.set_survivor(Survivor::new(data)).unwrap();
        w
    }

    /// Load the save into a fresh game and check that it writes the same.
    fn reload(w: &World) {
        let data = crate::catalog::checkout::data();
        let saved = w.snapshot().unwrap();
        let mut fresh = game();
        if w.water_sources_enabled() {
            fresh = with_water(fresh);
        }
        fresh
            .restore_snapshot(&saved, |_| Ok(floor(data, "t_floor")))
            .unwrap();
        assert_eq!(
            serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
            serde_json::to_value(saved).unwrap()
        );
    }

    fn with_water(mut w: World<'static>) -> World<'static> {
        w.enable_needs().unwrap();
        w.seed_combat(42);
        w.enable_settlement(crate::Calendar::default()).unwrap();
        w.enable_environment(crate::Calendar::default(), 42)
            .unwrap();
        w.enable_food_temperature().unwrap();
        w.enable_water_sources(42).unwrap();
        w
    }

    fn put(w: &mut World, at: Point, id: &str) -> u64 {
        w.place_single_by_id(at, id).unwrap()
    }

    fn pour(w: &mut World, bottle: u64, charges: u16) -> u64 {
        pour_of(w, "water_clean", bottle, charges)
    }

    fn pour_of(w: &mut World, liquid: &str, bottle: u64, charges: u16) -> u64 {
        let water = w.map.catalog().item_kind(liquid).unwrap();
        w.place_liquid(bottle, water, charges).unwrap()
    }

    /// Move a floor item below `parent` as a restored save would, without the
    /// time and the rules of a player action.
    fn nest(w: &mut World, child: u64, parent: u64) {
        w.items.isolate(child);
        let mut batch = w.items.remove_batch(child).unwrap();
        batch.position = None;
        w.items.nested.insert(parent, child, batch);
    }

    fn total(w: &World, id: &str) -> u32 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.items.quantities.get(&kind).map_or(0, |q| q.total)
    }

    /// Everything below `id`, with its parent, in the order of the list.
    fn tree(w: &World, id: u64) -> Vec<(u64, u64, String)> {
        w.nested(id)
            .map(|n| (n.id, n.parent, w.item_id(n.kind).to_owned()))
            .collect()
    }

    fn row(id: u64, parent: u64, kind: &str) -> (u64, u64, String) {
        (id, parent, kind.to_owned())
    }

    /// The items of a new zone get ids above those in use. A sack with a
    /// hammer, a zipper bag around a screwdriver and a bottle of water has to
    /// arrive with every child, parent link, liquid id, label and opened pack
    /// shifted by the same number, beside the tree that was already there.
    #[test]
    fn a_new_zone_shifts_nested_ids_and_parents() {
        let data = crate::catalog::checkout::data();
        let mut w = game();
        let stone = put(&mut w, EAST, "rock");
        let old_sack = put(&mut w, EAST, "bag_canvas");
        let old_hammer = put(&mut w, EAST, "hammer");
        nest(&mut w, old_hammer, old_sack);
        assert_eq!([stone, old_sack, old_hammer], [1, 2, 3]);

        let mut new = floor(data, "t_floor");
        let ids = [
            "bag_canvas",
            "hammer",
            "bag_zipper",
            "aspirin",
            "bottle_plastic",
        ]
        .map(|id| put(&mut new, EAST, id));
        let [sack, hammer, zipper, pills, bottle] = ids;
        assert_eq!(pour(&mut new, bottle, 2), 6);
        new.update_item_state(hammer, |s| {
            s.vars.insert("item_label".into(), "Ada".into());
        })
        .unwrap();
        new.items.portions.insert(pills, 7);
        nest(&mut new, pills, zipper);
        for child in [hammer, zipper, bottle] {
            nest(&mut new, child, sack);
        }
        w.enter_zone("forest", Some(new)).unwrap();

        assert_eq!(
            tree(&w, 4),
            [
                row(5, 4, "hammer"),
                row(6, 4, "bag_zipper"),
                row(7, 6, "aspirin"),
                row(8, 4, "bottle_plastic"),
            ]
        );
        assert_eq!(w.items.last_id, 9);
        assert_eq!(w.items.nested.get(8).unwrap().contents.unwrap().id, 9);
        assert!(w.items.native.same(5, 5) && w.items.portions.get(&7) == Some(&7));
        reload(&w);
        let label = w.item_state(5).and_then(|s| s.vars.get("item_label"));
        assert_eq!(label.map(String::as_str), Some("Ada"));
        assert_eq!(total(&w, "hammer"), 2);
        // The sack of the old zone keeps its ids on its parked floor.
        assert_eq!(tree(&w, old_sack), [row(3, 2, "hammer")]);
    }

    /// A save from an import can hold poisoned raw water in a bottle inside a
    /// sack. The check of an imported world against its original must see it,
    /// and the save must load.
    #[test]
    fn poisoned_water_in_a_sack_is_still_known() {
        let mut w = with_water(game());
        let sack = put(&mut w, EAST, "bag_canvas");
        let bottle = put(&mut w, EAST, "bottle_plastic");
        let water = pour_of(&mut w, "water", bottle, 1);
        w.items.isolate(bottle).contents.as_mut().unwrap().poison = 2;
        nest(&mut w, bottle, sack);
        let found = w.contaminated_vessels();
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), [bottle]);
        assert_eq!(found[&bottle].id, water);
        reload(&w);
    }

    /// A saved record that names an item (a repair, an issued data card) asks
    /// for its type wherever it is. Look one item up as it moves from the
    /// pocket to a floor, a container, another container, vehicle cargo and a
    /// parked floor, and after it is gone.
    #[test]
    fn an_item_is_found_wherever_it_is() {
        let mut w = game();
        let hammer = put(&mut w, EAST, "hammer");
        let kind = w.instance(hammer).unwrap().kind;
        let check = |w: &World| {
            assert_eq!(w.kind_anywhere(hammer), Some(kind));
        };
        check(&w);
        let zipper = put(&mut w, EAST, "bag_zipper");
        let sack = put(&mut w, EAST, "bag_canvas");
        nest(&mut w, hammer, zipper);
        check(&w);
        nest(&mut w, zipper, sack);
        check(&w);
        w.store_cargo(sack).unwrap();
        check(&w);
        w.drop_stored_items("valley", HERE, std::iter::once(sack));
        let data = crate::catalog::checkout::data();
        w.enter_zone("forest", Some(floor(data, "t_floor")))
            .unwrap();
        check(&w);
        w.enter_zone("valley", None).unwrap();
        w.dismiss_item(sack);
        assert_eq!(w.kind_anywhere(hammer), None);
    }

    /// When a floor falls, the sacks on a square go to the landing square
    /// with everything inside, between two maps in either direction or on the
    /// same one. Ids, ages and rot corrections of nested food do not change.
    #[test]
    fn a_falling_floor_takes_the_contents_along() {
        for case in 0..3 {
            let data = crate::catalog::checkout::data();
            let mut w = game();
            w.enter_zone("below", Some(floor(data, "t_floor"))).unwrap();
            w.enter_zone("valley", None).unwrap();
            let sack = put(&mut w, EAST, "bag_canvas");
            let meat = put(&mut w, EAST, "meat_cooked");
            let empty = put(&mut w, EAST, "bag_canvas");
            nest(&mut w, meat, sack);
            {
                let batch = w.items.nested.get_mut(meat).unwrap();
                (batch.born_at, batch.rot_delta) = (-600, 12);
            }
            let (from, to) = match case {
                0 => ("valley", "valley"),
                1 => ("valley", "below"),
                _ => ("below", "valley"),
            };
            if case == 2 {
                w.send_to_zone("below", [sack, empty]);
            }
            w.drop_ground((from, EAST), (to, FAR));
            let (batches, _) = w.ground_of(to);
            for id in [sack, empty] {
                assert_eq!(batches[&id].position, Some(FAR), "{case}");
            }
            assert_eq!(tree(&w, sack), [row(meat, sack, "meat_cooked")]);
            let batch = w.items.nested.get(meat).unwrap();
            assert_eq!((batch.born_at, batch.rot_delta), (-600, 12), "{case}");
        }
    }

    /// BN moves an item off a door square as a whole, or breaks glass with
    /// its contents at one in two (game::forced_door_closing). A jar with a
    /// hammer weighs 365 + 566 g; the hammer never lies loose. A rigid box of
    /// cardboard never breaks.
    #[test]
    fn a_closing_gate_moves_a_container_or_ends_it_with_its_contents() {
        let mut ends = [0, 0];
        for seed in 1..=64 {
            for (container, glass) in [("jar_3l_glass", true), ("box_small", false)] {
                let mut w = game();
                w.seed_combat(42);
                w.enable_settlement(crate::Calendar::default()).unwrap();
                w.settlement.as_mut().unwrap().rolls = crate::random::Random(seed);
                let jar = put(&mut w, EAST, container);
                let hammer = put(&mut w, EAST, "hammer");
                nest(&mut w, hammer, jar);
                w.clear_gate_items(EAST, FAR);
                assert_eq!(total(&w, container), total(&w, "hammer"));
                if let Some(it) = w.instance(jar) {
                    assert_eq!(it.position, Some(FAR));
                    assert_eq!(tree(&w, jar), [row(hammer, jar, "hammer")]);
                    if glass {
                        assert_eq!(w.dimensions(it).0, 931_000);
                        ends[0] += 1;
                    }
                } else {
                    assert!(glass && w.kind_anywhere(hammer).is_none(), "{seed}");
                    ends[1] += 1;
                }
                assert!(w
                    .items
                    .batches
                    .values()
                    .all(|b| b.kind != kind_of(&w, "hammer")));
            }
        }
        assert!(ends[0] > 0 && ends[1] > 0, "{ends:?}");
    }

    fn kind_of(w: &World, id: &str) -> Item {
        w.map.catalog().item_kind(id).unwrap()
    }

    /// BN drops what is in the hand for no moves, whatever is inside it. A
    /// sack has no weapon values in CRT, so put it into the hand directly.
    #[test]
    fn a_sack_leaves_the_hand_at_once_with_its_contents() {
        let mut w = game();
        let data = crate::catalog::checkout::data();
        let kind = data.item_kind("bag_canvas").unwrap();
        let sack = w.give_starting_item(kind).unwrap();
        let hammer = put(&mut w, EAST, "hammer");
        nest(&mut w, hammer, sack);
        w.items.equip_weapon(Some(sack));
        assert_eq!(w.drop_cost(sack, 1).unwrap(), 0);
        let outcome = w.drop_item(sack, 1, EAST);
        assert!(matches!(outcome, crate::Outcome::Dropped(_)), "{outcome:?}");
        assert_eq!(tree(&w, sack), [row(hammer, sack, "hammer")]);
    }

    /// Floor capacity counts the whole volume of a sack and its contents as
    /// one item (BN map::add_item_or_charges). On a square of 1500 ml an empty
    /// sack of 1000 ml stays and one of 1900 ml goes east whole. Where no
    /// square takes it, sack and contents are gone.
    #[test]
    fn an_overflowing_sack_moves_or_ends_whole() {
        let item = |id: &str, volume: &str| {
            json!({"type":"CONTAINER","id":id,"weight":"1 g","volume":volume,
                "contains":"15 L","seals":true,"rigid":false})
        };
        let data = Catalog::from_json(
            &Value::Array(vec![
                json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2}),
                json!({"type":"terrain","id":"small","copy-from":"floor","max_volume":"1500 ml"}),
                json!({"type":"terrain","id":"void","copy-from":"floor","flags":["NOITEM"]}),
                item("sack", "1000 ml"),
                json!({"type":"GENERIC","id":"log","weight":"1 g","volume":"900 ml"}),
            ])
            .to_string(),
        )
        .unwrap();
        for open in [true, false] {
            let rest = if open { "floor" } else { "void" };
            let spec: MapSpec = serde_json::from_value(json!({
                "rows":["s.."], "fill_ter":rest, "terrain":{"s":"small"}
            }))
            .unwrap();
            let start = Point { x: 0, y: 0 };
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 2, y: 0 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            let empty = put(&mut w, start, "sack");
            assert!(matches!(
                w.settle_overflowing(start, &[empty], false),
                super::super::ItemDrop::Placed { at, .. } if at == start
            ));
            w.dismiss_item(empty);
            let full = put(&mut w, start, "sack");
            let log = put(&mut w, start, "log");
            nest(&mut w, log, full);
            let fate = w.settle_overflowing(start, &[full], false);
            if open {
                let east = Point { x: 1, y: 0 };
                assert_eq!(w.instance(full).unwrap().position, Some(east));
                assert_eq!(tree(&w, full), [row(log, full, "log")]);
                assert_eq!(w.items_at(east).iter().map(|s| s.1).sum::<u32>(), 1);
            } else {
                assert_eq!(fate, super::super::ItemDrop::Refused);
                assert!(w.instance(full).is_none() && w.items.nested.is_empty());
                assert_eq!([total(&w, "sack"), total(&w, "log")], [0, 0]);
            }
        }
    }

    /// BN counts a mission item on every level (mission::is_complete) and
    /// gives back the contents of a container that it takes (remove_ammo).
    /// A filled box is handed in and its screwdriver stays with the survivor;
    /// a hammer and water inside a sack count; the sack stays.
    #[test]
    fn a_hand_in_takes_items_at_every_level_and_returns_contents() {
        let mut w = game();
        let filled = put(&mut w, EAST, "box_small");
        let driver = put(&mut w, EAST, "screwdriver");
        nest(&mut w, driver, filled);
        assert!(w.can_hand_in_object("box_small"));
        w.hand_in("box_small", 1).unwrap();
        assert!(w.instance(filled).is_none());
        let back = w.instance(driver).expect("given back");
        assert_eq!(back.position, None);
        assert_eq!(total(&w, "screwdriver"), 1);
        reload(&w);

        let sack = put(&mut w, EAST, "bag_canvas");
        let hammer = put(&mut w, EAST, "hammer");
        let bottle = put(&mut w, EAST, "bottle_plastic");
        pour(&mut w, bottle, 2);
        nest(&mut w, hammer, sack);
        nest(&mut w, bottle, sack);
        assert!(w.can_hand_in_object("hammer"));
        w.hand_in("hammer", 1).unwrap();
        w.hand_in("water_clean", 2).unwrap();
        assert!(w.kind_anywhere(hammer).is_none() && total(&w, "hammer") == 0);
        assert!(w.items.nested.get(bottle).unwrap().contents.is_none());
        assert_eq!(tree(&w, sack), [row(bottle, sack, "bottle_plastic")]);
        reload(&w);
    }

    /// A box in a box of the wanted type: the inner one goes first, and the
    /// outer one only when a second is asked, with nothing lost either way.
    #[test]
    fn a_hand_in_spends_the_inner_item_first() {
        let mut w = game();
        let outer = put(&mut w, EAST, "box_medium");
        let inner = put(&mut w, EAST, "box_small");
        let loose = put(&mut w, EAST, "box_small");
        nest(&mut w, inner, outer);
        w.hand_in("box_small", 1).unwrap();
        assert!(w.instance(loose).is_some() && w.kind_anywhere(inner).is_none());
        assert!(tree(&w, outer).is_empty());
        reload(&w);
    }

    /// A campaign from before the rule hands in only outer, empty items.
    #[test]
    fn an_earlier_campaign_hands_in_nothing_that_is_inside() {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.enable_wave(Wave::of_release("0.209.0").unwrap()).unwrap();
        let sack = put(&mut w, EAST, "bag_canvas");
        let hammer = put(&mut w, EAST, "hammer");
        nest(&mut w, hammer, sack);
        assert!(!w.can_hand_in_object("hammer"));
        assert!(!w.can_hand_in_object("bag_canvas"));
    }

    /// BN spills the solids of a bucket that is picked up (item::on_pickup)
    /// or put into a vehicle (vehicle::add_item). Only a save from an import
    /// can hold such a bucket.
    #[test]
    fn a_bucket_spills_when_it_is_picked_up_or_loaded() {
        for load in [false, true] {
            let mut w = game();
            let bucket = put(&mut w, EAST, "bucket");
            let hammer = put(&mut w, EAST, "hammer");
            nest(&mut w, hammer, bucket);
            if load {
                w.store_cargo(bucket).unwrap();
                assert!(w.cargo_item(bucket).is_some());
            } else {
                let outcome = w.apply(crate::Action::Pickup(bucket));
                assert!(
                    matches!(outcome, crate::Outcome::PickedUp(_)),
                    "{outcome:?}"
                );
            }
            assert!(tree(&w, bucket).is_empty());
            assert!(w.instance(hammer).unwrap().position.is_some(), "{load}");
        }
    }

    /// What: a look at another floor keeps the revisions of both floors, and a
    /// change there gives new ones.
    /// Why: sums and food are counted again for each new revision. An old
    /// revision after a change would leave them wrong.
    /// How: read the other floor, then put a rock down there, then change the
    /// bag from there, and compare the revisions and the load each time.
    #[test]
    fn a_look_at_another_floor_counts_nothing_again() {
        let data = crate::catalog::checkout::data();
        let mut w = game();
        w.enter_zone("below", Some(floor(data, "t_floor"))).unwrap();
        w.enter_zone("valley", None).unwrap();
        put(&mut w, EAST, "rock");
        let rag = w
            .give_starting_item(data.item_kind("rag").unwrap())
            .unwrap();
        let known = |w: &World| {
            let parked = &w.zones.parked["below"].ground.batches;
            (w.items.batches.revision(), parked.revision())
        };
        let load = w.load().weight_mg;
        let before = known(&w);
        let far = w.with_parked_area("below", |w| (w.square_sum(EAST).units, w.load().weight_mg));
        assert_eq!(far, Some((0, load)));
        assert_eq!(known(&w), before);
        assert_eq!((w.square_sum(EAST).units, w.load().weight_mg), (1, load));

        w.with_parked_area("below", |w| put(w, EAST, "rock"))
            .unwrap();
        let changed = known(&w);
        assert!(changed.0 != before.0 && changed.1 != before.1);
        let far = w.with_parked_area("below", |w| w.square_sum(EAST).units);
        assert_eq!(far, Some(1));

        w.with_parked_area("below", |w| w.put_unit(rag, Some(EAST)));
        assert!(w.load().weight_mg < load);
        assert!(known(&w).0 != changed.0 && known(&w).1 != changed.1);
        w.items.assert_partition();
    }

    /// Check that `carried` and `GroundTile::batches` partition
    /// `items.batches`, that parked floors satisfy the same invariant, and that
    /// `ground_instances_at(p)` yields the exact ascending-id sequence of
    /// `instances().filter(|i| i.position == Some(p))` across batch splits,
    /// moves, partial `take_at`, nesting, cross-floor transfers, `eject_tool_cell`,
    /// `destroy_burnt_item`, and save/restore.
    #[test]
    fn ground_index_partitions_batches_and_matches_instances() {
        let assert_parity = |w: &World| {
            w.items.assert_partition();
            for z in w.zones.parked.values() {
                z.ground.assert_partition();
            }
            for p in [HERE, EAST, FAR] {
                let indexed: Vec<_> = w.ground_instances_at(p).collect();
                let scanned: Vec<_> = w.instances().filter(|i| i.position == Some(p)).collect();
                assert_eq!(indexed, scanned, "parity mismatch at {p:?}");
                let mut batch_ids: Vec<_> = w.ground_batches_at(p).collect();
                let mut sorted = batch_ids.clone();
                sorted.sort_unstable();
                assert_eq!(batch_ids, sorted, "unsorted batches at {p:?}");
                batch_ids.dedup();
                assert_eq!(batch_ids.len(), sorted.len(), "duplicate batch at {p:?}");
            }
        };

        let data = crate::catalog::checkout::data();
        let mut w = game();
        w.enter_zone("below", Some(floor(data, "t_floor"))).unwrap();
        w.enter_zone("valley", None).unwrap();
        let rock = data.item_kind("rock").unwrap();
        let hammer = data.item_kind("hammer").unwrap();
        let first_rocks = w.insert_items(rock, 4, Some(EAST)).unwrap();
        let far_rocks = w.insert_items(rock, 3, Some(FAR)).unwrap();
        let carried = w.give_starting_item(hammer).unwrap();
        assert_parity(&w);

        // Isolate middle unit of a ground batch and move it to HERE.
        let mid_rock = first_rocks + 1;
        w.items.isolate(mid_rock);
        assert!(w.move_blast_item(mid_rock, HERE));
        assert_parity(&w);

        // Partial take_at leaving one kind and one foreign id on EAST.
        let kept_hammer = put(&mut w, EAST, "hammer");
        let leave_rock = first_rocks + 2;
        let theirs: BTreeSet<u64> = [leave_rock].into_iter().collect();
        let (_, taken_ids) = w.items.take_at(EAST, |k| k == hammer, &theirs);
        assert!(taken_ids.contains(&first_rocks));
        assert!(!taken_ids.contains(&kept_hammer));
        assert!(!taken_ids.contains(&leave_rock));
        assert_parity(&w);

        // Nest and unnest a carried item onto a floor bag.
        let bag = put(&mut w, EAST, "bag_canvas");
        w.nest(carried, bag);
        assert_parity(&w);
        w.unwrap_item(carried, FAR);
        assert_parity(&w);

        // Cross-floor send_to_zone, set_apart_within, on_floor, drop_ground.
        w.on_floor("below", |w| {
            let _ = w.insert_items(rock, 2, Some(EAST))?;
            Ok(())
        })
        .unwrap();
        w.send_to_zone("below", far_rocks..=far_rocks);
        assert_parity(&w);
        let floor_mut = std::sync::Arc::make_mut(w.zones.parked.get_mut("below").unwrap());
        let split = floor_mut.ground.set_apart_within(|p| p == EAST);
        assert_eq!(split.len(), 2);
        assert_parity(&w);
        w.drop_ground(("below", EAST), ("valley", HERE));
        assert_parity(&w);

        // Consume the single moved rock on HERE until tile shrinks; keep parity.
        w.items.consume_one(mid_rock);
        assert_parity(&w);

        // Exercise the two approved helper sites: eject_tool_cell and destroy_burnt_item.
        let flash = put(&mut w, EAST, "flashlight");
        let cell = data.item_kind("light_battery_cell").unwrap();
        let cell_id = w.give_starting_item(cell).unwrap();
        w.install_magazine(flash, cell_id);
        w.eject_tool_cell(flash);
        assert!(w.ground_instances_at(EAST).any(|it| it.id == cell_id));
        assert_parity(&w);

        let flash2 = put(&mut w, FAR, "flashlight");
        let cell2 = w.give_starting_item(cell).unwrap();
        w.install_magazine(flash2, cell2);
        w.destroy_burnt_item(flash2, FAR);
        assert!(w.ground_instances_at(FAR).any(|it| it.id == cell2));
        assert_parity(&w);

        // Snapshot round-trip keeps exact JSON and partition.
        let saved = w.snapshot().unwrap();
        let mut fresh = game();
        fresh
            .restore_snapshot(&saved, |_| Ok(floor(data, "t_floor")))
            .unwrap();
        assert_parity(&fresh);
        assert_eq!(
            serde_json::to_value(fresh.snapshot().unwrap()).unwrap(),
            serde_json::to_value(saved).unwrap()
        );
    }
}
