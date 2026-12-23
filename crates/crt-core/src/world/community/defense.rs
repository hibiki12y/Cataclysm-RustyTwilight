//! How a resident evades an attack. The dodge is that of BN's person: a
//! quarter of the dexterity and the skill, less what the clothes hinder.
use super::{teachers::Distribution, World};
use crate::{random::Random, BodyPart};
use serde::Serialize;
use serde_json::Value;

const DEXTERITY_SALT: u64 = 0x6e70_635f_6465_7874;

/// The dexterity of a class. An imported person has the saved number.
#[derive(Clone, Debug, Serialize)]
pub(super) enum Dexterity {
    Class(Option<Distribution>),
    Saved(u8),
}

impl Dexterity {
    pub(super) fn class(row: &Value) -> Self {
        Self::Class(Distribution::read(&row["bonus_dex"]))
    }

    pub(super) fn plain(&self) -> bool {
        matches!(self, Self::Class(None))
    }

    /// BN rolls `dice(4, 3)` and adds the bonus of the class. The roll comes
    /// from its own seed, so it is the same at every call and after a reload.
    fn value(&self, seed: u64) -> i32 {
        match self {
            Self::Saved(value) => i32::from(*value),
            Self::Class(bonus) => {
                let mut rolls = Random(seed);
                let dice: i32 = (0..4).map(|_| 1 + rolls.below(3) as i32).sum();
                let bonus = bonus.as_ref().and_then(|b| b.roll(&mut rolls));
                dice.saturating_add(bonus.unwrap_or(0)).max(0)
            }
        }
    }
}

impl World<'_> {
    /// The dexterity that serves every blow and dodge of a resident.
    pub(in crate::world) fn resident_dexterity(&self, id: u32) -> i32 {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return 8;
        };
        let class = c.data.templates().get(&npc.template).map(|t| &t.class);
        let Some(class) = class.and_then(|class| c.data.classes().get(class)) else {
            return 8;
        };
        let seed = c.teacher_seed.unwrap_or(0);
        class
            .dexterity
            .value(seed ^ DEXTERITY_SALT ^ u64::from(npc.id))
    }

    /// dexterity / 4 + dodge skill - encumbrance, not below zero.
    pub(in crate::world) fn resident_dodge(&self, id: u32) -> f32 {
        let (Some(c), Some(npc)) = (self.community.as_ref(), self.npc(id)) else {
            return 0.0;
        };
        if c
            .data
            .templates()
            .get(&npc.template)
            .and_then(|t| c.data.classes().get(&t.class))
            .is_none()
        {
            return 0.0;
        }
        let seed = c.teacher_seed.unwrap_or(0);
        let dexterity = self.resident_dexterity(id);
        // One level serves lessons and fights.
        let skill = c
            .skill_levels(npc, seed)
            .and_then(|mut levels| levels.find(|&(skill, _, _)| skill == "dodge"))
            .map_or(0, |(_, _, level)| level);
        let burden = |part| {
            npc.gear
                .iter()
                .flat_map(|gear| &gear.worn)
                .filter_map(|&worn| self.armor_stats(self.cargo_item(worn)?.kind))
                .map(|armor| armor.encumbrance_on(part))
                .sum::<u32>() as f32
        };
        (dexterity as f32 / 4.0 + f32::from(skill)
            - (burden(BodyPart::LegL) + burden(BodyPart::LegR)) / 20.0
            - burden(BodyPart::Torso) / 10.0)
            .max(0.0)
    }
}

mod rules;
#[cfg(test)]
mod tests;
