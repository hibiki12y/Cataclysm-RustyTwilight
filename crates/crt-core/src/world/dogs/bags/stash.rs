//! Selection reserves room in input order. BN only reorders the items
//! after deciding which ones fit, before computing the activity cost.
use super::{Direction, ItemInstance, Outcome, PetBagState, World};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::HashSet};

/// One carried instance and the number of charges to hand over.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetStashChoice {
    pub id: u64,
    pub count: u16,
}

/// Contents and handling cost added by a single confirmation.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PetStashPlan {
    pub accepted: Vec<PetStashChoice>,
    pub skipped: Vec<PetStashChoice>,
    pub weight_mg: u64,
    pub volume_ml: u64,
    pub moves: u32,
}

struct Transfer {
    choice: PetStashChoice,
    /// Original volume for loose items or storage capacity for worn items.
    size: u64,
    moves: u32,
}

impl PetStashPlan {
    fn push(&mut self, item: &Transfer) -> Result<()> {
        self.moves = self
            .moves
            .checked_add(item.moves)
            .context("stash cost overflow")?;
        self.accepted.push(item.choice);
        Ok(())
    }

    /// Match pickup::reorder_for_dropping. Loose items that fit inside
    /// removed clothing travel immediately after it with no handling cost.
    fn pack(&mut self, mut loose: Vec<Transfer>, mut worn: Vec<Transfer>) -> Result<()> {
        loose.sort_by_key(|it| it.size);
        worn.sort_by_key(|it| Reverse(it.size));
        let mut storage = worn
            .iter()
            .try_fold(0u64, |n, it| n.checked_add(it.size))
            .context("stash storage overflow")?;
        let mut loose = loose.into_iter().peekable();
        let mut worn = worn.into_iter();
        while loose.peek().is_some_and(|it| it.size <= storage) {
            let Some(garment) = worn.next() else { break };
            self.push(&garment)?;
            storage -= garment.size;
            let mut room = garment.size;
            while let Some(item) = loose.next_if(|it| it.size <= room) {
                room -= item.size;
                self.accepted.push(item.choice);
            }
        }
        for item in loose.chain(worn) {
            self.push(&item)?;
        }
        Ok(())
    }
}

