//! Splints. They are worn like a garment but are no armor: they cover one
//! limb, add encumbrance there and take away the healing penalty of a broken
//! limb.

use crate::{gates, BodyPart, Item, Splint, World};

/// Raw moves of `takeoff_move_cost`.
pub(in crate::world) const SPLINT_OFF_MOVES: u32 = 250;

impl World<'_> {
    /// The splint data of a type, in games that can wear splints.
    pub fn splint_kind(&self, kind: Item) -> Option<Splint> {
        self.map
            .catalog()
            .splint(kind)
            .filter(|_| self.in_wave(gates::SM_TREATMENT) && self.injuries.is_some())
    }

    /// The worn splints and their limbs.
    pub fn splints(&self) -> &[(u64, BodyPart)] {
        self.items.worn.splints()
    }

    pub fn splinted(&self, part: BodyPart) -> bool {
        self.splints().iter().any(|&(_, limb)| limb == part)
    }

    /// The limb that a new splint of this type would go on. BN asks for a
    /// broken limb without one. The right one comes first.
    pub fn splint_place(&self, kind: Item) -> Option<BodyPart> {
        let splint = self.splint_kind(kind)?;
        let health = self.injuries.as_ref()?;
        let limbs = if splint.arm {
            [BodyPart::ArmR, BodyPart::ArmL]
        } else {
            [BodyPart::LegR, BodyPart::LegL]
        };
        limbs
            .into_iter()
            .find(|&limb| health.part(limb).fractured && !self.splinted(limb))
    }

    /// Encumbrance on the covered limb. A TINY wearer feels twice as much.
    pub(in crate::world) fn splint_encumbrance(&self, kind: Item) -> u32 {
        self.splint_kind(kind).map_or(0, |s| {
            u32::from(s.encumbrance) * if self.tiny_wearer() { 2 } else { 1 }
        })
    }

    /// Raw moves to put the splint on: `item_wear_cost` of an outer layer.
    /// There are no handcuffs yet; combat-tools brings them.
    pub fn splint_moves(&self, id: u64) -> Option<u32> {
        let it = self.instance(id)?;
        self.splint_kind(it.kind)?;
        let (weight, mut volume) = self.dimensions(it);
        if self.tiny_wearer() {
            volume = volume.saturating_mul(2);
        }
        let base = 100 + (volume / 20).min(200) as u32;
        let grab = if self.grabbed() { 2 } else { 1 };
        let (left, right) = (
            self.hand_encumbrance(crate::Side::Left),
            self.hand_encumbrance(crate::Side::Right),
        );
        let hands = if self.needs_two_hands(it, weight) {
            left + right
        } else {
            left.min(right)
        };
        let handling = (base * grab + hands).min(400);
        let bulk = (f64::from(self.splint_encumbrance(it.kind)) / 10.).max(1.);
        Some((f64::from(handling) / 1.5 * bulk) as u32)
    }
}
