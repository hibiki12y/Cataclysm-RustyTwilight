//! Optional metabolism for a baseline human. Five-minute ticks are aligned to
//! the world clock, so one long rest and a sequence of waits use the same rolls.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{World, MOVES_PER_TURN};
use crate::{random::Random, FoodStats, NeedsRates};

const DAY_KCAL: i32 = 2500;
const CAPACITY: i32 = DAY_KCAL * 7;
pub(super) const TICK: u32 = MOVES_PER_TURN * 300;
const NEEDS_SEED: u64 = 0x6e65_6564_735f_726e;
const MAX_DEBT: i32 = 6 * 24 * 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedDeath {
    Starvation,
    Dehydration,
    Overdose,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    pub stored_kcal: i32,
    pub healthy_kcal: i32,
    pub stomach_kcal: i32,
    /// Energy missing from the seven-day reserve, after food in the stomach.
    pub hunger: i32,
    pub thirst: i32,
    pub fatigue: i32,
    /// Minutes of sleep debt.
    pub sleep_deprivation: i32,
    pub health: i32,
    pub stimulant: i32,
    pub sickness_seconds: u32,
    pub bloated_seconds: u32,
    pub parasites: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub disease: Option<super::Disease>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub infestation: Option<super::Infestation>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effect_symptoms: Option<super::EffectSymptoms>,
    pub death: Option<NeedDeath>,
    rolls: Random,
    #[serde(skip)]
    pub(super) sleeping: bool,
}

fn rounded(rolls: &mut Random, value: f32) -> i32 {
    let floor = value as i32;
    floor.saturating_add(i32::from(
        value.fract() > 0.0 && rolls.uniform() < f64::from(value.fract()),
    ))
}

impl Needs {
    pub(super) fn new(seed: u64) -> Self {
        Self {
            stored_kcal: CAPACITY - 100,
            healthy_kcal: CAPACITY,
            stomach_kcal: 0,
            hunger: 100,
            thirst: 0,
            fatigue: 0,
            sleep_deprivation: 0,
            health: 0,
            stimulant: 0,
            sickness_seconds: 0,
            bloated_seconds: 0,
            parasites: false,
            disease: None,
            infestation: None,
            effect_symptoms: None,
            death: None,
            rolls: Random(seed ^ NEEDS_SEED),
            sleeping: false,
        }
    }

    pub(super) fn reseed(&mut self, seed: u64) {
        self.rolls = Random(seed ^ NEEDS_SEED);
        if let Some(s) = &mut self.effect_symptoms {
            s.reseed(seed);
        }
        if let Some(i) = &mut self.infestation {
            i.reseed(seed);
        }
    }

    pub(super) fn validate(&self, hp: u16) -> Result<()> {
        self.validate_patient(hp, false, false, 0)
    }

    pub(super) fn validate_patient(
        &self,
        hp: u16,
        disease: bool,
        parasites: bool,
        elapsed: u64,
    ) -> Result<()> {
        ensure!(
            self.infestation.is_some() == parasites
                && self
                    .infestation
                    .map_or(true, |i| disease && i.valid(self.parasites, elapsed)),
            "invalid foodborne disease state"
        );
        ensure!(
            self.disease.is_some() == disease && self.disease.map_or(true, super::Disease::valid),
            "invalid disease state"
        );
        ensure!(
            self.healthy_kcal == CAPACITY
                && (0..=CAPACITY).contains(&self.stored_kcal)
                && (self.stored_kcal > 0 || self.death.is_some())
                && self.stomach_kcal >= 0
                && self.hunger == self.deficit()
                && self.thirst >= -100
                && self.fatigue >= 0
                && (0..=MAX_DEBT).contains(&self.sleep_deprivation)
                && (-200..=200).contains(&self.health)
                && self.bloated_seconds <= 300
                && self.sickness_seconds <= 86400,
            "invalid survival needs"
        );
        if let Some(death) = self.death {
            ensure!(
                hp == 0 && self.fatal() == Some(death),
                "invalid cause of death"
            );
        }
        Ok(())
    }