impl World<'_> {
    pub fn enable_native_pet_stash(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.pet_storage && !self.pet_stash,
            "pet stash requires a new native campaign with pet storage"
        );
        self.pet_stash = true;
        Ok(())
    }

    pub fn native_pet_stash_enabled(&self) -> bool {
        self.pet_stash
    }

    fn stash_target(&self, dir: Direction) -> Option<(usize, PetBagState)> {
        if !self.pet_stash {
            return None;
        }
        let index = self.bag_target(dir)?;
        let bag = self.pet_bag(&self.zombies[index])?;
        bag.kind.as_ref()?;
        Some((index, bag))
    }

    fn stash_supply(&self, it: ItemInstance) -> Option<PetStashChoice> {
        self.pet_transfer_cost(it)?;
        let count = self.pack_charges_for(it).unwrap_or(it.count);
        (count > 0).then_some(PetStashChoice { id: it.id, count })
    }

    /// Offer even oversized packs. A smaller number of charges may fit.
    pub fn pet_stash_items(&self, dir: Direction) -> Vec<PetStashChoice> {
        if self.stash_target(dir).is_none() {
            return Vec::new();
        }
        // Native profiles issue clothing before loose supplies. Keep both
        // groups stable and start on a loose item when one is available.
        let mut supplies = Vec::new();
        let mut gear = Vec::new();
        for it in self.instances() {
            if let Some(choice) = self.stash_supply(it) {
                if it.equipped {
                    gear.push(choice);
                } else {
                    supplies.push(choice);
                }
            }
        }
        supplies.extend(gear);
        supplies
    }

    /// Validate the entire selection before charging for any item. A full
    /// bag skips an entry, while a stale or repeated id invalidates the plan.
    pub fn pet_stash_preview(
        &self,
        dir: Direction,
        choices: &[PetStashChoice],
    ) -> Result<PetStashPlan> {
        let (_, bag) = self
            .stash_target(dir)
            .context("no adjacent pet with a bag")?;
        let mut plan = PetStashPlan::default();
        let mut loose = Vec::new();
        let mut worn = Vec::new();
        let mut seen = HashSet::new();
        let mut weight_left = bag.capacity_mg.saturating_sub(bag.weight_mg);
        let mut volume_left = bag.capacity_ml.saturating_sub(bag.volume_ml);
        for &choice in choices {
            let PetStashChoice { id, count } = choice;
            ensure!(seen.insert(id), "repeated stash item");
            let it = self.instance(id).context("missing stash item")?;
            let available = self.stash_supply(it).context("unavailable stash item")?;
            ensure!(
                count > 0 && count <= available.count,
                "invalid stash quantity"
            );
            let def = self
                .item_definition(it.kind)
                .context("unknown stash item")?;
            let (weight, volume) = if count == available.count {
                self.dimensions(it)
            } else {
                self.validate_cargo_split(id, count)?;
                (def.weight_for(count), def.volume_for(count))
            };
            if weight > weight_left || volume > volume_left {
                plan.skipped.push(choice);
                continue;
            }
            weight_left -= weight;
            volume_left -= volume;
            plan.weight_mg += weight;
            plan.volume_ml += volume;
            if self.weapon_instance() == Some(id) {
                plan.accepted.push(choice);
            } else if it.equipped {
                worn.push(Transfer {
                    choice,
                    size: def.storage_ml,
                    moves: self.drop_cost(id, it.count).expect("validated equipment"),
                });
            } else {
                loose.push(Transfer {
                    choice,
                    size: self.dimensions(it).1,
                    moves: self.handling_cost_for_size(it, weight, volume),
                });
            }
        }
        plan.pack(loose, worn)?;
        Ok(plan)
    }

    /// Move one already selected stack. The activity owns time and capacity
    /// checks. The returned id identifies the portion that went into the bag.
    pub(super) fn stash_selected_item(
        &mut self,
        index: usize,
        choice: PetStashChoice,
    ) -> Result<u64> {
        let PetStashChoice { id, count } = choice;
        let it = self.instance(id).context("missing stash item")?;
        let available = self.pack_charges_for(it).unwrap_or(it.count);
        ensure!(
            it.position.is_none() && self.pet_supply(it) && count > 0 && count <= available,
            "unavailable stash item"
        );
        let mut change = self.zombies[index].timers.bag.take().unwrap_or_default();
        let stored = if count == available {
            self.stow_pet_item(&mut change, id)?;
            id
        } else {
            let portion = self.split_into_cargo(id, count)?;
            change.stored.push(portion);
            portion
        };
        self.zombies[index].timers.bag = Some(change);
        Ok(stored)
    }

    /// Commit the preview atomically, preserving the original load for
    /// elapsed time and the survivor's physical ids for all whole items.
    pub fn stash_pet_items(
        &mut self,
        dir: Direction,
        choices: &[PetStashChoice],
    ) -> Result<PetStashPlan> {
        let plan = self.pet_stash_preview(dir, choices)?;
        ensure!(!plan.accepted.is_empty(), "no supplies fit the bag");
        let index = self.bag_target(dir).context("missing pet")?;
        let load = self.load();
        let speed = self.speed_with_load(load);
        let mut next = self.clone();
        for &choice in &plan.accepted {
            next.stash_selected_item(index, choice)?;
        }
        if self.manual_pickup
            && self.survivor.is_some()
            && plan
                .accepted
                .iter()
                .any(|c| self.instance(c.id).is_some_and(|it| it.equipped))
        {
            let after = next.load();
            ensure!(
                after.volume_ml <= after.storage_ml,
                "insufficient storage after removing gear"
            );
        }
        next.clear_action_feedback();
        next.reset_aim();
        if plan.moves > 0 {
            next.advance_clock(
                Outcome::Waited,
                plan.moves,
                crate::world::movement::elapsed_at_speed(plan.moves, speed),
                load,
            );
        }
        *self = next;
        Ok(plan)
    }
}
