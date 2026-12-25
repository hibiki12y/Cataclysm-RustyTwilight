//! The order in the pet menu is independent of the owner's inventory.
//! Original slots keep their indices. New items are appended in transfer order.
use super::{BagChange, Monster, PetBagAction, PetBagItem, PetBagSlot, PetBagState, World};
use crate::{ItemInstance, Outcome};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

impl Monster<'_> {
    pub(in crate::world) fn bag_item_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.timers
            .bag
            .iter()
            .flat_map(|b| b.stored.iter().copied())
    }
}

impl World<'_> {
    pub fn enable_native_pet_storage(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_bags && !self.pet_storage,
            "pet storage requires a new native campaign with bags"
        );
        self.pet_storage = true;
        Ok(())
    }

    pub fn native_pet_storage_enabled(&self) -> bool {
        self.pet_storage
    }

    pub(super) fn stored_supply(&self, id: u64) -> Option<PetBagItem> {
        let item = self.cargo_item(id)?;
        let (weight_mg, volume_ml) = self.cargo_dimensions(id)?;
        Some(PetBagItem {
            slot: PetBagSlot::Stored(id),
            kind: self.item_id(item.kind).to_owned(),
            count: u32::from(if self.pet_stash {
                self.pack_charges_for(item).unwrap_or(item.count)
            } else {
                item.count
            }),
            weight_mg,
            volume_ml,
        })
    }

    pub(in crate::world) fn can_hand_over(&self, it: ItemInstance) -> bool {
        self.item_definition(it.kind).is_some_and(|def| {
            !(def.flags.contains("NO_DROP") || it.equipped && def.flags.contains("NO_UNWIELD"))
        }) && !self.holds_animal(it.id)
            && !self.fuse_burning(it.id)
            && (!self.vehicle_assembly_enabled()
                || self.item_id(it.kind) != "generic_folded_vehicle")
    }

    pub(super) fn pet_supply(&self, it: ItemInstance) -> bool {
        self.can_hand_over(it)
    }

    pub(super) fn pet_transfer_cost(&self, it: ItemInstance) -> Option<u32> {
        if it.position.is_some()
            || self.conjured_seconds(it.id).is_some()
            || !self.pet_supply(it)
            || it.equipped && !self.can_drop_at(self.player)
        {
            return None;
        }
        self.drop_cost(it.id, it.count).ok()
    }

    fn stowable_on_pet(&self, bag: &PetBagState, it: ItemInstance) -> bool {
        if self.pet_transfer_cost(it).is_none() {
            return false;
        }
        let (weight, volume) = self.dimensions(it);
        bag.weight_mg
            .checked_add(weight)
            .is_some_and(|w| w <= bag.capacity_mg)
            && bag
                .volume_ml
                .checked_add(volume)
                .is_some_and(|v| v <= bag.capacity_ml)
    }

    pub(super) fn storage_actions(&self, pet: &Monster<'_>, actions: &mut Vec<PetBagAction>) {
        let Some(bag) = self.pet_bag(pet) else { return };
        if !bag.contents.is_empty() {
            if self.can_drop_at(self.player) {
                actions.push(PetBagAction::Dump);
            }
            actions.extend(bag.contents.iter().map(|i| PetBagAction::Take(i.slot)));
        }
        if bag.kind.is_some() {
            actions.extend(
                self.instances()
                    .filter(|it| self.stowable_on_pet(&bag, *it))
                    .map(|it| PetBagAction::Store(it.id)),
            );
        }
    }

    /// Each command finishes one ACT_STASH selection. BN removes the
    /// temporary ai_waiting effect as soon as that selection is exhausted.
    pub(super) fn stow_pet_item(&mut self, change: &mut BagChange, id: u64) -> Result<()> {
        let it = self.instance(id).context("missing pet supply")?;
        if it.equipped {
            ensure!(
                matches!(
                    self.drop_item(id, it.count, self.player),
                    Outcome::Dropped(_)
                ),
                "cannot detach equipped item"
            );
        }
        self.store_cargo(id)?;
        change.stored.push(id);
        Ok(())
    }

    /// monexamine::take_items_from calls i_add without a pickup move.
    /// Materialize the exact native slot only once and keep every placed id.
    pub(super) fn take_pet_item(
        &mut self,
        pet: &Monster<'_>,
        change: &mut BagChange,
        slot: PetBagSlot,
    ) -> Result<()> {
        match slot {
            PetBagSlot::Native(i) => {
                let item = pet
                    .native
                    .as_ref()
                    .filter(|n| i < n.inventory_count && pet.owns_native_slot(i))
                    .and_then(|n| n.items.get(i))
                    .context("missing original pet item")?;
                let ids = self.place_bn_stack(self.player, std::slice::from_ref(item))?;
                ensure!(!ids.is_empty(), "empty native pet item");
                for id in ids {
                    self.receive_native_supply(id)?;
                }
                let at = change.taken.partition_point(|&n| n < i);
                change.taken.insert(at, i);
            }
            PetBagSlot::Stored(id) => {
                let at = change
                    .stored
                    .iter()
                    .position(|n| *n == id)
                    .context("missing stored pet item")?;
                let zone = self.active_zone().to_owned();
                self.drop_stored_items(&zone, self.player, std::iter::once(id));
                self.receive_native_supply(id)?;
                change.stored.remove(at);
            }
        }
        Ok(())
    }

    /// Both explicit dumping and bag removal place everything on the
    /// survivor's square, leaving equipment and previously taken slots alone.
    pub(super) fn dump_pet_bag(&mut self, pet: &Monster<'_>, change: &mut BagChange) -> Result<()> {
        if let Some(n) = &pet.native {
            for (i, item) in n.items[..n.inventory_count].iter().enumerate() {
                if pet.owns_native_slot(i) {
                    self.place_bn_stack(self.player, std::slice::from_ref(item))?;
                }
            }
            change.taken = (0..n.inventory_count).collect();
        }
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, self.player, change.stored.drain(..));
        Ok(())
    }

    pub(super) fn validate_pet_storage(
        &self,
        pet: &Monster<'_>,
        change: &BagChange,
        cargo: &mut BTreeSet<u64>,
    ) -> Result<()> {
        let inv = pet.native.as_ref().map_or(0, |n| n.inventory_count);
        let all = change.taken.iter().copied().eq(0..inv);
        let original = pet
            .native
            .as_ref()
            .is_some_and(|n| n.storage_index.is_some());
        ensure!(
            change.taken.windows(2).all(|pair| pair[0] < pair[1])
                && change.taken.last().map_or(true, |&i| i < inv)
                && (!change.removed || all)
                && (change.taken.is_empty()
                    || (self.pet_storage || pet.timers.thrall) && pet.bag_equipped()
                    || all && (!original || change.removed || change.unflagged)),
            "invalid original pet bag slots"
        );
        if !change.stored.is_empty() {
            ensure!(
                (self.pet_storage || pet.timers.thrall) && pet.bag_equipped(),
                "disabled pet storage"
            );
            for &id in &change.stored {
                let it = self.cargo_item(id).context("missing stored pet supply")?;
                ensure!(
                    cargo.insert(id) && self.pet_supply(it),
                    "invalid pet cargo owner"
                );
            }
            let bag = self.bag_info(pet).context("invalid bag contents")?;
            // A saddle added later can make the animal overweight. Its
            // storage capacity is fixed by the bag and cannot be exceeded.
            ensure!(
                bag.kind.is_some() && bag.volume_ml <= bag.capacity_ml,
                "pet bag exceeds capacity"
            );
        }
        Ok(())
    }
}
