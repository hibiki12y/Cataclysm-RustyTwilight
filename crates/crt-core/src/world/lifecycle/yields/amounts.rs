//! BN's butchery arithmetic (`butchery_drops_harvest`) and the damage of a
//! death (`mdeath::normal`), without a world.

use crate::{random::Random, Part, Yield};

/// What a body went through before the knife.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world::lifecycle) struct Condition {
    pub damage_level: u8,
    pub gibbed: bool,
    pub skinned: bool,
    pub quartered: bool,
    pub bled: bool,
    pub dressed: bool,
    pub botched: bool,
}

/// BN's item::damage_level(4).
pub(in crate::world::lifecycle) fn damage_level(damage: u32) -> u8 {
    match damage.min(4000) {
        0 => 0,
        n => (3 * (n - 1) / 3999 + 1) as u8,
    }
}

/// `rng_float`, which swaps reversed bounds.
pub(super) fn between(lo: f64, hi: f64, rolls: &mut Random) -> f64 {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    lo + (hi - lo) * rolls.uniform()
}

/// `rng`, both ends included.
pub(super) fn range(lo: i32, hi: i32, rolls: &mut Random) -> i32 {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    lo + rolls.below(u64::from(lo.abs_diff(hi)) + 1) as i32
}

/// Grams after the losses. `variation` is in -0.1..=0.1.
pub(super) fn mass(grams: u32, variation: f64, state: Condition) -> i32 {
    let grams = i32::try_from(grams).unwrap_or(i32::MAX);
    let mut mass = grams.saturating_add((f64::from(grams) * variation).round() as i32);
    if state.quartered {
        mass = (f64::from(mass) * 0.95) as i32;
    }
    for (cut, keeps) in [
        (state.gibbed, 0.85),
        (state.skinned, 0.85),
        (state.bled, 0.90),
    ] {
        if cut {
            mass = (keeps * f64::from(mass)).round() as i32;
        }
    }
    mass
}

pub(super) fn after_damage(amount: i32, part: Part, level: u8) -> i32 {
    use Part::*;
    let factor: f32 = match (level, part) {
        (2, Flesh) => 0.9,
        (2, Offal | Skin) | (3, Flesh) | (4, Bone) => 0.75,
        (3, Offal) | (4, Offal | Skin) => 0.,
        (3, Skin) | (4, Flesh) => 0.5,
        (3, Bone) => 0.9,
        _ => return amount,
    };
    (amount as f32 * factor).round() as i32
}

/// The amount of one entry before the method, without the bionic ones.
/// `skill` is the roll of this entry.
pub(super) fn raw_amount(
    entry: &Yield,
    mass: i32,
    skill: i32,
    state: Condition,
    rolls: &mut Random,
) -> i32 {
    let mut amount = if entry.mass_ratio != 0. {
        let grams = (entry.mass_ratio * mass as f32).round() as i32;
        after_damage(grams, entry.part, state.damage_level)
    } else {
        let [lo, hi] = [0, 1].map(|i| entry.base[i] + skill as f32 * entry.scale[i]);
        let roll = between(f64::from(lo), f64::from(hi), rolls).round() as i32;
        let roll = after_damage(roll.min(entry.max), entry.part, state.damage_level);
        roll.max(entry.base[0] as i32)
    };
    if state.gibbed && matches!(entry.part, Part::Flesh | Part::Bone) {
        amount /= 2;
    }
    amount
}

/// Grams to a number of items of `item_g` grams each.
pub(super) fn to_items(
    entry: &Yield,
    amount: i32,
    efficiency: f64,
    species_g: u32,
    item_g: u32,
) -> i32 {
    let amount = (f64::from(amount) * efficiency) as i32;
    let limit = species_g as f32 * entry.mass_ratio;
    let amount = (amount as f32).min(limit) as i32;
    (f64::from(amount) / f64::from(item_g)).ceil() as i32
}

/// The survivor and the tool. `quality` is None with claws alone: no penalty
/// in [`Hands::care`] and -50 in [`Hands::efficiency`].
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Hands {
    pub survival: u8,
    pub quality: Option<i16>,
    pub dexterity: u8,
}

impl Hands {
    /// BN's roll_butchery.
    pub fn care(&self, rolls: &mut Random) -> i32 {
        let mut shift = f64::from(self.survival);
        shift += between(0., f64::from(self.dexterity) - 8., rolls) / 4.;
        if let Some(quality) = self.quality.filter(|&q| q < 0) {
            shift -= between(0., -f64::from(quality) / 5., rolls);
        }
        shift.round() as i32
    }

    /// BN's roll_drops.
    pub fn efficiency(&self) -> f64 {
        let quality = self.quality.unwrap_or(-50).max(-50);
        0.5 * f64::from(self.survival) / 10.
            + 0.3 * (f64::from(quality) + 50.) / 100.
            + 0.2 * f64::from(self.dexterity) / 20.
    }

