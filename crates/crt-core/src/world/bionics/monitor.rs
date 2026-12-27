//! The motion sensor and the blood analyzer on a newly created survivor.

use super::{SignKind, World, MOVES_PER_TURN};
use crate::{CombatCondition, Wake};
use anyhow::{ensure, Result};
use std::collections::BTreeSet;

impl World<'_> {
    /// Test each monster once after its turn, including friendly and unseen
    /// monsters. An attack may have killed it or moved its slot in the list.
    pub(in crate::world) fn check_motion_alarm(&mut self, slot: usize, second: u64) {
        let Some(sensor) = self.map.catalog().bionic("bio_alarm") else {
            return;
        };
        let cost = u64::from(sensor.trigger_j);
        if self.hp == 0 || self.bionic_power_j() < cost || !self.bionic_active("bio_alarm") {
            return;
        }
        let Some(i) = self.monster_index(slot) else {
            return;
        };
        let actor = &self.zombies[i];
        if actor.hp == 0
            || actor.is_hallucination()
            || self.distance_to(self.player, actor.position) > 5
        {
            return;
        }
        self.drain_bionic_power_j(cost);
        // Several monsters can cost power in the same second. Wake only once.
        if !self
            .implant_sign()
            .is_some_and(|s| s.kind == SignKind::MotionAlarm && s.second == second)
        {
            self.show_sign(SignKind::MotionAlarm, second);
            self.wake(Wake::Danger);
        }
    }

    /// Interrupt only the current interval. An earlier alert in a restored
    /// checkpoint cannot stop the next task.
    pub(in crate::world) fn motion_alarm_since(&self, start: u64) -> bool {
        self.implant_sign().is_some_and(|s| {
            s.kind == SignKind::MotionAlarm && s.second > start / u64::from(MOVES_PER_TURN)
        })
    }

    /// Earlier saves and imported characters retain their own supported devices.
    pub fn has_blood_analyzer(&self) -> bool {
        self.bionics.as_ref().is_some_and(|state| {
            state.module_rules().scenario_start && state.installed.contains_key("bio_blood_anal")
        })
    }

    /// BN charges only the activation cost, even for a negative result.
    pub fn analyze_blood_implant(&mut self) -> Result<()> {
        ensure!(
            self.hp > 0 && self.has_blood_analyzer(),
            "cannot analyze blood"
        );
        self.pay_activation("bio_blood_anal")
    }

    /// BN reports each effect type once, regardless of how many body parts
    /// have it. Different effect types may have identical test descriptions.
    pub fn blood_analysis_results(&self) -> Vec<(&str, bool)> {
        let mut effects: BTreeSet<_> = self
            .native_modifiers()
            .map(|e| e.id)
            .chain(self.dormant_effects().map(|e| e.id))
            .chain(self.stimulation_modifiers().into_iter().map(|e| e.id))
            .collect();
        if self
            .injuries()
            .is_some_and(|w| w.parts().any(|(_, part)| part.infected))
        {
            effects.insert("infected");
        }
        if self.fungal_infection().is_some() {
            effects.insert("fungus");
        }
        if self.exposure().is_some_and(|e| e.radiation > 0) {
            effects.insert("irradiated");
        }
        for condition in self.combat_conditions().keys() {
            effects.insert(match condition {
                CombatCondition::Poisoned => "poison",
                CombatCondition::BadlyPoisoned => "badpoison",
                CombatCondition::Weakened => "venom_weaken",
                _ => continue,
            });
        }
        if let Some(needs) = self.needs() {
            let parasites = needs.infestation.as_ref();
            let medicine = needs.disease.unwrap_or_default();
            for (id, present) in [
                ("tapeworm", parasites.is_some_and(|p| p.tapeworm)),
                ("bloodworms", parasites.is_some_and(|p| p.bloodworms)),
                ("brainworms", parasites.is_some_and(|p| p.brainworms)),
                ("paincysts", parasites.is_some_and(|p| p.paincysts)),
                ("weak_antibiotic", medicine.weak_antibiotic_seconds > 0),
                ("antibiotic", medicine.antibiotic_seconds > 0),
                ("strong_antibiotic", medicine.strong_antibiotic_seconds > 0),
                (
                    "pkill",
                    needs.effect_symptoms.is_some_and(|s| s.painkiller > 0),
                ),
            ] {
                if present {
                    effects.insert(id);
                }
            }
        }
        effects
            .into_iter()
            .filter_map(|id| {
                let kind = self.map.catalog().effect_type(id)?;
                (!kind.blood_analysis.is_empty())
                    .then_some((kind.blood_analysis.as_str(), kind.good))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
