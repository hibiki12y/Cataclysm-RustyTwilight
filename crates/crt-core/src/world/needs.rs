//! Optional metabolism for a baseline human. Five-minute ticks are aligned to
//! the world clock, so one long rest and a sequence of waits use the same rolls.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{bionics::recycled, World, MOVES_PER_TURN};
use crate::{random::Random, FoodStats, NeedsRates};

const DAY_KCAL: i32 = 2500;
pub(super) const CAPACITY: i32 = DAY_KCAL * 7;
pub(super) const TICK: u32 = MOVES_PER_TURN * 300;
const NEEDS_SEED: u64 = 0x6e65_6564_735f_726e;
const MAX_DEBT: i32 = 6 * 24 * 60;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedDeath {
    Starvation,
    Dehydration,
    Overdose,
    Sepsis,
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
    #[serde(default, skip_serializing_if = "super::sleep::Rest::is_empty")]
    pub(super) sleep: super::sleep::Rest,
    /// The data of the sleep rules that the game started with.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(super) sleep_data: Option<u64>,
    #[serde(skip)]
    pub(super) sleeping: bool,
    #[serde(skip)]
    pub(super) live: super::sleep::Live,
    /// Scheduled alarm clock timestamp in absolute `elapsed_moves` (`ui-clock-alarm`).
    /// Saved exclusively at `WorldSnapshot::alarm_at`.
    #[serde(skip)]
    pub(super) alarm_at: Option<u64>,
    /// The alarm rang for a sleeper who could not hear it (BN
    /// `slept_through_alarm`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) slept_through: bool,
}

