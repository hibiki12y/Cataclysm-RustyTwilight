//! What BN's item windows ask about things in reach: the ground within one
//! square counts as well as the bag. Nothing here changes the world.
use super::super::{Direction, Outcome, World};
use crate::{gates, Item, ItemInstance, ItemUse, Point};
use std::borrow::Cow;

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

/// The place of a piece of cargo in reach.
#[derive(Clone, Copy, Debug)]
pub(super) struct CargoSpot {
    pub(super) vehicle: u32,
    pub(super) part: usize,
    at: Point,
}

impl<'a> World<'a> {
    /// What lies in the holds of standing vehicles beside the survivor, BN
    /// `inventory_selector::add_nearby_items`.
    fn cargo_beside(&self) -> Vec<(u64, CargoSpot)> {
        if !self.in_wave(gates::ITEMS_HAND_REACH) || self.transfer_ready().is_err() {
            return Vec::new();
        }
        let here = self.player;
        let beside = |at: Point| here.x.abs_diff(at.x) <= 1 && here.y.abs_diff(at.y) <= 1;
        let mut found = Vec::new();
        for v in self.vehicles() {
            if v.zone != self.active_zone() || v.speed != 0 || v.cargo.is_empty() {
                continue;
            }
            for (&id, &part) in v.cargo.iter().zip(&v.cargo_parts) {
                let at = v.parts.get(part).and_then(|p| v.position(p.offset));
                let near = at.filter(|&at| beside(at) && !self.vehicle_wall(here, at));
                let loose = |it: ItemInstance| {
                    self.item_definition(it.kind).map_or(true, |def| {
                        !def.liquid && !def.flags.contains("HIDDEN_ITEM")
                    })
                };
                if let Some(at) = near.filter(|_| self.cargo_item(id).is_some_and(loose)) {
                    let vehicle = v.id;
                    found.push((id, CargoSpot { vehicle, part, at }));
                }
            }
        }
        found.sort_unstable_by_key(|&(id, _)| id);
        found
    }

    pub(super) fn cargo_hold(&self, id: u64) -> Option<CargoSpot> {
        self.cargo_item(id)?;
        let mut beside = self.cargo_beside().into_iter();
        beside.find(|it| it.0 == id).map(|it| it.1)
    }

    /// The cargo that `a` and `w` of BN list, ascending by id.
    pub fn cargo_in_reach(&self) -> Vec<ItemInstance> {
        let ids = self.cargo_beside().into_iter();
        ids.filter_map(|(id, _)| self.cargo_item(id)).collect()
    }

    /// The square of an item in reach that is not carried.
    pub fn reach_square(&self, id: u64) -> Option<Point> {
        match self.instance(id) {
            Some(it) => it.position.filter(|&at| self.can_pick_up_at(at)),
            None => self.cargo_hold(id).map(|hold| hold.at),
        }
    }

    /// Whose cargo this is, if the survivor may not simply take it.
    pub(in crate::world) fn cargo_claim(&self, id: u64) -> Option<(u32, &str)> {
        let vehicle = self.cargo_hold(id)?.vehicle;
        let owner = self.foreign_item(id);
        let owner = owner.or_else(|| self.vehicle_theft_question(vehicle))?;
        Some((vehicle, owner))
    }

    /// Lay a piece of cargo under the survivor. False if it is gone.
    pub(super) fn lay_cargo(&mut self, id: u64, vehicle: u32) -> bool {
        if self.take_from_hold(id, vehicle).is_err() {
            return false;
        }
        let zone = self.active_zone().to_owned();
        self.drop_stored_items(&zone, self.player, std::iter::once(id));
        true
    }

    /// A view with this piece of cargo on the ground, where the rules of a
    /// pickup find it.
    pub(super) fn with_cargo_laid(&self, id: u64) -> Option<Self> {
        let hold = self.cargo_hold(id)?;
        let mut view = self.clone();
        view.lay_cargo(id, hold.vehicle).then_some(view)
    }

    /// The same for all cargo in reach. A list asks about every item, so it
    /// takes the view once.
    pub fn with_cargo_at_hand(&self) -> Cow<'_, Self> {
        let beside = self.cargo_beside();
        if beside.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut view = self.clone();
        for (id, hold) in beside {
            view.lay_cargo(id, hold.vehicle);
        }
        Cow::Owned(view)
    }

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

    /// The uses of the items on the ground and in the cargo in reach, as they
    /// would be with all of these items in the bag.
    pub fn ground_uses(&self) -> Vec<ItemUse<'a>> {
        let view = self.with_cargo_at_hand();
        let near: Vec<ItemInstance> = view
            .squares_in_reach()
            .flat_map(|at| view.ground_batches_at(at))
            .filter_map(|id| view.instance(id))
            .filter(|it| view.uses_of(it.kind).is_some_and(|uses| !uses.is_empty()))
            .filter(|it| {
                matches!(
                    view.pickup_preview(it.id),
                    Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Worn(_)
                )
            })
            .collect();
        if near.is_empty() {
            return Vec::new();
        }
        let mut next = view.into_owned();
        near.iter().for_each(|&it| next.collect(it));
        let mut uses = next.item_uses();
        uses.retain(|entry| near.iter().any(|it| it.id == entry.item));
        uses
    }

    /// None for a thing that no hand holds here. BN lists a weapon that
    /// cannot be taken now with the reason.
    pub fn wield_check(&self, id: u64) -> Option<Result<(), WieldDenial>> {
        if self.one_hand_free() {
            if let Some(whole) = self.with_pile(id) {
                return whole.wield_check(id);
            }
        }
        if let Some(laid) = self.with_cargo_laid(id) {
            return laid.wield_check(id);
        }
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
        let direct = self.in_wave(gates::ITEMS_HAND_REACH);
        let outcome = match it.position {
            Some(_) if direct => self.pickup_equip_preview(it.id, crate::PickupGear::Hold),
            Some(_) => self.pickup_preview(it.id),
            None => self.wield_change(it.id),
        };
        let outcome = match (it.position, outcome) {
            // With no room in the bag it goes straight into empty hands.
            (Some(_), Outcome::PickedUp(_) | Outcome::Wielded(_)) | (None, _) => outcome,
            _ if direct || self.any_grip(it.kind).is_none() => outcome,
            (Some(_), _) => match self.pickup_equip_preview(it.id, crate::PickupGear::Wield) {
                direct @ Outcome::Wielded(_) => direct,
                _ => outcome,
            },
        };
        match outcome {
            Outcome::PickedUp(_) | Outcome::Wielded(_) | Outcome::Stowed(_) => None,
            Outcome::TooHeavy => Some(WieldDenial::TooHeavy),
            // The survivor is asked where the held item goes.
            Outcome::NoStorage if direct && self.can_dispose_of_weapon() => None,
            Outcome::NoStorage => Some(WieldDenial::NoRoom),
            _ => Some(WieldDenial::Unsuitable),
        }
    }
}
