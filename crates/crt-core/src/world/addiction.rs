//! BN addiction and withdrawal (`src/addiction.cpp`, `src/suffer.cpp`).
//!
//! Stores per-type addiction intensity, remaining sated seconds,
//! and withdrawal interval timer in the `features.addictions` subsystem so
//! games without addictions omit the field completely.

use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, World, MOVES_PER_TURN};
use crate::{
    character::{MoraleGain, MoraleSubject},
    random::Random,
};

const SECOND: u64 = MOVES_PER_TURN as u64;
const ADDICTION_RNG_TAG: u64 = 0x6164_6469_6374_696f;

/// BN `MIN_ADDICTION_LEVEL`: addictions below 3 do not withdraw.
pub const MIN_ADDICTION_LEVEL: i32 = 3;
/// BN `MAX_ADDICTION_LEVEL`.
pub const MAX_ADDICTION_LEVEL: i32 = 20;
/// BN `suffer_from_addictions` base threshold (`-6_hours`).
pub const BASE_RECOVERY_LIMIT_SECS: i64 = -6 * 3600;
/// Bounds accepted when validating restored addiction timers.
const MAX_SATED_SECS: i64 = 365 * 24 * 3600;

fn is_zero(v: &i64) -> bool {
    *v == 0
}

/// One active addiction on the survivor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddictionEntry {
    pub kind: String,
    pub intensity: i32,
    pub sated_secs: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub withdrawal_timer_secs: i64,
}

/// Active addictions kept in `World::features.addictions`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Addictions {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, AddictionEntry>,
}

impl Subsystem for Addictions {
    fn wave() -> u16 {
        gates::SM_ADDICTION
    }

    fn pass(world: &mut World<'_>, start: u64) {
        world.tick_addictions(start);
    }

    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(!self.entries.is_empty(), "empty addictions subsystem");
        let data = world.map.catalog();
        for (key, entry) in &self.entries {
            ensure!(key == &entry.kind, "mismatched addiction key");
            ensure!(
                data.addiction_type(&entry.kind).is_some(),
                "unknown addiction type {}",
                entry.kind
            );
            // Doses cap at 20, but BN's tweaker starts at 30. Only the
            // original addiction may retain its higher starting intensity.
            let limit = initial
                .addictions()
                .and_then(|entries| entries.get(key))
                .map_or(MAX_ADDICTION_LEVEL, |base| {
                    base.intensity.max(MAX_ADDICTION_LEVEL)
                });
            ensure!(
                (1..=limit).contains(&entry.intensity),
                "invalid addiction intensity {}",
                entry.intensity
            );
            ensure!(
                (-MAX_SATED_SECS..=MAX_SATED_SECS).contains(&entry.sated_secs),
                "invalid addiction sated time {}",
                entry.sated_secs
            );
            ensure!(
                (0..=MAX_SATED_SECS).contains(&entry.withdrawal_timer_secs),
                "invalid addiction withdrawal timer {}",
                entry.withdrawal_timer_secs
            );
        }
        Ok(())
    }
}

/// Trait modifiers from BN `data/json/mutations/mutations.json` for
/// `ADDICTIVE` and `NONADDICTIVE`.
fn trait_modifiers(world: &World<'_>) -> (f64, i64, i64) {
    let mut strength_mul = 1.0_f64;
    let mut time_per_add = 0_i64;
    let mut time_per_intensity = 0_i64;
    if world.has_mutation("ADDICTIVE") {
        strength_mul += 1.0;
        time_per_add -= 3600;
        time_per_intensity -= 14400;
    }
    if world.has_mutation("NONADDICTIVE") {
        strength_mul -= 0.5;
        time_per_add += 14400;
        time_per_intensity += 10800;
    }
    (strength_mul, time_per_add, time_per_intensity)
}

/// Active withdrawal stat deltas `[str, dex, per, int]` for one addiction type
/// matching BN `addict_effect` (`src/addiction.cpp`).
fn withdrawal_stat_penalty(kind: &str) -> [i32; 4] {
    match kind {
        "nicotine" => [0, 0, 0, -1],
        "alcohol" | "diazepam" => [0, 0, -1, -1],
        "opiate" => [-1, -1, -1, 0],
        "amphetamine" => [-1, 0, 0, -1],
        "cocaine" | "crack" => [0, 0, -1, -1],
        _ => [0, 0, 0, 0],
    }
}

