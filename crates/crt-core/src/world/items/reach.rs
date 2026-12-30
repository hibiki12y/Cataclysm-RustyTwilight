//! What BN's item windows ask about things in reach: the ground within one
//! square counts as well as the bag. Nothing here changes the world.
use super::super::{Direction, Outcome, World};
use crate::{Item, ItemInstance, ItemUse, Point};

/// Why BN `Character::can_wield` or a pickup keeps an item out of the hands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WieldDenial {
    NoArms,
    /// This thing cannot leave the hands.
    HeldFast(Item),
    HandsHindered,
    OneArm,
    /// Heavy enough to need both arms of this survivor.
    TooWeakForOneArm,
    TooHeavy,
    NoRoom,
    Unsuitable,
}

impl<'a> World<'a> {
    /// The survivor's square first, then the squares around it.
    fn squares_in_reach(&self) -> impl Iterator<Item = Point> + '_ {
        let here = self.player;
        std::iter::once(here)
            .chain(
                Direction::ALL
                    .into_iter()
                    .filter_map(move |dir| here.neighbor(dir)),
            )
            .filter(|&at| self.can_pick_up_at(at))
    }

    /// The uses of the items on the ground in reach, as they would be with
    /// all of these items in the bag.
    pub fn ground_uses(&self) -> Vec<ItemUse<'a>> {
        let near: Vec<ItemInstance> = self
            .squares_in_reach()
            .flat_map(|at| self.ground_batches_at(at))
            .filter_map(|id| self.instance(id))
            .filter(|it| self.uses_of(it.kind).is_some_and(|uses| !uses.is_empty()))
            .filter(|it| {
                matches!(
                    self.pickup_preview(it.id),
                    Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
                )
            })
            .collect();
        if near.is_empty() {
            return Vec::new();
        }
        let mut next = self.clone();
        near.iter().for_each(|&it| next.collect(it));
        let mut uses = next.item_uses();
        uses.retain(|entry| near.iter().any(|it| it.id == entry.item));
        uses
    }

    /// None for a thing that no hand holds here. BN lists a weapon that
    /// cannot be taken now with the reason.
    pub fn wield_check(&self, id: u64) -> Option<Result<(), WieldDenial>> {
        let it = self.instance(id)?;
        let near = it.position.map_or(true, |at| self.can_pick_up_at(at));
        if self.hp == 0 || !near || !self.can_wield_instance(id, it.kind) {
            return None;
        }
        Some(self.wield_denial(it).map_or(Ok(()), Err))
    }

    pub(super) fn hands_denial(&self, it: ItemInstance) -> Option<WieldDenial> {
        let held = |id| self.instance(id).map(|it| WieldDenial::HeldFast(it.kind));
        if let Some(cuffs) = self.cuffs_locked() {
            return held(cuffs);
        }
        // A gun on its strap has to come into the hands like one of the bag.
        let slung = self.has_sling(it.id) && self.weapon_instance() != Some(it.id);
        if it.equipped && !slung {
            return None;
        }
        if self.working_arms() == 0 {
            return Some(WieldDenial::NoArms);
        }
        let mech = self.mech_weapon();
        let mech = mech.and_then(|name| self.map.catalog().item_kind(name));
        if let Some(weapon) = self.implant_weapon().or(mech) {
            return Some(WieldDenial::HeldFast(weapon));
        }
        if self.is_two_handed(it.id) {
            if self.hands_restricted() {
                return Some(WieldDenial::HandsHindered);
            }
            if self.working_arms() < 2 {
                let always = |flags: &crate::ItemDefinition| flags.flags.contains("ALWAYS_TWOHAND");
                return Some(if self.item_definition(it.kind).is_some_and(always) {
                    WieldDenial::OneArm
                } else {
                    WieldDenial::TooWeakForOneArm
                });
            }
        }
        None
    }

    fn wield_denial(&self, it: ItemInstance) -> Option<WieldDenial> {
        if let Some(reason) = self.hands_denial(it) {
            return Some(reason);
        }
        let outcome = match it.position {
            Some(_) => self.pickup_preview(it.id),
            None => self.wield_change(it.id),
        };
        let outcome = match (it.position, outcome) {
            // With no room in the bag it goes straight into empty hands.
            (Some(_), Outcome::PickedUp(_) | Outcome::Wielded(_)) | (None, _) => outcome,
            _ if self.any_grip(it.kind).is_none() => outcome,
            (Some(_), _) => match self.pickup_equip_preview(it.id, crate::PickupGear::Wield) {
                direct @ Outcome::Wielded(_) => direct,
                _ => outcome,
            },
        };
        match outcome {
            Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Stowed(_) => None,
            Outcome::TooHeavy => Some(WieldDenial::TooHeavy),
            Outcome::NoStorage => Some(WieldDenial::NoRoom),
            _ => Some(WieldDenial::Unsuitable),
        }
    }
}
