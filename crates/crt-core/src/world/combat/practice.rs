//! What a fight teaches, as BN melee_train, on_dodge and on_hit do it.
use super::super::World;
use crate::{
    catalog::BuffEvent, world::gates, DamageType, ItemDefinition, MeleeAttack, SpecialAttack,
};

/// What one swing can teach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Lesson {
    /// A bare hand or an UNARMED_WEAPON.
    Unarmed,
    /// The cut, stab and bash damage of the attack that was used.
    Weapon { cut: u32, stab: u32, bash: u32 },
}

impl Lesson {
    /// `None` is a bare hand. The values are those of a new item: wear,
    /// strength, skills and criticals do not change the shares.
    pub(in crate::world) fn of(def: Option<&ItemDefinition>, attack: Option<&MeleeAttack>) -> Self {
        let Some(def) = def.filter(|d| !d.flags.contains("UNARMED_WEAPON")) else {
            return Self::Unarmed;
        };
        let (cut, stab, bash) = if let Some(attack) = attack {
            let unit = |kind| attack.unit(kind).map_or(0, |u| u32::from(u.amount));
            (
                unit(DamageType::Cut),
                unit(DamageType::Stab),
                unit(DamageType::Bash),
            )
        } else {
            let edge = u32::try_from(def.cutting).unwrap_or(0);
            let bash = u32::try_from(def.bashing).unwrap_or(0);
            if def.edge_type() == DamageType::Stab {
                (0, edge, bash)
            } else {
                (edge, 0, bash)
            }
        };
        Self::Weapon { cut, stab, bash }
    }

    /// Amounts before focus, in the order of BN. `roll(lo, hi)` includes both
    /// ends. BN practices `melee`, then `unarmed` or the three weapon shares,
    /// each with its own draw, also when a share is nothing.
    fn awards(
        self,
        landed: bool,
        mut roll: impl FnMut(u32, u32) -> u32,
    ) -> Vec<(&'static str, u32)> {
        let (lo, hi) = bounds(landed);
        let mut awards = vec![("melee", roll(lo, hi).div_ceil(2))];
        match self {
            Self::Unarmed => awards.push(("unarmed", roll(lo, hi))),
            Self::Weapon { cut, stab, bash } => {
                // Mod data can give values whose products pass u32.
                let total = [cut, stab, bash].map(u64::from).iter().sum::<u64>().max(1);
                for (skill, share) in [("cutting", cut), ("stabbing", stab), ("bashing", bash)] {
                    let part = (u64::from(share) * u64::from(roll(lo, hi))).div_ceil(total);
                    awards.push((skill, u32::try_from(part).unwrap_or(u32::MAX)));
                }
            }
        }
        awards
    }
}

/// The draws of one swing and the highest level that still learns.
fn bounds(landed: bool) -> (u32, u32) {
    if landed {
        (5, 10)
    } else {
        (2, 5)
    }
}

/// How an attack on the survivor calls BN on_dodge and on_hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) enum Contact {
    /// deal_melee_attack: the dodge event of a tie comes with a hit.
    Contest,
    /// A dodge check of its own: the dodge or the hit, never both.
    Exclusive {
        hit: bool,
    },
    /// Bile: one dodge event for every result.
    Always,
    Silent,
}

/// Amount and level cap of one dodge lesson.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::world) struct DodgeLesson {
    pub amount: u32,
    pub cap: u8,
}

impl DodgeLesson {
    fn new(amount: u32, cap: u32) -> Self {
        Self {
            amount,
            cap: u8::try_from(cap).unwrap_or(u8::MAX),
        }
    }
}

impl Contact {
    /// `hydraulic` is the upper-case SMASH of a mech.
    pub(in crate::world) fn of(special: Option<SpecialAttack>, hydraulic: bool) -> Self {
        use SpecialAttack::*;
        let Some(special) = special else {
            return Self::Contest;
        };
        match special {
            Smash if hydraulic => Self::Exclusive { hit: false },
            Bite | Scratch | Smash | HulkSwing | HulkLift | Impale | LesserImpale | Slam
            | Inject | Sting | Tentacle | LongSwipe | Stretch | CutThroat | Stagger | Dropkick
            | Execute => Self::Contest,
            AcidBarf | Lunge => Self::Exclusive { hit: true },
            Grab | GrabDrag | RangedPull => Self::Exclusive { hit: false },
            Boomer => Self::Always,
            Tazer | Acid | AcidAccurate | SpitSap | Leap | Shriek | ShriekAlert | ShriekStun
            | Howl | Rattle => Self::Silent,
        }
    }

