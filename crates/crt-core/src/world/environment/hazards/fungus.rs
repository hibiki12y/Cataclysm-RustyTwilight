//! BN's permanent fungal effect counts upward in stages one and two.
//! Keep only the changes caused by exposure and treatment. A long rest
//! needs no per-second save records and can cross both stage boundaries.
use super::{penetrates, roll, BodyPart, Environment, FieldKind, World};
use crate::{CombatCondition, Direction, Infestation, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, ops::Range};

const SECOND: u64 = MOVES_PER_TURN as u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FungalInfection {
    pub intensity: u8,
    pub seconds: u32,
}

impl FungalInfection {
    fn advance(mut self, mut turns: u64) -> Self {
        while turns > 0 && self.intensity < 3 {
            let threshold = if self.intensity == 1 {
                3_600_u32
            } else {
                21_600
            };
            // The test uses the duration before adding one second. A newly
            // exposed patient can already be well past the threshold.
            let step = (threshold + 2).saturating_sub(self.seconds).max(1);
            let count = turns.min(u64::from(step)) as u32;
            self.seconds = self.seconds.saturating_add(count).min(i32::MAX as u32);
            turns -= u64::from(count);
            if count == step {
                self.intensity += 1;
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Cause {
    Haze(u8),
    Spores(u8),
    Attack(u32),
    Cure,
}

impl Cause {
    fn apply(self, prior: Option<FungalInfection>) -> Option<FungalInfection> {
        let mut infection = prior.unwrap_or(FungalInfection {
            intensity: 1,
            seconds: 0,
        });
        let added = match self {
            // add_env_effect supplies intensity 1 explicitly for each
            // successful mouth and eye contact. Spores leave it unchanged.
            Self::Haze(count) => {
                infection.intensity = 1;
                u32::from(count) * 600
            }
            Self::Spores(count) => u32::from(count),
            Self::Attack(seconds) => seconds,
            Self::Cure => return None,
        };
        infection.seconds = infection.seconds.saturating_add(added).min(i32::MAX as u32);
        Some(infection)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Change {
    at: u64,
    cause: Cause,
    #[serde(deserialize_with = "Option::deserialize")]
    result: Option<FungalInfection>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FungalState {
    history: Vec<Change>,
    last_spasm: u64,
    last_emesis: u64,
    last_nausea: u64,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    cleared_spores: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    cleared_poison: Option<u64>,
    // Field contact is resolved before the survivor's effects. A single
    // action can cross more than one second and encounter the haze twice.
    #[serde(skip)]
    contacts: VecDeque<(u64, u8)>,
}

impl World<'_> {
    /// Imported effects and any acquired mutations are available at setup.
    pub fn enable_fungal_infections(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.parasites_enabled()
                && self.combat_effects_enabled()
                && self.fungal_monsters_enabled()
                && !self.fungal_infections_enabled()
                && self
                    .imported_effects
                    .map_or(true, |e| (e.fungus > 0) == e.fungus_seconds.is_some()),
            "invalid fungal infection setup"
        );
        let hazards = self
            .environment
            .as_mut()
            .and_then(|e| e.hazards.as_mut())
            .context("missing hazard fields")?;
        hazards.fungus = Some(FungalState::default());
        self.filter_gear = true;
        self.refresh_fungal_penalty();
        Ok(())
    }

    fn fungal_state(&self) -> Option<&FungalState> {
        self.environment.as_ref()?.hazards.as_ref()?.fungus.as_ref()
    }

    fn fungal_state_mut(&mut self) -> &mut FungalState {
        self.environment
            .as_mut()
            .and_then(|e| e.hazards.as_mut())
            .and_then(|h| h.fungus.as_mut())
            .expect("fungal effects enabled")
    }

    pub fn fungal_infections_enabled(&self) -> bool {
        self.fungal_state().is_some()
    }

    fn initial_fungus(&self) -> Option<FungalInfection> {
        let effects = self.imported_effects?;
        Some(FungalInfection {
            intensity: effects.fungus,
            seconds: effects.fungus_seconds?,
        })
    }

    fn infection_at(&self, turn: u64) -> Option<FungalInfection> {
        if let Some(change) = self.fungal_state()?.history.last() {
            return Some(change.result?.advance(turn.saturating_sub(change.at)));
        }
        Some(self.initial_fungus()?.advance(turn))
    }

    pub fn fungal_infection(&self) -> Option<FungalInfection> {
        self.infection_at(self.elapsed_moves / SECOND)
    }

    fn change_infection(&mut self, at: u64, cause: Cause) {
        let result = cause.apply(self.infection_at(at));
        self.fungal_state_mut()
            .history
            .push(Change { at, cause, result });
        self.refresh_fungal_penalty();
    }

    pub(super) fn queue_fungal_contact(&mut self, turn: u64, count: u8) {
        self.fungal_state_mut().contacts.push_back((turn, count));
    }

    /// BN `FUNGUS_INJECT` / `FUNGUS_BRISTLE` / spore hit on the survivor.
    /// Returns false if fungal infection tracking is not enabled.
    pub(in crate::world) fn infect_player_fungus(&mut self, seconds: u32) -> bool {
        if !self.fungal_infections_enabled() || seconds == 0 {
            return false;
        }
        self.change_infection(self.elapsed_moves / SECOND, Cause::Attack(seconds));
        true
    }

    pub(super) fn remove_fungal_infection(&mut self) {
        if self.fungal_infection().is_some() {
            self.change_infection(self.elapsed_moves / SECOND, Cause::Cure);
        }
    }

    /// Whether spores infected the survivor in these seconds, or the first
    /// fungicide took them off.
    pub(in crate::world) fn records_spores_in(&self, seconds: Range<u64>) -> bool {
        self.fungal_state().is_some_and(|state| {
            let infections = state
                .history
                .iter()
                .filter_map(|change| match change.cause {
                    Cause::Spores(_) => Some(change.at),
                    _ => None,
                });
            infections
                .chain(state.cleared_spores)
                .any(|at| seconds.contains(&at))
        })
    }

    pub(in crate::world) fn cleared_modifier_at(&self, id: &str, second: u64) -> bool {
        let cleared = match id {
            "spores" => self.fungal_state().and_then(|s| s.cleared_spores),
            "poison" | "badpoison" => self.fungal_state().and_then(|s| s.cleared_poison),
            _ => None,
        };
        cleared.is_some_and(|at| at <= second)
    }

    pub(in crate::world) fn clear_native_poison(&mut self) {
        if self.fungal_infections_enabled()
            && (self.native_modifier_active("poison") || self.native_modifier_active("badpoison"))
        {
            self.fungal_state_mut().cleared_poison = Some(self.elapsed_moves / SECOND);
        }
    }

    pub(in crate::world) fn fungal_symptoms_at(&self, second: u64) -> bool {
        self.fungal_state().is_some_and(|state| {
            !state.contacts.is_empty()
                || self.infection_at(second).is_some()
                || self.native_modifier_active_at("spores", second)
        })
    }

    fn fungal_penalty(&self) -> u8 {
        if self.has_mutation("POISRESIST") || self.native_modifier_active("antitoxin") {
            5
        } else {
            10
        }
    }

    pub(in crate::world) fn refresh_fungal_penalty(&mut self) {
        let penalty = if self.fungal_infection().is_some() {
            self.fungal_penalty()
        } else {
            0
        };
        self.environment
            .as_mut()
            .expect("enabled")
            .exposure
            .fungal_penalty = penalty;
    }

    pub(in crate::world) fn fungal_strength_penalty(&self) -> i32 {
        i32::from(self.fungal_infection().is_some() && self.fungal_penalty() == 10)
    }

    pub(in crate::world) fn fungal_delay_since(&self, start: u64) -> u32 {
        self.fungal_state().map_or(0, |s| {
            100 * u32::from(s.last_spasm > start / SECOND && s.last_spasm != s.last_emesis)
                + 200 * u32::from(s.last_emesis > start / SECOND)
        })
    }

    pub(super) fn validate_fungal_state(
        &self,
        saved: &Environment,
        state: Option<&FungalState>,
    ) -> Result<()> {
        ensure!(
            state.is_some() == self.fungal_infections_enabled(),
            "changed fungal infection rules"
        );
        let Some(state) = state else {
            return Ok(());
        };
        let now = self.elapsed_moves / SECOND;
        // A dose acts before its move cost is paid. A fast survivor can
        // finish treatment before the next whole-second symptom tick.
        let treated = |at: u64| at.saturating_mul(SECOND) < self.elapsed_moves;
        let mut prior = self.initial_fungus();
        let mut infected_at_dose = Some(prior.is_some());
        let mut last = 0;
        let mut haze = None;
        let mut spores = None;
        for change in &state.history {
            let at = change.at;
            ensure!(last <= at && at <= now, "invalid infection chronology");
            let before = prior.map(|n| n.advance(at - last));
            match change.cause {
                Cause::Haze(n) => {
                    ensure!(
                        (1..=2).contains(&n) && at < now && haze != Some(at),
                        "invalid fungal haze contact"
                    );
                    haze = Some(at);
                }
                Cause::Spores(count) => {
                    ensure!(
                        count > 0
                            && usize::from(count) <= self.spores_at(at, state.cleared_spores)
                            && at < now
                            && spores != Some(at),
                        "invalid spore contact"
                    );
                    spores = Some(at);
                }
                Cause::Attack(seconds) => {
                    ensure!(
                        self.in_wave(crate::world::gates::COMBAT_FUNGAL_ATTACKS)
                            && seconds > 0
                            && at <= now,
                        "invalid fungal attack infection"
                    );
                }
                Cause::Cure => ensure!(treated(at) && before.is_some(), "cure without infection"),
            }
            let expected = change.cause.apply(before);
            ensure!(expected == change.result, "invalid fungal infection stage");
            if let Some(turn) = state.cleared_spores {
                if at < turn {
                    infected_at_dose = Some(expected.is_some());
                } else if at == turn && before.is_some() != expected.is_some() {
                    // The history records seconds, not the order of doses
                    // and changes of infection within the same second.
                    infected_at_dose = None;
                }
            }
            prior = expected;
            last = at;
        }
        ensure!(
            self.valid_spore_release(state.cleared_spores, infected_at_dose)
                && [state.last_spasm, state.last_emesis, state.last_nausea]
                    .into_iter()
                    .all(|t| t <= now)
                && state.cleared_spores.map_or(true, |t| treated(t)
                    && self.native_modifier_active_at("spores", t))
                && state.cleared_poison.map_or(true, |t| t <= now
                    && self.magic_enabled()
                    && (self.native_modifier_active_at("poison", t)
                        || self.native_modifier_active_at("badpoison", t)))
                && saved.exposure.fungal_penalty
                    == if prior.is_some() {
                        self.fungal_penalty()
                    } else {
                        0
                    },
            "invalid fungal symptoms or speed penalty"
        );
        Ok(())
    }
}

impl World<'_> {
    /// Process one survivor turn. BN adds fungal nausea before the
    /// ordinary one-second decay, including on the first affected turn.
    pub(in crate::world) fn fungal_symptom_turn(
        &mut self,
        turn: u64,
        patient: &mut Infestation,
        nausea_before_decay: u16,
        vomit_rate: u64,
        resistant: bool,
    ) -> u32 {
        let at = turn - 1;
        let mut rolls = self.field_rolls(turn, FieldKind::FungalHaze, u64::MAX);
        if let Some(&(when, count)) = self.fungal_state_mut().contacts.front() {
            if when == turn {
                self.fungal_state_mut().contacts.pop_front();
                self.change_infection(at, Cause::Haze(count));
            }
        }
        let health = self.needs().expect("survival").health;
        if self.native_modifier_active_at("spores", at) && !self.has_mutation("M_IMMUNE") {
            // Each affected body part gets its own roll. Preserve the
            // original intensity until the scheduled BN decay tick.
            let risk = 900.0 + f64::from(health) * 0.6;
            let infected = self
                .modifiers_at(at * SECOND)
                .filter(|m| m.id == "spores")
                .filter(|m| {
                    rolls.below(100) == 0 && rolls.uniform() * risk < f64::from(m.intensity)
                })
                .count();
            if infected > 0 {
                self.change_infection(at, Cause::Spores(infected as u8));
            }
        }
        let Some(active) = self.infection_at(at) else {
            return 0;
        };
        if self.has_mutation("THRESH_MYCUS") {
            self.needs
                .as_mut()
                .expect("survival")
                .vomit_symptom(patient, turn, false);
            if patient.last_vomit_turn == turn {
                self.vomit_drugs();
            }
            self.change_infection(at, Cause::Cure);
            return 0;
        }
        self.refresh_fungal_penalty();
        let bonus = health / 10 + if resistant { 100 } else { 0 };
        let mut delay = 0;
        match active.intensity {
            1 => {
                if rolls.below((960 + bonus * 6) as u64) == 0 && patient.cough_suppress_seconds == 0
                {
                    self.cough(patient, turn);
                    let hurt = self.harmful_cough(&mut rolls);
                    if let Some(effects) =
                        self.needs.as_mut().and_then(|n| n.effect_symptoms.as_mut())
                    {
                        effects.last_harmful_cough = turn;
                        if hurt {
                            effects.last_hurt_turn = turn;
                        }
                    }
                    delay = 80;
                }
                // BN's first-stage queasiness is a warning only.
                if rolls.below(600) == 0 {
                    self.fungal_state_mut().last_nausea = turn;
                }
            }
            2 => {
                if rolls.below((3600 + bonus * 18) as u64) == 0 {
                    self.effect_hurt(BodyPart::Torso, 5, false);
                    self.fungal_state_mut().last_spasm = turn;
                    delay += 100;
                }
                // This particular emesis costs calories and water but does
                // not call Character::vomit or empty the whole stomach.
                if self.hp > 0
                    && (rolls.below(2 * (4800 + bonus * 24) as u64) < vomit_rate
                        || rolls.below((12000 + bonus * 60) as u64) == 0)
                {
                    let severity = rolls.below(11) as i32;
                    let needs = self.needs.as_mut().expect("survival");
                    needs.charge_needs(10 * severity, severity, 0);
                    if needs.death.is_some() {
                        self.die_from_needs();
                    } else {
                        self.effect_hurt(BodyPart::Torso, 1, false);
                    }
                    self.fungal_state_mut().last_emesis = turn;
                    // BN assigns moves = -200, overriding a spasm on this turn.
                    delay = 200;
                }
            }
            _ => {
                let fungus = self
                    .map
                    .at(self.player)
                    .is_some_and(|cell| cell.terrain.flags.contains("FUNGUS"));
                if !fungus && rolls.below((600 + bonus * 4) as u64) == 0 {
                    patient.nausea_seconds = nausea_before_decay.saturating_add(300).min(900) - 1;
                    self.fungal_state_mut().last_nausea = turn;
                }
            }
        }
        delay
    }

    /// Bits index eligible neighbors in the order they are tested. Blocked
    /// squares never consume a roll. No more than eight can be tested.
    pub(in crate::world) fn fungicide_rolls(&self, at: u64, infected: bool) -> (bool, Option<u8>) {
        let mut rolls = self.field_rolls(at, FieldKind::FungicidalGas, u64::MAX);
        let cure = infected && rolls.below(3) == 0;
        if rolls.below(2) != 0 {
            return (cure, None);
        }
        let mut count = 1 + rolls.below(6);
        let mut hits = 0;
        for draw in 0..8 {
            if rolls.below(8) < count {
                hits |= 1 << draw;
                count -= 1;
                if count == 0 {
                    break;
                }
            }
        }
        (cure, Some(hits))
    }

    /// Agricultural fungicide and antifungal medication have different
    /// success rates. Only the powder can also dislodge surface spores.
    pub(in crate::world) fn apply_fungicide(&mut self) {
        let (cure, hits) =
            self.fungicide_rolls(self.elapsed_moves, self.fungal_infection().is_some());
        if cure {
            self.cure_fungus();
        }
        let shed = hits.is_some() && self.native_modifier_active("spores");
        self.note_fungus(cure, shed);
        let Some(mut hits) = hits.filter(|_| self.native_modifier_active("spores")) else {
            return;
        };
        // The record of a treatment holds the first one. Spores can only come
        // back through the effect store, which ends them for all later ones.
        let first = self
            .fungal_state()
            .is_some_and(|state| state.cleared_spores.is_none());
        if first {
            self.fungal_state_mut().cleared_spores = Some(self.elapsed_moves / SECOND);
            self.release_spores();
        } else {
            self.end_effect("spores", None).expect("spores from play");
        }
        for (index, direction) in Direction::ALL.into_iter().enumerate() {
            if hits == 0 {
                break;
            }
            let Some(p) = self.player.neighbor(direction) else {
                continue;
            };
            if self.map.standing_cost(p).is_none() || self.vehicle_at(p).is_some() {
                continue;
            }
            let selected = hits & 1 != 0;
            hits >>= 1;
            if selected && !self.fungicide_monster(p) && self.npc_at(p).is_none() {
                // A mod may remove the spore or its allowed habitat.
                let _ = if first {
                    self.spawn_spore(index, p)
                } else {
                    self.release_again(p)
                };
            }
        }
    }

    pub(in crate::world::environment) fn fungicidal_gas_contact(
        &mut self,
        second: u64,
        mouth: u16,
    ) {
        let kind = FieldKind::FungicidalGas;
        let level = self.field_exposure(kind);
        if level == 0 {
            return;
        }
        let mut rolls = self.field_rolls(second, kind, 0);
        let duration = u16::from(level) * 10;
        if penetrates(&mut rolls, 5, mouth) {
            self.inhale_poison(CombatCondition::Poisoned, second, duration);
        }
        if self.has_mutation("THRESH_MYCUS") || self.has_mutation("THRESH_MARLOSS") {
            if penetrates(&mut rolls, 5, mouth) {
                self.inhale_poison(CombatCondition::BadlyPoisoned, second, duration);
            }
            let damage = i32::from(roll(&mut rolls, u16::from(level), u16::from(level) * 2));
            self.hurt_all(damage);
        }
    }
}
