//! The arithmetic of a resident's defense. Nothing here needs a world.
use crate::{catalog::HitTable, BodyPart, DamageType};

/// What `Character::get_dodge` reads of a resident.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Agility {
    pub dexterity: i32,
    pub skill: u8,
    /// The `dodge_modifier` of the mutations, already floored.
    pub traits: i32,
    /// Encumbrance of both legs together.
    pub legs: u32,
    pub torso: u32,
    /// In a beartrap or a snare.
    pub snared: bool,
    /// Wearing `ROLLER_INLINE`, `ROLLER_QUAD`, or `ROLLER_ONE` under `SM_SKATE_BALANCE`.
    pub skates: bool,
    /// Has `PROF_SKATER`, softening the skate dodge penalty to /2 instead of /5.
    pub skater: bool,
    /// Dodges already spent in this turn. The first one is free.
    pub dodged: u32,
}

/// The dodge of a resident, not cut: an attack needs both bounds.
pub(super) fn agility(a: &Agility) -> f32 {
    let base = a.dexterity.max(0) as f32 / 4.0 + f32::from(a.skill) + a.traits as f32
        - a.legs as f32 / 20.0
        - a.torso as f32 / 10.0;
    let share = if a.snared { 0.5 } else { 1.0 };
    let wheeled = if a.skates {
        if a.skater {
            0.5
        } else {
            0.2
        }
    } else {
        1.0
    };
    (base * share * wheeled - 2.0 * a.dodged as f32).max(0.0)
}

/// The part that a blow strikes, BN `anatomy::select_body_part`. `size` is
/// the melee size penalty of the attacker, positive for a small one. A higher
/// `spread` of the hit roll favors the parts that are hard to reach.
pub(super) fn pick_part(table: &HitTable, size: i16, spread: i32, ticket: f64) -> BodyPart {
    let column = match size.signum() {
        1 => 0,
        0 => 1,
        _ => 2,
    };
    let weights = BodyPart::ALL.map(|part| {
        let odds = table.odds(part);
        let weight = odds.relative[column];
        if weight <= 0.0 {
            0.0
        } else if spread == 0 {
            weight
        } else {
            weight * f64::from(spread).powf(odds.difficulty)
        }
    });
    let mut left = ticket * weights.iter().sum::<f64>();
    for (part, weight) in BodyPart::ALL.into_iter().zip(weights) {
        if left < weight {
            return part;
        }
        left -= weight;
    }
    BodyPart::Torso
}

/// How often a wound of this kind and depth starts to bleed: 0 to 3.
pub(in crate::world) fn bleeds(kind: DamageType, dealt: u16) -> u16 {
    let sharp = matches!(
        kind,
        DamageType::Cut | DamageType::Stab | DamageType::Bullet
    );
    if sharp && dealt > 15 {
        (dealt / 25).clamp(1, 3)
    } else {
        0
    }
}

/// One kind of damage of a swing on its way through the armor.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Swing {
    pub kind: DamageType,
    /// Before the multiplier. The armor lowers it.
    pub amount: f32,
    pub multiplier: f32,
    /// What the attack leaves of a resistance.
    pub armor: f32,
    pub penetration: u32,
}

impl Swing {
    /// The damage as it stands, after the multiplier.
    pub fn value(&self) -> u16 {
        (self.amount * self.multiplier) as u16
    }