/// BN `dice(count, sides)`: sum of `count` uniform rolls in `1..=sides`.
fn dice(rng: &mut Random, count: u32, sides: u64) -> i32 {
    (0..count).map(|_| 1 + rng.below(sides)).sum::<u64>() as i32
}

/// BN `rng(lo, hi)`: inclusive uniform roll in `lo..=hi`.
fn rng_range(rng: &mut Random, lo: i32, hi: i32) -> i32 {
    lo + rng.below((hi - lo + 1) as u64) as i32
}

/// BN `one_in(chance)`: always true when `chance <= 1`.
fn one_in(rng: &mut Random, chance: i32) -> bool {
    chance <= 1 || rng.below(chance as u64) == 0
}

/// BN `x_in_y(x, y)` for integer bounds.
fn x_in_y(rng: &mut Random, x: i32, y: u64) -> bool {
    x > 0 && (x as u64 >= y || rng.below(y) < x as u64)
}

impl World<'_> {
    pub(in crate::world) fn addictions_enabled(&self) -> bool {
        self.in_wave(gates::SM_ADDICTION)
    }

    /// Read-only view of all active addictions on the survivor.
    pub fn addictions(&self) -> Option<&BTreeMap<String, AddictionEntry>> {
        self.features.addictions.as_deref().map(|a| &a.entries)
    }

    /// Whether the survivor is actively addicted (`intensity >= MIN_ADDICTION_LEVEL`).
    pub fn has_addiction(&self, kind: &str) -> bool {
        self.addictions()
            .and_then(|map| map.get(kind))
            .is_some_and(|e| e.intensity >= MIN_ADDICTION_LEVEL)
    }

    /// Sum of stat deltas `[str, dex, per, int]` from all addictions currently
    /// in withdrawal (`sated_secs <= 0 && intensity >= 3`).
    pub fn addiction_stat_penalties(&self) -> [i32; 4] {
        let mut total = [0_i32; 4];
        if !self.addictions_enabled() {
            return total;
        }
        let Some(entries) = self.addictions() else {
            return total;
        };
        let painkiller = self
            .needs()
            .and_then(|n| n.effect_symptoms)
            .map_or(0, |s| s.painkiller);
        let on_meth = self.native_modifier_active("meth");
        for entry in entries.values() {
            if entry.sated_secs > 0 || entry.intensity < MIN_ADDICTION_LEVEL {
                continue;
            }
            if entry.kind == "opiate" && painkiller >= 35 {
                continue;
            }
            if entry.kind == "amphetamine" && on_meth {
                continue;
            }
            let delta = withdrawal_stat_penalty(&entry.kind);
            for (slot, d) in total.iter_mut().zip(delta) {
                *slot += d;
            }
        }
        total
    }

    /// Restore imported BN addictions verbatim when `SM_ADDICTION` is open.
    pub(in crate::world) fn set_addictions(&mut self, entries: Vec<AddictionEntry>) {
        if !self.addictions_enabled() || entries.is_empty() {
            self.features.addictions = None;
            return;
        }
        let mut map = BTreeMap::new();
        for entry in entries {
            if self.map.catalog().addiction_type(&entry.kind).is_none() {
                continue;
            }
            let intensity = entry.intensity.clamp(1, MAX_ADDICTION_LEVEL);
            map.insert(
                entry.kind.clone(),
                AddictionEntry {
                    kind: entry.kind,
                    intensity,
                    sated_secs: entry.sated_secs.clamp(-MAX_SATED_SECS, MAX_SATED_SECS),
                    withdrawal_timer_secs: entry.withdrawal_timer_secs.clamp(0, MAX_SATED_SECS),
                },
            );
        }
        self.features.addictions = (!map.is_empty()).then(|| Box::new(Addictions { entries: map }));
    }

    /// BN `Character::add_addiction`: starts or deepens an addiction based on
    /// `strength` and the `ADDICTIVE` / `NONADDICTIVE` traits.
    pub fn add_addiction(&mut self, kind: &str, base_strength: i32) {
        if !self.addictions_enabled() {
            return;
        }
        let Some(def) = self.map.catalog().addiction_type(kind) else {
            return;
        };
        let (strength_mul, time_per_add, _) = trait_modifiers(self);
        let timer = (def.sated_time_secs + time_per_add).max(0);
        let strength = (f64::from(base_strength) * strength_mul).round() as i32;
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut rng = Random(seed ^ self.elapsed_moves.rotate_left(17) ^ ADDICTION_RNG_TAG);

        if let Some(state) = self.features.addictions.as_deref_mut() {
            if let Some(entry) = state.entries.get_mut(kind) {
                if entry.sated_secs < 0 {
                    entry.sated_secs = timer;
                } else if entry.sated_secs < 600 {
                    entry.sated_secs += timer;
                } else {
                    entry.sated_secs += timer / 2;
                }
                entry.sated_secs = entry.sated_secs.clamp(-MAX_SATED_SECS, MAX_SATED_SECS);
                let factor = 2 + rng.below(4) as i32; // rng(2, 5)
                if entry.intensity < MAX_ADDICTION_LEVEL && strength > entry.intensity * factor {
                    entry.intensity += 1;
                }
                return;
            }
        }
        let roll = rng.below(101) as i32; // rng(0, 100)
        if roll < strength {
            let state = self
                .features
                .addictions
                .get_or_insert_with(|| Box::new(Addictions::default()));
            state.entries.insert(
                kind.to_owned(),
                AddictionEntry {
                    kind: kind.to_owned(),
                    intensity: 1,
                    sated_secs: def.sated_time_secs,
                    withdrawal_timer_secs: 0,
                },
            );
        }
    }

    /// BN `Character::rem_addiction`.
    pub fn rem_addiction(&mut self, kind: &str) {
        if let Some(state) = self.features.addictions.as_deref_mut() {
            state.entries.remove(kind);
            if state.entries.is_empty() {
                self.features.addictions = None;
            }
        }
    }

    fn addiction_craving(
        &mut self,
        morale: Option<&str>,
        bonus: i32,
        max: i32,
        lasts: i32,
        fades: i32,
    ) {
        let Some(kind) = morale else {
            return;
        };
        let _ = self.add_morale(&MoraleGain {
            kind,
            subject: MoraleSubject::None,
            bonus,
            max,
            lasts,
            fades,
            capped: false,
        });
    }

    fn addiction_mod_stim(&mut self, delta: i32) {
        if let Some(needs) = &mut self.needs {
            needs.stimulant = needs.stimulant.saturating_add(delta).clamp(-200, 200);
        }
    }

    fn addiction_lower_health_target(&mut self, floor: i32) {
        if let Some(state) = self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut()) {
            state.lower_health_target(1, floor.clamp(-200, 200) as i16);
        }
    }

    fn addiction_drain_focus(&mut self, amount: i32) {
        if let Some(training) = &mut self.training {
            if training.focus > 40 {
                training.focus = training.focus.saturating_sub(amount as u16).max(1);
            }
        }
    }

    /// BN `Character::vomit` triggered by severe opiate withdrawal.
    fn addiction_vomit(&mut self, second: u64) {
        let mut vomited = false;
        if let Some(needs) = &mut self.needs {
            if needs.stomach_kcal > 0 || needs.thirst < 0 {
                if let Some(mut p) = needs.infestation {
                    needs.vomit_symptom(&mut p, second, false);
                    needs.infestation = Some(p);
                } else {
                    needs.vomit();
                }
                if let Some(state) = &mut needs.effect_symptoms {
                    state.lower_health_target(200, 0);
                }
                vomited = true;
            }
        }
        if vomited {
            self.vomit_drugs();
            self.suffer_delay = self.suffer_delay.saturating_add(MOVES_PER_TURN);
        }
    }

    /// Advance active addictions by whole seconds matching BN
    /// `Character::suffer_from_addictions` and `process_withdrawal_tick`.
    pub(in crate::world) fn tick_addictions(&mut self, start: u64) {
        if !self.addictions_enabled() || self.features.addictions.is_none() {
            return;
        }
        let (from, to) = (start / SECOND, self.elapsed_moves / SECOND);
        if to <= from {
            return;
        }
        if !self.in_wave(gates::SM_ADDICTION_SYMPTOMS) {
            self.tick_addictions_legacy(from, to);
            return;
        }
        if self.hp == 0 {
            return;
        }
        let (_, _, time_per_intensity) = trait_modifiers(self);
        let recovery_limit = BASE_RECOVERY_LIMIT_SECS + time_per_intensity;
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let [lasts, fades] = [3600, 1800];
        let intervals: BTreeMap<String, (i64, Option<String>)> = self
            .features
            .addictions
            .as_deref()
            .into_iter()
            .flat_map(|a| a.entries.keys())
            .filter_map(|k| {
                let def = self.map.catalog().addiction_type(k)?;
                Some((
                    k.clone(),
                    (def.withdrawal_interval_secs, def.craving_morale.clone()),
                ))
            })
            .collect();

        let Some(mut state) = self.features.addictions.take() else {
            return;
        };
        let mut removed: Vec<String> = Vec::new();
        let mut dosed_ailment = false;

        for second in from + 1..=to {
            let mut rng = Random(seed ^ second.rotate_left(23) ^ ADDICTION_RNG_TAG);
            for (kind, entry) in &mut state.entries {
                let (interval, craving_morale) = intervals
                    .get(kind)
                    .map_or((0, None), |(i, m)| (*i, m.as_deref()));
                let in_withdrawal = entry.sated_secs <= 0 && entry.intensity >= MIN_ADDICTION_LEVEL;
                let mut opiate_doped = false;
                if !in_withdrawal {
                    entry.withdrawal_timer_secs = 0;
                } else if interval <= 0 || entry.withdrawal_timer_secs <= 0 {
                    entry.withdrawal_timer_secs = interval;
                    let intensity = entry.intensity.min(MAX_ADDICTION_LEVEL);
                    let current_stim = self.needs().map_or(0, |n| n.stimulant);
                    match kind.as_str() {
                        "nicotine" => {
                            if one_in(&mut rng, 2000 - 20 * intensity) {
                                self.addiction_craving(
                                    craving_morale,
                                    -15,
                                    -3 * intensity,
                                    lasts,
                                    fades,
                                );
                                if one_in(&mut rng, 800 - 50 * intensity) {
                                    if let Some(needs) = &mut self.needs {
                                        needs.fatigue = needs.fatigue.saturating_add(1).max(0);
                                    }
                                }
                                if current_stim > -5 * intensity
                                    && one_in(&mut rng, 400 - 20 * intensity)
                                {
                                    self.addiction_mod_stim(-1);
                                }
                            }
                        }
                        "caffeine" => {
                            if one_in(&mut rng, 2000 - 20 * intensity) {
                                self.addiction_craving(craving_morale, -5, -30, lasts, fades);
                                if current_stim > -10 * intensity
                                    && rng_range(&mut rng, 0, 10) < intensity
                                {
                                    self.addiction_mod_stim(-1);
                                }
                                if rng_range(&mut rng, 8, 400) < intensity {
                                    self.dose_effect_at("shakes", 120, None, second);
                                    dosed_ailment = true;
                                }
                            }
                        }
                        "alcohol" | "diazepam" => {
                            if x_in_y(&mut rng, intensity, 7200) {
                                self.addiction_lower_health_target(-intensity * 10);
                            }
                            let is_alcohol = kind == "alcohol";
                            let on_ghb = is_alcohol
                                && self.native_modifier_active_at("took_antinarcoleptic", second);
                            let (morale_min, morale_max) = if on_ghb {
                                (-18, -5 * intensity)
                            } else {
                                (-35, -10 * intensity)
                            };
                            if x_in_y(&mut rng, intensity, 2400) && (!on_ghb || one_in(&mut rng, 2))
                            {
                                self.addiction_craving(
                                    craving_morale,
                                    morale_min,
                                    morale_max,
                                    lasts,
                                    fades,
                                );
                            } else if second % 60 == 0
                                && rng_range(&mut rng, 8, 300) < intensity
                                && (!on_ghb || one_in(&mut rng, 2))
                            {
                                self.addiction_craving(
                                    craving_morale,
                                    morale_min,
                                    morale_max,
                                    lasts,
                                    fades,
                                );
                                let duration = if on_ghb { 120 } else { 300 };
                                self.dose_effect_at("shakes", duration, None, second);
                                dosed_ailment = true;
                            }
                        }
                        "sleeping pill" => {
                            if entry.sated_secs < 0 && one_in(&mut rng, 2) {
                                entry.sated_secs += 1;
                            }
                        }
                        "opiate" => {
                            let period = (100 - intensity * 4).max(1) as u64;
                            if second % period == 0 {
                                if let Some(symptoms) =
                                    self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut())
                                {
                                    if i32::from(symptoms.painkiller) > 20 - intensity {
                                        symptoms.painkiller = symptoms.painkiller.saturating_sub(1);
                                    }
                                }
                            }
                            let painkiller = self
                                .needs()
                                .and_then(|n| n.effect_symptoms)
                                .map_or(0, |s| s.painkiller);
                            if painkiller >= 35 {
                                // BN `addiction.cpp:267-270`: pin sated at 0 while doped up.
                                entry.sated_secs = 0;
                                opiate_doped = true;
                            } else {
                                if self
                                    .injuries()
                                    .is_some_and(|h| i32::from(h.pain()) < intensity * 2)
                                    && !self.has_mutation("NOPAIN")
                                    && !self.narcotized()
                                {
                                    self.add_pain(1);
                                }
                                if one_in(&mut rng, 1200 - 30 * intensity) {
                                    self.addiction_lower_health_target(-intensity * 30);
                                }
                                if one_in(&mut rng, 20) && dice(&mut rng, 2, 20) < intensity {
                                    self.addiction_craving(
                                        craving_morale,
                                        -40,
                                        -10 * intensity,
                                        lasts,
                                        fades,
                                    );
                                    self.dose_effect_at(
                                        "shakes",
                                        120 + (intensity as u32) * 30,
                                        None,
                                        second,
                                    );
                                    dosed_ailment = true;
                                } else if one_in(&mut rng, 20) && dice(&mut rng, 2, 30) < intensity
                                {
                                    self.addiction_craving(
                                        craving_morale,
                                        -30,
                                        -10 * intensity,
                                        lasts,
                                        fades,
                                    );
                                } else if one_in(&mut rng, 50) && dice(&mut rng, 3, 50) < intensity
                                {
                                    self.addiction_vomit(second);
                                }
                            }
                        }
                        "amphetamine" => {
                            if !self.native_modifier_active_at("meth", second) {
                                if second % 180 == 0 && current_stim > -75 {
                                    self.addiction_mod_stim(-1);
                                }
                                if rng_range(&mut rng, 0, 150) <= intensity {
                                    self.addiction_lower_health_target(-intensity);
                                }
                                if dice(&mut rng, 2, 100) < intensity {
                                    self.addiction_craving(
                                        craving_morale,
                                        -25,
                                        -50 - 10 * intensity,
                                        lasts,
                                        fades,
                                    );
                                } else if one_in(&mut rng, 10) && dice(&mut rng, 2, 80) < intensity
                                {
                                    self.addiction_craving(
                                        craving_morale,
                                        -25,
                                        -50 - 10 * intensity,
                                        lasts,
                                        fades,
                                    );
                                    self.dose_effect_at(
                                        "shakes",
                                        (intensity as u32) * 120,
                                        None,
                                        second,
                                    );
                                    dosed_ailment = true;
                                } else if one_in(&mut rng, 50) && dice(&mut rng, 2, 100) < intensity
                                {
                                    self.suffer_delay = self.suffer_delay.saturating_add(300);
                                } else if !self.native_modifier_active_at("hallu", second)
                                    && one_in(&mut rng, 20)
                                    && 8 + dice(&mut rng, 2, 80) < intensity
                                {
                                    self.dose_effect_at("hallu", 6 * 3600, None, second);
                                    dosed_ailment = true;
                                }
                            }
                        }
                        "cocaine" | "crack" => {
                            if one_in(&mut rng, 900 - 30 * intensity) {
                                self.addiction_craving(
                                    craving_morale,
                                    -20,
                                    -50 - 10 * intensity,
                                    lasts,
                                    fades,
                                );
                            }
                            if dice(&mut rng, 2, 80) <= intensity {
                                self.addiction_craving(
                                    craving_morale,
                                    -20,
                                    -50 - 10 * intensity,
                                    lasts,
                                    fades,
                                );
                                if current_stim > -150 {
                                    self.addiction_mod_stim(-3);
                                }
                            }
                        }
                        "mutagen" => {
                            if self.has_mutation("MUT_JUNKIE") {
                                if one_in(&mut rng, 600 - 50 * intensity) {
                                    self.addiction_craving(craving_morale, -20, -200, lasts, fades);
                                }
                                if self.training.as_ref().is_some_and(|t| t.focus > 40)
                                    && one_in(&mut rng, 800 - 20 * intensity)
                                {
                                    self.addiction_drain_focus(intensity);
                                }
                            } else if one_in(&mut rng, 500 - 15 * intensity) {
                                self.addiction_craving(craving_morale, -5, -50, lasts, fades);
                            }
                        }
                        "marloss_r" | "marloss_b" | "marloss_y" => {
                            if one_in(&mut rng, 800 - 20 * intensity) {
                                self.addiction_craving(craving_morale, -5, -25, lasts, fades);
                                self.addiction_drain_focus(intensity);
                            }
                        }
                        _ => {}
                    }
                } else {
                    entry.withdrawal_timer_secs = entry.withdrawal_timer_secs.saturating_sub(1);
                }
                if opiate_doped {
                    continue;
                }
                entry.sated_secs -= 1;
                if entry.sated_secs - 600 * i64::from(entry.intensity) < recovery_limit {
                    if entry.intensity <= 2 {
                        removed.push(kind.clone());
                    } else {
                        entry.intensity -= 1;
                        entry.sated_secs = 0;
                    }
                }
            }
            for kind in removed.drain(..) {
                state.entries.remove(&kind);
            }
            if state.entries.is_empty() {
                break;
            }
        }
        if !state.entries.is_empty() {
            self.features.addictions = Some(state);
        }
        if dosed_ailment {
            self.retire_ailments();
        }
    }

    /// Pre-`SM_ADDICTION_SYMPTOMS` withdrawal loop kept for older saves.
    fn tick_addictions_legacy(&mut self, from: u64, to: u64) {
        let (_, _, time_per_intensity) = trait_modifiers(self);
        let recovery_limit = BASE_RECOVERY_LIMIT_SECS + time_per_intensity;
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let mut cravings: Vec<(String, i32, i32)> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        let mut stim_delta: i32 = 0;
        let mut current_stim = self.needs().map_or(0, |n| n.stimulant);
        let painkiller = self
            .needs()
            .and_then(|n| n.effect_symptoms)
            .map_or(0, |s| s.painkiller);

        let intervals: BTreeMap<String, (i64, Option<String>)> = self
            .features
            .addictions
            .as_deref()
            .into_iter()
            .flat_map(|a| a.entries.keys())
            .filter_map(|k| {
                let def = self.map.catalog().addiction_type(k)?;
                Some((
                    k.clone(),
                    (def.withdrawal_interval_secs, def.craving_morale.clone()),
                ))
            })
            .collect();

        if let Some(state) = self.features.addictions.as_deref_mut() {
            for second in from + 1..=to {
                let mut rng = Random(seed ^ second.rotate_left(23) ^ ADDICTION_RNG_TAG);
                for (kind, entry) in &mut state.entries {
                    let (interval, craving_morale) = intervals
                        .get(kind)
                        .map_or((0, None), |(i, m)| (*i, m.as_deref()));
                    let in_withdrawal =
                        entry.sated_secs <= 0 && entry.intensity >= MIN_ADDICTION_LEVEL;
                    let mut opiate_doped = false;
                    if !in_withdrawal {
                        entry.withdrawal_timer_secs = 0;
                    } else if interval <= 0 || entry.withdrawal_timer_secs <= 0 {
                        entry.withdrawal_timer_secs = interval;
                        let intensity = entry.intensity.min(MAX_ADDICTION_LEVEL);
                        match kind.as_str() {
                            "nicotine" => {
                                let denom = (2000 - 20 * intensity).max(1) as u64;
                                if rng.below(denom) == 0 {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((morale.to_owned(), -15, -3 * intensity));
                                    }
                                    if current_stim > -5 * intensity
                                        && rng.below((400 - 20 * intensity).max(1) as u64) == 0
                                    {
                                        stim_delta -= 1;
                                        current_stim = (current_stim - 1).clamp(-200, 200);
                                    }
                                }
                            }
                            "caffeine" => {
                                let denom = (2000 - 20 * intensity).max(1) as u64;
                                if rng.below(denom) == 0 {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((morale.to_owned(), -5, -30));
                                    }
                                    if current_stim > -10 * intensity
                                        && (rng.below(11) as i32) < intensity
                                    {
                                        stim_delta -= 1;
                                        current_stim = (current_stim - 1).clamp(-200, 200);
                                    }
                                }
                            }
                            "alcohol" | "diazepam" => {
                                if (rng.below(2400) as i32) < intensity {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((morale.to_owned(), -35, -10 * intensity));
                                    }
                                }
                            }
                            "sleeping pill" => {
                                if entry.sated_secs < 0 && rng.below(2) == 0 {
                                    entry.sated_secs += 1;
                                }
                            }
                            "opiate" => {
                                if painkiller >= 35 {
                                    // BN `addiction.cpp:259-262`: pin sated at 0 while doped up.
                                    entry.sated_secs = 0;
                                    opiate_doped = true;
                                } else if rng.below(20) == 0 {
                                    let roll = (1 + rng.below(20)) + (1 + rng.below(20));
                                    if (roll as i32) < intensity {
                                        if let Some(morale) = craving_morale {
                                            cravings.push((
                                                morale.to_owned(),
                                                -40,
                                                -10 * intensity,
                                            ));
                                        }
                                    }
                                }
                            }
                            "amphetamine" => {
                                if second % 180 == 0 && current_stim > -75 {
                                    stim_delta -= 1;
                                    current_stim = (current_stim - 1).clamp(-200, 200);
                                }
                                let roll = (1 + rng.below(100)) + (1 + rng.below(100));
                                if (roll as i32) < intensity {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((
                                            morale.to_owned(),
                                            -25,
                                            -50 - 10 * intensity,
                                        ));
                                    }
                                }
                            }
                            "cocaine" | "crack" => {
                                let denom = (900 - 30 * intensity).max(1) as u64;
                                if rng.below(denom) == 0 {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((
                                            morale.to_owned(),
                                            -20,
                                            -50 - 10 * intensity,
                                        ));
                                    }
                                }
                            }
                            "mutagen" => {
                                let denom = (500 - 15 * intensity).max(1) as u64;
                                if rng.below(denom) == 0 {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((morale.to_owned(), -5, -50));
                                    }
                                }
                            }
                            "marloss_r" | "marloss_b" | "marloss_y" => {
                                let denom = (800 - 20 * intensity).max(1) as u64;
                                if rng.below(denom) == 0 {
                                    if let Some(morale) = craving_morale {
                                        cravings.push((morale.to_owned(), -5, -25));
                                    }
                                }
                            }
                            _ => {}
                        }
                    } else {
                        entry.withdrawal_timer_secs = entry.withdrawal_timer_secs.saturating_sub(1);
                    }
                    if opiate_doped {
                        continue;
                    }
                    entry.sated_secs -= 1;
                    if entry.sated_secs - 600 * i64::from(entry.intensity) < recovery_limit {
                        if entry.intensity <= 2 {
                            removed.push(kind.clone());
                        } else {
                            entry.intensity -= 1;
                            entry.sated_secs = 0;
                        }
                    }
                }
                for kind in removed.drain(..) {
                    state.entries.remove(&kind);
                }
                if state.entries.is_empty() {
                    break;
                }
            }
            if state.entries.is_empty() {
                self.features.addictions = None;
            }
        }
        if let Some(needs) = &mut self.needs {
            if stim_delta != 0 {
                needs.stimulant = needs.stimulant.saturating_add(stim_delta).clamp(-200, 200);
            }
        }
        // BN add_morale() without a time: an hour, and half of it before it fades.
        let [lasts, fades] = if self.in_wave(gates::SM_CRAVING_CLOCK) {
            [3600, 1800]
        } else {
            [60, 30]
        };
        for (morale_id, amount, limit) in cravings {
            let _ = self.add_morale(&MoraleGain {
                kind: &morale_id,
                subject: MoraleSubject::None,
                bonus: amount,
                max: limit,
                lasts,
                fades,
                capped: false,
            });
        }
    }
}
