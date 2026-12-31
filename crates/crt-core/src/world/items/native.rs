//! The state of one physical item that no other table holds.
//!
//! A record belongs to a physical id, never to a kind or to a stack. Its
//! owner is a batch of one unit, so the record follows the id to another
//! square, zone, vehicle or gun without being touched. Only four events
//! change the table:
//!
//! - an import or a rule writes a record ([`World::update_item_state`]),
//! - a pack is divided, and both parts keep the state like in item::split,
//! - a new zone moves its ids into the shared id space,
//! - the item is consumed, and its record goes with it.
//!
//! Packs with different records do not merge, as in item::stacks_with.

mod labels;
mod taint;
pub(in crate::world) use taint::{inherited, serving_poison};
pub use taint::{Marks, TaintTags};
mod timers;
mod wear;
pub(in crate::world) use wear::{split_wear, wear_fits};

use super::{super::FADED_LIMIT, World};
use crate::{
    character::{DropToken, NativeItemState, StartingItem, UnfinishedCraft},
    Item, Point, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const SECOND: u64 = MOVES_PER_TURN as u64;

/// Records are shared until one changes, because every preview clones the
/// world and divided packs start with the same state. Side sets track active
/// per-second entries so ticks skip passive items.
#[derive(Clone, Debug, Default)]
pub(in crate::world) struct NativeStates {
    entries: BTreeMap<u64, Arc<NativeItemState>>,
    running: BTreeSet<u64>,
    cuffed: BTreeSet<u64>,
    counters: BTreeSet<u64>,
    conjured: BTreeSet<u64>,
    lit: BTreeSet<u64>,
    /// A toggle or a mod makes these draw from a UPS.
    ups: BTreeSet<u64>,
}

impl NativeStates {
    fn sync_sets(&mut self, id: u64, state: &NativeItemState) {
        if state.running.is_some() {
            self.running.insert(id);
        } else {
            self.running.remove(&id);
        }
        if state.cuffs.is_some() {
            self.cuffed.insert(id);
        } else {
            self.cuffed.remove(&id);
        }
        if state.counter.is_some() {
            self.counters.insert(id);
        } else {
            self.counters.remove(&id);
        }
        if state.conjured.is_some() {
            self.conjured.insert(id);
        } else {
            self.conjured.remove(&id);
        }
        if state.fuse.is_some() {
            self.lit.insert(id);
        } else {
            self.lit.remove(&id);
        }
        if super::ups::state_draws(state) {
            self.ups.insert(id);
        } else {
            self.ups.remove(&id);
        }
    }

    fn clear_sets(&mut self, id: u64) {
        self.running.remove(&id);
        self.cuffed.remove(&id);
        self.counters.remove(&id);
        self.conjured.remove(&id);
        self.lit.remove(&id);
        self.ups.remove(&id);
    }

    /// The record of an item. The mark of a drop alone is none.
    pub(super) fn get(&self, id: u64) -> Option<&NativeItemState> {
        let state = self.record(id)?;
        (state.dropped.is_none() || state.unmarked().is_some()).then_some(state)
    }

    /// What a save keeps, with the mark of a drop.
    pub(super) fn record(&self, id: u64) -> Option<&NativeItemState> {
        self.entries.get(&id).map(Arc::as_ref)
    }

    pub(super) fn dropped(&self, id: u64) -> Option<DropToken> {
        self.record(id)?.dropped
    }

    /// Mark what a unit was put down with. The caller has isolated the item.
    pub(super) fn set_dropped(&mut self, id: u64, dropped: Option<DropToken>) {
        let old = self.entries.get(&id);
        if old.and_then(|state| state.dropped) == dropped {
            return;
        }
        let state = old.map(|state| (**state).clone()).unwrap_or_default();
        match (NativeItemState { dropped, ..state }).nonempty() {
            Some(state) => self.put(id, state),
            None => self.remove(id),
        }
    }

    /// Every item state record in ascending physical id order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&u64, &NativeItemState)> {
        self.entries.iter().map(|(id, state)| (id, state.as_ref()))
    }

    /// The work inside every unfinished item, on any floor.
    pub(super) fn crafts(&self) -> impl Iterator<Item = &UnfinishedCraft> {
        self.entries
            .values()
            .filter_map(|state| state.craft.as_deref())
    }

    /// The type of every mod that sits in a tool.
    pub(super) fn toolmod_ids(&self) -> impl Iterator<Item = &str> + '_ {
        let parts = self.entries.values().flat_map(|state| &state.toolmods);
        parts.map(|part| part.id.as_str())
    }

    pub(super) fn has_running(&self) -> bool {
        !self.running.is_empty()
    }

    pub(super) fn has_cuffed(&self) -> bool {
        !self.cuffed.is_empty()
    }

    /// The ids of the running tools, in order.
    pub(super) fn ids_running(&self) -> impl Iterator<Item = u64> + '_ {
        self.running.iter().copied()
    }

    /// The ids of items with active electronic handcuffs state, in order.
    pub(super) fn ids_cuffed(&self) -> impl Iterator<Item = u64> + '_ {
        self.cuffed.iter().copied()
    }

    /// The ids of items with a remaining non-food timer, in order.
    pub(super) fn ids_with_counter(&self) -> impl Iterator<Item = u64> + '_ {
        self.counters.iter().copied()
    }

    /// The ids of items that a toggle or a mod connects to a UPS, in order.
    pub(super) fn ids_on_ups(&self) -> impl Iterator<Item = u64> + '_ {
        self.ups.iter().copied()
    }

    /// Whoever writes a state may not have seen the mark of a drop. It stays.
    pub(super) fn insert(&mut self, id: u64, mut state: NativeItemState) {
        state.dropped = state.dropped.or(self.dropped(id));
        self.put(id, state);
    }

    fn put(&mut self, id: u64, state: NativeItemState) {
        self.sync_sets(id, &state);
        self.entries.insert(id, Arc::new(state));
    }

    /// Shorten the fuse of a lit item. Nothing changes without one.
    fn burn(&mut self, id: u64, left: u16) {
        if let Some(state) = self.entries.get_mut(&id) {
            if state.fuse.is_some_and(|fuse| left < fuse) {
                Arc::make_mut(state).fuse = Some(left);
            }
        }
    }

    pub(super) fn remove(&mut self, id: u64) {
        if self.entries.remove(&id).is_some() {
            self.clear_sets(id);
        }
    }

    /// The new pack `to` was taken from the pack `from`.
    pub(super) fn divide(&mut self, from: u64, to: u64) {
        if let Some(state) = self.entries.get(&from).cloned() {
            self.sync_sets(to, &state);
            self.entries.insert(to, state);
        }
    }

    /// Whether any item state record lies in the inclusive physical id range.
    pub(super) fn has_in_range(&self, first: u64, last: u64) -> bool {
        self.entries.range(first..=last).next().is_some()
    }

    pub(super) fn same(&self, a: u64, b: u64) -> bool {
        taint::stack_alike(self.get(a), self.get(b))
    }

    pub(super) fn same_but_letter(&self, a: u64, b: u64) -> bool {
        let plain = |id| super::marks::without_letter(self.get(id)?);
        taint::stack_alike(plain(a).as_ref(), plain(b).as_ref())
    }

    pub(super) fn import_ground(&mut self, incoming: Self, offset: u64) {
        self.running
            .extend(incoming.running.into_iter().map(|id| id + offset));
        self.cuffed
            .extend(incoming.cuffed.into_iter().map(|id| id + offset));
        self.counters
            .extend(incoming.counters.into_iter().map(|id| id + offset));
        self.conjured
            .extend(incoming.conjured.into_iter().map(|id| id + offset));
        self.lit
            .extend(incoming.lit.into_iter().map(|id| id + offset));
        self.ups
            .extend(incoming.ups.into_iter().map(|id| id + offset));
        self.entries
            .extend(incoming.entries.into_iter().map(|(id, s)| (id + offset, s)));
    }
}