    pub(super) fn vomit(&mut self) {
        self.stomach_kcal = 0;
        self.thirst = self.thirst.max(0);
        self.bloated_seconds = 0;
        self.sickness_seconds = self.sickness_seconds.saturating_sub(1800);
        self.hunger = self.deficit();
    }

    pub(super) fn charge_needs(&mut self, hunger: i32, thirst: i32, fatigue: i32) {
        self.stored_kcal = self.stored_kcal.saturating_sub(hunger).clamp(0, CAPACITY);
        self.hunger = self.deficit();
        self.thirst = self.thirst.saturating_add(thirst).max(-100);
        self.fatigue = self.fatigue.saturating_add(fatigue).max(0);
        self.death = self.fatal();
    }

    fn deficit(&self) -> i32 {
        (CAPACITY - self.stored_kcal - self.stomach_kcal).max(0)
    }

    fn fatal(&self) -> Option<NeedDeath> {
        if self.stimulant > 250 || self.stimulant < -200 {
            Some(NeedDeath::Overdose)
        } else if self.stored_kcal == 0 {
            Some(NeedDeath::Starvation)
        } else if self.thirst >= 1200 {
            Some(NeedDeath::Dehydration)
        } else {
            None
        }
    }

    /// Linear interpolation at the BN thirst and energy thresholds.
    pub fn speed_penalty(&self) -> u32 {
        let thirst = match self.thirst {
            ..=240 => 0,
            241..=480 => (self.thirst - 240) * 25 / 240,
            481..=600 => 25 + (self.thirst - 480) * 25 / 120,
            n => 50 + (n.min(1200) - 600) * 25 / 600,
        };
        let k = self.stored_kcal as f32 / CAPACITY as f32;
        let hunger = if k < 0.1 {
            90.0 - 400.0 * k
        } else {
            ((0.5 - k) * 125.0).max(0.0)
        };
        thirst as u32 + hunger.round() as u32 + if self.sickness_seconds > 0 { 20 } else { 0 }
    }

    pub(super) fn absorb(&mut self, stats: FoodStats, no_bloat: bool) {
        let mut kcal = stats.effective_kcal();
        if self.infestation.map_or(self.parasites, |i| i.tapeworm) {
            kcal /= 2;
        }
        self.stomach_kcal = self.stomach_kcal.saturating_add(kcal).max(0);
        self.thirst = self.thirst.saturating_sub(stats.quench).max(-100);
        if !no_bloat && (self.stomach_kcal > CAPACITY - self.stored_kcal || self.thirst < 0) {
            self.bloated_seconds = 300;
        }
        self.hunger = self.deficit();
        self.fatigue = self.fatigue.saturating_sub(stats.fatigue_mod).max(0);
        self.medication(stats.healthy, stats.stimulant);
    }

    pub(super) fn medication(&mut self, health: i32, stim: i32) {
        self.health = self.health.saturating_add(health).clamp(-200, 200);
        let cap = stim.saturating_mul(3);
        if (stim > 0 && self.stimulant < cap) || (stim < 0 && self.stimulant > cap) {
            let next = self.stimulant.saturating_add(stim);
            self.stimulant = if stim > 0 {
                next.min(cap)
            } else {
                next.max(cap)
            };
        }
    }

    /// `roll_remainder` of a resident's own stream.
    pub(super) fn share(&mut self, value: f32) -> i32 {
        rounded(&mut self.rolls, value)
    }

    /// True once in `n` draws of a resident's own stream.
    pub(super) fn one_in(&mut self, n: u64) -> bool {
        self.rolls.below(n) == 0
    }

    /// `x_in_y` with a chance in millionths.
    pub(super) fn chance(&mut self, ppm: u32) -> bool {
        self.rolls.below(1_000_000) < u64::from(ppm)
    }

    /// The food poisoning of a rotten meal: `short` to `long` seconds.
    pub(super) fn poison_by_food(&mut self, short: u32, long: u32) {
        let span = u64::from(long.saturating_sub(short)) + 1;
        let seconds = short + self.rolls.below(span) as u32;
        self.sickness_seconds = self.sickness_seconds.saturating_add(seconds).min(86400);
    }

