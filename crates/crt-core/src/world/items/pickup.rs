//! BN handle_problematic_pickup. Check both choices before moving anything,
//! including the old weapon. Earlier replays still use Action::Pickup.
use super::{Item, ItemInstance, Outcome, World};
use crate::{gates, ArmorLayer, BodySite, PickupGear, PickupProblem};

impl World<'_> {
    /// BN lets the survivor hold any solid item. In CRT it does not become a
    /// weapon in the catalog, in the ordinary wield list or in combat previews.
    /// Of the things counted by charges only a pile of material can be held.
    pub(super) fn can_hold_pickup(&self, id: u64, kind: Item) -> bool {
        self.can_wield_instance(id, kind)
            || (self.limited_inventory()
                && (super::found::is_charge_stackable(self.map.catalog(), kind)
                    || (self.item_definition(kind)).is_some_and(|def| !def.count_by_charges))
                && !self.needs_container(kind)
                && self.held_tool_stats(kind).is_some())
    }

    /// The question of BN `pick_one_up` about this item. None if it goes
    /// straight into storage, or if the survivor cannot take it at all.
    pub fn pickup_problem(&self, id: u64) -> Option<PickupProblem> {
        let it = self.instance(id)?;
        if self.hp == 0
            || !it.position.is_some_and(|p| self.can_pick_up_at(p))
            || self.limited_inventory() && self.needs_container(it.kind)
        {
            return None;
        }
        let (weight, _) = self.dimensions(it);
        if self.limited_inventory() && !self.load().can_lift(weight, self.lifts_overload()) {
            return Some(PickupProblem::TooHeavy);
        }
        if self.filled_bucket(id) {
            return Some(PickupProblem::Filled);
        }
        matches!(
            self.pickup_preview(id),
            Outcome::Worn(_) | Outcome::Wielded(_) | Outcome::NoStorage | Outcome::HandsBusy
        )
        .then_some(PickupProblem::NoRoom)
    }

    /// Check the live physical item again on confirmation and replay.
    pub fn pickup_equip_preview(&self, id: u64, gear: PickupGear) -> Outcome {
        use PickupGear::*;
        if self.pickup_problem(id).is_none() {
            return Outcome::Blocked;
        }
        let it = self.instance(id).expect("reachable pickup");
        let kind = it.kind;
        if gear == Spill {
            // BN asks only for the room: the weight goes with the contents.
            let load = self.load();
            let volume = load.volume_ml.saturating_add(self.dimensions(it).1);
            return if !self.filled_bucket(id) {
                Outcome::Blocked
            } else if self.limited_inventory() && volume > load.storage_ml {
                Outcome::NoStorage
            } else {
                Outcome::PickedUp(kind)
            };
        }
        if gear == Wear {
            let clash = self
                .armor_instance_stats(id)
                .is_some_and(crate::ArmorStats::restricts_hands)
                && self
                    .weapon_instance()
                    .is_some_and(|held| self.is_two_handed(held));
            return if self.can_put_on(id, kind) && !clash {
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
            (WearAndWield, Some(old)) => {
                let kind = self.instance(old).expect("held item").kind;
                // What the survivor wears then can take up a hand.
                self.can_put_on(old, kind) && {
                    let mut next = self.clone();
                    next.wear_held(old);
                    next.hands_denial(it).is_none()
                }
            }
            (HolsterAndWield(holster), Some(old)) => {
                self.worn_holsters_for(old).any(|id| id == holster)
            }
            _ => false,
        };
        if ready {
            Outcome::Wielded(kind)
        } else {
            Outcome::Blocked
        }
    }

    fn can_put_on(&self, id: u64, kind: Item) -> bool {
        self.armor_instance_stats(id)
            .is_some_and(|armor| self.free_armor_slot_for(id, kind, armor))
            && self.wear_denial(id).is_none()
            && !self.wool_allergy_blocks(kind)
    }

    /// The worn holsters with room for this item, in the order of the clothes.
    pub fn worn_holsters_for(&self, id: u64) -> impl Iterator<Item = u64> + '_ {
        let worn = self.worn_armor_ids();
        worn.filter(move |&holster| self.can_holster(holster, id))
    }

    /// The moves of BN `Character::dispose_item` for the weapon. They come on
    /// top of those of the pickup.
    pub fn disposal_moves(&self, gear: PickupGear) -> Option<u32> {
        let old = self.weapon_instance()?;
        match gear {
            PickupGear::StowAndWield => self.handling_cost(old),
            PickupGear::DropAndWield => Some(0),
            PickupGear::WearAndWield => Some(self.pickup_wear_moves(self.instance(old)?)),
            PickupGear::HolsterAndWield(holster) => self.holster_moves(holster, old),
            _ => None,
        }
    }

    /// Put on what is in the hands. Its contents go first, as in BN.
    fn wear_held(&mut self, id: u64) {
        if self.stow_spills(id) {
            self.empty_bucket(id);
        }
        let armor = self.armor_instance_stats(id).expect("checked garment");
        self.items.isolate(id);
        self.items.equip_weapon(None);
        self.items.worn = self.wearing(id, armor);
        self.put_on(id);
        self.put_away_drink(id);
    }

    /// Character::item_wear_cost uses the garment's layer and the mean
    /// encumbrance of the covered body parts.
    fn pickup_wear_moves(&self, it: ItemInstance) -> u32 {
        let handling = f64::from(self.handling_moves(it));
        let moves = match self.armor_instance_profile(it.id).map(|p| p.layer) {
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
        if !matches!(
            slot,
            Outcome::Worn(_) | Outcome::Wielded(_) | Outcome::PickedUp(_)
        ) {
            return slot;
        }
        let stowed = self
            .weapon_instance()
            .filter(|_| gear == PickupGear::StowAndWield);
        let disposal = self.disposal_moves(gear).unwrap_or(0);
        let extra = match gear {
            PickupGear::Wear => self.pickup_wear_moves(self.instance(id).expect("checked garment")),
            PickupGear::Wield => 0,
            PickupGear::Spill => {
                self.empty_bucket(id);
                0
            }
            PickupGear::StowAndWield => disposal,
            PickupGear::WearAndWield => {
                let old = self.weapon_instance().expect("checked weapon");
                #[cfg(feature = "lua")]
                if !self.lua_try_wear(old) {
                    return Outcome::Blocked;
                }
                self.wear_held(old);
                #[cfg(feature = "lua")]
                self.lua_on_item_wear(old);
                disposal
            }
            PickupGear::HolsterAndWield(holster) => {
                let old = self.weapon_instance().expect("checked weapon");
                self.nest(old, holster);
                #[cfg(feature = "lua")]
                self.lua_on_unwield(old);
                disposal
            }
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
        // A bucket keeps its contents in the hands, as in BN.
        self.finish_pickup(id, slot, matches!(slot, Outcome::Wielded(_)));
        if let Some(old) = stowed {
            self.spill_stowed(old);
        }
        slot
    }

    /// The type of the first thing in a container, solid or liquid.
    pub fn first_content(&self, id: u64) -> Option<Item> {
        let solid = self.items.nested.children(id).first();
        solid
            .and_then(|&child| self.nested_instance(child))
            .map(|it| it.kind)
            .or_else(|| self.contents(id).map(|liquid| liquid.kind))
    }

    /// Whether this item in the hands loses its contents in storage.
    pub fn stow_spills(&self, id: u64) -> bool {
        self.in_wave(gates::B_OPEN_VESSELS) && self.filled_bucket(id)
    }

    /// BN `Character::dispose_item`: a filled bucket is emptied before it goes
    /// from the hands into storage. Older games keep their rule.
    pub(super) fn spill_stowed(&mut self, id: u64) {
        if self.stow_spills(id) {
            self.spill_bucket(id, self.player);
        }
    }

    /// Empty a bucket on the ground. As in BN `handle_liquid_or_spill` solids
    /// go into storage if they fit. A liquid goes to the survivor's feet.
    fn empty_bucket(&mut self, id: u64) {
        let at = self.player;
        if self.holds_standing_drink(id) {
            return self.spill_drink(id, at);
        }
        let bucket = self.instance(id).expect("checked bucket");
        for child in self.items.nested.children(id).to_vec() {
            // Leave room for the bucket itself.
            let (load, size) = (self.load(), self.nested_dimensions(child));
            let volume = load
                .volume_ml
                .saturating_add(self.dimensions(bucket).1)
                .saturating_add(size.map_or(0, |(_, volume)| volume));
            let fits = !self.limited_inventory() || volume <= load.storage_ml;
            if !fits || self.unnest(child).is_err() {
                self.unwrap_item(child, at);
                self.settle_unwrapped(child, at);
            }
        }
    }
}
