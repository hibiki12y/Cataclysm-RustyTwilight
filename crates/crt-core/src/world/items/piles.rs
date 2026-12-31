//! What BN counts by charges is one object on a square or in the bag, however
//! many packs came together (`item::merge_charges`). CRT keeps those packs
//! apart and joins them when the pile goes into the hands.
use super::super::{Outcome, World};
use super::found::is_charge_stackable;
use crate::{gates, Item};

#[cfg(test)]
mod tests;

impl World<'_> {
    pub(super) fn holds_piles(&self) -> bool {
        self.in_wave(gates::ITEMS_WIELD_STACK)
    }

    pub(super) fn counted(&self, kind: Item) -> bool {
        self.item_definition(kind)
            .is_some_and(|def| def.count_by_charges)
    }

    /// The other packs of the pile of `id`, ascending: equal but for their
    /// charges and at the same place. What is worn or held is not in a pile.
    fn pile_mates(&self, id: u64) -> Vec<u64> {
        let Some(it) = self.stored_item(id).filter(|it| !it.equipped) else {
            return Vec::new();
        };
        if !self.holds_piles() || !self.counted(it.kind) || !self.plain_pack(id) {
            return Vec::new();
        }
        let near: Vec<u64> = if let Some(hold) = self.cargo_hold(id) {
            let vehicle = self.vehicles().find(|v| v.id == hold.vehicle);
            vehicle.map_or(Vec::new(), |v| {
                let parts = v.cargo.iter().zip(&v.cargo_parts);
                let here = parts.filter(|&(_, &part)| part == hold.part);
                here.map(|(&other, _)| other).collect()
            })
        } else if self.instance(id).is_none() {
            return Vec::new();
        } else {
            let batches: Vec<_> = match it.position {
                Some(at) => self.items.ground_batches(at).collect(),
                None => {
                    let ids = self.items.carried.of(|kind| kind == it.kind);
                    ids.into_iter()
                        .filter_map(|first| self.items.batch(first))
                        .collect()
                }
            };
            batches
                .into_iter()
                .filter(|(_, batch)| batch.kind == it.kind)
                .flat_map(|(first, batch)| first..first + u64::from(batch.units()))
                .collect()
        };
        let mut room = u32::from(u16::MAX).saturating_sub(self.item_units(id));
        let mut mates: Vec<u64> = near
            .into_iter()
            .filter(|&other| {
                other != id
                    && self.stored_item(other).is_some_and(|it| !it.equipped)
                    && self.plain_pack(other)
                    && self.foreign_item(other) == self.foreign_item(id)
                    && self.same_but_charges(id, other)
            })
            .collect();
        mates.sort_unstable();
        mates.retain(|&other| {
            let left = room.checked_sub(self.item_units(other));
            room = left.unwrap_or(room);
            left.is_some()
        });
        mates
    }

    /// Join the pile of `id` into this pack, as it goes into the hands.
    pub(in crate::world) fn gather_pile(&mut self, id: u64) {
        let hold = self.cargo_hold(id);
        for mate in self.pile_mates(id) {
            // The line of a list has the letter of any of its packs.
            if self.item_letter(id).is_none() {
                if let Some(letter) = self.item_letter(mate) {
                    let _ = self.write_letter(id, Some(letter));
                }
            }
            let units = self.item_units(mate) as u16;
            match hold {
                Some(hold) => {
                    self.take_from_hold(mate, hold.vehicle)
                        .expect("listed cargo");
                    while self.consume_cargo_portion(mate) {}
                }
                None => self.consume_material(mate, units),
            }
            self.grow_pack(id, units);
        }
    }

    /// The same if this change takes the thing in hand.
    pub(in crate::world) fn gather_for(&mut self, id: u64, change: Outcome) {
        if matches!(change, Outcome::Wielded(_)) {
            self.gather_pile(id);
        }
    }

    fn grow_pack(&mut self, id: u64, units: u16) {
        let it = self.stored_item(id).expect("pack");
        if it.kind != Item::Bandage {
            let sum = self.item_units(id) as u16 + units;
            let full = self.full_pack(it.kind);
            if !self.items.cargo.contains_key(&id) {
                self.items.isolate(id);
            }
            self.items.set_portion(id, (sum != full).then_some(sum));
            return;
        }
        // The totals count the bandages and not the packs.
        let added = u32::from(units);
        let mut carried = 0;
        if let Some(batch) = self.items.cargo.get_mut(&id) {
            batch.count += units;
        } else {
            self.items.isolate(id).count += units;
            match it.position {
                Some(at) => self.items.add_ground(at, it.kind, added),
                None => carried = added,
            }
        }
        let quantity = self.items.quantities.entry(it.kind).or_default();
        quantity.total += added;
        quantity.carried += carried;
    }

    pub(super) fn full_pack(&self, kind: Item) -> u16 {
        let def = self.item_definition(kind);
        def.map_or(1, |def| def.default_charges.max(1))
    }

    /// Whether one object of this kind may hold more than a pack elsewhere
    /// than in the hands. Rounds and materials already do.
    fn piles_anywhere(&self, kind: Item) -> bool {
        kind == Item::Bandage
            || self.map.catalog().ammo_stats(kind).is_some()
            || is_charge_stackable(self.map.catalog(), kind)
    }

    /// Food and medicine that leave the hands become packs again, which is
    /// how a shop and a meal know them.
    pub(in crate::world) fn part_pile(&mut self, id: u64) {
        let Some(it) = self.instance(id) else { return };
        if !self.holds_piles() || !self.counted(it.kind) || self.piles_anywhere(it.kind) {
            return;
        }
        let full = self.full_pack(it.kind);
        while self.item_units(id) > u32::from(full) {
            // Without room for another object the pile stays whole.
            let Ok(pack) = self.divide_pack(id, full.into()) else {
                return;
            };
            self.items.set_portion(pack, None);
            if self.item_letter(pack).is_some() {
                let _ = self.write_letter(pack, None);
            }
        }
        if self.items.portion_of(id) == Some(full) {
            self.items.set_portion(id, None);
        }
    }

    /// The outcome of a change of gear with the whole pile. Joining it makes
    /// room in the bag, and its weight can need the second hand. Nothing else
    /// depends on it, so a list seldom needs the copy of the world.
    pub(super) fn with_whole_pile(
        &self,
        id: u64,
        outcome: Outcome,
        ask: impl Fn(&Self) -> Outcome,
    ) -> Outcome {
        let depends = match outcome {
            Outcome::Wielded(_) => self.one_hand_free(),
            Outcome::NoStorage => true,
            _ => false,
        };
        let view = depends.then(|| self.with_pile(id)).flatten();
        view.map_or(outcome, |view| ask(&view))
    }

    pub(super) fn one_hand_free(&self) -> bool {
        self.hands_restricted() || self.working_arms() < 2
    }

    /// A view with this pile in one object, if it is in several.
    pub(super) fn with_pile(&self, id: u64) -> Option<Self> {
        (!self.pile_mates(id).is_empty()).then(|| {
            let mut view = self.clone();
            view.gather_pile(id);
            view
        })
    }

    /// Whether a throw takes one charge off this pack, BN `avatar::throw_item`.
    pub(in crate::world) fn throws_one_charge(&self, id: u64) -> bool {
        self.loose_rounds(id).is_some_and(|n| n > 1)
            || self.holds_piles() && self.pack_charges(id).is_some_and(|n| n > 1)
    }
}
