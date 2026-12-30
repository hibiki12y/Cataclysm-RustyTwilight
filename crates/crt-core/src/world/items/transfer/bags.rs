//! BN `item_drop_token`: a worn bag that is put down takes along what fits
//! into it, without another move. The bag and these items stay one group for
//! as long as they lie on one square, and one pickup takes them all.
//!
//! The things are not inside the bag. A mark on each item of the ground says
//! what it was put down with, and an item in the pack never has one.
use super::{super::ItemInstance, gates, TransferPlace, World};
use crate::{character::DropToken, Action, Outcome, PickupGear, PickupProblem, Point};
use anyhow::{ensure, Context, Result};
use std::collections::{BTreeMap, BTreeSet};

impl World<'_> {
    /// Whether things that are put down with their bag stay with it.
    pub fn keeps_bags_together(&self) -> bool {
        self.in_wave(gates::BAG_GROUPS) && self.limited_inventory()
    }

    /// The bag of each item at this place that was put down with one. A bag
    /// with something is its own bag. Things of other people are in no group:
    /// each of them needs an answer about the theft.
    pub fn bag_groups(&self, place: TransferPlace) -> BTreeMap<u64, u64> {
        let TransferPlace::Ground(at) = place else {
            return BTreeMap::new();
        };
        if !self.keeps_bags_together() {
            return BTreeMap::new();
        }
        let marked: Vec<_> = self
            .ground_instances_at(at)
            .filter_map(|it| Some((it.id, self.items.native.dropped(it.id)?)))
            .filter(|&(id, _)| self.foreign_item(id).is_none())
            .collect();
        let bags: BTreeMap<_, _> = marked
            .iter()
            .filter(|(_, token)| token.number == token.bag)
            .map(|&(id, token)| ((token.turn, token.bag), id))
            .collect();
        let mut groups: BTreeMap<_, _> = marked
            .iter()
            .filter(|(_, token)| token.number != token.bag)
            .filter_map(|&(id, token)| Some((id, *bags.get(&(token.turn, token.bag))?)))
            .collect();
        let led: BTreeSet<_> = groups.values().copied().collect();
        groups.extend(led.into_iter().map(|bag| (bag, bag)));
        groups
    }

    /// Whether things lie around this bag that were put down with it.
    pub(in crate::world::items) fn leads_group(&self, id: u64) -> bool {
        self.items.native.dropped(id).is_some()
            && self
                .instance(id)
                .and_then(|it| it.position)
                .is_some_and(|at| self.bag_groups(TransferPlace::Ground(at)).get(&id) == Some(&id))
    }

    /// [`World::place_groups`] for the list of a pickup: a bag and what was
    /// put down with it share no line with anything else.
    pub fn pickup_groups(&self, place: TransferPlace) -> Vec<Vec<u64>> {
        let bags = self.bag_groups(place);
        self.groups_by(place, |id| bags.get(&id).map(|&bag| (bag, bag == id)))
    }

    /// The volume that a worn bag gives, in millilitres.
    pub(in crate::world::items) fn bag_storage(&self, id: u64) -> u64 {
        self.instance(id)
            .and_then(|it| self.item_definition(it.kind))
            .map_or(0, |def| self.garment_storage_ml(id, def))
    }

    /// Put down a worn bag with these items and amounts of the pack, which
    /// have to fit into it. BN takes 250 moves for the bag and nothing for the
    /// rest. What the remaining pockets cannot hold any more falls out: it
    /// costs nothing either and is in no group.
    pub fn drop_bag(
        &mut self,
        bag: u64,
        contents: &[(u64, u16)],
        spilled: &[(u64, u16)],
        position: Point,
    ) -> Result<Outcome> {
        ensure!(
            self.keeps_bags_together()
                && self.hp > 0
                && self.worn_armor_ids().any(|id| id == bag)
                && self.can_drop_at(position)
                && !(contents.is_empty() && spilled.is_empty()),
            "no bag to put down"
        );
        let mut seen = BTreeSet::from([bag]);
        let mut volume = 0_u64;
        for &(id, count) in contents.iter().chain(spilled) {
            let it = self.instance(id).context("missing item")?;
            ensure!(
                seen.insert(id)
                    && !it.equipped
                    && (1..=self.drop_units(it)).contains(&count)
                    && self.drop_cost(id, 1).is_ok(),
                "cannot put down this item"
            );
        }
        for &(id, count) in contents {
            volume = volume.saturating_add(self.drop_volume(id, count));
        }
        ensure!(volume <= self.bag_storage(bag), "the bag is too small");
        // A refused item must leave the pack and the clock alone.
        let mut next = self.clone();
        let token = |number| DropToken {
            turn: self.elapsed_moves / u64::from(crate::MOVES_PER_TURN),
            number,
            bag,
        };
        let mut packed = Vec::new();
        for &(id, count) in contents {
            packed.push(next.drop_part(id, count, position)?);
        }
        for &(id, count) in spilled {
            let load = next.load_with(
                next.weapon_instance(),
                &next.items.worn.without(bag),
                Some(bag),
            );
            ensure!(
                load.volume_ml > load.storage_ml,
                "the pockets still hold this item"
            );
            next.drop_part(id, count, position)?;
        }
        let outcome = next.apply(Action::Drop {
            id: bag,
            count: 1,
            position,
        });
        ensure!(
            matches!(outcome, Outcome::Dropped(_)),
            "cannot put down this bag"
        );
        // Loose rounds can have joined a pile that lay there before, and an
        // explosion or a fire can have taken anything since.
        let lies = |world: &Self, id| world.instance(id).is_some_and(|it| it.position.is_some());
        packed.retain(|&id| lies(&next, id));
        if !packed.is_empty() && lies(&next, bag) {
            for id in packed.into_iter().chain([bag]) {
                next.items.isolate(id);
                next.items.native.set_dropped(id, Some(token(id)));
            }
        }
        if let Some(note) = &mut next.last_drop {
            note.several = true;
        }
        *self = next;
        Ok(outcome)
    }

    /// The volume of this amount of a carried item.
    pub(in crate::world::items) fn drop_volume(&self, id: u64, count: u16) -> u64 {
        let Some(it) = self.instance(id) else {
            return 0;
        };
        let rest = u32::from(self.drop_units(it).saturating_sub(count));
        let whole = self.dimensions(it).1;
        whole.saturating_sub(self.transfer_dimensions(id, rest).1)
    }

    /// Put a part of the pack on a square without a move. Returns its id.
    fn drop_part(&mut self, id: u64, count: u16, position: Point) -> Result<u64> {
        let it = self.instance(id).context("missing item")?;
        let (id, count) = match self.drop_units(it) {
            units if count == units => (id, it.count),
            units if units > it.count => (self.divide_pack(id, count.into())?, 1),
            _ => (id, count),
        };
        #[cfg(feature = "lua")]
        ensure!(
            self.allow_lua_item(Action::Drop {
                id,
                count,
                position
            }),
            "this item stays"
        );
        let part = count < self.instance(id).context("missing item")?.count;
        ensure!(
            matches!(self.drop_item(id, count, position), Outcome::Dropped(_)),
            "cannot put down this item"
        );
        Ok(if part { self.items.last_id } else { id })
    }

    fn checked_group(&self, bag: u64, contents: &[(u64, u32)]) -> Option<ItemInstance> {
        let it = self.instance(bag)?;
        let bags = self.bag_groups(TransferPlace::Ground(it.position?));
        let mut seen = BTreeSet::new();
        let belongs = |&(id, units): &(u64, u32)| {
            id != bag
                && seen.insert(id)
                && bags.get(&id) == Some(&bag)
                && (1..=self.item_units(id)).contains(&units)
        };
        contents.iter().all(belongs).then_some(it)
    }

    /// The question of BN `pick_one_up` about a bag with these units of the
    /// things around it: the weight and the volume count together.
    pub fn bag_problem(&self, bag: u64, contents: &[(u64, u32)]) -> Option<PickupProblem> {
        let it = self.checked_group(bag, contents)?;
        if self.hp == 0 || !it.position.is_some_and(|at| self.can_pick_up_at(at)) {
            return None;
        }
        let (weight, volume) = contents
            .iter()
            .map(|&(id, units)| self.transfer_dimensions(id, units))
            .fold(self.dimensions(it), |(mg, ml), (weight, volume)| {
                (mg.saturating_add(weight), ml.saturating_add(volume))
            });
        let load = self.load();
        if !load.can_lift(weight, self.lifts_overload()) {
            Some(PickupProblem::TooHeavy)
        } else if self.filled_bucket(bag) {
            Some(PickupProblem::Filled)
        } else if !load.can_store(weight, volume, self.lifts_overload()) {
            Some(PickupProblem::NoRoom)
        } else {
            None
        }
    }

    /// Take a bag and these units of the things around it for the moves of the
    /// bag alone. Without `gear` everything goes into the pack. With it the
    /// bag goes on the body or into the hands, and the things that find no
    /// room then stay behind.
    pub fn pickup_bag(
        &mut self,
        bag: u64,
        contents: &[(u64, u32)],
        gear: Option<PickupGear>,
    ) -> Result<Outcome> {
        self.checked_group(bag, contents)
            .context("these things do not belong together")?;
        ensure!(
            gear.is_some() || self.bag_problem(bag, contents).is_none(),
            "no room for the bag and its things"
        );
        let mut next = self.clone();
        let mut taken = Vec::new();
        if gear.is_none() {
            // They are in the pack before anything can come between.
            for &(id, units) in contents {
                taken.push(next.stow_part(id, units)?);
            }
        }
        let here = (next.player, next.active_zone().to_owned());
        let outcome = next.apply(match gear {
            Some(gear) => Action::EquipPickup(bag, gear),
            None => Action::Pickup(bag),
        });
        ensure!(
            matches!(
                outcome,
                Outcome::PickedUp(_) | Outcome::Worn(_) | Outcome::Wielded(_)
            ),
            "cannot take this bag"
        );
        if gear.is_some() {
            for &(id, units) in contents {
                let (weight, volume) = next.transfer_dimensions(id, units);
                if next.hp > 0
                    && here == (next.player, next.active_zone().to_owned())
                    && next.instance(id).is_some_and(|it| it.position.is_some())
                    && next.item_units(id) >= units
                    && next.load().can_store(weight, volume, next.lifts_overload())
                {
                    taken.push(next.stow_part(id, units)?);
                }
            }
        }
        // The report of the bag comes first, then one for each of its things.
        next.last_pickups
            .extend(taken.iter().map(|&(it, units)| (it.kind, units)));
        next.note_own_pickups(taken.iter().map(|(it, _)| it.id));
        *self = next;
        Ok(outcome)
    }

    fn stow_part(&mut self, id: u64, units: u32) -> Result<(ItemInstance, u32)> {
        let id = match self.item_units(id) {
            all if units == all => id,
            _ => self.divide_pack(id, units)?,
        };
        let item = self.instance(id).context("missing item")?;
        let units = self.pickup_units(item);
        self.collect(item);
        self.finish_stow(item);
        Ok((item, units))
    }
}

#[cfg(test)]
mod tests;
