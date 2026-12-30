//! A dismantled sheet leaves separate physical ids for the charges of
//! one rag stack. Keep those ids in old saves and in the survivor's bag.
use super::{super::found::is_charge_stackable, gates, TransferPlace, World};
use crate::{Action, Item, Outcome, PickupGear, PickupProblem};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    /// Check the requested stack as a unit. A dismantled material may have
    /// one id per charge, while a pile put down from the hands has just one.
    /// Other items still need their ordinary pickup and ownership checks.
    pub fn pickup_material_preview(&self, ids: &[u64], amount: u32) -> Option<Outcome> {
        let first = self.instance(*ids.first()?)?;
        is_charge_stackable(self.map.catalog(), first.kind)
            .then(|| self.pile_preview(ids, amount))
            .flatten()
    }

    /// Whether the hands take a pile of this kind as one object.
    fn held_as_pile(&self, kind: Item) -> bool {
        is_charge_stackable(self.map.catalog(), kind)
            || self.holds_piles() && self.counted(kind) && kind != Item::Bandage
    }

    /// Whether the hands take this amount of the pile of `first` in one go.
    pub fn takes_as_pile(&self, first: u64, amount: u32) -> bool {
        self.holds_piles() && self.material_in_hand(first, amount).is_ok()
    }

    /// Why the marked part of a pile of other counted things, such as food,
    /// does not go into the bag. BN then offers the hands for all of it. One
    /// whole pack has its own question.
    pub fn pile_refusal(&self, ids: &[u64], amount: u32) -> Option<Outcome> {
        let whole = ids.first().is_some_and(|&id| self.item_units(id) == amount);
        (self.holds_piles() && !whole)
            .then(|| self.pile_preview(ids, amount))
            .flatten()
            .filter(|outcome| !matches!(outcome, Outcome::PickedUp(_)))
    }

    fn pile_preview(&self, ids: &[u64], amount: u32) -> Option<Outcome> {
        let first = self.instance(*ids.first()?)?;
        let units = u32::from(self.pack_charges(first.id)?);
        if amount < 2
            || !self.held_as_pile(first.kind)
            || units == 0
            || ids.len() != amount.div_ceil(units) as usize
            || !ids.windows(2).all(|pair| pair[0] < pair[1])
            || !matches!(
                self.pickup_preview(first.id),
                Outcome::PickedUp(_) | Outcome::NoStorage | Outcome::TooHeavy
            )
        {
            return None;
        }
        let mut left = amount;
        let mut weight = 0_u64;
        let mut volume = 0_u64;
        for &id in ids {
            if self.instance(id)?.position != first.position
                || self.foreign_item(id).is_some()
                || !self.same_item_stack(first.id, id)
                || self.holds_solids(id)
                || self.contents(id).is_some()
            {
                return None;
            }
            let take = units.min(left);
            let (mg, ml) = self.transfer_dimensions(id, take);
            left -= take;
            weight = weight.saturating_add(mg);
            volume = volume.saturating_add(ml);
        }
        if self.limited_inventory() {
            let load = self.load();
            if !load.can_lift(weight, self.lifts_overload()) {
                return Some(Outcome::TooHeavy);
            }
            if !load.can_store(weight, volume, self.lifts_overload()) {
                return Some(Outcome::NoStorage);
            }
        }
        Some(Outcome::PickedUp(first.kind))
    }

    /// The ids that hold the chosen amount of the pile of `first`.
    fn material_ids(&self, first: u64, amount: u32) -> Result<Vec<u64>> {
        let at = self
            .instance(first)
            .and_then(|it| it.position)
            .context("missing material")?;
        let group = self
            .pickup_groups(TransferPlace::Ground(at))
            .into_iter()
            .find(|ids| ids.first() == Some(&first))
            .context("missing material stack")?;
        let units = self.item_units(first);
        ensure!(units != 0, "empty material stack");
        let count = amount.div_ceil(units) as usize;
        let ids = group.get(..count).context("invalid material quantity")?;
        Ok(ids.to_vec())
    }

    /// Why BN asks before it takes this amount of the pile.
    pub fn material_problem(&self, first: u64, amount: u32) -> Option<PickupProblem> {
        let ids = self.material_ids(first, amount).ok()?;
        match self.pile_preview(&ids, amount)? {
            Outcome::TooHeavy => Some(PickupProblem::TooHeavy),
            Outcome::NoStorage => Some(PickupProblem::NoRoom),
            _ => None,
        }
    }

    /// Only a confirmed wield needs one physical id in the hands. Stage the
    /// exact group on a copy so cancellation and a failed swap keep every id.
    fn material_in_hand(&self, first: u64, amount: u32) -> Result<(Self, u64)> {
        ensure!(
            self.in_wave(gates::W_MAPGEN_RULES)
                && (self.holds_piles() || self.material_problem(first, amount).is_some()),
            "invalid material pickup"
        );
        let units = self.item_units(first);
        let ids = self.material_ids(first, amount)?;
        ensure!(self.pile_preview(&ids, amount).is_some(), "not a pile");
        let charges = u16::try_from(amount)?;
        let mut next = self.clone();
        let held = if amount < units {
            next.divide_pack(first, amount)?
        } else {
            if ids.len() > 1 {
                next.set_pack_charges(first, charges);
                let mut left = amount - units;
                for &id in &ids[1..] {
                    let take = units.min(left);
                    next.consume_material(id, u16::try_from(take)?);
                    left -= take;
                }
            }
            first
        };
        Ok((next, held))
    }

    /// Offer only swaps that work for the weight and size of the entire pile.
    pub fn material_wield_choices(&self, first: u64, amount: u32) -> Vec<PickupGear> {
        use PickupGear::*;
        let Ok((next, id)) = self.material_in_hand(first, amount) else {
            return vec![];
        };
        let old = next.weapon_instance();
        let holsters = old.into_iter().flat_map(|old| next.worn_holsters_for(old));
        [Wield, StowAndWield, DropAndWield, WearAndWield]
            .into_iter()
            .chain(holsters.map(HolsterAndWield))
            .filter(|&gear| matches!(next.pickup_equip_preview(id, gear), Outcome::Wielded(_)))
            .collect()
    }

    /// Recheck the pile and the old weapon on both live input and replay.
    pub fn wield_materials(
        &mut self,
        first: u64,
        amount: u32,
        gear: PickupGear,
    ) -> Result<Outcome> {
        let (mut next, id) = self.material_in_hand(first, amount)?;
        let outcome = next.apply(Action::EquipPickup(id, gear));
        ensure!(
            matches!(outcome, Outcome::Wielded(_)),
            "cannot wield this stack"
        );
        *self = next;
        Ok(outcome)
    }

    /// BN pays 100 moves for the selected charges together. Run the normal
    /// pickup first, so a hit or a change of map still stops at that id.
    pub fn pickup_materials(&mut self, ids: &[u64]) -> Result<usize> {
        ensure!(
            ids.len() >= 2
                && matches!(
                    self.pickup_material_preview(ids, u32::try_from(ids.len())?),
                    Some(Outcome::PickedUp(_))
                ),
            "invalid material stack"
        );
        let start = self.elapsed_moves();
        let here = self.player;
        let zone = self.active_zone().to_owned();
        let first = ids[0];
        let at = self.instance(first).context("missing material")?.position;
        ensure!(
            matches!(self.apply(Action::Pickup(first)), Outcome::PickedUp(_)),
            "material pickup failed"
        );
        let mut taken = 1;
        for &id in &ids[1..] {
            if self.player != here
                || self.active_zone() != zone
                || self.passed_out()
                || self.pickup_interrupted(start)
                || !self.instance(id).is_some_and(|it| it.position == at)
                || !self.same_item_stack(first, id)
                || self.foreign_item(id).is_some()
                || !matches!(self.pickup_preview(id), Outcome::PickedUp(_))
            {
                break;
            }
            let item = self.instance(id).expect("validated pickup");
            self.collect(item);
            self.finish_stow(item);
            taken += 1;
        }
        self.note_own_pickups(ids[1..taken].iter().copied());
        self.last_pickups.first_mut().context("missing pickup")?.1 = taken as u32;
        Ok(taken)
    }
}
