//! Clothing, gloves and a shield retain distinct physical identities. Only the
//! shield has a chosen side, which is discarded when the shield comes off.

mod burden;
mod layers;
mod powered;

use super::{Item, ItemInstance, Outcome, World};
use crate::world::gates;
use crate::{ArmorProfile, ArmorStats, BodyPart, CoverPart, Side, SplitArmor};

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct Worn {
    /// Clothing and shield in dressing order for ties on a blocking layer.
    /// Other garments keep their original position before gloves and shield.
    layers: Vec<u64>,
    gloves: Option<u64>,
    shield: Option<(u64, Side)>,
    /// Splints and their limbs. They are no armor.
    splints: Vec<(u64, BodyPart)>,
}

impl Worn {
    fn shield_id(&self) -> Option<u64> {
        self.shield.map(|(id, _)| id)
    }

    fn shield_index(&self) -> usize {
        self.shield_id()
            .and_then(|id| self.layers.iter().position(|&old| old == id))
            .unwrap_or(self.layers.len())
    }

    fn clothing(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.layers
            .iter()
            .copied()
            .filter(|&id| Some(id) != self.shield_id())
    }

    /// Everything that is worn.
    pub(in crate::world) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.armor().chain(self.splints.iter().map(|&(id, _)| id))
    }

    /// The worn armor, without the splints.
    fn armor(&self) -> impl Iterator<Item = u64> + '_ {
        let (inner, outer) = self.layers.split_at(self.shield_index());
        inner
            .iter()
            .copied()
            .chain(self.gloves)
            .chain(outer.iter().copied())
    }

    pub(super) fn remove(&mut self, id: u64) {
        self.layers.retain(|&old| old != id);
        self.splints.retain(|&(old, _)| old != id);
        if self.gloves == Some(id) {
            self.gloves = None;
        } else if self.shield.is_some_and(|(shield, _)| shield == id) {
            self.shield = None;
        }
    }

    pub(in crate::world) fn splints(&self) -> &[(u64, BodyPart)] {
        &self.splints
    }

    pub(super) fn splinted_with(&self, id: u64, limb: BodyPart) -> Self {
        let mut next = self.clone();
        next.splints.push((id, limb));
        next
    }

    pub(super) fn take_splints(&mut self) -> Vec<(u64, BodyPart)> {
        std::mem::take(&mut self.splints)
    }

    pub(super) fn set_splints(&mut self, splints: Vec<(u64, BodyPart)>) {
        self.splints = splints;
    }

    pub(super) fn without(&self, id: u64) -> Self {
        let mut next = self.clone();
        next.remove(id);
        next
    }
}

fn arm(side: Side) -> BodyPart {
    match side {
        Side::Left => BodyPart::ArmL,
        Side::Right => BodyPart::ArmR,
    }
}

