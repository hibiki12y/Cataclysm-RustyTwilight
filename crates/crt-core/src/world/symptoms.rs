//! What timed effects do each turn beyond the attributes. From wave 2 every
//! survivor has this state. Before, only an imported one did.
use super::{Infestation, NativeModifier, Needs, World, MOVES_PER_TURN};
use crate::{catalog::status::symptoms::Pulse, random::Random, BodyPart, ModifierRule, Symptom};
use anyhow::Result;
use serde::{Deserialize, Serialize};

const SECOND: u64 = MOVES_PER_TURN as u64;
const STREAM: u64 = 0x7379_6d70_746f_6d73;
const SCALE: i32 = 10000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSymptoms {
    pub painkiller: u16,
    pub health_target: i16,
    pub last_sleep_turn: u64,
    pub last_hurt_turn: u64,
    pub last_pain_turn: u64,
    pub last_harmful_cough: u64,
    pending_sleep_seconds: u32,
    target_fraction: i32,
    health_fraction: i32,
    rolls: Random,
}

impl EffectSymptoms {
    pub(super) fn new(seed: u64, painkiller: u16, health_target: i16) -> Self {
        Self {
            painkiller,
            health_target,
            last_sleep_turn: 0,
            last_hurt_turn: 0,
            last_pain_turn: 0,
            last_harmful_cough: 0,
            pending_sleep_seconds: 0,
            target_fraction: 0,
            health_fraction: 0,
            rolls: Random(seed ^ STREAM),
        }
    }

    /// BN keeps health as a decimal number. These are the parts below one
    /// point in ten thousandths, as `recover` carries them on.
    pub(super) fn with_fractions(mut self, target: i32, health: i32) -> Self {
        self.target_fraction = target;
        self.health_fraction = health;
        self
    }

    /// BN `mod_healthy_mod` downwards: the floor holds for the whole decimal
    /// number, and a target below it stays.
    pub(super) fn lower_health_target(&mut self, amount: i16, floor: i16) {
        let target = i32::from(self.health_target) * SCALE + self.target_fraction;
        let floor = i32::from(floor) * SCALE;
        if target > floor {
            let lowered = (target - i32::from(amount) * SCALE).max(floor);
            self.health_target = (lowered / SCALE) as i16;
            self.target_fraction = lowered % SCALE;
        }
    }

    /// BN `mod_healthy_mod` upwards: the cap holds in the same way.
    pub(super) fn raise_health_target(&mut self, amount: i16, cap: i16) {
        let target = i32::from(self.health_target) * SCALE + self.target_fraction;
        let cap = i32::from(cap) * SCALE;
        if target < cap {
            let raised = (target + i32::from(amount) * SCALE).min(cap);
            self.health_target = (raised / SCALE) as i16;
            self.target_fraction = raised % SCALE;
        }
    }

    /// Sleep that falls on the survivor. BN adds up the time of two.
    pub(super) fn add_forced_sleep(&mut self, seconds: u32, second: u64) {
        self.pending_sleep_seconds = (self.pending_sleep_seconds + seconds).min(86400);
        self.last_sleep_turn = second.max(1);
    }

    /// Sleep from a drug or blackout: keep the longer of the two durations.
    pub(super) fn set_forced_sleep_max(&mut self, seconds: u32, second: u64) {
        if seconds > 0 {
            self.pending_sleep_seconds = self.pending_sleep_seconds.max(seconds).min(86400);
            self.last_sleep_turn = second.max(1);
        }
    }

    pub(super) fn pending_sleep(&self) -> bool {
        self.pending_sleep_seconds > 0
    }

    pub(super) fn reseed(&mut self, seed: u64) {
        self.rolls = Random(seed ^ STREAM);
    }

