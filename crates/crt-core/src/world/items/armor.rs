//! The torso, glove and shield slots hold distinct physical items. Only the
//! shield has a chosen side, which is discarded when the shield comes off.

use super::{ItemInstance, Outcome, World};
use crate::{ArmorStats, BodyPart, Side};

#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Worn {
    pub(super) torso: Option<u64>,
    gloves: Option<u64>,
    shield: Option<(u64, Side)>,
}

impl Worn {
    pub(in crate::world) fn ids(self) -> impl Iterator<Item = u64> {
        [self.torso, self.gloves, self.shield.map(|(id, _)| id)]
            .into_iter()
            .flatten()
    }

    pub(super) fn slot(self, stats: ArmorStats) -> Option<u64> {
        if stats.is_shield() {
            self.shield.map(|(id, _)| id)
        } else if stats.is_gloves() {
            self.gloves
        } else {
            self.torso
        }
    }

    pub(super) fn without(mut self, id: u64) -> Self {
        if self.torso == Some(id) {
            self.torso = None;
        } else if self.gloves == Some(id) {
            self.gloves = None;
        } else if self.shield.is_some_and(|(shield, _)| shield == id) {
            self.shield = None;
        }
        self
    }
}

fn arm(side: Side) -> BodyPart {
    match side {
        Side::Left => BodyPart::ArmL,
        Side::Right => BodyPart::ArmR,
    }
}

impl World<'_> {
    pub fn gloves_instance(&self) -> Option<u64> {
        self.items.worn.gloves
    }

    pub fn shield_instance(&self) -> Option<u64> {
        self.items.worn.shield.map(|(id, _)| id)
    }

    pub fn shield_side(&self) -> Option<Side> {
        self.items.worn.shield.map(|(_, side)| side)
    }

    pub(in crate::world) fn shield_stats(&self) -> Option<ArmorStats> {
        self.armor_stats(self.instance(self.shield_instance()?)?.kind)
    }

    fn glove_stats(&self) -> Option<ArmorStats> {
        self.armor_stats(self.instance(self.gloves_instance()?)?.kind)
    }

    pub fn arm_encumbrance(&self, side: Side) -> u32 {
        let part = arm(side);
        let torso = self.armor().and_then(|kind| self.armor_stats(kind));
        torso.map_or(0, |a| a.encumbrance_on(part))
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
            .sum()
    }

    /// BN chooses the side with the lower existing burden on the parts
    /// the new item covers. Do not include a shield that is being replaced.
    fn preferred_side(&self, shield: ArmorStats) -> Side {
        let burden = |side| {
            let arm_cost = self
                .armor()
                .and_then(|kind| self.armor_stats(kind))
                .map_or(0, |a| a.encumbrance_on(arm(side)));
            let hand_cost = self
                .glove_stats()
                .filter(|a| shield.covers_hand(side, None) && a.covers_hand(side, None))
                .map_or(0, |a| u32::from(a.encumbrance));
            arm_cost + hand_cost
        };
        if burden(Side::Left) <= burden(Side::Right) {
            Side::Left
        } else {
            Side::Right
        }
    }

    pub(super) fn wearing(&self, id: u64, stats: ArmorStats) -> Worn {
        let mut worn = self.items.worn;
        if stats.is_shield() {
            worn.shield = Some((id, self.preferred_side(stats)));
        } else if stats.is_gloves() {
            worn.gloves = Some(id);
        } else {
            worn.torso = Some(id);
        }
        worn
    }

    pub(in crate::world) fn set_shield_side(&mut self, id: u64, side: Side) -> Outcome {
        if self.shield_instance() != Some(id) || self.shield_side() == Some(side) {
            return Outcome::Blocked;
        }
        self.items.worn.shield = Some((id, side));
        Outcome::ShieldSide(side)
    }

    pub(in crate::world) fn hands_restricted(&self) -> bool {
        self.shield_stats().is_some_and(ArmorStats::restricts_hands)
    }

    /// BN's item::is_two_handed for a medium human. Include liquid and
    /// compare the same integer number of 113 gram units as the engine.
    pub(super) fn needs_two_hands(&self, it: ItemInstance, weight_mg: u64) -> bool {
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

    pub(super) fn handling_moves(&self, it: ItemInstance) -> u32 {
        let (weight, volume) = self.dimensions(it);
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