/// The turn on which a conjured item of the BN save disappears.
fn last_turn(state: &NativeItemState) -> Option<u64> {
    Some(u64::from(state.conjured?.max(1)))
}

/// Whether this row or something inside it is a conjured `item` that is gone
/// at `turn`. The state of a row belongs to its outer object.
fn row_ended(row: &StartingItem, item: &str, turn: u64) -> bool {
    let last = row.native.as_ref().and_then(last_turn);
    (row.container.as_ref().unwrap_or(&row.id) == item && last.is_some_and(|n| n <= turn))
        || row.contents.iter().any(|it| row_ended(it, item, turn))
}

/// Whether this row or something inside it was lit with this fuse.
fn row_burns(row: &StartingItem, fuse: u16) -> bool {
    row.native
        .as_ref()
        .is_some_and(|s| s.fuse.is_some_and(|n| n >= fuse))
        || row.contents.iter().any(|it| row_burns(it, fuse))
}

impl super::Items {
    /// Write who owns an item and whom it was taken from in front of whom.
    pub(in crate::world) fn set_owner(
        &mut self,
        id: u64,
        owner: Option<&str>,
        old_owner: Option<&str>,
    ) {
        let mut state = self.native.get(id).cloned().unwrap_or_default();
        state.owner = owner.map(str::to_owned);
        state.old_owner = old_owner.map(str::to_owned);
        match state.nonempty() {
            Some(state) => self.native.insert(id, state),
            None => self.native.remove(id),
        }
    }

    /// The ids of the items that belong to somebody else, in order.
    pub(in crate::world) fn owned_ids(&self) -> impl Iterator<Item = (u64, &str)> {
        self.native
            .entries
            .iter()
            .filter_map(|(&id, state)| Some((id, state.owner.as_deref()?)))
    }

