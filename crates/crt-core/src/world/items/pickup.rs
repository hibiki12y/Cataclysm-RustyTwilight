//! BN handle_problematic_pickup. Check both choices before moving anything,
//! including the old weapon. Earlier replays still use Action::Pickup.
use super::{Item, ItemInstance, Outcome, World};
use crate::{ArmorLayer, BodySite, PickupGear};

impl World<'_> {
    /// A garment or a pile of material can occupy the hands without becoming a weapon in the
    /// catalog, in the ordinary wield list or in combat previews.
    pub(super) fn can_hold_pickup(&self, id: u64, kind: Item) -> bool {
        self.can_wield_instance(id, kind)
            || (self.limited_inventory()
                && (self.armor_stats(kind).is_some()
                    || super::found::is_charge_stackable(self.map.catalog(), kind))
                && !self.needs_container(kind)
                && self.held_tool_stats(kind).is_some())
    }

    /// Check the live physical item again on confirmation and replay.
    pub fn pickup_equip_preview(&self, id: u64, gear: PickupGear) -> Outcome {
        use PickupGear::*;
        if !matches!(
            self.pickup_preview(id),
            Outcome::Worn(_) | Outcome::Wielded(_) | Outcome::NoStorage | Outcome::HandsBusy
        ) {
            return Outcome::Blocked;
        }
        let it = self.instance(id).expect("reachable pickup");
        let kind = it.kind;
        if gear == Wear {
            return if self
                .armor_stats(kind)
                .is_some_and(|a| self.free_armor_slot(kind, a))
                && self.wear_denial_of(kind).is_none()
                && !self.wool_allergy_blocks(kind)
                && !self.incompatible_gear(it)
            {
                Outcome::Worn(kind)
            } else {
                Outcome::Blocked
            };
        }
        if !self.can_hold_pickup(id, kind)
            || self.hands_denial(it).is_some()
            || self
                .weapon()
                .and_then(|old| self.item_definition(old))
                .is_some_and(|def| def.flags.contains("NO_UNWIELD"))
        {
            return Outcome::HandsBusy;
        }
        let ready = match (gear, self.weapon_instance()) {
            (Wield, None) => true,
            (StowAndWield, Some(old)) => matches!(self.gear_change(old), Outcome::Stowed(_)),
            (DropAndWield, Some(old)) => {
                self.can_drop_at(self.player)
                    && self
                        .instance(old)
                        .is_some_and(|held| self.drop_cost(old, held.count).is_ok())
            }
            _ => false,
        };
        if ready {
            Outcome::Wielded(kind)
        } else {
            Outcome::Blocked
        }
    }

    /// Character::item_wear_cost uses the garment's layer and the mean
    /// encumbrance of the covered body parts.
    fn pickup_wear_moves(&self, it: ItemInstance) -> u32 {
        let handling = f64::from(self.handling_moves(it));
        let moves = match self.armor_profile(it.kind).map(|p| p.layer) {
            Some(ArmorLayer::Underwear) => handling * 1.5,
            Some(ArmorLayer::Waist | ArmorLayer::Outer) => handling / 1.5,
            Some(ArmorLayer::Belted) => handling / 2.,
            _ => handling,
        };
        let (sum, count) = BodySite::ALL
            .into_iter()
            .filter_map(|site| self.site_cover(it.id, site))
            .filter(|&value| value > 0)
            .fold((0, 0), |(sum, count), value| (sum + value, count + 1));
        (moves * (f64::from(sum / count.max(1)) / 10.).max(1.)) as u32
    }

    pub(in crate::world) fn equip_pickup(
        &mut self,
        id: u64,
        gear: PickupGear,
        cost: &mut u32,
    ) -> Outcome {
        let slot = self.pickup_equip_preview(id, gear);
        if !matches!(slot, Outcome::Worn(_) | Outcome::Wielded(_)) {
            return slot;
        }
        let extra = match gear {
            PickupGear::Wear => self.pickup_wear_moves(self.instance(id).expect("checked garment")),
            PickupGear::Wield => 0,
            PickupGear::StowAndWield => self
                .handling_cost(self.weapon_instance().expect("checked weapon"))
                .expect("held item"),
            PickupGear::DropAndWield => {
                let old = self.weapon_instance().expect("checked weapon");
                let count = self.instance(old).expect("held item").count;
                #[cfg(feature = "lua")]
                if !self.allow_lua_item(crate::Action::Drop {
                    id: old,
                    count,
                    position: self.player,
                }) {
                    return Outcome::Blocked;
                }
                if !matches!(self.drop_item(old, count, self.player), Outcome::Dropped(_)) {
                    return Outcome::Blocked;
                }
                0
            }
        };
        *cost = cost.saturating_add(extra);
        self.finish_pickup(id, slot);
        slot
    }
}
