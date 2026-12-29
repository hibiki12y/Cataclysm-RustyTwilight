//! What a projectile still carries while it flies, after BN's damage
//! instance: whole numbers only where BN cuts them.

use std::collections::BTreeSet;

use super::{Impact, ShotStats};
use crate::{DamageType, DamageUnit};

/// The ammo effects that change what a shot does to the squares it meets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct FlightTags {
    /// NO_PENETRATE_OBSTACLES.
    pub stops: bool,
    pub shot: bool,
    pub laser: bool,
    pub incendiary: bool,
    pub no_damage: bool,
    pub stream: bool,
    pub no_overshoot: bool,
    /// IGNITE, EXPLOSIVE or a gun with NO_RECOVER_AMMO.
    pub no_recovery: bool,
    /// The round carries its `drop` item.
    pub leaves_item: bool,
    /// IGNITE sets creatures alight. Kept out of the hash of the tags.
    #[serde(skip)]
    pub ignite: bool,
    /// NO_DAMAGE_SCALING: every hit deals its plain damage. Also kept out.
    #[serde(skip)]
    pub flat: bool,
    /// The effects that hold or weaken what is hit. Also kept out.
    #[serde(skip)]
    pub disabling: Disabling,
}

/// The ammo effects, or thrown item flags, that disable a creature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Disabling {
    pub tangle: bool,
    pub net: bool,
    pub blinds: bool,
    pub paralyze: bool,
    pub poison: bool,
    pub beanbag: bool,
    pub large_beanbag: bool,
}

/// The effect ids of `Disabling`, in the order of its fields.
const DISABLING: [&str; 7] = [
    "TANGLE",
    "NET_TANGLE",
    "BLINDS_EYES",
    "PARALYZEPOISON",
    "POISON",
    "BEANBAG",
    "LARGE_BEANBAG",
];

impl Disabling {
    pub(crate) fn from_tags(tags: &BTreeSet<String>) -> Self {
        let has = DISABLING.map(|id| tags.contains(id));
        let [tangle, net, blinds, paralyze, poison, beanbag, large_beanbag] = has;
        Self {
            tangle,
            net,
            blinds,
            paralyze,
            poison,
            beanbag,
            large_beanbag,
        }
    }

    fn flags(self) -> [bool; 7] {
        [
            self.tangle,
            self.net,
            self.blinds,
            self.paralyze,
            self.poison,
            self.beanbag,
            self.large_beanbag,
        ]
    }

    pub(crate) fn any(self) -> bool {
        self.flags().contains(&true)
    }

    pub(crate) fn join(self, other: Self) -> Self {
        Self {
            tangle: self.tangle || other.tangle,
            net: self.net || other.net,
            blinds: self.blinds || other.blinds,
            paralyze: self.paralyze || other.paralyze,
            poison: self.poison || other.poison,
            beanbag: self.beanbag || other.beanbag,
            large_beanbag: self.large_beanbag || other.large_beanbag,
        }
    }

    /// The ids of the effects that are set.
    pub(crate) fn ids(self) -> BTreeSet<String> {
        DISABLING
            .iter()
            .zip(self.flags())
            .filter(|&(_, set)| set)
            .map(|(&id, _)| id.to_owned())
            .collect()
    }
}

impl FlightTags {
    pub(crate) fn from_tags(tags: &BTreeSet<String>) -> Self {
        let any = |keys: &[&str]| keys.iter().any(|&key| tags.contains(key));
        Self {
            stops: any(&["NO_PENETRATE_OBSTACLES"]),
            shot: any(&["SHOT"]),
            laser: any(&["LASER"]),
            incendiary: any(&["INCENDIARY"]),
            no_damage: any(&["NO_DAMAGE"]),
            stream: any(&["STREAM", "STREAM_BIG", "JET"]),
            no_overshoot: any(&["NO_OVERSHOOT"]),
            no_recovery: any(&["IGNITE", "EXPLOSIVE"]),
            leaves_item: false,
            ignite: any(&["IGNITE"]),
            flat: any(&["NO_DAMAGE_SCALING"]),
            disabling: Disabling::from_tags(tags),
        }
    }