/// What a tick of the sleep rules adds to the old ones.
#[derive(Clone, Copy, Default)]
struct Slumber {
    /// The new rules hold.
    new: bool,
    bedding: i32,
    synaptic: bool,
    /// Calendar second of the tick.
    second: u64,
    /// Elapsed second of the tick.
    elapsed: u64,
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
            sleep: Default::default(),
            sleep_data: None,
            sleeping: false,
            live: Default::default(),
            alarm_at: None,
            slept_through: false,
        }
    }

    /// The record of a body that has been ill with nothing, in a game with
    /// the rules of this one.
    pub(in crate::world) fn for_body(&self, seed: u64) -> Self {
        let mut next = self.clone();
        next.sickness_seconds = 0;
        next.bloated_seconds = 0;
        next.parasites = false;
        next.disease = next.disease.map(|_| Default::default());
        if let Some(i) = &mut next.infestation {
            i.tapeworm = false;
            i.bloodworms = false;
            i.brainworms = false;
            i.paincysts = false;
            i.nausea_seconds = 0;
            i.cough_suppress_seconds = 0;
            i.blind_seconds = 0;
            i.last_cough_turn = 0;
            i.last_vomit_turn = 0;
        }
        next.effect_symptoms = next
            .effect_symptoms
            .map(|_| super::EffectSymptoms::new(seed, 0, 0));
        next.death = None;
        next.sleep = Default::default();
        next
    }

    /// Hunger, thirst, tiredness and health are what a resident has too.
    /// Each side keeps its own calorie capacity (`CAPACITY` on residents,
    /// mutation-scaled capacity on survivors).
    pub(in crate::world) fn take_physiology(&mut self, other: &Self) {
        self.stored_kcal = other.stored_kcal.min(self.healthy_kcal);
        self.stomach_kcal = other.stomach_kcal;
        self.hunger = self.deficit();
        self.thirst = other.thirst;
        self.fatigue = other.fatigue;
        self.sleep_deprivation = other.sleep_deprivation;
        self.health = other.health;
        self.stimulant = other.stimulant;
        self.death = other.death;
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

    pub(super) fn rolls(&mut self) -> &mut Random {
        &mut self.rolls
    }

    /// A resident has no traits and does not sleep by these rules.
    pub(super) fn validate(&self, hp: u16) -> Result<()> {
        ensure!(
            self.healthy_kcal == CAPACITY
                && self.sleep.is_empty()
                && self.sleep_data.is_none()
                && !self.slept_through
                && self.death != Some(NeedDeath::Sepsis),
            "invalid survival needs of a resident"
        );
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
            self.death != Some(NeedDeath::Sepsis),
            "invalid cause of death"
        );
        self.validate_patient_with(hp, disease, parasites, elapsed, false)
    }

    pub(super) fn validate_patient_with(
        &self,
        hp: u16,
        disease: bool,
        parasites: bool,
        elapsed: u64,
        drug_overdose: bool,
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
            // The world checks the limit once the traits are restored.
            self.healthy_kcal > 0
                && (0..=self.healthy_kcal).contains(&self.stored_kcal)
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
            let valid = self.fatal() == Some(death)
                || death == NeedDeath::Overdose && drug_overdose
                || death == NeedDeath::Sepsis;
            ensure!(hp == 0 && valid, "invalid cause of death");
        }
        Ok(())
    }

    pub(in crate::world) fn vomit(&mut self) {
        self.stomach_kcal = 0;
        self.thirst = self.thirst.max(0);
        self.bloated_seconds = 0;
        self.sickness_seconds = self.sickness_seconds.saturating_sub(1800);
        self.hunger = self.deficit();
    }

    pub(in crate::world) fn charge_needs(&mut self, hunger: i32, thirst: i32, fatigue: i32) {
        self.stored_kcal = self
            .stored_kcal
            .saturating_sub(hunger)
            .clamp(0, self.healthy_kcal);
        self.hunger = self.deficit();
        self.thirst = self.thirst.saturating_add(thirst).max(-100);
        self.fatigue = self.fatigue.saturating_add(fatigue).max(0);
        self.death = self.fatal();
    }

    pub(super) fn deficit(&self) -> i32 {
        (self.healthy_kcal - self.stored_kcal - self.stomach_kcal).max(0)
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
        let k = self.stored_kcal as f32 / self.healthy_kcal as f32;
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
        if !no_bloat
            && (self.stomach_kcal > self.healthy_kcal - self.stored_kcal || self.thirst < 0)
        {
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

    pub(super) fn below_roll(&mut self, n: u64) -> u64 {
        self.rolls.below(n)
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

    /// Returns whether the tick was sleep. `asleep: None` uses the old
    /// implicit rule (`fatigue >= 192`).
    pub(super) fn settle_tick(
        &mut self,
        rates: NeedsRates,
        food: &mut u32,
        water: &mut u32,
        asleep: Option<bool>,
    ) -> bool {
        let slept = asleep.unwrap_or(self.fatigue >= 192);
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
        self.tick(rates, 0, 2., Slumber::default());
        self.sleeping = false;
        slept
    }

    fn tick(&mut self, rates: NeedsRates, pain: u16, recovery: f32, slumber: Slumber) {
        if self.digest(rates, slumber, false) {
            self.rest_tick(rates, pain, recovery, slumber);
        }
    }

    /// The stomach and the burned energy. False after a death.
    fn digest(&mut self, rates: NeedsRates, slumber: Slumber, no_thirst: bool) -> bool {
        // stomach_contents::get_digest_rates uses 100 kcal or half the meal,
        // whichever is larger, capped by what remains in the stomach.
        let digest = (self.stomach_kcal / 2 + self.stomach_kcal % 2)
            .max(100)
            .min(self.stomach_kcal);
        self.stomach_kcal -= digest;
        let burn = rounded(&mut self.rolls, rates.hunger * DAY_KCAL as f32 / 288.0);
        self.stored_kcal = ((self.stored_kcal + digest).min(self.healthy_kcal) - burn).max(0);
        self.hunger = self.deficit();
        self.thirst = self
            .thirst
            .saturating_add(rounded(&mut self.rolls, rates.thirst));
        if no_thirst {
            self.thirst = 0;
        }
        self.death = self.fatal();
        if slumber.new && slumber.second % (6 * 3600) < 300 {
            let ratio = self.stored_kcal as f32 / self.healthy_kcal as f32;
            let stage = [0.1, 0.25, 0.5, 0.7].iter().position(|&at| ratio < at);
            if let Some(stage) = stage {
                self.live.hungry = Some(4 - stage as u8);
            }
        }
        self.death.is_none()
    }

    fn rest_tick(&mut self, rates: NeedsRates, pain: u16, recovery: f32, slumber: Slumber) {
        // Sleep that fell on the survivor in this tick counts for it.
        let forced = slumber.new && self.effect_symptoms.is_some_and(|s| s.pending_sleep());
        if self.sleeping || forced {
            let mut recovered = rounded(
                &mut self.rolls,
                (recovery - f32::from(pain) / 60.0).max(0.0),
            );
            if slumber.new && self.sleep.coughed(slumber.elapsed) {
                recovered /= 2;
            }
            self.fatigue = (self.fatigue - recovered).max(0);
            self.sleep_deprivation =
                (self.sleep_deprivation - recovered * 15 * (100 + slumber.bedding) / 200).max(0);
        } else if self.fatigue < 1050 {
            let added = rounded(&mut self.rolls, rates.fatigue);
            self.fatigue = self.fatigue.saturating_add(added);
            if !slumber.new {
                self.fatigue = self.fatigue.min(1050);
            }
            if !slumber.synaptic {
                self.sleep_deprivation = self
                    .sleep_deprivation
                    .saturating_add(added.saturating_mul(5))
                    .min(MAX_DEBT);
            }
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
        if self.in_wave(super::gates::SM_SLEEP) {
            self.map.catalog().check_mutation_traits()?;
        }
        if self.in_wave(super::gates::SM_START_THIRST) {
            needs.thirst = 1;
        }
        self.needs = Some(needs);
        self.resize_reserve();
        Ok(())
    }

    pub fn needs(&self) -> Option<&Needs> {
        self.needs.as_ref()
    }

    /// Start a practice as someone who has gone without for a while. Only a
    /// survivor who has not acted yet can begin like this.
    pub fn begin_needy(&mut self, thirst: u16, fatigue: u16, missing_kcal: u16) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && thirst < 600 && fatigue < 600 && missing_kcal < 5000,
            "invalid needs of a new survivor"
        );
        let needs = self.needs.as_mut().context("needs are disabled")?;
        needs.thirst = i32::from(thirst);
        needs.fatigue = i32::from(fatigue);
        needs.stored_kcal = CAPACITY - i32::from(missing_kcal).max(100);
        needs.hunger = CAPACITY - needs.stored_kcal;
        Ok(())
    }

    /// Sleep for up to the supplied world moves. A hit, full rest or a
    /// life-threatening need wakes the survivor before the requested time.
    pub fn sleep(&mut self, moves: u32) -> Result<()> {
        self.sleep_with(moves, super::sleep::Nearby::Stop)
    }

    pub(super) fn sleep_with(&mut self, moves: u32, nearby: super::sleep::Nearby) -> Result<()> {
        ensure!(
            moves > 0 && self.hp > 0 && self.needs.is_some() && !self.is_riding(),
            "cannot sleep"
        );
        self.running = false;
        self.reset_aim();
        if self.sleep_rules() {
            return self.try_sleep(moves, nearby);
        }
        let needs = self.needs.as_mut().expect("needs enabled");
        needs.sleeping = true;
        needs.live.woken = false;
        let end = self.elapsed_moves + u64::from(moves);
        let result = self.advance_time(moves);
        self.needs.as_mut().expect("needs enabled").sleeping = false;
        if self.elapsed_moves < end {
            self.drop_alarm_on_waking();
        }
        if result.is_ok() && self.hp > 0 {
            self.happened(super::Happening::WokeUp);
        }
        self.observe();
        result
    }

    pub(super) fn until_needs_tick(&self, moves: u32) -> u32 {
        if self.needs.is_none() && self.community.is_none() {
            return moves;
        }
        let period = if self.sleep_needs_single_second()
            || self.smoking().is_some()
            || self.needs().is_some_and(Needs::needs_symptom_checks)
            || self.fungal_symptoms_at(self.elapsed_moves / u64::from(MOVES_PER_TURN))
            || self.timed_symptoms_at(self.elapsed_moves / u64::from(MOVES_PER_TURN))
            || self.in_wave(super::gates::SM_DRUGS)
                && self.needs().is_some_and(|n| n.stimulant != 0)
        {
            MOVES_PER_TURN
        } else {
            TICK
        };
        let step = moves.min(period - (self.elapsed_moves % u64::from(period)) as u32);
        let step = self.until_sleep_event(step);
        // An alarm rings on its second and not at the next tick.
        self.until_alarm()
            .map_or(step, |left| u64::from(step).min(left) as u32)
    }

    pub(super) fn woke_up(&mut self) -> bool {
        if self.sleep_rules() {
            return self.sleep_step();
        }
        // An alarm has ended this sleep.
        if let Some(n) = &mut self.needs {
            if std::mem::take(&mut n.live.woken) {
                return true;
            }
        }
        self.needs.as_ref().is_some_and(|n| {
            n.sleeping
                && (self.too_cold_to_sleep() && !self.sleeps_through_cold()
                    || !self.sleeps_through_damage()
                        && (self.damage_taken > 0
                            || self.blocked_damage > 0
                            || self.survivor_fought()
                            || self.ranged_report().is_some())
                    || n.thirst >= 600
                    || n.stored_kcal <= DAY_KCAL
                    || (n.fatigue == 0
                        && self.elapsed_moves % u64::from(TICK) == 0
                        && !self.is_hibernating()))
        })
    }

    /// Return the interruption cost for a paid action. A long wait or
    /// activity handles interruptions at each scheduling boundary instead.
    pub(super) fn advance_needs(&mut self, start: u64, per_turn_stamina: bool) -> u32 {
        if self.hp == 0 || self.needs.is_none() {
            return 0;
        }
        if !self.sleep_rules() {
            let delay = self.advance_needs_part(start, per_turn_stamina);
            self.tick_phobias(self.elapsed_moves / u64::from(MOVES_PER_TURN));
            return delay;
        }
        let trying = self.attempting();
        let n = self.needs.as_mut().expect("needs enabled");
        // Any other passage of time ends an attempt that waits for an answer.
        if !trying {
            n.sleep.attempt_over();
        }
        n.live.lost_moves = 0;
        if n.sleep_data.is_none() {
            let data = Some(self.sleep_data());
            self.needs.as_mut().expect("needs enabled").sleep_data = data;
        }
        // Each second in BN's order, so that a long action and many short
        // ones give the same result.
        let end = self.elapsed_moves;
        let step = if self.sleep_needs_single_second() {
            u64::from(MOVES_PER_TURN)
        } else {
            u64::from(TICK)
        };
        let mut at = start;
        let mut delay = 0;
        while at < end && self.hp > 0 {
            let next = end.min((at / step + 1) * step);
            self.elapsed_moves = next;
            delay += self.advance_needs_part(at, per_turn_stamina);
            at = next;
        }
        if self.hp > 0 {
            self.tick_phobias(self.elapsed_moves / u64::from(MOVES_PER_TURN));
        }
        self.elapsed_moves = end;
        delay + self.needs.as_ref().map_or(0, |n| n.live.lost_moves)
    }

    fn advance_needs_part(&mut self, start: u64, per_turn_stamina: bool) -> u32 {
        let new = self.sleep_rules();
        let mut delay = 0;
        let period = u64::from(TICK);
        let ticks = self.elapsed_moves / period - start / period;
        let seconds = (self.elapsed_moves / u64::from(MOVES_PER_TURN)
            - start / u64::from(MOVES_PER_TURN)) as u32;
        let symptoms = seconds > 0 && self.parasites_enabled();
        if symptoms && !new {
            delay = self.advance_symptoms(start, per_turn_stamina);
            self.suffer(start);
            delay = delay.saturating_add(std::mem::take(&mut self.suffer_delay));
            self.retire_ailments();
            if self.hp == 0 {
                return 0;
            }
        } else if !symptoms {
            if let Some(state) = &mut self.needs {
                state.sickness_seconds = state.sickness_seconds.saturating_sub(seconds);
            }
        }
        if ticks > 0 {
            self.needs_ticks(start / period, ticks, new);
        }
        self.tick_vitamins(start);
        if let Some(state) = &mut self.needs {
            state.bloated_seconds = state.bloated_seconds.saturating_sub(seconds);
        }
        self.tick_alarm();
        if symptoms && new && self.hp > 0 {
            delay = self.advance_symptoms(start, per_turn_stamina);
            self.suffer(start);
            delay = delay.saturating_add(std::mem::take(&mut self.suffer_delay));
            self.retire_ailments();
        }
        #[cfg(feature = "lua")]
        if seconds > 0 && self.hp > 0 && self.lua_hears_effect_tick() {
            let start_sec = start / u64::from(MOVES_PER_TURN);
            let end_sec = self.elapsed_moves / u64::from(MOVES_PER_TURN);
            for sec in (start_sec + 1)..=end_sec {
                self.lua_tick_effects(sec);
            }
        }
        delay
    }

    fn needs_ticks(&mut self, before: u64, ticks: u64, new: bool) {
        let asleep = self.needs.as_ref().is_some_and(|n| n.sleeping);
        let forced = new && self.passed_out();
        let bedding = if asleep || forced || new {
            self.bedding_bonus()
        } else {
            0
        };
        let slow_thirst = self.worn_armor_ids().any(|id| {
            self.instance(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|d| d.flags.contains("SLOWS_THIRST"))
        });
        let no_thirst = self.in_wave(super::gates::SM_NO_THIRST)
            && (self.has_mutation("NO_THIRST") || self.has_mutation("M_DEPENDENT"));
        let pain = self.perceived_pain();
        let mut rates = self.map.catalog().needs_rates();
        let e = self.mutation_effects();
        rates.hunger *= (1. + e.metabolism_modifier).max(0.);
        rates.thirst *= (1. + e.thirst_modifier).max(0.);
        rates.fatigue *= (1. + e.fatigue_modifier).max(0.);
        self.hibernation_rates(&mut rates);
        if slow_thirst {
            rates.thirst *= 0.7;
        }
        if self.recycles() {
            rates.hunger = recycled(rates.hunger);
            rates.thirst = recycled(rates.thirst);
        }
        let recovery = 2.;
        #[cfg(feature = "lua")]
        let recovery = recovery
            * (1.
                + self
                    .selected_rpg_mutations()
                    .map(|m| m.selection.fatigue_regen_modifier)
                    .sum::<f32>());
        // BN takes the lowest negative and the highest positive modifier.
        let recovery = if new {
            let (low, high) = self
                .mutations()
                .map(|m| m.traits.values.fatigue_regen_modifier)
                .fold((0f32, 0f32), |(low, high), v| (low.min(v), high.max(v)));
            2. * (1. + low + high)
        } else {
            recovery
        };
        let synaptic = new && self.bionic_active("bio_synaptic_regen");
        let bedding = if new {
            let melatonin = self.native_modifier_active_at(
                "melatonin",
                self.elapsed_moves / u64::from(MOVES_PER_TURN),
            );
            bedding + if synaptic { 100 } else { 0 } + if melatonin { 20 } else { 0 }
        } else {
            bedding
        };
        for tick in before + 1..=before + ticks {
            let elapsed = tick * 300;
            if self.drug_overdose() {
                if let Some(state) = &mut self.needs {
                    state.death = Some(NeedDeath::Overdose);
                }
                self.die_from_needs();
                break;
            }
            let slumber = Slumber {
                new,
                bedding,
                synaptic,
                second: self.effect_epoch() + elapsed,
                elapsed,
            };
            let state = self.needs.as_mut().expect("needs enabled");
            if state.digest(rates, slumber, no_thirst) {
                if new {
                    self.exhaustion_tick(slumber.second);
                }
                let state = self.needs.as_mut().expect("needs enabled");
                state.rest_tick(rates, pain, recovery, slumber);
            }
            if self.needs.as_ref().is_some_and(|n| n.death.is_some()) {
                self.die_from_needs();
                break;
            }
        }
    }
}
