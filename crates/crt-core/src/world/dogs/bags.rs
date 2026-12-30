//! A native bag and its contents are immutable source slots until removed.
//! Player equipment keeps its physical id while carried by a pet.
mod activity;
pub use activity::{PetStashActivity, PetStashEntry, PetStashReport};
pub(in crate::world) use activity::{StashRules, StashSource};
mod stash;
mod storage;
use super::{Monster, World, MOVES_PER_TURN};
use crate::{Direction, Item, ItemInstance, Outcome};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
pub use stash::{PetStashChoice, PetStashPlan};
use std::collections::BTreeSet;

const HANDLING: u32 = 2 * MOVES_PER_TURN;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetBagAction {
    Attach(u64),
    Remove,
    Store(u64),
    Take(PetBagSlot),
    Dump,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetBagSlot {
    Native(usize),
    Stored(u64),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetBagItem {
    pub slot: PetBagSlot,
    pub kind: String,
    pub count: u32,
    pub weight_mg: u64,
    pub volume_ml: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PetBagState {
    pub equipped: bool,
    pub native_bag: bool,
    pub bag: Option<u64>,
    pub kind: Option<String>,
    pub capacity_ml: u64,
    pub volume_ml: u64,
    pub weight_mg: u64,
    pub capacity_mg: u64,
    pub contents: Vec<PetBagItem>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct BagChange {
    pub(in crate::world) fitted: Option<u64>,
    removed: bool,
    /// Sorted indices in the original inv array. Equipment is not part of inv.
    taken: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stored: Vec<u64>,
    /// mattack::check_money_left removes the has_bag effect of a lapsed
    /// grocery bot that carried something, but the bag stays attached.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unflagged: bool,
}

impl Monster<'_> {
    /// Filter the original equipment in its original order, before any
    /// indices have shifted because a saddle, leash or bag was removed.
    pub(in crate::world) fn owns_native_slot(&self, i: usize) -> bool {
        let Some(n) = self.native.as_ref() else {
            return false;
        };
        if n.battery_index == Some(i) && self.timers.mech.is_some()
            || n.armor_index == Some(i) && self.timers.pet_armor.is_some_and(|a| a.removed)
            || n.tack_index == Some(i) && self.timers.care.is_some_and(|c| c.tack_removed)
            || n.tied_index == Some(i) && !self.leash_state().native_rope
        {
            return false;
        }
        !self.timers.bag.as_ref().is_some_and(|b| {
            b.removed && n.storage_index == Some(i) || b.taken.binary_search(&i).is_ok()
        })
    }

    pub(in crate::world) fn stored_pet_items(&self) -> impl Iterator<Item = u64> + '_ {
        self.timers
            .care
            .and_then(|c| c.tack)
            .into_iter()
            .chain(self.timers.leash.and_then(|l| l.rope))
            .chain(self.timers.bag.as_ref().and_then(|b| b.fitted))
            .chain(self.bag_item_ids())
            .chain(self.timers.pet_armor.and_then(|a| a.fitted))
            .chain(self.mech_cell())
    }

    pub(in crate::world) fn bag_equipped(&self) -> bool {
        !self.timers.bag.as_ref().is_some_and(|b| b.unflagged) && self.bag_attached()
    }

    /// The bag item hangs on the creature, with or without has_bag.
    pub(in crate::world) fn bag_attached(&self) -> bool {
        let delta = self.timers.bag.as_ref();
        delta.is_some_and(|b| b.fitted.is_some())
            || !delta.is_some_and(|b| b.removed)
                && self
                    .native
                    .as_ref()
                    .is_some_and(|n| n.has_bag || n.storage_index.is_some())
    }
}

impl World<'_> {
    pub fn enable_native_pet_bags(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_orders && !self.pet_bags,
            "pet bags require a new native campaign with pet orders"
        );
        self.pet_bags = true;
        Ok(())
    }

    pub fn native_pet_bags_enabled(&self) -> bool {
        self.pet_bags
    }

    /// Measure imported inventory using the normal loader so that packed
    /// ammunition, bottled liquids and nested gear keep their actual size.
    fn native_bag_contents(&self, m: &Monster<'_>) -> Option<Vec<PetBagItem>> {
        let mut result = Vec::new();
        let Some(native) = &m.native else {
            return Some(result);
        };
        if native.inventory_count == 0 {
            return Some(result);
        }
        let mut probe = self.navigation_copy();
        for (i, item) in native
            .items
            .get(..native.inventory_count)?
            .iter()
            .enumerate()
        {
            if !m.owns_native_slot(i) {
                continue;
            }
            let ids = probe
                .place_bn_stack(probe.player(), std::slice::from_ref(item))
                .ok()?;
            let mut weight_mg = 0u64;
            let mut volume_ml = 0u64;
            let mut count = 0u32;
            for id in ids {
                let instance = probe.instance(id)?;
                count = count.checked_add(u32::from(
                    probe.pack_charges_for(instance).unwrap_or(instance.count),
                ))?;
                let (weight, volume) = probe.dimensions(instance);
                weight_mg = weight_mg.checked_add(weight)?;
                volume_ml = volume_ml.checked_add(volume)?;
            }
            let kind = item.container.as_ref().unwrap_or(&item.id).clone();
            result.push(PetBagItem {
                slot: PetBagSlot::Native(i),
                kind,
                count: if self.pet_stash { count } else { item.count },
                weight_mg,
                volume_ml,
            });
        }
        Some(result)
    }

    /// Weight includes wearable gear. Only the loose inventory takes space.
    pub fn pet_bag(&self, m: &Monster<'_>) -> Option<PetBagState> {
        if !(self.pet_bags || m.timers.thrall) || !m.leash_pet() || !self.can_see(m.position) {
            return None;
        }
        self.bag_info(m)
    }

    fn bag_info(&self, m: &Monster<'_>) -> Option<PetBagState> {
        let bag = m.timers.bag.as_ref().and_then(|b| b.fitted);
        let original = m.native.as_ref().and_then(|n| {
            let i = n.storage_index?;
            m.owns_native_slot(i).then(|| &n.items[i])
        });
        let kind = if let Some(id) = bag {
            Some(self.item_id(self.cargo_item(id)?.kind).to_owned())
        } else {
            original.map(|item| item.id.clone())
        };
        let capacity_ml = kind
            .as_ref()
            .and_then(|id| self.map.catalog().item_definition(id))
            .map_or(0, |d| d.storage_ml);
        let mut contents = self.native_bag_contents(m)?;
        for id in m.bag_item_ids() {
            contents.push(self.stored_supply(id)?);
        }
        let volume_ml = contents
            .iter()
            .try_fold(0u64, |sum, item| sum.checked_add(item.volume_ml))?;
        Some(PetBagState {
            equipped: m.bag_equipped(),
            native_bag: original.is_some(),
            bag,
            kind,
            capacity_ml,
            volume_ml,
            weight_mg: self.animal_gear_weight(m),
            capacity_mg: m.definition?.capacity(),
            contents,
        })
    }

    fn is_pet_bag(&self, kind: Item) -> bool {
        self.item_definition(kind)
            .is_some_and(crate::ItemDefinition::can_equip_pet_bag)
    }

    fn can_fit_pet_bag(&self, item: ItemInstance) -> bool {
        item.count == 1
            && self.is_pet_bag(item.kind)
            && self.conjured_seconds(item.id).is_none()
            && item.position.map_or_else(
                || {
                    !item.equipped
                        || self.can_drop_at(self.player) && self.drop_cost(item.id, 1).is_ok()
                },
                |p| self.can_access_items(p),
            )
    }

    fn bag_target(&self, dir: Direction) -> Option<usize> {
        let i = self
            .adjacent_companion(dir)
            .filter(|_| self.pet_bags)
            .or_else(|| self.adjacent_thrall(dir))?;
        self.zombies[i].leash_pet().then_some(i)
    }

    pub fn pet_bag_actions(&self, dir: Direction) -> Vec<PetBagAction> {
        let Some(index) = self.bag_target(dir) else {
            return vec![];
        };
        let pet = &self.zombies[index];
        // BN would offer to attach a second bag and discard the one that
        // lost has_bag. CRT offers to take that bag off instead.
        if pet.bag_equipped() || pet.bag_attached() {
            let mut actions = Vec::new();
            if self.can_drop_at(self.player)
                && (pet
                    .native
                    .as_ref()
                    .is_some_and(|n| n.storage_index.is_some())
                    || pet.timers.bag.as_ref().is_some_and(|b| b.fitted.is_some()))
            {
                actions.push(PetBagAction::Remove);
            }
            if (self.pet_storage || pet.timers.thrall) && pet.bag_equipped() {
                self.storage_actions(pet, &mut actions);
            }
            return actions;
        }
        self.instances()
            .filter(|item| self.can_fit_pet_bag(*item))
            .map(|it| PetBagAction::Attach(it.id))
            .collect()
    }

    /// Preview the raw move cost before committing the selected transfer.
    /// An absent action is unavailable, while a zero-cost action is valid.
    pub fn pet_bag_cost(&self, dir: Direction, action: PetBagAction) -> Option<u32> {
        let pet = &self.zombies[self.bag_target(dir)?];
        if !self.pet_bag_actions(dir).contains(&action) {
            return None;
        }
        match action {
            PetBagAction::Attach(_) | PetBagAction::Dump => Some(HANDLING),
            PetBagAction::Take(_) => Some(0),
            PetBagAction::Store(id) => self.drop_cost(id, self.instance(id)?.count).ok(),
            PetBagAction::Remove => {
                let loaded = pet.bag_item_ids().next().is_some()
                    || pet
                        .native
                        .as_ref()
                        .is_some_and(|n| (0..n.inventory_count).any(|i| pet.owns_native_slot(i)));
                Some(if loaded { 2 * HANDLING } else { HANDLING })
            }
        }
    }

    /// An occupied bag is emptied first, so removal costs two separate
    /// two-second actions. Neither operation picks anything up automatically.
    pub fn interact_pet_bag(&mut self, dir: Direction, action: PetBagAction) -> Result<u32> {
        let index = self.bag_target(dir).context("no adjacent pet")?;
        let cost = self
            .pet_bag_cost(dir, action)
            .context("unavailable pet bag action")?;
        let load = self.load();
        let speed = self.speed_with_load(load);
        let mut next = self.clone();
        let mut change = next.zombies[index].timers.bag.take().unwrap_or_default();
        match action {
            PetBagAction::Attach(id) => {
                if next.instance(id).is_some_and(|it| it.equipped) {
                    ensure!(
                        matches!(next.drop_item(id, 1, next.player), Outcome::Dropped(_)),
                        "cannot detach worn bag"
                    );
                }
                next.store_cargo(id)?;
                change.fitted = Some(id);
            }
            PetBagAction::Store(id) => next.stow_pet_item(&mut change, id)?,
            PetBagAction::Take(slot) => {
                next.take_pet_item(&self.zombies[index], &mut change, slot)?;
            }
            PetBagAction::Dump => next.dump_pet_bag(&self.zombies[index], &mut change)?,
            PetBagAction::Remove => {
                let pet = &self.zombies[index];
                next.dump_pet_bag(pet, &mut change)?;
                if let Some(id) = change.fitted.take() {
                    next.drop_stored_items(self.active_zone(), self.player, std::iter::once(id));
                } else {
                    let item = pet
                        .native
                        .as_ref()
                        .and_then(|n| n.items.get(n.storage_index?))
                        .context("missing native bag")?;
                    next.place_bn_stack(self.player, std::slice::from_ref(item))?;
                    change.removed = true;
                }
                change.unflagged = false;
            }
        }
        next.zombies[index].timers.bag = (change != BagChange::default()).then_some(change);
        next.clear_action_feedback();
        next.reset_aim();
        if cost != 0 {
            next.advance_clock(
                Outcome::Waited,
                cost,
                crate::world::movement::elapsed_at_speed(cost, speed),
                load,
            );
        } else {
            // The fuse of a lit charge starts as soon as it is in hand.
            next.tend_fuses();
        }
        *self = next;
        Ok(cost)
    }

    /// A bag belongs to one actor, including when that actor is parked
    /// upstairs. A source bag can be replaced only after its first removal.
    pub(in crate::world) fn validate_pet_bags(&self, cargo: &mut BTreeSet<u64>) -> Result<()> {
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .chain(self.contained_creatures())
        {
            let Some(change) = &m.timers.bag else {
                continue;
            };
            let native = m.native.as_ref();
            let original = native.is_some_and(|n| n.storage_index.is_some());
            let converted = self.fungal_monsters_enabled()
                && m.definition.is_some_and(|d| d.species.contains("FUNGUS"));
            ensure!(
                (self.pet_bags || m.timers.thrall)
                    && m.summon.is_none()
                    && (m.leash_pet_in_save() || converted || self.lapsed_pay_bot(m))
                    && change != &BagChange::default()
                    && (!change.removed || original)
                    && (!change.unflagged || self.lapsed_pay_bot(m) && m.bag_attached()),
                "invalid pet bag state"
            );
            self.validate_pet_storage(m, change, cargo)?;
            if let Some(id) = change.fitted {
                let item = self.cargo_item(id).context("missing pet bag")?;
                ensure!(
                    cargo.insert(id)
                        && item.count == 1
                        && self.is_pet_bag(item.kind)
                        && (change.removed
                            || !native.is_some_and(|n| n.has_bag || n.storage_index.is_some())),
                    "invalid equipped pet bag"
                );
            }
        }
        Ok(())
    }
}

impl World<'_> {
    /// monster::drop_items puts the loose inventory on the creature's own
    /// square. Gear, including the bag item, stays attached. Report whether
    /// anything dropped and clear has_bag only then.
    pub(in crate::world) fn drop_pet_bag_contents(
        &mut self,
        pet: &Monster<'_>,
        change: &mut BagChange,
    ) -> Result<bool> {
        let native = pet
            .native
            .as_ref()
            .map_or(0..0, |n| 0..n.inventory_count)
            .filter(|&i| pet.owns_native_slot(i))
            .count();
        if native == 0 && change.stored.is_empty() {
            return Ok(false);
        }
        let attached = pet.bag_equipped();
        if let Some(n) = &pet.native {
            for (i, item) in n.items[..n.inventory_count].iter().enumerate() {
                if pet.owns_native_slot(i) {
                    self.place_bn_stack(pet.position, std::slice::from_ref(item))?;
                }
            }
            change.taken = (0..n.inventory_count).collect();
        }
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, pet.position, change.stored.drain(..));
        change.unflagged |= attached;
        Ok(true)
    }
}
