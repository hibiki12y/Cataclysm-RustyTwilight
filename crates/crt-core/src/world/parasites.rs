//! Permanent foodborne effects from BN effects.json. The food hazard roll
//! still uses the nutrition stream. Species and symptom rolls are independent
//! of meals, wound treatment, UI previews and how a wait is split.
use super::{Needs, World, MOVES_PER_TURN};
use crate::{random::Random, BodyPart, DamageType};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;
const SEED: u64 = 0x7061_7261_7369_7465;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Infestation {
    pub tapeworm: bool,
    pub bloodworms: bool,
    pub brainworms: bool,
    pub paincysts: bool,
    pub nausea_seconds: u16,
    pub cough_suppress_seconds: u32,
    pub blind_seconds: u8,
    /// Seconds elapsed since campaign start. Zero means no such event.
    pub last_cough_turn: u64,
    pub last_vomit_turn: u64,
    rolls: Random,
}

impl Infestation {
    pub(super) fn reseed(&mut self, seed: u64) {
        self.rolls = Random(seed ^ SEED);
    }

    pub(super) fn any(&self) -> bool {
        self.tapeworm || self.bloodworms || self.brainworms || self.paincysts
    }

    pub(super) fn valid(self, parasites: bool, elapsed: u64) -> bool {
        self.any() == parasites
            && self.nausea_seconds <= 900
            && self.cough_suppress_seconds <= i32::MAX as u32
            && self.blind_seconds <= 20
            && self.last_cough_turn.max(self.last_vomit_turn) <= elapsed / SECOND
    }

    fn purge(&mut self) {
        self.tapeworm = false;
        self.bloodworms = false;
        self.brainworms = false;
        self.paincysts = false;
    }
}

impl World<'_> {
    /// BN's blood filter ends an infestation of bloodworms alone.
    pub(in crate::world) fn clear_bloodworms(&mut self) {
        if let Some(needs) = &mut self.needs {
            if let Some(p) = &mut needs.infestation {
                p.bloodworms = false;
                needs.parasites = p.any();
            }
        }
    }
}

impl Needs {
    pub(super) fn vomit_symptom(&mut self, p: &mut Infestation, turn: u64, strong: bool) {
        if self.stomach_kcal == 0 && self.thirst >= 0 {
            return;
        }
        if !strong && p.nausea_seconds == 0 {
            p.nausea_seconds = self.stomach_kcal.saturating_mul(9).clamp(300, 900) as u16;
        }
        self.vomit();
        p.last_vomit_turn = turn;
    }

    pub fn ill(&self) -> bool {
        self.parasites
            || self.sickness_seconds > 0
            || self
                .infestation
                .is_some_and(|i| i.nausea_seconds > 0 || i.blind_seconds > 0)
    }

    pub fn treatment_pain_rolls(&self) -> u8 {
        self.infestation.map_or(u8::from(self.parasites), |p| {
            u8::from(p.tapeworm) + u8::from(p.brainworms)
        })
    }

    pub(super) fn clear_parasites(&mut self) -> u8 {
        let count = self.treatment_pain_rolls();
        if let Some(p) = &mut self.infestation {
            p.purge();
        }
        self.parasites = false;
        count
    }

    pub(super) fn catch_parasite(&mut self) {
        if let Some(p) = &mut self.infestation {
            match p.rolls.below(4) {
                0 => p.tapeworm = true,
                1 => p.bloodworms = true,
                2 => p.brainworms = true,
                _ => p.paincysts = true,
            }
        }
        self.parasites = true;
    }

    /// Only effects capable of modifying an action need a one-second
    /// scheduling boundary. A lone tapeworm never interrupts a long sleep.
    pub(super) fn needs_symptom_checks(&self) -> bool {
        self.infestation.is_some_and(|p| {
            self.sickness_seconds > 0
                || p.bloodworms
                || p.brainworms
                || p.paincysts
                || p.nausea_seconds > 0
        })
    }

    pub(super) fn symptomatic(&self) -> bool {
        self.infestation.is_some_and(|p| {
            self.sickness_seconds > 0
                || self.parasites
                || p.nausea_seconds > 0
                || p.blind_seconds > 0
                || p.cough_suppress_seconds > 0
        })
    }
}