impl World<'_> {
    /// Return each worn item once, even if it covers more than one part.
    pub fn worn_armor_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.items.worn.armor()
    }

    pub fn armor_profile(&self, item: Item) -> Option<ArmorProfile> {
        if self.shield_gear {
            if let Some(shield) = self.map.catalog().blocking_armor(item) {
                return Some(shield.1);
            }
        }
        if self.radiation_gear {
            if let Some(suit) = self.map.catalog().radiation_suit(item) {
                return Some(suit.1);
            }
        }
        if self.thermoregulation_enabled() && self.combat_enabled() {
            if let Some((_, profile)) = self.map.catalog().extremity_gear(item) {
                return Some(profile);
            }
        }
        if self.environment.is_some() {
            if let Some((_, mask, _)) = self.respirator(item) {
                return Some(mask);
            }
        }
        if self.keen_senses() {
            if let Some((_, profile)) = self.map.catalog().sense_gear(item) {
                return Some(profile);
            }
        }
        self.map
            .catalog()
            .armor_profile(item)
            .or_else(|| self.split_armor(item).map(|split| split.profile))
    }

    /// Armor with different values per body part. This does not ask for
    /// combat: imports place damaged copies before they enable it.
    pub fn split_armor(&self, item: Item) -> Option<SplitArmor> {
        if !self.in_wave(gates::ITEMS_SPLIT_ARMOR) {
            return None;
        }
        self.map.catalog().split_armor(item)
    }

    /// Character::run_cost adds the burden of feet and legs to a step. Only
    /// split garments count so far. `items-encumbrance-effects` replaces
    /// this sum with the one of all garments and must not add a second one.
    pub(in crate::world) fn split_stride(&self) -> f32 {
        let (feet, legs) = self
            .items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .filter(|armor| armor.is_split())
            .fold((0, 0), |(feet, legs), a| {
                (
                    feet + a.encumbrance_foot(Side::Left) + a.encumbrance_foot(Side::Right),
                    legs + a.encumbrance_on(BodyPart::LegL) + a.encumbrance_on(BodyPart::LegR),
                )
            });
        let implants =
            |ids: [&str; 2]| -> u32 { ids.map(|id| self.implant_encumbrance(id)).iter().sum() };
        let feet = feet + implants(["foot_l", "foot_r"]);
        let legs = legs + implants(["leg_l", "leg_r"]);
        (feet as f32 * 2.5 + legs as f32 * 1.5) / 10.0
    }

    fn split_clothing(&self) -> impl Iterator<Item = ArmorStats> + '_ {
        self.items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .filter(|armor| armor.is_split())
    }

    /// The old single-slot API presents the outermost layer on the torso.
    pub fn armor_instance(&self) -> Option<u64> {
        let mut clothing = self.items.worn.clothing();
        if !self.combat_enabled() {
            return clothing.next_back();
        }
        clothing
            .filter(|&id| {
                self.armor_stats(self.items.batches[&id].kind)
                    .is_some_and(|a| a.covers(BodyPart::Torso))
            })
            .max_by_key(|id| {
                self.armor_profile(self.items.batches[id].kind)
                    .map(|p| p.layer)
            })
    }

    pub fn armor_damage(&self, id: u64) -> Option<u32> {
        let (_, batch) = self.items.batch(id)?;
        self.armor_stats(batch.kind)?;
        Some(batch.damage)
    }

    pub(in crate::world) fn set_armor_damage(&mut self, id: u64, damage: u32) {
        debug_assert!(self.worn_armor_ids().any(|worn| worn == id));
        #[cfg(feature = "lua")]
        if let Some(item) = self.instance(id) {
            self.lua_durability(item.kind, self.armor_damage(id).unwrap_or_default(), damage);
        }
        self.items.isolate(id).damage = damage;
    }

    /// The blow can break a storage garment even when its pockets are full.
    /// The carried contents remain available to move or drop after the hit.
    pub(in crate::world) fn destroy_armor(&mut self, id: u64) {
        debug_assert!(self.worn_armor_ids().any(|worn| worn == id));
        self.items.worn.remove(id);
        self.eject_tool_cell(id);
        self.spill_at_item(id);
        self.items.consume_one(id);
    }

    pub fn clothing_encumbrance(&self, part: BodyPart) -> u32 {
        self.items
            .worn
            .clothing()
            .filter_map(|id| self.armor_instance_stats(id))
            .map(|armor| armor.encumbrance_on(part))
            .sum::<u32>()
            + self
                .splints()
                .iter()
                .filter(|&&(_, limb)| limb == part)
                .filter_map(|&(id, _)| self.items.batch(id))
                .map(|(_, batch)| self.splint_encumbrance(batch.kind))
                .sum::<u32>()
            + self.implant_encumbrance(part.id())
    }

    pub fn gloves_instance(&self) -> Option<u64> {
        self.items.worn.gloves
    }

    pub fn shield_instance(&self) -> Option<u64> {
        self.items.worn.shield_id()
    }

    pub fn shield_side(&self) -> Option<Side> {
        self.items.worn.shield.map(|(_, side)| side)
    }

    pub(in crate::world) fn shield_stats(&self) -> Option<ArmorStats> {
        self.armor_instance_stats(self.shield_instance()?)
    }

    fn glove_stats(&self) -> Option<ArmorStats> {
        self.armor_instance_stats(self.gloves_instance()?)
    }

    pub fn arm_encumbrance(&self, side: Side) -> u32 {
        let part = arm(side);
        self.clothing_encumbrance(part)
            + self
                .shield_stats()
                .filter(|a| a.covers_on(part, self.shield_side()))
                .map_or(0, |a| u32::from(a.encumbrance))
    }

    pub fn hand_encumbrance(&self, side: Side) -> u32 {
        [self.glove_stats(), self.shield_stats()]
            .into_iter()
            .flatten()
            .filter(|a| a.covers_hand(side, self.shield_side()))
            .map(|a| u32::from(a.encumbrance))
            .sum::<u32>()
            + self
                .split_clothing()
                .map(|a| a.encumbrance_hand(side))
                .sum::<u32>()
            + self.implant_encumbrance(match side {
                Side::Left => "hand_l",
                Side::Right => "hand_r",
            })
    }

    /// BN chooses the side with the lower existing burden on the parts
    /// the new item covers. Do not include a shield that is being replaced.
    fn preferred_side(&self, shield: ArmorStats) -> Side {
        let burden = |side| {
            let arm_cost = self.clothing_encumbrance(arm(side));
            let hand_cost = self
                .glove_stats()
                .filter(|a| shield.covers_hand(side, None) && a.covers_hand(side, None))
                .map_or(0, |a| u32::from(a.encumbrance));
            let split_cost: u32 = self
                .split_clothing()
                .filter(|_| shield.covers_hand(side, None))
                .map(|a| a.encumbrance_hand(side))
                .sum();
            arm_cost + hand_cost + split_cost
        };
        if burden(Side::Left) <= burden(Side::Right) {
            Side::Left
        } else {
            Side::Right
        }
    }

    /// A shirt and trousers can share a layer. Replacing a full suit can
    /// displace both items, which must fit into the remaining pockets together.
    fn overlaps(&self, old_id: u64, new: Item, stats: ArmorStats) -> bool {
        let old = self.items.batches[&old_id].kind;
        let data = self.map.catalog();
        if self.filter_gear
            && data.gas_mask_filter(old).is_some()
            && data.gas_mask_filter(new).is_some()
        {
            // BN permits overlapping respirators, but a second rigid helmet
            // must still displace the first one.
            return data.filter_hood(old).is_some() && data.filter_hood(new).is_some();
        }
        if old == new {
            return true;
        }
        if self.expedition_badge(old) || self.expedition_badge(new) {
            return false;
        }
        if !self.combat_enabled() {
            return true;
        }
        let (Some(a), Some(b)) = (self.armor_profile(old), self.armor_profile(new)) else {
            return true;
        };
        if self.map.catalog().mask(old).is_some() && self.map.catalog().mask(new).is_some() {
            return true;
        }
        let previous = self.armor_stats(old).expect("worn garment");
        if stats.is_split() || previous.is_split() {
            return a.layer == b.layer
                && CoverPart::ALL.into_iter().any(|part| {
                    self.covers_part(new, stats, part) && self.covers_part(old, previous, part)
                });
        }
        a.layer == b.layer
            && (BodyPart::ALL
                .into_iter()
                .any(|p| stats.covers(p) && previous.covers(p))
                || [Side::Left, Side::Right]
                    .into_iter()
                    .any(|side| stats.covers_foot(side) && previous.covers_foot(side)))
    }

    /// Whether clothing covers one of BN's twelve parts, so that split
    /// garments also clash on hands and mouth.
    fn covers_part(&self, kind: Item, armor: ArmorStats, part: CoverPart) -> bool {
        match part {
            CoverPart::Body(part) => armor.covers(part),
            CoverPart::Mouth => armor.covers_mouth() || self.respirator(kind).is_some(),
            CoverPart::Hand(side) => armor.covers_hand(side, None) || armor.suit_contact[0],
            CoverPart::Foot(side) => armor.covers_foot(side) || armor.suit_contact[1],
        }
    }

    /// Character::can_wear permits at most MAX_WORN_PER_TYPE copies.
    pub(super) fn filter_limit_reached(&self, kind: Item) -> bool {
        if !self.filter_gear || self.map.catalog().gas_mask_filter(kind).is_none() {
            return false;
        }
        let only_one = self
            .item_definition(kind)
            .is_some_and(|d| d.flags.contains("ONLY_ONE"));
        self.worn_armor_ids()
            .filter(|id| self.items.batches[id].kind == kind)
            .nth(usize::from(!only_one))
            .is_some()
    }

    pub(super) fn free_armor_slot(&self, kind: Item, stats: ArmorStats) -> bool {
        if self.mutation_blocks_gear(kind) || self.filter_limit_reached(kind) {
            return false;
        }
        let worn = &self.items.worn;
        if stats.is_shield() {
            worn.shield.is_none()
        } else if stats.is_gloves() {
            worn.gloves.is_none()
        } else {
            !worn.clothing().any(|old| self.overlaps(old, kind, stats))
        }
    }

    pub(super) fn wearing(&self, id: u64, stats: ArmorStats) -> Worn {
        let mut worn = self.items.worn.clone();
        if stats.is_shield() {
            if let Some(old) = worn.shield_id() {
                worn.remove(old);
            }
            worn.shield = Some((id, self.preferred_side(stats)));
            worn.layers.push(id);
        } else if stats.is_gloves() {
            worn.gloves = Some(id);
        } else {
            let kind = self.items.batch(id).expect("selected garment").1.kind;
            let shield = worn.shield_id();
            worn.layers
                .retain(|&old| Some(old) == shield || !self.overlaps(old, kind, stats));
            // BN inserts new armor after existing pieces on its layer. Retain
            // that tie in the saved worn ids without reordering other clothes.
            let over_shield = shield.is_some_and(|sid| {
                self.map
                    .catalog()
                    .blocking_armor(kind)
                    .is_some_and(|(_, guard)| {
                        self.armor_profile(self.items.batches[&sid].kind)
                            .is_some_and(|s| s.layer == guard.layer)
                    })
            });
            if over_shield {
                worn.layers.push(id);
            } else {
                worn.layers.insert(worn.shield_index(), id);
            }
        }
        worn
    }

    pub(in crate::world) fn set_shield_side(&mut self, id: u64, side: Side) -> Outcome {
        if let Some(at) = self.splints().iter().position(|&(splint, _)| splint == id) {
            return self.swap_splint(at, side);
        }
        if self.shield_instance() != Some(id) || self.shield_side() == Some(side) {
            return Outcome::Blocked;
        }
        self.items.worn.shield = Some((id, side));
        Outcome::ShieldSide(side)
    }

    /// BN `change_side`: a splint can also go to a healthy limb, but only to
    /// one without a splint.
    fn swap_splint(&mut self, at: usize, side: Side) -> Outcome {
        let limb = self.items.worn.splints[at].1;
        let leg = matches!(limb, BodyPart::LegL | BodyPart::LegR);
        let next = match (leg, side) {
            (false, Side::Left) => BodyPart::ArmL,
            (false, Side::Right) => BodyPart::ArmR,
            (true, Side::Left) => BodyPart::LegL,
            (true, Side::Right) => BodyPart::LegR,
        };
        if next == limb || self.splinted(next) {
            return Outcome::Blocked;
        }
        self.items.worn.splints[at].1 = next;
        Outcome::ShieldSide(side)
    }

    pub(in crate::world) fn hands_restricted(&self) -> bool {
        self.shield_stats().is_some_and(ArmorStats::restricts_hands)
    }

    /// BN's item::is_two_handed for a medium human. Include liquid and
    /// compare the same integer number of 113 gram units as the engine.
    pub(in crate::world) fn needs_two_hands(&self, it: ItemInstance, weight_mg: u64) -> bool {
        let strength = self.survivor().map_or(8, |s| s.strength);
        self.item_definition(it.kind)
            .is_some_and(|def| def.flags.contains("ALWAYS_TWOHAND"))
            || weight_mg / 113_000 > u64::from(strength) * 4
    }

    pub fn is_two_handed(&self, id: u64) -> bool {
        self.instance(id)
            .is_some_and(|it| self.needs_two_hands(it, self.dimensions(it).0))
    }

    pub(super) fn incompatible_gear(&self, it: ItemInstance) -> bool {
        if self.weapon_stats(it.kind).is_some() {
            self.hands_restricted() && self.is_two_handed(it.id)
        } else {
            self.armor_stats(it.kind)
                .is_some_and(ArmorStats::restricts_hands)
                && self
                    .weapon_instance()
                    .is_some_and(|id| self.is_two_handed(id))
        }
    }

    /// Raw Character::item_handling_cost. Worn and wielded drops use their
    /// own removal costs. Apply the survivor's speed only to elapsed time.
    pub fn handling_cost(&self, id: u64) -> Option<u32> {
        Some(self.handling_moves(self.instance(id)?))
    }

    pub(in crate::world) fn handling_moves(&self, it: ItemInstance) -> u32 {
        let (weight, volume) = self.dimensions(it);
        self.handling_cost_for_size(it, weight, volume)
    }

    /// Use the dimensions of the selected charges, rounded once for the pack.
    pub(in crate::world) fn handling_cost_for_size(
        &self,
        it: ItemInstance,
        weight: u64,
        volume: u64,
    ) -> u32 {
        let left = self.hand_encumbrance(Side::Left);
        let right = self.hand_encumbrance(Side::Right);
        let penalty = if self.needs_two_hands(it, weight) {
            left + right
        } else {
            left.min(right)
        };
        (100 + (volume / 20).min(200) as u32 + penalty).min(400)
    }
}