    pub(super) fn valid(self, elapsed: u64) -> bool {
        let second = elapsed / SECOND;
        (-200..=200).contains(&self.health_target)
            && self.target_fraction.unsigned_abs() < SCALE as u32
            && self.health_fraction.unsigned_abs() < SCALE as u32
            && self.pending_sleep_seconds <= 86400
            && (self.pending_sleep_seconds == 0 || self.last_sleep_turn > 0)
            && [
                self.last_sleep_turn,
                self.last_hurt_turn,
                self.last_pain_turn,
                self.last_harmful_cough,
            ]
            .iter()
            .all(|&at| at <= second)
    }

    // BN uses floats for health. Retain changes below one point across
    // updates instead of losing the entire 0.29% adjustment each time.
    /// `leukocyte` is BN's `bio_leukocyte`: health heads for 100 while the
    /// target itself sinks by 50, down to -200.
    fn recover(&mut self, needs: &mut Needs, when: u64, radiation: i32, leukocyte: bool) {
        if when % 300 == 0 {
            self.painkiller = self.painkiller.saturating_sub(1);
        }
        if when % 1800 == 0 {
            let mut target = i32::from(self.health_target) * SCALE + self.target_fraction;
            let mut aim = target;
            if leukocyte {
                if target > -200 * SCALE {
                    target = (target - 50 * SCALE).max(-200 * SCALE);
                }
                aim = 100 * SCALE;
            }
            let diff = i64::from(aim - needs.health * SCALE - self.health_fraction)
                - i64::from(radiation) * i64::from(SCALE);
            let change = (diff * 29 / i64::from(SCALE)) as i32 + self.health_fraction;
            needs.health = (needs.health + change / SCALE).clamp(-200, 200);
            self.health_fraction = change % SCALE;
            let reduced = (i64::from(target) * 9955 / i64::from(SCALE)) as i32;
            self.health_target = (reduced / SCALE) as i16;
            self.target_fraction = reduced % SCALE;
        }
    }
}