impl World<'_> {
    pub fn enable_parasites(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.disease_progression_enabled()
                && !self.parasites_enabled(),
            "parasites require a new campaign with disease progression"
        );
        let n = self.needs.as_mut().expect("disease enabled");
        n.infestation = Some(Infestation {
            tapeworm: n.parasites,
            bloodworms: false,
            brainworms: false,
            paincysts: false,
            nausea_seconds: 0,
            cough_suppress_seconds: 0,
            blind_seconds: 0,
            last_cough_turn: 0,
            last_vomit_turn: 0,
            rolls: Random(self.combat.0 ^ SEED),
        });
        Ok(())
    }

    pub fn parasites_enabled(&self) -> bool {
        self.needs().is_some_and(|n| n.infestation.is_some())
    }

    pub(super) fn immune_to_food_parasites(&self) -> bool {
        self.parasites_enabled()
            && (self.mutations().any(|m| m.food_parasite_immune)
                || self
                    .installed_bionics()
                    .any(|(b, _)| b.food_parasite_immune))
    }

    pub(super) fn parasite_blind(&self) -> bool {
        self.needs()
            .and_then(|n| n.infestation)
            .is_some_and(|p| p.blind_seconds > 0)
    }

    pub(super) fn symptom_cost_since(&self, start: u64) -> u32 {
        let Some(p) = self.needs().and_then(|n| n.infestation) else {
            return 0;
        };
        80 * u32::from(p.last_cough_turn > start / SECOND)
            + MOVES_PER_TURN * u32::from(p.last_vomit_turn > start / SECOND)
            + self.fungal_delay_since(start)
    }

    pub(super) fn vomit_woke_sleeper(&self, start: u64) -> bool {
        self.needs().is_some_and(|n| {
            n.sleeping
                && n.infestation
                    .is_some_and(|p| p.last_vomit_turn > start / SECOND)
        })
    }

    fn symptom_pain(&mut self, amount: u16, cap: u16) {
        let pain = self.injuries().expect("disease enabled").pain();
        if pain < cap && !self.has_mutation("NOPAIN") {
            self.spell_pain(-i64::from(amount.min(cap - pain)));
        }
    }

    pub(super) fn cough(&mut self, p: &mut Infestation, turn: u64) {
        p.last_cough_turn = turn;
        if self.in_wave(super::gates::SM_SLEEP) {
            if let Some(n) = &mut self.needs {
                n.sleep.cough(turn);
            }
        }
        self.noise(self.player, 4, turn * SECOND);
    }

    pub(super) fn advance_symptoms(&mut self, start: u64, per_turn_stamina: bool) -> u32 {
        let n = self.needs().expect("parasites enabled");
        let mut p = n.infestation.expect("parasites enabled");
        let profiles = n.effect_symptoms.is_some();
        let fungal = self.fungal_symptoms_at(start / SECOND);
        if !per_turn_stamina && !fungal && !n.symptomatic() {
            if profiles {
                self.recover_between(start / SECOND, self.elapsed_moves / SECOND);
            }
            return 0;
        }
        let mut delay = 0u32;
        // character_turn.cpp removes existing infections on the next turn.
        if self.has_mutation("PARAIMMUNE") {
            p.purge();
        }
        if self.has_mutation("ACIDBLOOD") {
            p.bloodworms = false;
            p.brainworms = false;
        }
        if self.has_mutation("EATHEALTH") {
            p.tapeworm = false;
        }
        let phase = self.imported_effects.map_or(0, |e| e.phase());
        let resistant_trait = self.has_mutation("POISRESIST");
        let strong = self.has_mutation("STRONGSTOMACH");
        let native_intensity = self.fungal_infections_enabled();
        let vomit_rate = 2 - u64::from(strong)
            + 2 * u64::from(self.has_mutation("WEAKSTOMACH"))
            + 4 * u64::from(self.has_mutation("NAUSEA"))
            + 4 * u64::from(self.has_mutation("VOMITOUS"));
        let was_blind = p.blind_seconds > 0;
        for turn in start / SECOND + 1..=self.elapsed_moves / SECOND {
            if per_turn_stamina {
                self.recover_symptom_stamina(turn - 1);
            }
            let resistant =
                resistant_trait || self.native_modifier_active_at("antitoxin", turn - 1);
            let n = self.needs.as_mut().expect("survival needs");
            let poisoned = n.sickness_seconds > 0;
            let nausea = p.nausea_seconds;
            let modifier = if nausea > 0 && n.stomach_kcal > 0 {
                // BN sets intensity to 1 + duration / int_dur_factor.
                // Exactly 300 and 600 seconds belong to the higher tier.
                let intensity = if native_intensity {
                    (1 + nausea / 300).min(3)
                } else {
                    nausea.div_ceil(300)
                };
                vomit_rate * 5 * u64::from(intensity)
            } else {
                vomit_rate
            };
            let pain = poisoned && p.rolls.below(if resistant { 900 } else { 300 }) == 0;
            let vomit = (poisoned && p.rolls.below(if resistant { 2400 } else { 1200 }) < modifier)
                || (nausea > 0 && p.rolls.below(120) < modifier);
            n.sickness_seconds = n.sickness_seconds.saturating_sub(1);
            p.nausea_seconds = p.nausea_seconds.saturating_sub(1);
            let mut vomited = false;
            if vomit {
                n.vomit_symptom(&mut p, turn, strong || nausea > 0);
                vomited = p.last_vomit_turn == turn;
            }
            if p.bloodworms && (phase + turn) % 600 == 0 {
                n.charge_needs(0, 1, 0);
            }
            if n.death.is_some() {
                self.die_from_needs();
                break;
            }
            if p.paincysts && p.rolls.below(256) == 0 {
                n.fatigue = n.fatigue.saturating_add(1);
            }
            let sleeping = n.sleeping;
            if vomited {
                self.vomit_drugs();
            }
            if pain {
                self.symptom_pain(1, u16::MAX);
            }
            if p.bloodworms && p.rolls.below(300) == 0 && p.cough_suppress_seconds == 0 {
                self.cough(&mut p, turn);
                delay = delay.saturating_add(80);
            }
            let coughing = self.timed_symptom_turn(turn, &mut p, modifier, strong || nausea > 0);
            delay = delay.saturating_add(coughing);
            if fungal && self.hp > 0 {
                delay = delay.saturating_add(
                    self.fungal_symptom_turn(turn, &mut p, nausea, modifier, resistant),
                );
            }
            // Vomiting empties the stomach, so repeated rolls on the same
            // turn can only cause one interruption.
            if p.last_vomit_turn == turn {
                delay = delay.saturating_add(MOVES_PER_TURN);
            }
            if self.hp == 0 {
                break;
            }
            p.cough_suppress_seconds = p.cough_suppress_seconds.saturating_sub(1);
            p.blind_seconds = p.blind_seconds.saturating_sub(1);
            if p.brainworms {
                if p.rolls.below(512) == 0 {
                    self.symptom_pain(2 + p.rolls.below(7) as u16, 30);
                }
                let mut damage = 0;
                if p.rolls.below(6144) == 0 {
                    damage += p.rolls.below(2) as u16;
                }
                if p.rolls.below(24576) == 0 {
                    damage += 1 + p.rolls.below(2) as u16;
                    if !sleeping
                        && p.blind_seconds == 0
                        && self.native_blind_moves() == 0
                        && !self.dazzled()
                        && !self.bile_blinded()
                        && !self.conjured_blindness()
                    {
                        p.blind_seconds = 5 + p.rolls.below(16) as u8;
                    }
                }
                if damage > 0 {
                    self.receive_units(BodyPart::Head, [(DamageType::Biological, damage)], false);
                    if self.hp == 0 {
                        break;
                    }
                }
            }
            if p.paincysts && p.rolls.below(256) == 0 {
                self.symptom_pain(1 + p.rolls.below(4) as u16, 45);
            }
        }
        let n = self.needs.as_mut().expect("survival needs");
        n.parasites = p.any();
        n.infestation = Some(p);
        if was_blind != (p.blind_seconds > 0) {
            self.invalidate_visibility();
        }
        if profiles {
            delay
        } else {
            self.symptom_cost_since(start)
        }
    }
}
