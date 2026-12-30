//! Survivor-only disease timers. BN's player_hardcoded_effects.cpp checks
//! wound age before adjusting it. All limbs share the same active doses.
//! Each dose from iuse.cpp adds twelve hours (Creature::add_effect).
//! Acute symptoms and foodborne parasites live in parasites.rs.
//! Health uses CRT's integer nutrition scale.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Item, Needs, World};
use crate::Medicine;

const MAX: u32 = i32::MAX as u32;
const DOSE: u32 = 12 * 3600;

/// Remaining whole turns. The world's movement clock owns sub-turn time.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Disease {
    pub weak_antibiotic_seconds: u32,
    pub antibiotic_seconds: u32,
    pub strong_antibiotic_seconds: u32,
    pub recover_seconds: u32,
}

impl Disease {
    pub(super) fn valid(self) -> bool {
        self.weak_antibiotic_seconds <= MAX
            && self.antibiotic_seconds <= MAX
            && self.strong_antibiotic_seconds <= MAX
            && self.recover_seconds <= MAX
    }

    pub(super) fn dosed(self, medicine: Medicine) -> bool {
        let left = match medicine {
            Medicine::WeakAntibiotic => self.weak_antibiotic_seconds,
            Medicine::Antibiotic => self.antibiotic_seconds,
            Medicine::StrongAntibiotic => self.strong_antibiotic_seconds,
            Medicine::Antiparasitic => 0,
        };
        left > 0
    }

    fn elapse(&mut self, seconds: u32) {
        for timer in [
            &mut self.weak_antibiotic_seconds,
            &mut self.antibiotic_seconds,
            &mut self.strong_antibiotic_seconds,
            &mut self.recover_seconds,
        ] {
            *timer = timer.saturating_sub(seconds);
        }
    }
}

impl Needs {
    /// Return the number of independent pain rolls. Preview never rolls.
    pub(super) fn take_medicine(&mut self, medicine: Medicine) -> u8 {
        let timers = self.disease.as_mut().expect("disease enabled");
        let timer = match medicine {
            Medicine::Antiparasitic => return self.clear_parasites(),
            Medicine::WeakAntibiotic => &mut timers.weak_antibiotic_seconds,
            Medicine::Antibiotic => &mut timers.antibiotic_seconds,
            Medicine::StrongAntibiotic => &mut timers.strong_antibiotic_seconds,
        };
        *timer = timer.saturating_add(DOSE).min(MAX);
        0
    }
}

impl World<'_> {
    pub fn enable_disease_progression(&mut self) -> Result<()> {
        let needs = self
            .needs
            .as_mut()
            .context("disease requires survival needs")?;
        ensure!(
            self.elapsed_moves == 0 && self.injuries.is_some() && needs.disease.is_none(),
            "disease progression requires a new campaign with injuries"
        );
        needs.disease = Some(Disease::default());
        Ok(())
    }

    pub fn disease_progression_enabled(&self) -> bool {
        self.needs().is_some_and(|n| n.disease.is_some())
    }

    pub fn medicine(&self, item: Item) -> Option<Medicine> {
        if !self.disease_progression_enabled() {
            return None;
        }
        Some(self.item_definition(item)?.medicine?.0)
    }
}

/// A neutral context preserves the exact pre-disease recovery roll and
/// progression, including for old campaigns with nonzero health.
pub(super) struct WoundCare<'a> {
    timers: Option<&'a mut Disease>,
    health: i32,
    pub(super) resistant: bool,
    phase: u64,
    /// The seconds in which a bleed hurt.
    pub(super) bled: Vec<u64>,
}

impl<'a> WoundCare<'a> {
    pub(super) fn new(needs: Option<&'a mut Needs>, resistant: bool, phase: u64) -> Self {
        let mut care = Self {
            timers: None,
            health: 0,
            resistant: false,
            phase,
            bled: Vec::new(),
        };
        if let Some(n) = needs.filter(|n| n.disease.is_some()) {
            care.health = n.health;
            care.resistant = resistant;
            care.timers = n.disease.as_mut();
        }
        care
    }

    fn active(&self) -> Option<Medicine> {
        match &self.timers {
            Some(d) if d.strong_antibiotic_seconds != 0 => Some(Medicine::StrongAntibiotic),
            Some(d) if d.antibiotic_seconds != 0 => Some(Medicine::Antibiotic),
            Some(d) if d.weak_antibiotic_seconds != 0 => Some(Medicine::WeakAntibiotic),
            _ => None,
        }
    }

    pub(super) fn recovery_factor(&self) -> u64 {
        let hours = self.timers.as_ref().map_or(0, |d| d.recover_seconds / 3600);
        let bonus = match self.active() {
            Some(Medicine::StrongAntibiotic) => 400,
            Some(Medicine::Antibiotic) => 200,
            Some(Medicine::WeakAntibiotic) => 100,
            _ => 0,
        };
        let factor = 100 + 200 * i32::from(self.resistant) + bonus - hours as i32;
        (factor * 10 + self.health).max(0) as u64 / 10
    }

    pub(super) fn recover(&mut self, age: u32) {
        if let Some(timers) = &mut self.timers {
            timers.recover_seconds = timers
                .recover_seconds
                .saturating_add(age.saturating_mul(4))
                .min(MAX);
        }
    }

    /// Only an unmedicated infection may become fatal. A dose that expires
    /// this turn still covers the entire turn, even on multi-second actions.
    pub(super) fn treated_age(&self, age: u32, turn: u64) -> Option<u32> {
        match self.active() {
            Some(Medicine::StrongAntibiotic) => Some(age - 1),
            Some(Medicine::Antibiotic) => Some(age),
            Some(Medicine::WeakAntibiotic) => {
                Some(age.saturating_add(u32::from((turn + self.phase) % 4 == 0)))
            }
            _ => None,
        }
    }

    pub(super) fn elapse(&mut self, seconds: u32) {
        if let Some(timers) = &mut self.timers {
            timers.elapse(seconds);
        }
    }
}