    /// BN `item::mitigate_damage`: the whole resistance also uses up the
    /// penetration for the layers below.
    pub fn stop(&mut self, resistance: u32) {
        let held = resistance.saturating_sub(self.penetration) as f32 * self.armor;
        self.amount = (self.amount - held).max(0.0);
        self.penetration = self.penetration.saturating_sub(resistance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dodge(dexterity: i32, skill: u8, legs: u32, torso: u32, snared: bool, dodged: u32) -> f32 {
        agility(&Agility {
            dexterity,
            skill,
            traits: 0,
            legs,
            torso,
            snared,
            skates: false,
            skater: false,
            dodged,
        })
    }

    /// The first dodge of a turn is free and each later one costs 2 points.
    /// Clothes and snares hinder. The values follow `Character::get_dodge`.
    #[test]
    fn agility_falls_with_each_dodge() {
        for (dodged, left) in [(0, 6.0), (1, 4.0), (2, 2.0), (3, 0.0)] {
            assert_eq!(dodge(12, 3, 0, 0, false, dodged), left);
        }
        assert_eq!(dodge(8, 0, 0, 0, false, 0), 2.0);
        assert_eq!(dodge(8, 0, 0, 0, false, 1), 0.0);
        assert_eq!(dodge(8, 0, 0, 20, false, 0), 0.0);
        assert_eq!(dodge(8, 0, 0, 5, false, 0), 1.5);
        assert_eq!(dodge(12, 3, 40, 0, false, 0), 4.0);
        assert_eq!(dodge(12, 3, 0, 0, true, 0), 3.0);
        assert_eq!(dodge(12, 3, 0, 0, true, 1), 1.0);
        let wheeled = |skater, dodged| {
            agility(&Agility {
                dexterity: 12,
                skill: 2,
                traits: 0,
                legs: 0,
                torso: 0,
                snared: false,
                skates: true,
                skater,
                dodged,
            })
        };
        assert!((wheeled(false, 0) - 1.0).abs() < 1e-6);
        assert!((wheeled(true, 0) - 2.5).abs() < 1e-6);
        assert!((wheeled(true, 1) - 0.5).abs() < 1e-6);
    }

    fn table() -> HitTable {
        HitTable::default()
    }

    /// The part is drawn from the sizes of `body_parts.json`, and a high roll
    /// favors the head by its difficulty 1.4. The tickets sit between the
    /// cumulated weights that BN's `select_body_part` gives.
    #[test]
    fn the_part_follows_size_and_accuracy() {
        let table = table();
        let pick = |size, spread, ticket| pick_part(&table, size, spread, ticket);
        assert_eq!(pick(0, 0, 0.34), BodyPart::Head);
        assert_eq!(pick(0, 10, 0.34), BodyPart::Torso);
        assert_eq!(pick(0, 10, 0.45), BodyPart::Head);
        assert_eq!(pick(-10, 10, 0.42), BodyPart::Torso);
        assert_eq!(pick(-10, 10, 0.50), BodyPart::Head);
        for step in 0..100 {
            let part = pick(15, 10, f64::from(step) / 100.0);
            assert!(!matches!(part, BodyPart::Head | BodyPart::Eyes), "{part:?}");
        }
    }

    /// Armor takes its resistance off the unscaled amount, and penetration is
    /// used up by the whole resistance of each layer (`item::mitigate_damage`).
    #[test]
    fn armor_comes_before_the_multiplier() {
        let swing = |amount, multiplier, armor, penetration| Swing {
            kind: DamageType::Cut,
            amount,
            multiplier,
            armor,
            penetration,
        };
        let mut s = swing(20.0, 1.25, 1.0, 0);
        assert_eq!(s.value(), 25);
        s.stop(18);
        assert_eq!(s.value(), 2);
        let mut s = swing(40.0, 1.0, 0.75, 0);
        s.stop(18);
        assert_eq!(s.value(), 26);
        let mut s = swing(40.0, 1.0, 1.0, 20);
        s.stop(18);
        s.stop(18);
        assert_eq!(s.value(), 24);
    }

    /// Only cuts, stabs and bullets above 15 bleed, one to three times.
    #[test]
    fn deep_cuts_bleed() {
        let cuts = [15, 16, 49, 50, 74, 75, 200].map(|n| bleeds(DamageType::Cut, n));
        assert_eq!(cuts, [0, 1, 1, 2, 2, 3, 3]);
        assert_eq!(bleeds(DamageType::Bash, 200), 0);
        assert_eq!(bleeds(DamageType::Heat, 200), 0);
    }
}