    pub(super) fn ingest(&mut self, stats: FoodStats, no_bloat: bool, rates: NeedsRates) {
        self.absorb(stats, no_bloat);
        if stats.parasites > 0 && self.rolls.below(u64::from(stats.parasites)) == 0 {
            self.catch_parasite();
        }
        if stats.contamination > 0
            && self.rolls.below(100) < u64::from(stats.contamination)
            && self.health <= rates.health_threshold
        {
            let span = u64::from(rates.sickness_max - rates.sickness_min) + 1;
            let duration = rates.sickness_min + self.rolls.below(span) as u32;
            self.sickness_seconds = self.sickness_seconds.saturating_add(duration).min(86400);
        }
    }

    /// Returns whether the tick was sleep.
    pub(super) fn settle_tick(
        &mut self,
        rates: NeedsRates,
        food: &mut u32,
        water: &mut u32,
    ) -> bool {
        let slept = self.fatigue >= 192;
        self.sleeping = slept;
        if self.hunger >= 250 {
            let meal = (*food).min(self.hunger as u32).min(500);
            *food -= meal;
            self.stomach_kcal += meal as i32;
        }
        if self.thirst >= 40 {
            let drink = (*water).min(self.thirst as u32);
            *water -= drink;
            self.thirst -= drink as i32;
        }
        self.tick(rates, 0, false, 0, 2.);
        self.sleeping = false;
        slept
    }

    fn tick(
        &mut self,
        rates: NeedsRates,
        pain: u16,
        slow_thirst: bool,
        bedding: i32,
        recovery: f32,
    ) {
        // stomach_contents::get_digest_rates uses 100 kcal or half the meal,
        // whichever is larger, capped by what remains in the stomach.
        let digest = (self.stomach_kcal / 2 + self.stomach_kcal % 2)
            .max(100)
            .min(self.stomach_kcal);
        self.stomach_kcal -= digest;
        let burn = rounded(&mut self.rolls, rates.hunger * DAY_KCAL as f32 / 288.0);
        self.stored_kcal = ((self.stored_kcal + digest).min(CAPACITY) - burn).max(0);
        self.hunger = self.deficit();
        let thirst = rates.thirst * if slow_thirst { 0.7 } else { 1.0 };
        self.thirst = self.thirst.saturating_add(rounded(&mut self.rolls, thirst));
        self.death = self.fatal();
        if self.death.is_some() {
            return;
        }
        if self.sleeping {
            let recovery = rounded(
                &mut self.rolls,
                (recovery - f32::from(pain) / 60.0).max(0.0),
            );
            self.fatigue = (self.fatigue - recovery).max(0);
            self.sleep_deprivation =
                (self.sleep_deprivation - recovery * 15 * (100 + bedding) / 200).max(0);
        } else if self.fatigue < 1050 {
            let added = rounded(&mut self.rolls, rates.fatigue);
            self.fatigue = self.fatigue.saturating_add(added).min(1050);
            self.sleep_deprivation = self
                .sleep_deprivation
                .saturating_add(added.saturating_mul(5))
                .min(MAX_DEBT);
        }
        self.stimulant -= self.stimulant.signum();
    }
}

