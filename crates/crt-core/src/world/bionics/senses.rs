//! Sense implants: terranian sonar, scent masking, sound dampeners and
//! enhanced hearing. Every rule is gated on [`gates::SM_BIONIC_SENSES`].

use super::super::{gates, senses::VIEW, World};
use crate::{Bionic, Point};

/// Switchable sense implants handled by this module.
const SWITCHES: &[&str] = &[
    "bio_ground_sonar",
    "bio_scent_mask",
    "bio_earplugs",
    "bio_ears",
];

/// One-shot travel/utility implants handled by `travel.rs`.
const ONCE: &[&str] = &["bio_teleport", "bio_probability_travel", "bio_magnet"];

/// Whether `id` is a switchable sense implant of this package.
pub(super) fn is_switch(id: &str) -> bool {
    SWITCHES.contains(&id)
}

/// Whether `id` is a one-shot travel/utility implant of this package.
pub(super) fn is_once(id: &str) -> bool {
    ONCE.contains(&id)
}

/// Whether `wave` allows installing this sense/travel implant.
pub(super) fn supported_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_SENSES)) && (is_switch(id) || is_once(id))
}

/// Whether `wave` allows toggling this sense implant on/off.
pub(super) fn switch_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_SENSES)) && is_switch(id)
}

fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl World<'_> {
    /// Whether the sense and travel bionic rules are active in this campaign.
    pub(in crate::world) fn sense_implants(&self) -> bool {
        self.in_wave(gates::SM_BIONIC_SENSES) && self.bionics.is_some()
    }

    /// Whether a one-shot sense/travel implant can be triggered right now.
    pub(super) fn bionic_sense_runs(&self, b: &Bionic) -> bool {
        self.sense_implants() && is_once(&b.id) && self.has_bionic(&b.id)
    }

    /// Whether `bio_ground_sonar` is powered on under this wave.
    pub fn ground_sonar(&self) -> bool {
        self.sense_implants() && self.bionic_active("bio_ground_sonar")
    }

    /// Whether `bio_scent_mask` is powered on under this wave.
    pub fn scent_masked(&self) -> bool {
        self.sense_implants() && self.bionic_active("bio_scent_mask")
    }

    /// Whether `bio_earplugs` is powered on under this wave.
    pub fn earplugs_active(&self) -> bool {
        self.sense_implants() && self.bionic_active("bio_earplugs")
    }

    /// Positions of living underground (burrowed) monsters detected by
    /// `bio_ground_sonar`, sorted and deduplicated by `(y, x)`.
    pub fn sensed_underground(&self) -> Vec<Point> {
        if !self.ground_sonar() {
            return Vec::new();
        }
        let reach = if self.mutation_powered("SHELL2") {
            2
        } else {
            VIEW
        };
        let mut found: Vec<Point> = self
            .monsters()
            .iter()
            .filter(|m| self.burrowed(m) && distance(self.player, m.position) <= reach)
            .map(|m| m.position)
            .collect();
        found.sort_by_key(|p| (p.y, p.x));
        found.dedup();
        found
    }

    /// BN `src/bionics.cpp`: turning on `bio_ears` turns off `bio_earplugs`,
    /// and turning on `bio_earplugs` turns off `bio_ears`.
    pub(super) fn mutual_ear_toggle(&mut self, id: &str) {
        if !self.sense_implants() {
            return;
        }
        let other = match id {
            "bio_ears" => "bio_earplugs",
            "bio_earplugs" => "bio_ears",
            _ => return,
        };
        if let Some(state) = &mut self.bionics {
            state.active.remove(other);
        }
    }
}