    /// The first ratio entry limits the tool for every later roll.
    pub fn limit(&mut self) {
        self.quality = Some(self.quality.unwrap_or(-50).max(-50));
    }
}

/// Damage of a body, and whether it was torn apart.
pub(in crate::world::lifecycle) fn death_damage(excess: u32, max_hp: u16) -> (u16, bool) {
    let max_hp = max_hp.max(1);
    let force = (2.5 * f64::from(excess) / f64::from(max_hp)) as f32;
    if force > 5. && excess > u32::from(max_hp) {
        (4000, true)
    } else {
        ((force * 1000.).floor().clamp(0., 4000.) as u16, false)
    }
}

/// The gib rounds without the die for a large body. -1 for a light blow:
/// clamp only after the die.
pub(super) fn gibs(excess: u32, max_hp: u16) -> i32 {
    let max_hp = max_hp.max(1);
    let force = (2.5 * f64::from(excess) / f64::from(max_hp)) as f32;
    (force.floor() - 1.).min(1. + f32::from(max_hp) / 5.) as i32
}

/// What one entry of flesh or bone throws about a torn body, in items.
pub(super) fn chunks(entry: &Yield, ratio: f32, species_g: u32, item_g: u32) -> u32 {
    (entry.mass_ratio / ratio / 10. * species_g as f32 / item_g as f32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::checkout;

    const HANDS: Hands = Hands {
        survival: 5,
        quality: Some(25),
        dexterity: 8,
    };

    /// The amounts of every entry with a ratio, without variation.
    fn cut(species: &str, hands: Hands, state: Condition, variation: f64) -> Vec<i32> {
        let data = checkout::data();
        let def = data.monster_definition(species).unwrap();
        let grams = (def.life.weight_mg / 1000) as u32;
        let mass = mass(grams, variation, state);
        let mut rolls = Random(1);
        data.body_yields(def)
            .unwrap()
            .iter()
            .filter(|e| e.mass_ratio != 0. && e.part != Part::Blood)
            .map(|e| {
                let item = data.item_definition(&e.drop).unwrap();
                let amount = raw_amount(e, mass, 5, state, &mut rolls);
                to_items(
                    e,
                    amount,
                    hands.efficiency(),
                    grams,
                    (item.weight_mg / 1000) as u32,
                )
            })
            .collect()
    }

    fn damaged(damage: u32) -> Condition {
        Condition {
            damage_level: damage_level(damage),
            ..Condition::default()
        }
    }

    /// The BN formula by hand for a zombie (81500 g) and a deer (87000 g) at
    /// survival 5, tool 25, dexterity 8: damage, the marks, skill and tool
    /// each change the numbers. A zombie at 0 damage gives ceil(11308/238).
    #[test]
    fn yields_follow_mass_damage_and_skill() {
        let zombie = |state| cut("mon_zombie", HANDS, state, 0.);
        assert_eq!(zombie(damaged(0)), [48, 19, 22]);
        assert_eq!(zombie(damaged(1333)), [48, 19, 22]);
        assert_eq!(zombie(damaged(1334)), [43, 17, 22]);
        assert_eq!(zombie(damaged(2667)), [36, 15, 20]);
        assert_eq!(zombie(damaged(4000)), [24, 10, 16]);
        let torn = Condition {
            gibbed: true,
            ..damaged(4000)
        };
        assert_eq!(zombie(torn), [11, 4, 7]);
        let bled = Condition {
            bled: true,
            ..damaged(0)
        };
        assert_eq!(zombie(bled), [43, 17, 20]);
        let deer = |hands, state| cut("mon_deer", hands, state, 0.);
        assert_eq!(
            deer(HANDS, damaged(0)),
            [53, 17, 4, 9, 5, 2, 2, 2, 48, 33, 20, 16]
        );
        assert_eq!(
            deer(HANDS, damaged(1334)),
            [47, 15, 3, 7, 4, 2, 2, 2, 48, 33, 15, 14]
        );
        assert_eq!(
            deer(HANDS, damaged(2667)),
            [40, 13, 3, 0, 4, 2, 0, 0, 43, 29, 10, 12]
        );
        assert_eq!(
            deer(HANDS, damaged(4000)),
            [27, 9, 2, 0, 3, 1, 0, 0, 36, 25, 0, 8]
        );
        let skinned = Condition {
            skinned: true,
            ..damaged(0)
        };
        assert_eq!(
            deer(HANDS, skinned),
            [45, 15, 3, 8, 4, 2, 2, 2, 41, 28, 17, 14]
        );
        let poor = Hands {
            survival: 0,
            quality: Some(0),
            ..HANDS
        };
        assert_eq!(
            deer(poor, damaged(0)),
            [22, 7, 2, 4, 2, 1, 1, 1, 20, 14, 8, 7]
        );
        let best = Hands {
            survival: 10,
            quality: Some(50),
            dexterity: 20,
        };
        assert_eq!(
            deer(best, damaged(0)),
            [95, 30, 6, 16, 8, 4, 4, 4, 87, 58, 35, 28]
        );
    }

    /// BN varies the mass by a tenth, and the limit of an amount uses the
    /// weight before that variation.
    #[test]
    fn the_mass_varies_by_a_tenth() {
        let at = |hands, v| cut("mon_zombie", hands, damaged(0), v);
        assert_eq!(at(HANDS, -0.1), [43, 17, 20]);
        assert_eq!(at(HANDS, 0.1), [53, 21, 24]);
        let best = Hands {
            survival: 10,
            quality: Some(50),
            dexterity: 20,
        };
        assert_eq!(at(best, 0.), [86, 34, 39]);
        assert_eq!(at(best, -0.1), [78, 31, 35]);
        assert_eq!(at(best, 0.1), [86, 34, 39]);
    }

    /// The four damage levels of BN start at 1, 1334, 2667 and 4000.
    #[test]
    fn damage_has_four_levels() {
        for (damage, level) in [
            (0, 0),
            (1, 1),
            (1333, 1),
            (1334, 2),
            (2666, 2),
            (2667, 3),
            (3999, 3),
            (4000, 4),
        ] {
            assert_eq!(damage_level(damage), level, "{damage}");
        }
    }

    /// An entry without a ratio takes its number from base and scale, is
    /// limited by `max` and never falls below the base.
    #[test]
    fn entries_without_a_ratio() {
        let mut entry = Yield {
            drop: "x".into(),
            part: Part::Offal,
            mass_ratio: 0.,
            base: [2., 2.],
            scale: [1., 1.],
            max: 5,
            flags: Default::default(),
            faults: Default::default(),
        };
        let take = |entry: &Yield, skill, level| {
            let state = Condition {
                damage_level: level,
                ..Condition::default()
            };
            raw_amount(entry, 1000, skill, state, &mut Random(3))
        };
        assert_eq!(take(&entry, 2, 0), 4);
        assert_eq!(take(&entry, 5, 0), 5);
        assert_eq!(take(&entry, 5, 4), 2);
        entry.base = [1., 1.];
        entry.scale = [0., 0.];
        assert_eq!(take(&entry, 5, 0), 1);
    }

    /// The skill roll and the efficiency of BN. A bad tool only costs until
    /// an entry with a ratio limits it to -50.
    #[test]
    fn care_and_efficiency() {
        let hands = |survival, quality, dexterity| Hands {
            survival,
            quality,
            dexterity,
        };
        for (h, d) in [
            (hands(0, Some(0), 8), 0.23),
            (hands(5, Some(25), 8), 0.555),
            (hands(10, Some(50), 20), 1.),
            (hands(0, Some(-50), 8), 0.08),
            (hands(0, Some(-250), 8), 0.08),
            (hands(0, None, 8), 0.08),
        ] {
            assert!((h.efficiency() - d).abs() < 1e-9, "{h:?}");
        }
        let spread = |h: Hands| {
            let mut rolls = Random(9);
            let all: Vec<_> = (0..2000).map(|_| h.care(&mut rolls)).collect();
            (*all.iter().min().unwrap(), *all.iter().max().unwrap())
        };
        assert_eq!(spread(hands(5, Some(0), 8)), (5, 5));
        assert_eq!(spread(hands(5, Some(0), 20)), (5, 8));
        assert_eq!(spread(hands(5, Some(0), 4)), (4, 5));
        let mut bad = hands(0, Some(-250), 8);
        assert_eq!(spread(bad), (-50, 0));
        bad.limit();
        assert_eq!(spread(bad), (-10, 0));
        let mut claws = hands(0, None, 8);
        assert_eq!(spread(claws), (0, 0));
        claws.limit();
        assert_eq!(spread(claws), (-10, 0));
    }

    /// BN's damage of a body and gib rounds for blows beyond the last hit
    /// point, with the trained maximum of a pet.
    #[test]
    fn a_hard_blow_spoils_the_body() {
        for (hp, over, damage, torn, rounds) in [
            (80, 0, 0, false, -1),
            (80, 10, 312, false, -1),
            (80, 43, 1343, false, 0),
            (80, 90, 2812, false, 1),
            (80, 128, 4000, false, 3),
            (80, 160, 4000, false, 4),
            (80, 161, 4000, true, 4),
            (60, 20, 833, false, -1),
            (88, 130, 3693, false, 2),
        ] {
            assert_eq!(death_damage(over, hp), (damage, torn), "{hp} {over}");
            assert_eq!(gibs(over, hp), rounds, "{hp} {over}");
        }
        assert_eq!(gibs(100, 5), 2);
    }
}