impl World<'_> {
    pub fn enable_needs(&mut self) -> Result<()> {
        ensure!(
            self.survivor.is_some()
                && self.elapsed_moves == 0
                && self.hp > 0
                && self.needs.is_none(),
            "survival needs require a new, live survivor"
        );
        // The diet rules read the traits. A broken one has no limit.
        if self.in_wave(super::gates::SM_DIET) {
            self.map.catalog().check_mutation_traits()?;
        }
        let mut needs = Needs::new(self.combat.0);
        if self.in_wave(2) {
            // An import replaces these values by its own.
            needs.effect_symptoms = Some(super::EffectSymptoms::new(self.combat.0, 0, 0));
        }
        self.needs = Some(needs);
        Ok(())
    }

    pub fn needs(&self) -> Option<&Needs> {
        self.needs.as_ref()
    }

    /// Sleep for up to the supplied world moves. A hit, full rest or a
    /// life-threatening need wakes the survivor before the requested time.
    pub fn sleep(&mut self, moves: u32) -> Result<()> {
        ensure!(
            moves > 0 && self.hp > 0 && self.needs.is_some() && !self.is_riding(),
            "cannot sleep"
        );
        self.running = false;
        self.reset_aim();
        self.needs.as_mut().expect("needs enabled").sleeping = true;
        let result = self.advance_time(moves);
        self.needs.as_mut().expect("needs enabled").sleeping = false;
        self.observe();
        result
    }

    pub(super) fn until_needs_tick(&self, moves: u32) -> u32 {
        if self.needs.is_none() && self.community.is_none() {
            return moves;
        }
        let period = if self.needs().is_some_and(Needs::needs_symptom_checks)
            || self.fungal_symptoms_at(self.elapsed_moves / u64::from(MOVES_PER_TURN))
            || self.timed_symptoms_at(self.elapsed_moves / u64::from(MOVES_PER_TURN))
        {
            MOVES_PER_TURN
        } else {
            TICK
        };
        moves.min(period - (self.elapsed_moves % u64::from(period)) as u32)
    }

    pub(super) fn woke_up(&self) -> bool {
        self.needs.as_ref().is_some_and(|n| {
            n.sleeping
                && (self.too_cold_to_sleep()
                    || self.damage_taken > 0
                    || self.blocked_damage > 0
                    || self.survivor_fought()
                    || self.ranged_report().is_some()
                    || n.thirst >= 600
                    || n.stored_kcal <= DAY_KCAL
                    || (n.fatigue == 0 && self.elapsed_moves % u64::from(TICK) == 0))
        })
    }

    /// Return the interruption cost for a paid action. A long wait or
    /// activity handles interruptions at each scheduling boundary instead.
    pub(super) fn advance_needs(&mut self, start: u64, per_turn_stamina: bool) -> u32 {
        if self.hp == 0 || self.needs.is_none() {
            return 0;
        }
        let mut delay = 0;
        let period = u64::from(TICK);
        let ticks = self.elapsed_moves / period - start / period;
        let seconds = (self.elapsed_moves / u64::from(MOVES_PER_TURN)
            - start / u64::from(MOVES_PER_TURN)) as u32;
        if seconds > 0 && self.parasites_enabled() {
            delay = self.advance_symptoms(start, per_turn_stamina);
            self.suffer(start);
            self.retire_ailments();
            if self.hp == 0 {
                return 0;
            }
        } else if let Some(state) = &mut self.needs {
            state.sickness_seconds = state.sickness_seconds.saturating_sub(seconds);
        }
        let bedding = if ticks > 0 && self.needs.as_ref().is_some_and(|n| n.sleeping) {
            self.bedding_bonus()
        } else {
            0
        };
        let slow_thirst = ticks > 0
            && self.worn_armor_ids().any(|id| {
                self.instance(id)
                    .and_then(|it| self.item_definition(it.kind))
                    .is_some_and(|d| d.flags.contains("SLOWS_THIRST"))
            });
        let pain = self.perceived_pain();
        let mut rates = self.map.catalog().needs_rates();
        let e = self.mutation_effects();
        rates.hunger *= (1. + e.metabolism_modifier).max(0.);
        rates.thirst *= (1. + e.thirst_modifier).max(0.);
        rates.fatigue *= (1. + e.fatigue_modifier).max(0.);
        let recovery = 2.;
        #[cfg(feature = "lua")]
        let recovery = recovery
            * (1.
                + self
                    .selected_rpg_mutations()
                    .map(|m| m.selection.fatigue_regen_modifier)
                    .sum::<f32>());
        let state = self.needs.as_mut().expect("needs enabled");
        state.bloated_seconds = state.bloated_seconds.saturating_sub(seconds);
        for _ in 0..ticks {
            state.tick(rates, pain, slow_thirst, bedding, recovery);
            if state.death.is_some() {
                self.die_from_needs();
                break;
            }
        }
        delay
    }
}