    /// The tags of a gun and of its cartridge.
    pub(crate) fn join(self, other: Self) -> Self {
        Self {
            stops: self.stops || other.stops,
            shot: self.shot || other.shot,
            laser: self.laser || other.laser,
            incendiary: self.incendiary || other.incendiary,
            no_damage: self.no_damage || other.no_damage,
            stream: self.stream || other.stream,
            no_overshoot: self.no_overshoot || other.no_overshoot,
            no_recovery: self.no_recovery || other.no_recovery,
            leaves_item: self.leaves_item || other.leaves_item,
            ignite: self.ignite || other.ignite,
            flat: self.flat || other.flat,
            disabling: self.disabling.join(other.disabling),
        }
    }
}

/// How an obstacle or a body shortens the flight, BN
/// `apply_overpenetration_penalty`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tire {
    /// Bullets and lasers lose range only.
    Bullet,
    /// Cut and stab outweigh bash.
    Arrow,
    Stone,
}

impl Tire {
    /// What is left of a count of squares, truncated.
    pub fn range(self, squares: usize) -> usize {
        match self {
            Self::Bullet => squares * 9 / 10,
            Self::Arrow => squares * 3 / 4,
            Self::Stone => squares / 2,
        }
    }

    fn damage(self) -> f32 {
        match self {
            Self::Bullet => 1.0,
            Self::Arrow => 0.75,
            Self::Stone => 0.5,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Energy {
    impacts: Vec<Impact>,
    pub tags: FlightTags,
}

fn impact(unit: &DamageUnit, penetration: f32) -> Impact {
    Impact {
        kind: unit.kind,
        amount: f32::from(unit.amount),
        penetration,
        armor_multiplier: 1.0,
        damage_multiplier: 1.0,
    }
}

impl Energy {
    pub fn of_shot(shot: &ShotStats) -> Self {
        Self {
            impacts: shot.impacts.clone(),
            tags: shot.flight,
        }
    }

    /// The acid and sap of monsters.
    pub fn of_units(units: &[DamageUnit], tags: FlightTags) -> Self {
        Self {
            impacts: units
                .iter()
                .map(|u| impact(u, f32::from(u.penetration)))
                .collect(),
            tags,
        }
    }

    /// BN `throw_item` adds half the throwing skill to every penetration.
    pub fn of_throw(units: &[DamageUnit], skill: u8, tags: FlightTags) -> Self {
        let extra = f32::from(skill) / 2.0;
        Self {
            impacts: units
                .iter()
                .map(|u| impact(u, f32::from(u.penetration) + extra))
                .collect(),
            tags,
        }
    }

    pub fn total(&self) -> f32 {
        self.impacts
            .iter()
            .map(|u| u.amount * u.damage_multiplier)
            .sum()
    }

    pub fn penetration(&self) -> f32 {
        self.impacts.iter().map(|u| u.penetration).sum()
    }

    pub fn armor(&self) -> f32 {
        self.impacts.iter().map(|u| u.armor_multiplier).product()
    }

    fn any(&self, kind: DamageType) -> bool {
        self.impacts
            .iter()
            .any(|u| u.kind == kind && u.amount > 0.0)
    }

    pub fn physical(&self) -> bool {
        use DamageType::{Bash, Bullet, Cut, Stab};
        [Bash, Cut, Stab, Bullet].into_iter().any(|k| self.any(k))
    }

    pub fn heat(&self) -> bool {
        self.any(DamageType::Heat)
    }

    pub fn tire(&self) -> Tire {
        let sum = |kind| {
            self.impacts
                .iter()
                .filter(|u| u.kind == kind)
                .map(|u| u.amount)
                .sum::<f32>()
        };
        let [bash, cut, stab] = [DamageType::Bash, DamageType::Cut, DamageType::Stab].map(sum);
        if bash + cut + stab <= 0.0 {
            Tire::Bullet
        } else if cut + stab >= bash {
            Tire::Arrow
        } else {
            Tire::Stone
        }
    }

    /// The damage that an obstacle left, out of what arrived, scales the
    /// damage and the penetration of every row (BN `map::shoot`).
    pub fn weaken(&mut self, start: f32, start_pen: f32, left: f32, pen: f32) {
        if left <= 0.0 {
            self.impacts.clear();
            return;
        }
        for unit in &mut self.impacts {
            if left < start {
                unit.damage_multiplier *= left / start;
            }
            if pen <= 0.0 {
                unit.penetration = 0.0;
            } else if start_pen > 0.0 {
                unit.penetration *= pen / start_pen;
            }
        }
    }

    /// The damage part of the penalty after an obstacle or a body.
    pub fn tired(&mut self, tire: Tire) {
        for unit in &mut self.impacts {
            unit.damage_multiplier *= tire.damage();
        }
    }

    /// BN `Creature::deal_projectile_attack`: the body keeps the share that
    /// armor stopped, then takes 10 damage and 5 penetration from each row.
    /// `before` arrived at the armor and `passed` went through, both after
    /// the grade of the hit.
    pub fn through_body(&mut self, before: u32, passed: u32) {
        let ratio = (passed as f32 / (before as f32).max(1.0)).min(1.0);
        for unit in &mut self.impacts {
            unit.amount = (unit.amount * ratio - 10.0).max(0.0);
            unit.penetration = (unit.penetration * ratio - 5.0).max(0.0);
        }
        if self.total() <= 0.0 {
            self.impacts.clear();
        }
    }

    /// The round as it now is, for a creature: the same rows as `base`.
    pub fn shot(&self, base: &ShotStats) -> ShotStats {
        let mut shot = base.clone();
        shot.impacts = base
            .impacts
            .iter()
            .map(|row| {
                let found = self.impacts.iter().find(|u| u.kind == row.kind);
                found.copied().unwrap_or(Impact {
                    amount: 0.0,
                    penetration: 0.0,
                    ..*row
                })
            })
            .collect();
        // As many rows as the round had, with what is left of each.
        for row in &mut shot.damage {
            let left = self.impacts.iter().find(|u| u.kind == row.kind);
            row.amount = left.map_or(0, |u| u.unit().amount);
            row.penetration = left.map_or(0, |u| u.unit().penetration);
        }
        shot
    }

    pub fn units(&self) -> Vec<DamageUnit> {
        self.impacts
            .iter()
            .map(Impact::unit)
            .filter(|u| u.amount > 0)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bullet(amount: u16, penetration: u16) -> Energy {
        let unit = DamageUnit {
            kind: DamageType::Bullet,
            amount,
            penetration,
        };
        Energy::of_units(&[unit], FlightTags::default())
    }

    /// Checks what a body takes from a projectile: it calls the BN formula of
    /// `Creature::deal_projectile_attack` with the four cases of armor,
    /// grade and grazing, and compares the remaining damage and penetration.
    #[test]
    fn a_body_takes_its_share_and_ten_damage() {
        let mut full = bullet(55, 24);
        full.through_body(55, 55);
        assert_eq!((full.total(), full.penetration()), (45.0, 19.0));
        // A grade of 1.266 makes 28 of 22: all of it goes through.
        let mut graded = bullet(22, 0);
        graded.through_body(28, 28);
        assert_eq!(graded.total(), 12.0);
        // Armor takes 10 of 30: two thirds, then minus 10.
        let mut armored = bullet(30, 0);
        armored.through_body(30, 20);
        assert!((armored.total() - 10.0).abs() < 0.001);
        let mut graze = bullet(30, 0);
        graze.through_body(1, 0);
        assert_eq!(graze.total(), 0.0);
    }

    /// Checks the three rows of the range penalty against BN, in whole
    /// numbers, and which damage kinds pick each row.
    #[test]
    fn the_range_penalty_depends_on_the_damage_kinds() {
        assert_eq!(bullet(30, 0).tire(), Tire::Bullet);
        assert_eq!(Tire::Bullet.range(15), 13);
        assert_eq!(Tire::Arrow.range(15), 11);
        assert_eq!(Tire::Stone.range(15), 7);
        let kind = |kind| DamageUnit {
            kind,
            amount: 10,
            penetration: 0,
        };
        let of = |u| Energy::of_units(&[u], FlightTags::default()).tire();
        assert_eq!(of(kind(DamageType::Stab)), Tire::Arrow);
        assert_eq!(of(kind(DamageType::Bash)), Tire::Stone);
    }
}