    /// The lesson of on_dodge. `plain` is the melee skill of the species,
    /// `trained` the one of this animal.
    pub(in crate::world) fn dodged(self, plain: u16, trained: f32) -> Option<DodgeLesson> {
        let trained = trained as u32;
        let plain = u32::from(plain);
        match self {
            Self::Contest => Some(DodgeLesson::new(trained.saturating_mul(2), trained)),
            Self::Exclusive { .. } => Some(DodgeLesson::new(4 * plain, 2 * plain)),
            Self::Always => Some(DodgeLesson::new(10, 5)),
            Self::Silent => None,
        }
    }

    /// The lesson of on_hit.
    pub(in crate::world) fn struck(self, trained: f32) -> Option<DodgeLesson> {
        let trained = trained as u32;
        matches!(self, Self::Contest | Self::Exclusive { hit: true })
            .then(|| DodgeLesson::new(trained, trained))
    }
}

impl World<'_> {
    pub(in crate::world) fn combat_practice_enabled(&self) -> bool {
        self.in_wave(gates::COMBAT_WEAPON_PRACTICE)
            && self.combat_enabled()
            && self.training().is_some()
    }

    /// Character::melee_attack. A pilot returns before it trains, and bio_cqb
    /// teaches nothing.
    pub(in crate::world) fn practice_swing(&mut self, lesson: Lesson, landed: bool) {
        if !self.combat_practice_enabled() || self.bionic_active("bio_cqb") || self.piloting_mech()
        {
            return;
        }
        let Some(training) = &mut self.training else {
            return;
        };
        let awards = lesson.awards(landed, |lo, hi| training.roll(lo, hi));
        let cap = bounds(landed).1 as u8;
        for (skill, amount) in awards {
            self.practice(skill, amount, cap);
        }
    }

    /// Character::on_dodge.
    pub(in crate::world) fn practice_dodge(&mut self, lesson: Option<DodgeLesson>) {
        if !self.bionic_active("bio_cqb") {
            self.practice_failed_dodge(lesson);
        }
    }

    /// Character::on_hit, which does not ask for bio_cqb. BN also finishes it
    /// for the blow that killed the survivor.
    pub(in crate::world) fn practice_failed_dodge(&mut self, lesson: Option<DodgeLesson>) {
        if let Some(lesson) = lesson.filter(|_| self.combat_practice_enabled()) {
            self.practice("dodge", lesson.amount, lesson.cap);
        }
    }

    /// The on_dodge of BN mattack::boomer: a spent dodge, the lesson, the
    /// buffs and, next to the shooter, a counter.
    pub(in crate::world) fn dodge_bile(&mut self, index: usize, now: u64) {
        if !self.combat_practice_enabled() {
            return;
        }
        let state = self.combat_state();
        state.dodges = state.dodges.saturating_add(1);
        self.practice_dodge(Contact::Always.dodged(0, 0.0));
        self.trigger_buffs(BuffEvent::Dodge, now, now);
        let from = self.zombies[index].position;
        if from.x.abs_diff(self.player.x) <= 1 && from.y.abs_diff(self.player.y) <= 1 {
            self.counterattack(index, now, true);
        }
    }

    /// handle_action after a blow at terrain or furniture, mounted or not by
    /// an animal or a mech.
    pub(in crate::world) fn practice_smash(&mut self) {
        if !self.in_wave(gates::COMBAT_WEAPON_PRACTICE)
            || self.is_riding()
            || self.skill("melee") != 0
        {
            return;
        }
        let Some(training) = &mut self.training else {
            return;
        };
        let amount = training.roll(0, 1) * training.roll(0, 1);
        self.practice("melee", amount, 99);
    }
}

#[cfg(test)]
mod tests;
