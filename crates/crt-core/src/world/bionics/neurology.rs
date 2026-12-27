//! Toggles granted by a scenario or profession. Their effects are derived
//! from the installed devices, so switching them cannot change base stats.

use super::{Bionic, World};

pub(super) const MEMORY: &str = "bio_memory";
pub(super) const SYNAPTIC: &str = "bio_synaptic_regen";

/// Only the new character creation rules can introduce these devices. The
/// two powered switches use BN's one-second and periodic charge timers.
pub(super) fn scenario_switch(b: &Bionic, scenario_start: bool) -> bool {
    scenario_start
        && b.flags.contains("BIONIC_TOGGLED")
        && match b.id.as_str() {
            "bio_soporific" | "bio_shock_absorber" => b.upkeep_j == 0,
            MEMORY => b.time == 1,
            SYNAPTIC => b.time > 1,
            _ => false,
        }
}

fn adjusted_pace(moves: u32, bonus: f32) -> u32 {
    moves
        .saturating_add_signed((moves as f32 * bonus) as i32)
        .max(100)
}

impl World<'_> {
    pub(in crate::world) fn memory_coprocessor(&self) -> Option<&Bionic> {
        if !self.bionic_active(MEMORY) {
            return None;
        }
        self.map.catalog().bionic(MEMORY)
    }

    /// A completed manual can outlive both the charge and the implant. A
    /// shortened chapter still needs a matching device in the body's history.
    pub(in crate::world) fn memory_reading_minute(&self) -> Option<u32> {
        if self.has_bionic(MEMORY)
            || self
                .operations()
                .is_some_and(|o| o.installed_ever(|id| id == MEMORY))
        {
            return Some(adjusted_pace(
                6000,
                self.map.catalog().bionic(MEMORY)?.active_reading,
            ));
        }
        None
    }

    /// Focus used for practice, including the running coprocessor. Only the
    /// underlying focus pool decays after a lesson.
    pub fn effective_focus(&self) -> u16 {
        self.training().map_or(100, |training| {
            let extra = self.memory_coprocessor().map_or(0, |b| b.active_focus);
            training.focus_with_bonus(extra)
        })
    }

    /// Apply the reading enchantment after mutations and before complexity.
    pub(in crate::world) fn reading_pace(&self, moves: u32) -> u32 {
        let bonus = self.memory_coprocessor().map_or(0., |b| b.active_reading);
        adjusted_pace(moves, bonus)
    }

    /// The deployed padding affects movement but leaves the eyes clear.
    pub(super) fn absorber_encumbrance(&self, part: &str) -> u32 {
        if !self.bionic_active("bio_shock_absorber") {
            return 0;
        }
        let Some(b) = self.map.catalog().bionic("bio_shock_absorber") else {
            return 0;
        };
        let eyes = if part == "eyes" {
            b.active_eye_encumbrance
        } else {
            0
        };
        u32::from(b.active_encumbrance.saturating_add(eyes).max(0) as u16)
    }
}

#[cfg(test)]
mod tests;