impl World<'_> {
    /// A complete BN map bypasses the valley's combat initialization.
    /// Give only this new stream the campaign seed so old map, combat
    /// and food rolls retain their original sequences.
    pub fn seed_effect_symptoms(&mut self, seed: u64) -> Result<()> {
        anyhow::ensure!(self.elapsed_moves == 0, "symptoms already in progress");
        let Some(state) = self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut()) else {
            anyhow::bail!("missing imported symptom state");
        };
        state.reseed(seed);
        Ok(())
    }

    pub fn perceived_pain(&self) -> u16 {
        let analgesia = self
            .needs()
            .and_then(|n| n.effect_symptoms)
            .map_or(0, |s| s.painkiller);
        self.injuries()
            .map_or(0, |inj| inj.pain().saturating_sub(analgesia))
    }

    pub(super) fn timed_symptoms_at(&self, second: u64) -> bool {
        self.needs().is_some_and(|n| n.effect_symptoms.is_some())
            && self
                .native_modifiers
                .as_ref()
                .is_some_and(|m| second < m.symptom_end)
    }

    /// List only active channels. For instance a first-level stimpack
    /// carries a scaling field but cannot change stamina until level two.
    pub fn modifier_symptoms(&self, effect: NativeModifier<'_>) -> Vec<Symptom> {
        if self.needs().map_or(true, |n| n.effect_symptoms.is_none()) {
            return Vec::new();
        }
        self.map
            .catalog()
            .effect_rule(effect.id)
            .into_iter()
            .flat_map(|rule| &rule.symptoms)
            .map(|r| r.at(effect.intensity, effect.resisted))
            .filter(|p| p.possible())
            .map(|p| p.kind)
            .collect()
    }

    pub fn passed_out(&self) -> bool {
        self.needs()
            .and_then(|n| n.effect_symptoms)
            .is_some_and(|s| s.pending_sleep_seconds > 0)
    }

    /// Resolve involuntary sleep after crediting the work actually done.
    /// The usual wake-up rules still apply to attacks, hunger and vomiting.
    pub fn resolve_effect_sleep(&mut self) -> Result<bool> {
        if !self.passed_out() {
            return Ok(false);
        }
        let s = self
            .needs
            .as_mut()
            .and_then(|n| n.effect_symptoms.as_mut())
            .expect("pending sleep");
        let duration = std::mem::take(&mut s.pending_sleep_seconds);
        if self.hp == 0 {
            // Nothing is left to sleep, and a save may not keep the reason.
            self.needs.as_mut().expect("needs").sleep.drop_cause();
            return Ok(false);
        }
        if self.sleep_rules() {
            self.sleep_for(duration)?;
        } else {
            self.sleep(duration * MOVES_PER_TURN)?;
        }
        Ok(true)
    }

    fn size_factor(&self) -> f64 {
        let size = self
            .mutations()
            .filter_map(|m| m.body_size.as_deref())
            .last();
        let factor = match size {
            Some("LARGE") => 2.,
            Some("HUGE") => 3.,
            _ => 1.,
        };
        if self.has_mutation("FAT") {
            factor * 1.5
        } else {
            factor
        }
    }

    pub(super) fn change_stamina(&mut self, delta: i32) {
        let maximum = self.stamina_max();
        let s = self.survivor.as_mut().expect("native survivor");
        s.stamina = s.stamina.saturating_add_signed(delta).min(maximum);
        if delta < 0 && self.running && !s.can_run(maximum) {
            self.running = false;
            self.stopped_running = true;
        }
    }

    /// Fungal and timed effects each have their own random stream.
    /// Return whether a cough at low stamina injured the torso.
    pub(super) fn harmful_cough(&mut self, rolls: &mut Random) -> bool {
        let amount = self.stamina_max() / 20;
        let before = self.survivor.expect("native survivor").stamina;
        self.change_stamina(-(amount as i32));
        if before < amount
            && rolls.below(u64::from(amount)) < u64::from(amount - before)
            && rolls.below(6) == 0
        {
            self.effect_hurt(BodyPart::Torso, 1, false);
            return true;
        }
        false
    }

    /// Skip symptom-free seconds. Recovery follows the saved calendar,
    /// which need not share a five-minute boundary with world elapsed time.
    pub(super) fn recover_between(&mut self, start: u64, end: u64) {
        let epoch = self.effect_epoch();
        let first = (epoch + start) / 300 + 1;
        for tick in first..=(epoch + end) / 300 {
            let mut s = self
                .needs()
                .and_then(|n| n.effect_symptoms)
                .expect("native patient");
            self.recover_at(&mut s, tick * 300);
            self.needs.as_mut().expect("native patient").effect_symptoms = Some(s);
        }
    }

    fn recover_at(&mut self, state: &mut EffectSymptoms, when: u64) {
        let radiation = if self.has_mutation("RADIOGENIC") {
            0
        } else {
            self.exposure().map_or(0, |e| i32::from(e.radiation))
        };
        let leukocyte = self.breeds_leukocytes();
        let needs = self.needs.as_mut().expect("needs");
        state.recover(needs, when, radiation, leukocyte);
    }

    pub(super) fn timed_symptom_turn(
        &mut self,
        turn: u64,
        p: &mut Infestation,
        modifier: u64,
        strong: bool,
    ) -> u32 {
        let Some(mut state) = self.needs().and_then(|n| n.effect_symptoms) else {
            return 0;
        };
        let mut coughing = 0;
        let when = self.effect_epoch() + turn;
        if when % 300 == 0 {
            self.recover_at(&mut state, when);
        }
        // A clock interval can end after the effect that triggered it.
        // Borrow from the first move of each elapsed second, before expiry.
        if self.timed_symptoms_at(turn - 1) {
            let pulses: Vec<_> = self
                .modifiers_at((turn - 1) * SECOND)
                .flat_map(|effect| {
                    let part = BodyPart::from_id(effect.part)
                        .unwrap_or(BodyPart::Torso)
                        .main();
                    self.map
                        .catalog()
                        .effect_rule(effect.id)
                        .expect("known effect")
                        .symptoms
                        .iter()
                        .map(move |r| (part, r.at(effect.intensity, effect.resisted)))
                })
                .collect();
            for (part, pulse) in pulses {
                let scale = if pulse.sizing {
                    self.size_factor()
                } else if pulse.kind == Symptom::Vomit {
                    modifier as f64 / 2.
                } else {
                    1.
                };
                if let Some(amount) = pulse.draw(when, scale, &mut state.rolls) {
                    let event = Event {
                        pulse,
                        amount,
                        part,
                        turn,
                        strong,
                    };
                    if pulse.kind == Symptom::Cough && p.cough_suppress_seconds == 0 {
                        coughing += 80;
                    }
                    self.apply_symptom(event, &mut state, p);
                    if self.hp == 0 {
                        break;
                    }
                }
            }
        }
        self.needs.as_mut().expect("native patient").effect_symptoms = Some(state);
        coughing
    }

    /// A new effect can change the survivor at once, before its first turn.
    pub(super) fn symptom_onset(
        &mut self,
        rule: &ModifierRule,
        part: &str,
        intensity: u16,
        second: u64,
    ) {
        if rule.dosing.onset.is_empty() {
            return;
        }
        let resisted = self.resists_modifier(rule, second);
        let needs = self.needs().expect("patient");
        let mut state = needs.effect_symptoms.expect("patient");
        let mut infestation = needs.infestation.expect("patient");
        for onset in &rule.dosing.onset {
            let pulse = onset.at(intensity, resisted);
            let Some(amount) = pulse.draw(second, 1., &mut state.rolls) else {
                continue;
            };
            let event = Event {
                pulse,
                amount,
                part: BodyPart::from_id(part).unwrap_or(BodyPart::Torso).main(),
                turn: second,
                strong: self.has_mutation("STRONGSTOMACH"),
            };
            self.apply_symptom(event, &mut state, &mut infestation);
        }
        let needs = self.needs.as_mut().expect("patient");
        needs.effect_symptoms = Some(state);
        needs.infestation = Some(infestation);
    }

    // Inhaled effects also occur in new campaigns with no imported symptom
    // tracker. The injury is the same in both cases. Only the timestamps
    // belong to the imported patient.
    fn apply_injury_pulse(&mut self, event: Event, state: Option<&mut EffectSymptoms>) {
        let Event {
            pulse,
            amount,
            part,
            turn,
            ..
        } = event;
        if pulse.kind == Symptom::Pain {
            let before = self.injuries().expect("injuries enabled").pain();
            let amount = pulse.bounded(i32::from(before), amount);
            if amount < 0 || !self.has_mutation("NOPAIN") {
                self.spell_pain(-i64::from(amount));
                if let Some(state) = state.filter(|_| amount > 0) {
                    state.last_pain_turn = turn;
                }
            }
        } else {
            debug_assert_eq!(pulse.kind, Symptom::Damage);
            self.effect_hurt(part, amount, true);
            if let Some(state) = state.filter(|_| amount > 0) {
                state.last_hurt_turn = turn;
            }
        }
    }

    /// Resolve both poisons after this second's contact. Separate streams
    /// keep an ordinary patient's rolls identical after crossing a threshold.
    pub(super) fn inhaled_poison_turn(&mut self, turn: u64) {
        let start = (turn - 1) * SECOND;
        if self.hp == 0 || !self.inhaled_at(start) {
            return;
        }
        let when = self
            .environment
            .as_ref()
            .expect("environment")
            .calendar
            .seconds(turn * SECOND);
        let data = self.map.catalog();
        let mut state = self.needs().and_then(|n| n.effect_symptoms);
        let mut pulses = Vec::new();
        for (kind, effect) in self.inhaled_modifiers_at(start) {
            let stream = if kind == crate::CombatCondition::Poisoned {
                u64::MAX
            } else {
                u64::MAX - 1
            };
            let mut rolls = self.field_rolls(turn, crate::FieldKind::FungicidalGas, stream);
            for rule in &data.gas_rule(kind).expect("gas rule").symptoms {
                let pulse = rule.at(1, effect.resisted);
                if !matches!(pulse.kind, Symptom::Pain | Symptom::Damage) {
                    continue;
                }
                let scale = if pulse.sizing { self.size_factor() } else { 1. };
                if let Some(amount) = pulse.draw(when, scale, &mut rolls) {
                    pulses.push(Event {
                        pulse,
                        amount,
                        part: BodyPart::Torso,
                        turn,
                        strong: false,
                    });
                }
            }
        }
        for event in pulses {
            self.apply_injury_pulse(event, state.as_mut());
            if self.hp == 0 {
                break;
            }
        }
        if let Some(needs) = &mut self.needs {
            needs.effect_symptoms = state;
        }
    }

    fn apply_symptom(&mut self, event: Event, state: &mut EffectSymptoms, p: &mut Infestation) {
        let Event {
            pulse,
            amount,
            turn,
            strong,
            ..
        } = event;
        use Symptom::*;
        let n = self.needs.as_mut().expect("native patient");
        let change = |n: i32| n.saturating_add(pulse.bounded(n, amount));
        match pulse.kind {
            HealthTarget => {
                state.health_target =
                    change(i32::from(state.health_target)).clamp(-200, 200) as i16;
            }
            Health => n.health = change(n.health).clamp(-200, 200),
            Thirst => {
                n.charge_needs(0, pulse.bounded(n.thirst, amount), 0);
                if n.death.is_some() {
                    self.die_from_needs();
                }
            }
            Fatigue if !n.sleeping && !n.live.trying => n.fatigue = change(n.fatigue).max(0),
            Pain | Damage => self.apply_injury_pulse(event, Some(state)),
            Sleep if !n.sleeping && state.pending_sleep_seconds == 0 && amount > 0 => {
                if !self.is_riding() && self.boarded_vehicle().is_none() {
                    state.pending_sleep_seconds = (amount as u32).min(86400);
                    state.last_sleep_turn = turn;
                }
            }
            Painkiller => {
                state.painkiller =
                    change(i32::from(state.painkiller)).clamp(0, i32::from(u16::MAX)) as u16
            }
            Cough if p.cough_suppress_seconds == 0 => {
                if pulse.harmful {
                    state.last_harmful_cough = turn;
                    if self.harmful_cough(&mut state.rolls) {
                        state.last_hurt_turn = turn;
                    }
                }
                self.cough(p, turn);
            }
            Vomit => {
                n.vomit_symptom(p, turn, strong);
                if p.last_vomit_turn == turn {
                    self.vomit_drugs();
                }
            }
            Stamina => {
                let value = self.survivor.expect("native survivor").stamina;
                self.change_stamina(pulse.bounded(value as i32, amount));
            }
            Stimulant => {
                let next = n
                    .stimulant
                    .saturating_add(pulse.bounded(n.stimulant, amount));
                n.stimulant = next;
            }
            Radiation => {
                let delta = pulse.bounded(
                    self.exposure().map_or(0, |e| i32::from(e.radiation)),
                    amount,
                );
                if delta < 0 {
                    self.reduce_radiation(delta.unsigned_abs().min(u32::from(u16::MAX)) as u16);
                }
            }
            Fatigue | Sleep | Cough => {}
        }
    }
}

struct Event {
    pulse: Pulse,
    amount: i32,
    part: BodyPart,
    turn: u64,
    strong: bool,
}

#[cfg(test)]
mod health_target_tests {
    use super::*;

    /// BN stops a penalty at its floor for the whole decimal number: -49.5
    /// with 5 more and a floor of -50 ends at -50, and a target below stays.
    #[test]
    fn the_floor_holds_for_the_fraction_too() {
        for (points, fraction, left) in [
            (-49, -5000, (-50, 0)),
            (-10, -5000, (-15, -5000)),
            (-60, -2500, (-60, -2500)),
        ] {
            let mut s = EffectSymptoms::new(1, 0, points).with_fractions(fraction, 0);
            s.lower_health_target(5, -50);
            assert_eq!((s.health_target, s.target_fraction), left);
        }
    }
}