    /// The ids of the items marked as taken from `faction`.
    pub(in crate::world) fn stolen_ids<'a>(
        &'a self,
        faction: &'a str,
    ) -> impl Iterator<Item = u64> + 'a {
        self.native
            .entries
            .iter()
            .filter(move |(_, state)| state.old_owner.as_deref() == Some(faction))
            .map(|(&id, _)| id)
    }

    /// The item around `id`, or `id` itself.
    pub(in crate::world) fn outermost(&self, id: u64) -> u64 {
        self.nested.root(id)
    }
}

impl World<'_> {
    /// State that belongs to this copy alone, wherever the item is.
    pub fn item_state(&self, id: u64) -> Option<&NativeItemState> {
        self.items.native.get(id)
    }

    /// The DNA of a genome workstation is a liquid that keeps its specimen.
    pub(in crate::world) fn genome_dna(&self, kind: Item) -> bool {
        self.in_wave(crate::world::gates::W_MACHINES) && self.item_id(kind) == "dna"
    }

    /// How much damage fire has done to this item.
    pub fn burnt(&self, id: u64) -> u32 {
        self.item_state(id).map_or(0, |state| state.burnt)
    }

    /// What has to be equal for two packs of one type to burn as one stack,
    /// besides their state: damage, age and rot.
    pub(in crate::world) fn burn_stack_key(&self, id: u64) -> (u32, i128, i128) {
        self.items
            .batch(id)
            .map(|(_, b)| (b.damage, b.born_at, b.rot_delta))
            .unwrap_or_default()
    }

    /// Destroy an item that fire has consumed on the floor square `at`. Its
    /// liquid, rounds, magazine, removable gun mods and the solids inside stay
    /// there, as BN moves the contents of the item to the tile.
    pub(in crate::world) fn destroy_burnt_item(&mut self, id: u64, at: Point) {
        self.spill(id, at);
        let liquid = self.contents(id).map(|stack| {
            self.open_vessel(id);
            let batch = self.items.isolate(id);
            let age = (batch.born_at, batch.rot_delta);
            (batch.contents.take().unwrap_or(stack), age)
        });
        let mut rounds = Vec::new();
        rounds.extend(self.items.ammo.loads.remove(&id));
        let mut parts = Vec::new();
        parts.extend(self.items.ammo.installed.remove(&id));
        if let Some(mods) = self.items.ammo.mods.remove(&id) {
            let data = self.map.catalog();
            let (kept, loose): (Vec<_>, Vec<_>) = mods.into_iter().partition(|part| {
                data.definition_for_item(part.batch.kind)
                    .is_some_and(|d| d.flags.contains("IRREMOVABLE"))
            });
            parts.extend(loose);
            if !kept.is_empty() {
                self.items.ammo.mods.insert(id, kept);
            }
        }
        self.forget_package(id);
        self.dismiss_item(id);
        for part in parts {
            let mut batch = part.batch;
            batch.position = Some(at);
            self.items.insert_batch(part.id, batch);
        }
        for load in rounds {
            self.drop_burn_product(at, load.ammo, u64::from(load.rounds), true);
        }
        if let Some((stack, (born_at, rot_delta))) = liquid {
            // Only food keeps an age when it lies loose.
            let food = self.map.catalog().food_stats(stack.kind).is_some();
            let born_at = food.then_some(born_at);
            if let Ok(packs) = self.place_loose_liquid(at, stack.kind, stack.charges, born_at) {
                for pack in packs.clone().filter(|_| food) {
                    self.items.isolate(pack).rot_delta = rot_delta;
                }
                self.spill_taint(packs, stack.poison, stack.marks);
            }
        }
        self.invalidate_visibility();
    }

    /// Leave `n` charges of a type that counts by charges, or `n` items of
    /// another type. A full quantity table drops the rest.
    pub(in crate::world) fn drop_burn_product(
        &mut self,
        at: Point,
        kind: Item,
        n: u64,
        charges: bool,
    ) {
        let size = self
            .item_definition(kind)
            .filter(|d| charges || d.count_by_charges)
            .map(|d| u64::from(d.default_charges.max(1)));
        let Some(size) = size else {
            let _ = self.insert_items(kind, u16::try_from(n).unwrap_or(u16::MAX), Some(at));
            return;
        };
        let mut left = n;
        while left > 0 {
            let pack = left.min(size);
            let Ok(id) = self.insert_items(kind, 1, Some(at)) else {
                return;
            };
            if pack != size {
                self.items.portions.insert(id, pack as u16);
            }
            left -= pack;
        }
    }

    /// Seconds until a conjured item disappears. One that a spell made in this
    /// game has a status with the spells, and an imported one has only a count.
    pub fn conjured_seconds(&self, id: u64) -> Option<u32> {
        if let Some(status) = self.conjuration(id) {
            return Some(status.seconds);
        }
        let turns = self.item_state(id)?.conjured?;
        let passed = u32::try_from(self.elapsed_moves / SECOND).unwrap_or(u32::MAX);
        Some(turns.saturating_sub(passed))
    }

    /// The conjured items of the BN save on every floor, with the turn on
    /// which each disappears.
    fn imported_conjurations(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        self.items.native.conjured.iter().filter_map(|&id| {
            let state = self.items.native.get(id)?;
            Some((id, last_turn(state)?))
        })
    }

    /// Every item that BN had lit, with the turns left in the save.
    pub(in crate::world) fn burn_fuse(&mut self, id: u64, left: u16) {
        self.items.native.burn(id, left);
    }

    pub(in crate::world) fn lit_items(&self) -> impl Iterator<Item = (u64, u16)> + '_ {
        self.items
            .native
            .lit
            .iter()
            .filter_map(|&id| Some((id, self.items.native.get(id)?.fuse?)))
    }

    /// Whether the BN save conjured the item `id` of the type `item`, and it
    /// is gone at `turn`. Ask the world as it was imported. What a creature
    /// carries there gets its id only when it leaves the creature.
    pub(in crate::world) fn conjuration_ended(&self, id: u64, item: &str, turn: u64) -> bool {
        if id <= self.items.last_id {
            return self
                .conjured_kind(id)
                .is_some_and(|kind| self.item_id(kind) == item)
                && self
                    .imported_conjurations()
                    .any(|(it, last)| it == id && last <= turn);
        }
        self.carried_rows().any(|row| row_ended(row, item, turn))
    }

    /// Whether `id` belongs to an item that this world has already placed.
    pub(in crate::world) fn imported_id(&self, id: u64) -> bool {
        id <= self.items.last_id
    }

    /// Whether a creature of the BN save carries an explosive with this fuse.
    pub(in crate::world) fn creature_fuse(&self, fuse: u16) -> bool {
        self.carried_rows().any(|row| row_burns(row, fuse))
    }

    /// The items of the BN save that get an id only when they leave their
    /// holder: what creatures carry and what unfinished constructions hold,
    /// on every floor.
    fn carried_rows(&self) -> impl Iterator<Item = &StartingItem> {
        let parked = self.zones.parked.values().flat_map(|zone| &zone.monsters);
        let natives = self.zombies.iter().chain(parked);
        let floors =
            std::iter::once(&self.map).chain(self.zones.parked.values().map(|zone| &zone.map));
        natives
            .chain(self.contained_creatures())
            .filter_map(|m| m.native.as_ref())
            .flat_map(|native| &native.items)
            .chain(self.original_cat_items())
            .chain(
                floors
                    .filter_map(|map| map.native.as_ref())
                    .flat_map(|floor| floor.sites.iter())
                    .flat_map(|(_, site)| &site.parts),
            )
    }

    /// Remove the imported conjured items whose last turn has passed. They end
    /// on every floor, like those of this game.
    pub(in crate::world) fn end_imported_conjurations(&mut self) {
        let turn = self.elapsed_moves / SECOND;
        let mut ended: Vec<_> = self
            .imported_conjurations()
            .filter(|&(_, last)| last <= turn)
            .collect();
        // In the order of their turns, as short steps meet them. On one turn
        // the contents go before the item that holds them.
        ended.sort_by_key(|&(id, last)| (last, std::cmp::Reverse(self.items.nested.level(id))));
        for (id, last) in ended {
            self.fade_item(id, last);
        }
    }

    /// The conjured items that disappeared from the pack or the hands of the
    /// survivor most recently, each with its turn, in the order of time. A
    /// front end tells which of them belong to the last action.
    pub fn faded_items(&self) -> &[(u64, Item)] {
        &self.faded
    }

    /// Remove a conjured item whose time ended on `turn`. As in BN, only the
    /// one who carries it notices.
    pub(in crate::world) fn fade_item(&mut self, id: u64, turn: u64) {
        let carried = self
            .instance(self.items.nested.root(id))
            .filter(|it| it.position.is_none())
            .and_then(|_| self.kind_anywhere(id));
        self.dismiss_item(id);
        let Some(kind) = carried.filter(|_| self.in_wave(1)) else {
            return;
        };
        let mut faded = std::mem::take(&mut self.faded);
        faded.push((turn, kind));
        // One long step and many short ones must leave the same record.
        faded.sort_by_key(|&(turn, kind)| (turn, self.item_id(kind)));
        let old = faded.len().saturating_sub(FADED_LIMIT);
        faded.drain(..old);
        self.faded = faded;
    }

    /// Change the state of one item on this floor, carried, stowed or
    /// installed. This separates the item from identical copies. A record
    /// left without content disappears.
    pub fn update_item_state(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut NativeItemState),
    ) -> Result<()> {
        ensure!(self.in_wave(1), "item state needs the rules of wave 1");
        let kind = self
            .instance(id)
            .or_else(|| self.cargo_item(id))
            .map(|item| item.kind)
            .or_else(|| self.items.nested.get(id).map(|b| b.kind))
            .or_else(|| {
                let ammo = &self.items.ammo;
                let mut parts = ammo.installed.values().chain(ammo.mods.values().flatten());
                parts.find(|part| part.id == id).map(|part| part.batch.kind)
            })
            .context("state of a missing item")?;
        let loose = self
            .item_definition(kind)
            .is_some_and(|def| def.liquid && def.count_by_charges);
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        let running = (state.running, state.loaded_cell);
        change(&mut state);
        ensure!(
            !loose || state.only_taint() || self.genome_dna(kind),
            "a loose liquid has no state of its own"
        );
        ensure!(
            (state.running, state.loaded_cell) == running,
            "only a use switches a tool"
        );
        ensure!(
            state.carried_damage == 0
                && (!state.carries_wear() || self.in_wave(crate::world::gates::B_EXACT_WEAR)),
            "invalid item wear"
        );
        state.dropped = state.dropped.or(self.items.native.dropped(id));
        let state = state.nonempty();
        ensure!(
            state.as_ref().map_or(true, |s| s.valid()
                && s.magazine.is_none()
                && self.valid_faults(kind, s)
                && (!s.singed() || self.burns_fuel())
                && (s.owner.is_none() && s.old_owner.is_none() || self.ownership_enabled())
                && (!s.heats_food || self.in_wave(super::super::gates::ITEMS_FOOD_HEATING))
                && (s.radio_channel.is_none()
                    || self.in_wave(super::super::gates::ITEMS_RADIO_CONTROL))
                && (s.clothing_mods.is_empty()
                    || (self.in_wave(crate::world::gates::ITEMS_CLOTHING_MODS)
                        && s.clothing_mods.iter().all(|flag| self
                            .map
                            .catalog()
                            .clothing_mods()
                            .iter()
                            .any(|m| m.flag == *flag))))),
            "invalid item state"
        );
        if let Some(state) = state.as_ref().filter(|s| s.craft.is_some()) {
            self.check_unfinished_item(kind, state)?;
        }
        if self.instance(id).is_some() {
            self.items.isolate(id);
        }
        match state {
            Some(state) => self.items.native.insert(id, state),
            None => self.items.native.remove(id),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        world::items::ItemDrop, Action, Direction, MapSpec, Outcome, Point, Survivor, Wave,
    };
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 0 };
    const THERE: Point = Point { x: 2, y: 0 };

    fn game() -> World<'static> {
        campaign(Some(Wave::CURRENT))
    }

    fn campaign(wave: Option<Wave>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.prepare_gun_mods().unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w
    }

    fn labeled(label: &str) -> Option<NativeItemState> {
        NativeItemState {
            vars: [("item_label".to_owned(), label.to_owned())].into(),
            ..Default::default()
        }
        .nonempty()
        .filter(|_| !label.is_empty())
    }

    fn pack(id: &str, charges: u32, label: &str) -> StartingItem {
        StartingItem {
            id: id.into(),
            count: 1,
            charges: Some(charges),
            native: labeled(label),
            ..Default::default()
        }
    }

    /// Put items on the survivor's square and pick all of them up.
    fn carry(w: &mut World<'_>, item: StartingItem) -> Vec<u64> {
        let ids = w.place_bn_stack(HERE, &[item]).unwrap();
        for &id in &ids {
            assert!(matches!(w.pickup(id), Outcome::PickedUp(_)));
        }
        ids
    }

    fn label(w: &World<'_>, id: u64) -> String {
        w.item_state(id)
            .map_or_else(String::new, |s| s.vars["item_label"].clone())
    }

    /// BN merges rounds on a square only when item::stacks_with finds equal
    /// variables. Drop four packs of one kind there: only the last has the
    /// state of an earlier pack.
    #[test]
    fn packs_with_different_state_do_not_merge() {
        let mut w = game();
        let mut drop = |text| {
            let row = pack("9mm", 5, text);
            w.place_overflowing(THERE, &[row], false).unwrap().remove(0)
        };
        let ItemDrop::Placed { ids: plain, .. } = drop("") else {
            panic!("first pack");
        };
        let ItemDrop::Placed { ids: ada, .. } = drop("Ada") else {
            panic!("a label merged into a plain pack");
        };
        assert!(matches!(drop("Bea"), ItemDrop::Placed { .. }));
        assert_eq!(
            drop("Ada"),
            ItemDrop::Merged {
                at: THERE,
                into: ada[0]
            }
        );
        assert_eq!(w.loose_rounds(ada[0]), Some(10));
        assert_eq!(w.loose_rounds(plain[0]), Some(5));
        assert_eq!(label(&w, ada[0]), "Ada");
        assert_eq!(
            w.items.native.entries.len(),
            2,
            "the merged pack left no record"
        );
    }

    /// Rounds from a gun have no state. Unload a shotgun beside a labeled
    /// pack with room for them: they must become a pack of their own.
    #[test]
    fn unloaded_rounds_do_not_join_a_labeled_pack() {
        for (text, packs) in [("Birds", 2), ("", 1)] {
            let mut w = game();
            let gun = StartingItem {
                ammo: Some("shot_bird".into()),
                ..pack("mossberg_500", 2, "")
            };
            let gun = carry(&mut w, gun)[0];
            assert!(matches!(w.toggle_instance(gun), Outcome::Wielded(_)));
            let old = carry(&mut w, pack("shot_bird", 3, text))[0];
            w.unload().unwrap();
            let kind = w.instance(old).unwrap().kind;
            let found = w.instances().filter(|it| it.kind == kind).count();
            assert_eq!(found, packs);
            assert_eq!(w.loose_rounds(old), Some(if packs == 1 { 5 } else { 3 }));
            assert_eq!(label(&w, old), text);
        }
    }

    /// item::split copies the whole item. Divide a pack in every way CRT
    /// can: a dropped part, a part for a vehicle, a thrown round, and an
    /// import that is larger than one CRT pack.
    #[test]
    fn both_parts_of_a_divided_pack_keep_the_state() {
        let mut w = game();
        let gauze = carry(&mut w, pack("bandages", 6, "Clinic"))[0];
        assert_eq!(w.instance(gauze).unwrap().kind, Item::Bandage);
        assert!(matches!(w.drop_item(gauze, 2, THERE), Outcome::Dropped(_)));
        assert_eq!(label(&w, w.items.last_id), "Clinic");
        let stowed = w.split_into_cargo(gauze, 1).unwrap();
        assert_eq!(label(&w, stowed), "Clinic");
        assert_eq!(label(&w, gauze), "Clinic");

        let rounds = carry(&mut w, pack("9mm", 5, "Shiny"))[0];
        assert!(w.release_thrown(rounds, Some(THERE)));
        let thrown = w.items.last_id;
        assert_eq!(w.loose_rounds(thrown), Some(1));
        assert_eq!(label(&w, thrown), "Shiny");
        assert_eq!(w.loose_rounds(rounds), Some(4));

        let pills = carry(&mut w, pack("aspirin", 41, "Daily"));
        assert_eq!(pills.len(), 3);
        assert!(pills.iter().all(|&id| label(&w, id) == "Daily"));
    }

    /// A record must not outlive its item. Use up a pack, and destroy a gun
    /// with a labeled magazine and a labeled sight inside.
    #[test]
    fn consumed_items_take_their_records_along() {
        let mut w = game();
        let gauze = carry(&mut w, pack("bandages", 2, "Clinic"))[0];
        w.spend_carried(gauze, 1);
        assert_eq!(label(&w, gauze), "Clinic");
        w.spend_carried(gauze, 1);
        assert!(w.items.native.entries.is_empty());

        let gun = StartingItem {
            id: "glock_19".into(),
            count: 1,
            magazine: Some("glockmag".into()),
            gun_mods: vec![StartingItem {
                id: "red_dot_sight".into(),
                count: 1,
                native: labeled("Sight"),
                ..Default::default()
            }],
            native: labeled("Gun").map(|s| NativeItemState {
                magazine: labeled("Magazine").map(Box::new),
                ..s
            }),
            ..Default::default()
        };
        let gun = carry(&mut w, gun)[0];
        assert_eq!(w.items.native.entries.len(), 3);
        let magazine = w.ranged_weapon(gun).unwrap().magazine_id.unwrap();
        assert_eq!(label(&w, magazine), "Magazine");
        w.update_item_state(magazine, |s| {
            s.vars.insert("item_label".into(), "Empty".into());
        })
        .unwrap();
        assert_eq!(label(&w, magazine), "Empty");
        w.dismiss_item(gun);
        assert!(w.items.native.entries.is_empty());
    }

    /// BN says "Your knife disappears!" only to the one who carries it. Two
    /// conjured items end in the pack and one on the ground, all within one
    /// wait. The world must remember the first two with their turns, however
    /// the wait is divided and also in a save. A turn that has not come yet
    /// is refused.
    #[test]
    fn the_world_remembers_what_vanished_from_the_pack() {
        let mut first = game();
        for (id, turns, at) in [("rock", 5, HERE), ("hammer", 3, HERE), ("ax", 4, THERE)] {
            let row = StartingItem {
                id: id.into(),
                count: 1,
                native: Some(NativeItemState {
                    conjured: Some(turns),
                    ..Default::default()
                }),
                ..Default::default()
            };
            if at == HERE {
                carry(&mut first, row);
            } else {
                first.place_bn_stack(at, &[row]).unwrap();
            }
        }
        assert_eq!(
            (first.elapsed_moves, first.items.native.entries.len()),
            (0, 3)
        );
        let gone = |w: &World| -> Vec<_> {
            let all = w.faded_items().iter();
            all.map(|&(turn, kind)| (turn, w.item_id(kind).to_owned()))
                .collect()
        };
        assert_eq!(gone(&first), []);
        let mut long = first.clone();
        long.advance_time(1000).unwrap();
        assert_eq!(gone(&long), [(3, "hammer".into()), (5, "rock".into())]);
        assert!(long.items.native.entries.is_empty());
        let mut short = first.clone();
        for _ in 0..10 {
            short.advance_time(100).unwrap();
        }
        assert_eq!(gone(&short), gone(&long));

        let mut saved = serde_json::to_value(long.snapshot().unwrap()).unwrap();
        let load = |saved: &serde_json::Value| {
            let mut copy = first.clone();
            let saved = serde_json::from_value(saved.clone()).unwrap();
            copy.restore_snapshot(&saved, |_| unreachable!())?;
            anyhow::Ok(copy)
        };
        assert_eq!(gone(&load(&saved).unwrap()), gone(&long));
        saved["feedback"]["faded"][1][0] = json!(13);
        let error = format!("{:#}", load(&saved).unwrap_err());
        assert!(
            error.contains("invalid record of vanished items"),
            "{error}"
        );
    }

    /// Spells of an older campaign conjure items as well. Its saves must not
    /// change, so an item that ends there leaves no record.
    #[test]
    fn an_older_campaign_has_no_record_of_vanished_items() {
        for (wave, records) in [(None, 0), (Some(Wave::CURRENT), 1)] {
            let mut w = campaign(wave);
            let rock = w.map.catalog().item_kind("rock").unwrap();
            let id = w.give_starting_item(rock).unwrap();
            w.fade_item(id, 0);
            assert!(w.instance(id).is_none());
            assert_eq!(w.faded_items().len(), records);
        }
    }

    /// A report has to name a labelled item that was picked up. Take a plain
    /// and a labelled hammer by hand, and then by a step onto their square:
    /// only the labelled one is on record, a snapshot keeps the record, and
    /// the next action clears it. An older campaign has no such record.
    #[test]
    fn a_pickup_records_the_items_with_a_state() {
        let hammer = |text| StartingItem {
            charges: None,
            ..pack("hammer", 1, text)
        };
        let mut w = game();
        let ids = w
            .place_bn_stack(HERE, &[hammer(""), hammer("Ada")])
            .unwrap();
        for (id, own) in [(ids[0], &[][..]), (ids[1], &ids[1..])] {
            assert!(matches!(w.apply(Action::Pickup(id)), Outcome::PickedUp(_)));
            assert_eq!(w.own_pickups(), own);
        }

        let mut w = game();
        w.set_manual_pickup(false);
        let start = w.clone();
        let ids = w
            .place_bn_stack(THERE, &[hammer(""), hammer("Ada")])
            .unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(w.last_pickups().iter().map(|p| p.1).sum::<u32>(), 2);
        assert_eq!(w.own_pickups(), &ids[1..]);

        let mut saved = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        let load = |saved: &serde_json::Value| {
            let mut copy = start.clone();
            let saved = serde_json::from_value(saved.clone()).unwrap();
            copy.restore_snapshot(&saved, |_| unreachable!())?;
            anyhow::Ok(copy)
        };
        assert_eq!(load(&saved).unwrap().own_pickups(), &ids[1..]);
        for wrong in [json!([99]), json!([0]), json!([1, 1, 1])] {
            saved["feedback"]["own_pickups"] = wrong;
            let error = format!("{:#}", load(&saved).unwrap_err());
            assert!(error.contains("invalid record of items"), "{error}");
        }
        w.apply(Action::Wait);
        assert!(w.own_pickups().is_empty());

        let mut old = campaign(None);
        let rock = old.map.catalog().item_kind("rock").unwrap();
        let id = old.give_starting_item(rock).unwrap();
        old.items.native.insert(id, labeled("Ada").unwrap());
        old.note_own_pickups([id]);
        assert!(old.own_pickups().is_empty());
    }

    /// What: a report of picked up nails has their number, not one for the
    /// pack. Why: BN's `show_pickup_message` adds up `item::count`, the charges
    /// of such items. How: take four nails by hand, then two packs of them and
    /// a hammer by a step onto their square.
    #[test]
    fn a_pickup_counts_the_charges_of_a_pack() {
        let counts = |w: &World| {
            let taken = w.last_pickups().iter();
            let mut counts: Vec<_> = taken
                .map(|&(kind, n)| (w.item_id(kind).to_owned(), n))
                .collect();
            counts.sort();
            counts
        };
        let nails = |n| pack("nail", n, "");
        let mut w = game();
        let ids = w.place_bn_stack(HERE, &[nails(4)]).unwrap();
        assert!(matches!(
            w.apply(Action::Pickup(ids[0])),
            Outcome::PickedUp(_)
        ));
        assert_eq!(counts(&w), [("nail".to_owned(), 4)]);

        let mut w = game();
        w.set_manual_pickup(false);
        let hammer = StartingItem {
            charges: None,
            ..pack("hammer", 1, "")
        };
        w.place_bn_stack(THERE, &[nails(4), hammer, nails(3)])
            .unwrap();
        assert_eq!(w.apply(Action::Step(Direction::East)), Outcome::Moved);
        assert_eq!(
            counts(&w),
            [("hammer".to_owned(), 1), ("nail".to_owned(), 7)]
        );
    }

    /// A row stands for one object. Reject a count above one and the state
    /// of a magazine that is not there, and leave the world as it was.
    #[test]
    fn a_shared_or_unowned_record_is_refused() {
        let mut w = game();
        let twice = StartingItem {
            count: 2,
            charges: None,
            ..pack("hammer", 1, "Ada")
        };
        let unowned = StartingItem {
            charges: None,
            native: Some(NativeItemState {
                magazine: labeled("Magazine").map(Box::new),
                ..Default::default()
            }),
            ..pack("glock_19", 1, "")
        };
        for row in [twice, unowned] {
            assert!(w.place_bn_stack(HERE, &[row]).is_err());
        }
        assert!(w.items.native.entries.is_empty());
    }

    /// What: `NativeStates` side sets (`running`, `cuffed`, `counters`, `conjured`, `lit`)
    /// and `has_in_range` stay exact across every mutation path.
    /// Why: per-second ticks read the side sets instead of scanning passive entries.
    /// How: exercise `insert`, `burn`, `divide`, `remove`, and `import_ground` and compare
    /// each side set against a full scan of `entries`.
    #[test]
    fn native_state_side_sets_track_mutations() {
        let assert_synced = |ns: &NativeStates| {
            let run: BTreeSet<u64> = ns
                .entries
                .iter()
                .filter(|(_, s)| s.running.is_some())
                .map(|(&id, _)| id)
                .collect();
            let cuff: BTreeSet<u64> = ns
                .entries
                .iter()
                .filter(|(_, s)| s.cuffs.is_some())
                .map(|(&id, _)| id)
                .collect();
            let cnt: BTreeSet<u64> = ns
                .entries
                .iter()
                .filter(|(_, s)| s.counter.is_some())
                .map(|(&id, _)| id)
                .collect();
            let conj: BTreeSet<u64> = ns
                .entries
                .iter()
                .filter(|(_, s)| s.conjured.is_some())
                .map(|(&id, _)| id)
                .collect();
            let lit: BTreeSet<u64> = ns
                .entries
                .iter()
                .filter(|(_, s)| s.fuse.is_some())
                .map(|(&id, _)| id)
                .collect();
            assert_eq!(ns.running, run);
            assert_eq!(ns.cuffed, cuff);
            assert_eq!(ns.counters, cnt);
            assert_eq!(ns.conjured, conj);
            assert_eq!(ns.lit, lit);
            assert_eq!(ns.ids_running().collect::<BTreeSet<_>>(), run);
            assert_eq!(ns.ids_cuffed().collect::<BTreeSet<_>>(), cuff);
            assert_eq!(ns.ids_with_counter().collect::<BTreeSet<_>>(), cnt);
        };
        let mut ns = NativeStates::default();
        ns.insert(
            10,
            NativeItemState {
                running: Some(0),
                fuse: Some(8),
                conjured: Some(12),
                ..Default::default()
            },
        );
        ns.insert(
            20,
            NativeItemState {
                cuffs: Some(crate::character::CuffsState::default()),
                counter: Some(5),
                ..Default::default()
            },
        );
        assert_synced(&ns);
        assert!(ns.has_in_range(1, 10));
        assert!(!ns.has_in_range(11, 19));
        ns.burn(10, 3);
        assert_eq!(ns.get(10).unwrap().fuse, Some(3));
        assert_synced(&ns);
        ns.divide(10, 15);
        assert_synced(&ns);
        ns.insert(10, NativeItemState::default());
        assert_synced(&ns);
        ns.remove(15);
        assert_synced(&ns);
        let mut incoming = NativeStates::default();
        incoming.insert(
            2,
            NativeItemState {
                fuse: Some(4),
                counter: Some(9),
                ..Default::default()
            },
        );
        ns.import_ground(incoming, 100);
        assert_synced(&ns);
        assert!(ns.has_in_range(101, 103));
        assert!(!ns.has_in_range(103, 120));
    }
}
