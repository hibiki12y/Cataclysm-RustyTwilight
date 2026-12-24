//! How well a shot or a throw hits: BN's Creature::deal_projectile_attack.
//! `goodhit` is the miss distance after the dodge: 0 is a perfect hit, 1 a miss.

use crate::{random::Random, world::gates, BodyPart, World};

/// Who sends the projectile. Skill and stats narrow the spread of the body
/// part and raise the damage of a critical hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) struct Marksman {
    variance: f64,
    bonus: f64,
    cap: f64,
}

impl Marksman {
    /// `attributes` is dexterity plus perception. `rested` means full stamina
    /// after paying for the shot: BN divides two integers. `crits` is false
    /// for the gun of someone with NO_RANGED_CRIT.
    pub(in crate::world) fn survivor(
        attributes: u16,
        skill: u8,
        rested: bool,
        crits: bool,
    ) -> Self {
        let stats = 0.05 * (f64::from(attributes) - 16.0);
        let trained = 0.15 * f64::from(skill);
        let condition = if rested { 1.0 } else { 0.0 };
        Self {
            variance: (0.9 - (stats + trained) * condition).clamp(0.05, 0.9),
            bonus: if crits { trained + stats.max(0.0) } else { 0.0 },
            cap: if crits { f64::INFINITY } else { 1.1 },
        }
    }

    /// BN `Creature::deal_projectile_attack` for an NPC shooter: `attributes`
    /// is dexterity plus perception, `skill` is the gun's weapon skill, and
    /// `percent` is `Character::hp_percentage` (clamped to 1..=80%).
    pub(in crate::world) fn resident(attributes: u16, skill: u8, percent: i32) -> Self {
        let stats = 0.05 * (f64::from(attributes) - 16.0);
        let trained = 0.1 * f64::from(skill);
        let condition = (f64::from(percent) / 100.0).clamp(0.01, 0.8);
        Self {
            variance: (0.9 - (stats + trained) * condition).clamp(0.05, 0.9),
            bonus: trained + stats.max(0.0),
            cap: f64::INFINITY,
        }
    }
}

/// Where a monster can be hit and how much each part can take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) struct Build {
    head: Option<f64>,
    head_cap: f64,
    torso_cap: f64,
    limb_cap: f64,
}

impl Build {
    /// `flag` answers for one JSON monster flag.
    pub(in crate::world) fn from_flags(flag: impl Fn(&str) -> bool) -> Self {
        let zone = if flag("TINY_HEAD") {
            0.05
        } else if flag("SMALL_HEAD") {
            0.08
        } else {
            0.1
        };
        let head_cap = if flag("NO_HEAD_BONUS_CRIT") {
            1.5
        } else if flag("HEAD_BONUS_CRIT_1") {
            2.5
        } else if flag("HEAD_BONUS_CRIT_2") {
            3.0
        } else {
            2.0
        };
        let resistant = [
            ("PROJECTILE_RESISTANT_4", 0.2),
            ("PROJECTILE_RESISTANT_3", 0.5),
            ("PROJECTILE_RESISTANT_2", 0.8),
            ("PROJECTILE_RESISTANT_1", 1.1),
        ]
        .into_iter()
        .find_map(|(name, cap)| flag(name).then_some(cap));
        let torso = if flag("TORSO_BONUS_CRIT_2") {
            2.0
        } else if flag("TORSO_BONUS_CRIT_1") {
            1.75
        } else {
            1.5
        };
        Self {
            head: (!flag("NOHEAD")).then_some(zone),
            head_cap,
            torso_cap: resistant.unwrap_or(torso),
            limb_cap: resistant.unwrap_or(1.25),
        }
    }

    /// A resident: divided health pools, so BN allows no more than 1.5 on
    /// the head.
    pub(in crate::world) fn person() -> Self {
        Self {
            head: Some(0.1),
            head_cap: 1.5,
            torso_cap: 1.5,
            limb_cap: 1.25,
        }
    }

    fn cap(&self, part: BodyPart) -> f64 {
        match part {
            BodyPart::Head => self.head_cap,
            BodyPart::Torso => self.torso_cap,
            _ => self.limb_cap,
        }
    }
}

/// The result of one hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::world) struct Grade {
    pub(in crate::world) part: BodyPart,
    pub(in crate::world) severity: f64,
    /// A graze reduces the damage before armor.
    pub(in crate::world) graze: bool,
    pub(in crate::world) critical: bool,
}

pub(in crate::world) fn grade(goodhit: f64, by: &Marksman, on: &Build, rng: &mut Random) -> Grade {
    let mut severity = severity(goodhit);
    if goodhit <= 0.2 {
        severity += by.bonus * (0.2 - goodhit) * 5.0;
    }
    let part = location(goodhit, by.variance, on.head, rng);
    Grade {
        part,
        severity: severity.min(on.cap(part)).min(by.cap),
        graze: goodhit > 0.8,
        critical: goodhit < 0.2,
    }
}

/// Damage multiplier from accuracy alone.
pub(super) fn severity(error: f64) -> f64 {
    if error > 0.8 {
        (4.0 * (1.0 - error)).max(0.01)
    } else if error > 0.5 {
        1.6 - error
    } else if error > 0.2 {
        1.766 - error * 4.0 / 3.0
    } else {
        1.5
    }
}

/// The body part that a hit with this error lands on.
pub(super) fn location(error: f64, variance: f64, head: Option<f64>, rng: &mut Random) -> BodyPart {
    let hit = (error + rng.uniform() * (2.0 * variance) - variance).abs();
    if head.is_some_and(|zone| hit <= zone) {
        return BodyPart::Head;
    }
    if hit <= 0.2
        || (if hit <= 0.5 {
            rng.below(5) != 0
        } else if hit <= 0.8 {
            rng.below(2) == 0
        } else {
            rng.below(5) == 0
        })
    {
        return BodyPart::Torso;
    }
    [
        BodyPart::LegL,
        BodyPart::LegR,
        BodyPart::ArmL,
        BodyPart::ArmR,
    ][rng.below(4) as usize]
}

/// Factor that keeps a carcass whole, for a hit that would deal more than
/// 1.25 times the whole health. `total` is the damage before armor.
pub(in crate::world) fn intact(total: f64, hp: u16) -> Option<f64> {
    let ratio = total / f64::from(hp);
    (ratio > 1.25).then_some(1.0 / ratio)
}

impl World<'_> {
    /// Whether the player's shots and throws are graded.
    pub fn grades_shots(&self) -> bool {
        self.in_wave(gates::COMBAT_SHOT_GRADING)
    }
}

#[cfg(test)]
mod tests;
