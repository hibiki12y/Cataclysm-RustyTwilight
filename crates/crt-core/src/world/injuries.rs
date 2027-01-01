//! Optional human health pools, using a separate stream for wounds and treatment.
//! The main parts own all effects, even when the hit roll selected an eye.

pub(in crate::world) mod autodoc;
pub(in crate::world) mod remedies;
pub(in crate::world) mod splints;

pub use remedies::CareReport;

use std::cmp::Reverse;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::disease::WoundCare;
use super::{gates, Happening, Item, Load, Outcome, World, MOVES_PER_TURN, PLAYER_MAX_HP};
use crate::{random::Random, BandageTreatment, BodyPart, DamageType, DressingRules, InjuryRules};

const HOUR: u32 = 3600;
const DAY: u32 = 24 * HOUR;
const REGEN_INTERVAL: u32 = 300;

/// Post-armor damage. Bite means a deep bite that already passed the attack's
/// infection check. Ordinary melee damage in CRT is bashing.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InjuryKind {
    Bash,
    Cut,
    Stab,
    Bullet,
    Bite,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PartHealth {
    pub hp: u16,
    pub max_hp: u16,
    pub fractured: bool,
    pub bleeding: u16,
    pub bleed_seconds: u32,
    pub bitten: bool,
    pub infected: bool,
    /// Age of the current bite or infection. A new stage starts at one turn.
    pub wound_seconds: u32,
    pub bandaged: bool,
    pub bandage_seconds: u32,
    /// Improvement from replacing this dressing. Full-strength wraps need no replacement.
    #[serde(skip)]
    bandage_improvement: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub disinfected_seconds: u32,
    /// Healing that the bandage and the disinfection still have to do.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage_bandaged: u16,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage_disinfected: u16,
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

impl InjuryRules {
    pub(super) fn add_bleed(&self, level: &mut u16, remaining: &mut u32, seconds: u32) {
        *remaining = remaining.saturating_add(seconds);
        if self.bleed_max_seconds != 0 {
            *remaining = (*remaining).min(self.bleed_max_seconds);
        }
        *level = if *level == 0 {
            1
        } else {
            (*level + u16::from(self.bleed_increment)).min(u16::from(self.bleed_max_intensity))
        };
    }

    pub(super) fn decay_bleed(&self, level: &mut u16, remaining: &mut u32, turn: u64) {
        // effect::decay only reduces intensity below a positive cap.
        if *level > 1
            && self.bleed_max_seconds > *remaining
            && self.bleed_decay_seconds != 0
            && turn % u64::from(self.bleed_decay_seconds) == 0
        {
            *level -= 1;
        }
        *remaining -= 1;
        if *remaining == 0 {
            *level = 0;
        }
    }
}

impl PartHealth {
    pub fn needs_treatment(&self) -> bool {
        self.bleeding > 0
            || ((!self.bandaged || self.bandage_improvement > 0)
                && (self.hp < self.max_hp || self.bitten || self.infected))
    }

    /// Medicine heals a broken limb without a splint at one quarter speed.
    pub fn healing_per_day_x100(&self, part: BodyPart, treatment: BandageTreatment) -> u32 {
        self.dressing_rate(part, treatment, 0.25)
    }
    fn dressing_rate(&self, part: BodyPart, treatment: BandageTreatment, mending: f32) -> u32 {
        let rate = treatment.healing_per_day_x100(part, self.bandage_seconds);
        if self.fractured {
            (rate as f64 * f64::from(mending)) as u32
        } else {
            rate
        }
    }

    fn set_dressing(&mut self, seconds: u32, treatment: BandageTreatment) {
        self.bandage_seconds = seconds;
        self.bandaged = seconds > 0;
        let full = treatment.intensity(treatment.duration_seconds.saturating_sub(1));
        self.bandage_improvement = if self.bandaged {
            full.saturating_sub(treatment.intensity(seconds))
        } else {
            0
        };
    }

    fn damage(
        &mut self,
        part: BodyPart,
        amount: u16,
        rules: &InjuryRules,
        care: Option<&DressingRules>,
        rolls: &mut Random,
    ) -> u16 {
        let lost = self.lose_hp(part, amount);
        // Character::apply_damage removes six hours of dressing per five damage.
        if let Some(care) = care {
            self.spoil(amount, care, rolls);
        } else if self.bandaged {
            let reduction = u32::from(rounded(rolls, u64::from(amount), 5)) * 6 * HOUR;
            self.set_dressing(
                self.bandage_seconds.saturating_sub(reduction),
                rules.treatment().expect("active dressing"),
            );
        }
        lost
    }

    fn lose_hp(&mut self, part: BodyPart, amount: u16) -> u16 {
        let lost = amount.min(self.hp);
        self.hp -= lost;
        if self.hp == 0 && !part.is_vital() {
            self.fractured = true;
        }
        lost
    }

    fn heal(&mut self, amount: u16) -> u16 {
        let gained = amount.min(self.max_hp - self.hp);
        self.hp += gained;
        if self.hp == self.max_hp {
            self.fractured = false;
        }
        gained
    }

    fn start_bleeding(&mut self, damage: u16, rules: &InjuryRules, rolls: &mut Random) {
        // Creature::deal_damage_handle_type adds one independently timed
        // effect for each intensity level. Repeated effects add duration.
        for _ in 0..(damage / 25).clamp(1, 3) {
            let minutes = 1 + rolls.below(u64::from(damage)) as u32;
            rules.add_bleed(&mut self.bleeding, &mut self.bleed_seconds, minutes * 60);
        }
    }

    fn bite(&mut self) {
        // Further bites accelerate whichever stage is already present.
        if self.infected {
            self.wound_seconds = self.wound_seconds.saturating_add(25 * 60);
        } else if self.bitten {
            self.wound_seconds = self.wound_seconds.saturating_add(40 * 60);
        } else {
            self.bitten = true;
            self.wound_seconds = 1;
        }
    }

    fn clear_wound(&mut self) {
        self.bitten = false;
        self.infected = false;
        self.wound_seconds = 0;
    }

    /// A bite advances before drugs can act. An established infection
    /// checks for active antibiotics before it can become fatal.
    fn progress_wound(&mut self, rolls: &mut Random, care: &mut WoundCare<'_>, turn: u64) -> bool {
        let age = self.wound_seconds;
        let limit = if self.infected { 5_184_000 } else { 648_000 };
        if age % 10 == 0 && rolls.below(limit) < care.recovery_factor() {
            if self.infected {
                care.recover(age);
            }
            self.clear_wound();
        } else if self.bitten && age > 6 * HOUR && !care.resistant {
            self.bitten = false;
            self.infected = true;
            self.wound_seconds = 1;
        } else if let Some(next) = care.treated_age(age, turn) {
            self.wound_seconds = next;
            if next == 0 {
                self.clear_wound();
            }
        } else if self.infected && age > DAY {
            return true;
        } else {
            self.wound_seconds = age.saturating_add(1);
        }
        false
    }

    fn immediate(&self, part: BodyPart, treatment: BandageTreatment) -> u16 {
        if self.hp == 0 {
            return 0;
        }
        treatment.immediate(part).min(self.max_hp - self.hp)
    }

    fn dress(&mut self, part: BodyPart, treatment: BandageTreatment, rolls: &mut Random) -> u16 {
        let gained = self.heal(self.immediate(part, treatment));
        let mut succeeds = |percent| rolls.below(100) < u64::from(percent);
        if self.bleeding > 0 && succeeds(treatment.bleed_percent) {
            self.bleeding = 0;
            self.bleed_seconds = 0;
        }
        if (self.bitten && succeeds(treatment.bite_percent))
            || (self.infected && succeeds(treatment.infect_percent))
        {
            self.clear_wound();
        }
        self.set_dressing(treatment.duration_seconds, treatment);
        gained
    }
}

/// BN uses stochastic rounding for fractional pain and five-minute healing.
fn rounded(rolls: &mut Random, value: u64, divisor: u64) -> u16 {
    let fraction = value % divisor;
    let whole = value / divisor + u64::from(fraction != 0 && rolls.below(divisor) < fraction);
    u16::try_from(whole).unwrap_or(u16::MAX)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Injuries {
    parts: [PartHealth; BodyPart::MAIN.len()],
    pain: u16,
    /// One bit per part: it healed naturally since the last midnight.
    #[serde(default, skip_serializing_if = "is_zero")]
    mended: u8,
}

impl Injuries {
    pub fn part(&self, part: BodyPart) -> &PartHealth {
        &self.parts[part.main_index()]
    }

    pub fn parts(&self) -> impl ExactSizeIterator<Item = (BodyPart, &PartHealth)> {
        BodyPart::MAIN.into_iter().zip(&self.parts)
    }

    pub fn pain(&self) -> u16 {
        self.pain
    }

    /// For the exchange of bodies, see `community::control`.
    pub(in crate::world) fn parts_mut(&mut self) -> &mut [PartHealth; BodyPart::MAIN.len()] {
        &mut self.parts
    }

    pub(in crate::world) fn set_pain(&mut self, pain: u16) {
        self.pain = pain;
    }

    /// An unhurt body with these limits.
    pub(in crate::world) fn whole(max: [u16; BodyPart::MAIN.len()]) -> Self {
        Self {
            parts: max.map(|hp| PartHealth {
                hp,
                max_hp: hp,
                ..PartHealth::default()
            }),
            pain: 0,
            mended: 0,
        }
    }

    /// Character::body_window prioritizes bleeding, untreated damage, then worn wraps.
    pub fn treatment_target(&self) -> Option<BodyPart> {
        self.parts()
            .filter(|(_, state)| state.needs_treatment())
            .min_by_key(|(_, state)| {
                if state.bleeding != 0 {
                    (0, Reverse(0))
                } else if !state.bandaged {
                    (1, Reverse(state.max_hp - state.hp))
                } else {
                    (2, Reverse(state.bandage_improvement))
                }
            })
            .map(|(part, _)| part)
    }

    /// Both legs must function before stamina can permit running.
    pub fn can_run(&self) -> bool {
        self.vital_health() > 0
            && !self.part(BodyPart::LegL).fractured
            && !self.part(BodyPart::LegR).fractured
    }

    /// Extra raw walking moves on flat ground.
    pub fn leg_penalty(&self) -> u32 {
        self.adjust_legs(100.0) as u32 - 100
    }

    pub(super) fn adjust_legs(&self, mut cost: f32) -> f32 {
        for leg in [BodyPart::LegL, BodyPart::LegR] {
            let state = self.part(leg);
            cost += 50.0 * (1.0 - f32::from(state.hp) / f32::from(state.max_hp));
        }
        cost
    }

    /// character_effects::get_pain_penalty for a human without enchantments.
    pub fn speed_penalty(&self) -> u32 {
        Self::penalty_at(self.pain)
    }

    pub(super) fn penalty_at(pain: u16) -> u32 {
        (f64::from(pain).powf(f64::from(0.7_f32)) as u32).min(30)
    }

    pub(super) fn clear_infections(&mut self) {
        for part in &mut self.parts {
            part.infected = false;
            if !part.bitten {
                part.wound_seconds = 0;
            }
        }
    }

    /// End every deep bite, or every bleeding.
    pub(super) fn close_wounds(&mut self, bites: bool) {
        for part in &mut self.parts {
            if !bites {
                part.bleeding = 0;
                part.bleed_seconds = 0;
            } else if part.bitten {
                part.bitten = false;
                if !part.infected {
                    part.wound_seconds = 0;
                }
            }
        }
    }

    pub(super) fn has_effects(&self) -> bool {
        self.pain > 0
            || self.parts.iter().any(|p| {
                p.bleeding > 0 || p.wound_seconds > 0 || p.bandaged || p.disinfected_seconds > 0
            })
    }

    /// Effects that can deal damage, worsen wounds, or kill on any single second.
    pub(super) fn has_urgent_effects(&self) -> bool {
        self.parts
            .iter()
            .any(|p| p.bleeding > 0 || p.wound_seconds > 0)
    }

    /// True when an untreated infection crossed 24h and zeroed every body part.
    pub(super) fn sepsis_fatal(&self) -> bool {
        self.parts.iter().all(|p| p.hp == 0)
            && self
                .parts
                .iter()
                .any(|p| p.infected && p.wound_seconds > DAY)
    }

    fn vital_health(&self) -> u16 {
        let percent = |part| {
            let p = self.part(part);
            (u32::from(p.hp) * u32::from(PLAYER_MAX_HP)).div_ceil(u32::from(p.max_hp)) as u16
        };
        percent(BodyPart::Head).min(percent(BodyPart::Torso))
    }

    /// Creature::deal_damage calculates wounds and pain for each damage type
    /// separately. Character::apply_damage removes HP and damages medicine once.
    #[allow(clippy::too_many_arguments)]
    fn hit(
        &mut self,
        part: BodyPart,
        units: impl IntoIterator<Item = (DamageType, u16)>,
        bleed_flag: bool,
        can_bleed: bool,
        rules: &InjuryRules,
        care: Option<&DressingRules>,
        rolls: &mut Random,
    ) -> u16 {
        let target = &mut self.parts[part.main_index()];
        let mut total = 0_u16;
        let mut pierced = false;
        for (kind, damage) in units {
            if damage == 0 {
                continue;
            }
            total = total.saturating_add(damage);
            pierced |= matches!(kind, DamageType::Cut | DamageType::Stab);
            if can_bleed
                && damage > 15
                && matches!(
                    kind,
                    DamageType::Cut | DamageType::Stab | DamageType::Bullet
                )
            {
                target.start_bleeding(damage, rules, rolls);
            }
            let divisor = match kind {
                DamageType::Bash => 5,
                DamageType::Acid => 3,
                _ => 4,
            };
            self.pain = self
                .pain
                .saturating_add(rounded(rolls, u64::from(damage), divisor));
        }
        if total == 0 {
            return 0;
        }
        if can_bleed && bleed_flag && pierced && total > 6 {
            rules.add_bleed(&mut target.bleeding, &mut target.bleed_seconds, 6 * 60);
        }
        self.pain = self.pain.saturating_add(total / 2);
        target.damage(part, total, rules, care, rolls)
    }

    /// Process one elapsed second. A fatal infection also ends the encounter
    /// when the original wound was on an arm or leg.
    fn tick(
        &mut self,
        turn: u64,
        rules: &InjuryRules,
        rolls: &mut Random,
        Healer { first_aid, mending }: Healer,
        care: &mut WoundCare<'_>,
        happened: &mut Vec<Happening>,
    ) -> u16 {
        let regen = turn % u64::from(REGEN_INTERVAL) == 0;
        if regen && self.pain > 0 {
            self.pain = self
                .pain
                .saturating_sub(rounded(rolls, u64::from(self.pain) + 10, 50));
        }
        let mut lost = 0_u16;
        for (part, state) in BodyPart::MAIN.into_iter().zip(&mut self.parts) {
            if state.bleeding > 0 {
                if !first_aid && rolls.below((36 / u64::from(state.bleeding)).max(1)) == 0 {
                    let hurt = state.damage(part, 1, rules, None, rolls);
                    happened.push(hurt_of(hurt));
                    lost += hurt;
                    self.pain = self.pain.saturating_add(1);
                    care.bled.push(turn);
                    if part.is_vital() && state.hp == 0 {
                        break;
                    }
                }
                rules.decay_bleed(&mut state.bleeding, &mut state.bleed_seconds, turn);
            }
            if state.wound_seconds > 0 && state.progress_wound(rolls, care, turn) {
                for (target, p) in BodyPart::MAIN.into_iter().zip(&mut self.parts) {
                    happened.push(hurt_of(p.hp));
                    lost = lost.saturating_add(p.hp);
                    p.hp = 0;
                    p.fractured = !target.is_vital();
                }
                return lost;
            }
            if state.bandaged {
                let treatment = rules.treatment().expect("active dressing");
                if regen {
                    let rate = state.dressing_rate(part, treatment, mending);
                    let healing = rounded(
                        rolls,
                        u64::from(rate) * u64::from(REGEN_INTERVAL),
                        u64::from(DAY) * 100,
                    );
                    happened.push(healed_of(state.heal(healing)));
                    if state.hp == state.max_hp {
                        state.set_dressing(0, treatment);
                        continue;
                    }
                }
                state.set_dressing(state.bandage_seconds - 1, treatment);
            }
        }
        lost
    }
}

/// What of the survivor works on his wounds as time passes.
struct Healer {
    first_aid: bool,
    mending: f32,
}

fn hurt_of(amount: u16) -> Happening {
    Happening::Hurt {
        amount: amount.into(),
    }
}

fn healed_of(amount: u16) -> Happening {
    Happening::Healed {
        amount: amount.into(),
    }
}

/// What ends a stretch of time before all of it has passed.
enum Until<'f, W> {
    Done,
    /// As [`Until::Done`], but the news that an action told before it paid
    /// its time stays.
    Paid,
    /// As [`Until::Done`], after the landing in a new zone.
    Landed,
    /// Work stops when the survivor is disturbed or this turns false.
    Idle(&'f dyn Fn(&W) -> bool),
    /// As [`Until::Done`], for an activity during which BN refuels fires.
    Fed,
    /// A wait stops at the first attack, blast, rising body, collapse or
    /// notice of a waiting event.
    News,
    /// As [`Until::Idle`], for an activity during which BN refuels fires.
    Tending(&'f dyn Fn(&W) -> bool),
    /// An operation on the survivor, who notices nothing. It stops only when
    /// this turns false.
    Operated(&'f dyn Fn(&W) -> bool),
}

impl World<'_> {
    /// Only opt in at creation. Re-enabling must never restore a damaged part.
    pub fn enable_injuries(&mut self) -> Result<()> {
        let strength = self.body_strength();
        let strength = strength.context("injuries require a survivor")?;
        ensure!(
            self.elapsed_moves == 0 && self.injuries.is_none(),
            "injuries must be enabled once before play begins"
        );
        let rules = self.map.catalog().injury_rules();
        let traits = self.mutation_modifiers();
        let parts = BodyPart::MAIN.map(|part| {
            let hp = traits.part_limit(rules, part, strength);
            PartHealth {
                hp,
                max_hp: hp,
                ..PartHealth::default()
            }
        });
        self.injuries = Some(Injuries {
            parts,
            pain: 0,
            mended: 0,
        });
        Ok(())
    }

    pub fn injuries(&self) -> Option<&Injuries> {
        self.injuries.as_ref()
    }

    pub fn last_treated(&self) -> Option<BodyPart> {
        self.last_treated
    }

    pub fn bandage_treatment(&self) -> Option<BandageTreatment> {
        self.map.catalog().injury_rules().treatment()
    }

    /// Current bandage healing rate, including recovery on a broken limb.
    pub fn bandage_rate(&self, part: BodyPart) -> u32 {
        match (self.injuries(), self.bandage_treatment()) {
            (Some(wounds), Some(rule)) => {
                wounds
                    .part(part)
                    .dressing_rate(part, rule, self.mending_rate())
            }
            _ => 0,
        }
    }
    pub fn treatment_healing(&self, part: BodyPart) -> u16 {
        match (self.injuries(), self.bandage_treatment()) {
            (Some(wounds), Some(rule)) => wounds.part(part).immediate(part, rule),
            _ => 0,
        }
    }

    pub fn treatment_cost(&self) -> Option<u32> {
        let moves = if self.dressing_care().is_some() {
            match self.bandage_action().map(|action| &action.rule) {
                Some(crate::UseRule::Heal(heal)) => heal.moves.saturating_add(250),
                _ => self.bandage_treatment()?.move_cost.saturating_add(250),
            }
        } else {
            self.bandage_treatment()?.move_cost
        };
        Some(self.elapsed_cost(moves))
    }

    pub(super) fn treat(&mut self, requested: Option<BodyPart>) -> Result<u32, Outcome> {
        if self.dressing_care().is_some() {
            return self.treat_remedy(requested);
        }
        let available = self.count(Item::Bandage);
        let injuries = self.injuries.as_mut().ok_or(Outcome::Blocked)?;
        let rule = self
            .map
            .catalog()
            .injury_rules()
            .treatment()
            .ok_or(Outcome::NoBandage)?;
        if available == 0 {
            return Err(Outcome::NoBandage);
        }
        let part = requested
            .or_else(|| injuries.treatment_target())
            .ok_or(Outcome::FullHealth)?
            .main();
        let state = &mut injuries.parts[part.main_index()];
        if !state.needs_treatment() {
            return Err(Outcome::FullHealth);
        }
        let gained = state.dress(part, rule, &mut self.injury_rolls);
        let vital = injuries.vital_health();
        self.healed = gained;
        self.happened(healed_of(gained));
        self.hp = vital;
        self.last_treated = Some(part);
        self.consume(Item::Bandage);
        Ok(rule.move_cost)
    }

    /// Apply a post-armor blunt hit without advancing time or drawing combat dice.
    pub fn injure(&mut self, part: BodyPart, damage: u16) -> Result<u16> {
        self.injure_with(part, damage, InjuryKind::Bash)
    }

    /// A scenario can supply environmental damage or a deep bite directly.
    pub fn injure_with(&mut self, part: BodyPart, damage: u16, kind: InjuryKind) -> Result<u16> {
        ensure!(self.injuries.is_some(), "injuries are disabled");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(damage > 0, "expected positive injury damage");
        self.clear_action_feedback();
        self.last_hit = Some((part, 0));
        self.receive_damage(part, damage, kind);
        #[cfg(feature = "lua")]
        self.lua_death();
        Ok(self.damage_taken)
    }

    pub(super) fn infect_wound(&mut self, part: BodyPart) {
        let wound = &mut self
            .injuries
            .as_mut()
            .expect("a wound requires injuries")
            .parts[part.main_index()];
        wound.bitten = false;
        wound.infected = true;
        wound.wound_seconds = wound.wound_seconds.max(1);
    }
    pub(super) fn infect_bite(&mut self, part: BodyPart) {
        if self.has_spell_effect("bio_weave") {
            return;
        }
        if let Some(health) = &mut self.injuries {
            health.parts[part.main_index()].bite();
        }
    }
    pub(super) fn receive_damage(&mut self, part: BodyPart, damage: u16, kind: InjuryKind) {
        let damage = match kind {
            InjuryKind::Bash => self.shield_absorb(DamageType::Bash, damage),
            InjuryKind::Cut => self.shield_absorb(DamageType::Cut, damage),
            InjuryKind::Stab => self.shield_absorb(DamageType::Stab, damage),
            InjuryKind::Bullet => self.shield_absorb(DamageType::Bullet, damage),
            InjuryKind::Bite => damage,
        };
        self.receive_unshielded(part, damage, kind);
    }
    /// Harm from within, which BN applies past armor and shields.
    pub(super) fn receive_unshielded(&mut self, part: BodyPart, damage: u16, kind: InjuryKind) {
        if damage == 0 || self.debug_god_mode() {
            return;
        }
        self.note_slime_hit(damage);
        if self.injuries.is_none() {
            let lost = damage.min(self.hp);
            // Before the health changes, so that the fatal blow counts.
            self.happened(hurt_of(lost));
            self.hp -= lost;
            if self.hp == 0 {
                self.take_work();
            }
            self.damage_taken = self.damage_taken.saturating_add(lost);
            return;
        };
        let ty = match kind {
            InjuryKind::Bash => DamageType::Bash,
            InjuryKind::Cut => DamageType::Cut,
            InjuryKind::Stab => DamageType::Stab,
            InjuryKind::Bullet => DamageType::Bullet,
            InjuryKind::Bite => {
                self.infect_bite(part);
                DamageType::Biological
            }
        };
        self.receive_units(part, [(ty, damage)], false);
    }

    pub(super) fn contact_bleed(&mut self, part: BodyPart, seconds: u16) {
        if self.prevents_bleeding() {
            return;
        }
        let wound = &mut self.injuries.as_mut().expect("combat injuries").parts[part.main_index()];
        self.map.catalog().injury_rules().add_bleed(
            &mut wound.bleeding,
            &mut wound.bleed_seconds,
            u32::from(seconds),
        );
    }
    pub(super) fn receive_units(
        &mut self,
        part: BodyPart,
        units: impl IntoIterator<Item = (DamageType, u16)>,
        bleed_flag: bool,
    ) {
        if self.debug_god_mode() {
            return;
        }
        let can_bleed = !self.prevents_bleeding();
        let care = self.dressing_care();
        let lost = self.injuries.as_mut().expect("enabled").hit(
            part,
            units,
            bleed_flag,
            can_bleed,
            self.map.catalog().injury_rules(),
            care.as_ref(),
            &mut self.injury_rolls,
        );
        self.damage_taken = self.damage_taken.saturating_add(lost);
        self.happened(hurt_of(lost));
        if lost != 0 {
            self.reset_aim();
        }
        self.sync_injuries();
    }

    /// Periodic HURT bypasses armor and dressing damage. A harmful cough
    /// also bypasses armor but still uses the normal dressing reduction.
    pub(super) fn effect_hurt(&mut self, part: BodyPart, amount: i32, bypass_med: bool) {
        if amount <= 0 || !self.has_mutation("NOPAIN") {
            self.spell_pain(-i64::from(amount / 2));
        }
        self.effect_damage(part, amount, bypass_med);
    }

    /// Character::hurtall draws once, adds pain once and then applies the
    /// same wound to every main part. Armor never rolls six separate times.
    pub(super) fn hurt_all(&mut self, amount: i32) {
        if !self.has_mutation("NOPAIN") {
            self.spell_pain(-i64::from(amount));
        }
        for part in BodyPart::MAIN {
            self.effect_damage(part, amount, true);
        }
    }

    pub(super) fn effect_damage(&mut self, part: BodyPart, amount: i32, bypass_med: bool) {
        if amount > 0 && self.debug_god_mode() {
            return;
        }
        let care = self.dressing_care();
        let target = &mut self.injuries.as_mut().expect("native injuries").parts[part.main_index()];
        let hp = amount.unsigned_abs().min(u32::from(u16::MAX)) as u16;
        if amount < 0 {
            let gained = target.heal(hp);
            self.healed = self.healed.saturating_add(gained);
            self.happened(healed_of(gained));
        } else {
            let lost = if bypass_med {
                target.lose_hp(part, hp)
            } else {
                target.damage(
                    part,
                    hp,
                    self.map.catalog().injury_rules(),
                    care.as_ref(),
                    &mut self.injury_rolls,
                )
            };
            self.damage_taken = self.damage_taken.saturating_add(lost);
            self.happened(hurt_of(lost));
            if lost != 0 {
                self.reset_aim();
            }
        }
        self.sync_injuries();
    }

    pub(in crate::world) fn spell_pain(&mut self, relief: i64) {
        let Some(h) = self.injuries.as_mut() else {
            return;
        };
        h.pain = (i64::from(h.pain) - relief).clamp(0, i64::from(u16::MAX)) as u16;
    }

    /// Add pain from a combat tool (e.g. electronic handcuffs shock).
    pub(in crate::world) fn add_pain(&mut self, amount: u16) {
        if let Some(h) = &mut self.injuries {
            h.pain = h.pain.saturating_add(amount);
        }
    }

    /// BN nanobots staunch one wound per thirty seconds and repair
    /// intact parts once every two minutes, paying per healed part.
    pub(super) fn repair_tissue(&mut self, repair: bool) {
        let Some(health) = &mut self.injuries else {
            return;
        };
        let mut parts = BodyPart::MAIN;
        parts.sort_by_key(|p| (!p.is_vital(), health.part(*p).hp));
        if let Some(p) = parts.iter().find(|&&p| health.part(p).bleeding > 0) {
            let part = &mut health.parts[p.main_index()];
            part.bleeding -= 1;
            if part.bleeding == 0 {
                part.bleed_seconds = 0;
            }
        }
        if !repair {
            return;
        }
        parts.sort_by_key(|p| i32::from(health.part(*p).hp) - 10 * i32::from(p.is_vital()));
        let b = self
            .map
            .catalog()
            .bionic("bio_nanobots")
            .expect("installed");
        let energy = b.kcal_trigger.min(100_000) as i32;
        for p in parts {
            let part = self.injuries().expect("injuries").part(p);
            if part.hp == 0 || part.hp >= part.max_hp {
                continue;
            }
            if energy > 0
                && !self
                    .needs()
                    .is_some_and(|n| n.stored_kcal - energy >= n.healthy_kcal * 85 / 100)
            {
                break;
            }
            if !self.implant_trigger("bio_nanobots") {
                break;
            }
            if let Some(n) = &mut self.needs {
                n.charge_needs(energy, 0, 0);
            }
            let part = &mut self.injuries.as_mut().expect("injuries").parts[p.main_index()];
            let gained = part.heal(1);
            self.happened(healed_of(gained));
        }
        self.sync_injuries();
    }

    pub(super) fn spend_blood(&mut self, part: BodyPart, cost: u16) {
        let health = self.injuries.as_mut().expect("magic requires injuries");
        health.parts[part.main_index()].hp -= cost;
        health.pain = health.pain.saturating_add((cost / 3).max(1));
        self.sync_injuries();
    }

    /// Redistribute health among intact main parts. Broken limbs still require splints.
    pub(super) fn redistribute_health(&mut self) {
        let health = self.injuries.as_mut().expect("validated health pools");
        let live = health.parts.iter().filter(|p| p.hp > 0);
        let count = live.clone().count().max(1) as u32;
        let each = (live.map(|p| u32::from(p.hp)).sum::<u32>() / count) as u16;
        for p in health.parts.iter_mut().filter(|p| p.hp > 0) {
            p.hp = each.min(p.max_hp);
        }
        self.sync_injuries();
    }

    pub(super) fn heal_spell(&mut self, amount: u16) -> u16 {
        self.heal_parts(amount, false)
    }

    /// Character::healall also reaches parts at zero HP. Spell healing
    /// keeps its existing rule for limbs that still need a splint.
    pub(super) fn heal_parts(&mut self, amount: u16, include_broken: bool) -> u16 {
        let counted = amount > 0 && self.dressing_care().is_some();
        let health = self.injuries.as_mut().expect("healing requires injuries");
        let mut gained = 0u16;
        let mut happened = Vec::new();
        for part in &mut health.parts {
            if include_broken || part.hp > 0 {
                let healed = part.heal(amount);
                happened.push(healed_of(healed));
                gained = gained.saturating_add(healed);
            }
        }
        if counted {
            // Character::healall adds to the healed total of every part.
            health.mended = (1 << BodyPart::MAIN.len()) - 1;
        }
        for event in happened {
            self.happened(event);
        }
        self.healed = gained;
        self.sync_injuries();
        gained
    }
    #[cfg(feature = "lua")]
    pub(super) fn revive_at_anchor(&mut self) -> Result<()> {
        let health = self
            .injuries
            .as_mut()
            .context("resurrection needs injury rules")?;
        for state in &mut health.parts {
            state.hp = 10.min(state.max_hp);
            state.fractured = false;
        }
        self.sync_injuries();
        Ok(())
    }

    /// `Character::recalc_hp` after a change of traits.
    pub(super) fn recalc_health(&mut self) {
        if self.injuries.is_some() && self.in_wave(gates::SM_TRAIT_MODIFIERS) {
            self.resize_mutation_health();
        }
    }

    /// The pools of an import once its traits are known. Another scaling of
    /// the pools without traits would round twice.
    pub(super) fn recalc_imported_health(&mut self, health: [(u16, u16); 6]) {
        if self.in_wave(gates::SM_TRAIT_MODIFIERS) {
            if let Some(injuries) = &mut self.injuries {
                injuries.import_health(health, injuries.pain);
                self.sync_injuries();
            }
        }
    }

    pub(super) fn resize_mutation_health(&mut self) {
        let e = self.mutation_modifiers();
        let rules = self.map.catalog().injury_rules();
        let strength = self.body_strength().expect("survivor");
        let injuries = self
            .injuries
            .as_mut()
            .expect("progression requires injuries");
        for (part, state) in BodyPart::MAIN.into_iter().zip(&mut injuries.parts) {
            let max = e.part_limit(rules, part, strength);
            state.hp =
                (u32::from(state.hp) * u32::from(max)).div_ceil(u32::from(state.max_hp)) as u16;
            state.max_hp = max;
            state.damage_bandaged = state.damage_bandaged.min(max);
            state.damage_disinfected = state.damage_disinfected.min(max);
            if state.hp == max {
                state.fractured = false
            }
        }
        self.sync_injuries();
    }

    fn sync_injuries(&mut self) {
        let injuries = self.injuries.as_ref().expect("enabled");
        self.hp = injuries.vital_health();
        let can_run = injuries.can_run();
        if self.hp == 0 {
            self.take_work();
        }
        if self.running && !can_run {
            self.running = false;
            self.stopped_running = true;
        }
    }

    /// The strength that sets the health of every body part. Temporary
    /// effects and implants do not count.
    pub(super) fn body_strength(&self) -> Option<u8> {
        let modifier = self.mutation_modifiers().strength;
        self.survivor
            .map(|s| modifier.apply(s.strength, self.stat_limit(40)))
    }

    /// Starvation, dehydration and overdoses target the torso directly.
    pub(super) fn die_from_needs(&mut self) {
        if self.debug_god_mode() {
            return;
        }
        if let Some(health) = &mut self.injuries {
            health.parts[BodyPart::Torso.main_index()].hp = 0;
        }
        self.hp = 0;
        self.take_work();
        self.running = false;
        self.reset_aim();
    }

    /// Every body part at once, as the portal takes them. Intentional
    /// self-sacrifice bypasses debug god mode (`#443`, BN `iexamine.cpp:8250-8253`).
    pub(super) fn give_up_life(&mut self) {
        if let Some(health) = &mut self.injuries {
            for (id, part) in BodyPart::MAIN.into_iter().zip(&mut health.parts) {
                part.hp = 0;
                part.fractured = !id.is_vital();
            }
        }
        self.hp = 0;
        self.take_work();
        self.running = false;
        self.reset_aim();
    }

    /// Restore every body part to full health and clear bleeding, fractures,
    /// bites, infections, and pain (used solely by the unlocked debug menu).
    pub(in crate::world) fn debug_restore_all_limbs(&mut self) -> bool {
        let Some(health) = &mut self.injuries else {
            return false;
        };
        for part in &mut health.parts {
            part.hp = part.max_hp;
            part.fractured = false;
            part.bleeding = 0;
            part.bleed_seconds = 0;
            part.bitten = false;
            part.infected = false;
            part.wound_seconds = 0;
        }
        health.pain = 0;
        self.hp = health.vital_health();
        true
    }

    /// Advance an explicit amount of world time, in hundredths of a second.
    /// Unlike an action cost, this duration is already adjusted for speed.
    pub fn advance_time(&mut self, moves: u32) -> Result<()> {
        self.advance_interval(moves, Until::Done)?;
        // A crossing that is paid this way brings a haul along too.
        self.follow_trail();
        Ok(())
    }

    /// [`World::advance_time`] for one of BN's activities with
    /// `refuel_fires` that nothing interrupts here.
    pub(super) fn advance_fed_time(&mut self, moves: u32) -> Result<()> {
        self.advance_interval(moves, Until::Fed).map(drop)
    }

    /// Let the time of an action pass and keep what it has already told.
    pub(super) fn advance_after(&mut self, moves: u32) -> Result<()> {
        self.advance_interval(moves, Until::Paid).map(drop)
    }

    /// Let up to `moves` pass for a survivor who waits. From wave 2 on the
    /// wait ends in the second of the first attack, blast or collapse, or in
    /// which a body rises in sight or a waiting event is noticed, also when
    /// the time until then had no monster.
    pub fn advance_wait(&mut self, moves: u32) -> Result<()> {
        let until = if self.in_wave(2) {
            Until::News
        } else {
            Until::Done
        };
        self.restful(|w| w.advance_interval(moves, until)).map(drop)
    }

    pub(super) fn advance_activity(&mut self, moves: u32) -> Result<()> {
        self.advance_guided_activity(moves, |_| true).map(drop)
    }

    /// [`World::advance_activity`] for one of BN's activities with
    /// `refuel_fires`, such as crafting, building or reading.
    pub(super) fn advance_tending_activity(&mut self, moves: u32) -> Result<()> {
        self.advance_tending(moves, |_| true).map(drop)
    }

    pub(super) fn advance_tending(
        &mut self,
        moves: u32,
        available: impl Fn(&Self) -> bool,
    ) -> Result<bool> {
        self.advance_interval(moves, Until::Tending(&available))
    }

    /// Return false when the activity was interrupted, even on its last
    /// tick. A participant who moves out of reach ends the current session.
    pub(super) fn advance_guided_activity(
        &mut self,
        moves: u32,
        available: impl Fn(&Self) -> bool,
    ) -> Result<bool> {
        self.advance_interval(moves, Until::Idle(&available))
    }

    /// Let the time of an operation on the survivor pass. Nothing wakes the
    /// patient, so only a loss of the equipment stops it.
    pub(super) fn advance_operation(
        &mut self,
        moves: u32,
        available: impl Fn(&Self) -> bool,
    ) -> Result<bool> {
        self.advance_interval(moves, Until::Operated(&available))
    }

    /// After entering a new zone, pay the crossing and resolve the actual
    /// landing. Keep the damage report, even if a mine kills the survivor.
    pub fn advance_travel(&mut self, moves: u32) -> Result<()> {
        // What the change of map has told of a haul stays.
        let told = self.haul_report;
        self.advance_interval(moves, Until::Landed)?;
        self.haul_report = told.or(self.haul_report);
        self.follow_trail();
        Ok(())
    }

    fn advance_interval(&mut self, mut moves: u32, until: Until<'_, Self>) -> Result<bool> {
        let landing = matches!(until, Until::Landed);
        let explosives = self.active_explosives().len();
        ensure!(self.hp > 0, "the survivor is dead");
        // A free mounted stair crossing still enters the landing square.
        if moves == 0 && !(landing && self.native_mount_stairs_enabled() && self.is_riding()) {
            return Ok(true);
        }
        if !matches!(until, Until::Paid) {
            self.clear_action_feedback();
        }
        let load = self.load();
        if landing && (self.traps_enabled() || self.web_fields_enabled()) {
            let speed = self.speed_with_load(load);
            self.meet_traps();
            moves =
                moves.saturating_add(super::movement::elapsed_at_speed(self.trap_delay(), speed));
        }
        if landing {
            self.arrive_hordes();
            if moves == 0 {
                self.observe();
            }
            // Either the survivor or an arriving monster can set off a
            // fatal mine. Both still pay for completing the crossing.
            if self.hp == 0 {
                self.advance_clock(Outcome::Waited, 0, moves, load);
                return Ok(false);
            }
        }
        let done = self.spend(moves, until, load, explosives);
        self.split_slimes();
        done
    }

    /// Cap coalesced waits/sleeps at the next 5-minute regeneration boundary
    /// when non-urgent injury effects (pain decay, bandages, disinfection, or
    /// natural rot) are present.
    fn until_injury_tick(&self, moves: u32) -> u32 {
        #[cfg(feature = "lua")]
        if self
            .lua_rpg()
            .is_some_and(|r| r.damaged_soul_until.is_some())
        {
            let partial = self.elapsed_moves % u64::from(MOVES_PER_TURN);
            return moves.min(MOVES_PER_TURN - partial as u32);
        }
        let needs_regen = self.injuries.as_ref().is_some_and(Injuries::has_effects) || self.rots();
        if !needs_regen {
            return moves;
        }
        let period = u64::from(REGEN_INTERVAL) * u64::from(MOVES_PER_TURN);
        let offset = if self.dressing_care().is_some() {
            (self.effect_epoch() * u64::from(MOVES_PER_TURN)).saturating_add(self.elapsed_moves)
        } else {
            self.elapsed_moves
        };
        let step = (period - offset % period) as u32;
        moves.min(step)
    }

    fn nearby_work_threat(&self) -> bool {
        let nearby = |p: crate::Point| {
            p.x.abs_diff(self.player.x).max(p.y.abs_diff(self.player.y)) <= 5 && self.can_see(p)
        };
        self.npcs()
            .any(|n| n.alive() && n.hostile && n.zone == self.active_zone() && nearby(n.position))
            || self.zombies.iter().any(|m| {
                self.monster_attitude(m) == crate::MonsterAttitude::Attack && nearby(m.position)
            })
    }

    /// A manual pickup pays one item at a time. Check the last action's
    /// feedback before picking up another item or equipping the first one.
    pub fn pickup_interrupted(&self, start: u64) -> bool {
        self.damage_taken > 0
            || self.blocked_damage > 0
            || self.trap_alert()
            || self.last_mount_fall().is_some()
            || self.motion_alarm_since(start)
            || self.symptom_cost_since(start) > 0
            || self.nearby_work_threat()
    }

    /// Let `moves` pass in slices. Only wounds, traps and falls that happen
    /// here interrupt: the caller clears or keeps the feedback of before.
    fn spend(
        &mut self,
        mut moves: u32,
        until: Until<'_, Self>,
        load: Load,
        explosives: usize,
    ) -> Result<bool> {
        let working = match until {
            Until::Idle(available) | Until::Tending(available) => Some(available),
            _ => None,
        };
        let operated = match until {
            Until::Operated(available) => Some(available),
            _ => None,
        };
        // BN waits with `ACT_WAIT`, which refuels too.
        let tends = matches!(until, Until::Fed | Until::News | Until::Tending(_));
        // BN `player_activity::do_turn` ticks `rooted()` on rooted activities.
        let rooted_act = matches!(
            until,
            Until::Done
                | Until::News
                | Until::Fed
                | Until::Idle(_)
                | Until::Tending(_)
                | Until::Operated(_)
        );
        let damage = self.damage_taken;
        let blocked = self.blocked_damage;
        let trapped = self.trap_alert();
        let fallen = self.last_mount_fall().is_some();
        let noticed = self.timed_event_report();
        // BN `game::mon_info` cancels an activity when more enemies are seen.
        let mut sighted = (working.is_some() && self.in_wave(gates::WORK_SPOTS))
            .then(|| self.enemies_seen(|m| self.can_see_monster(m)));
        while moves > 0 && self.hp > 0 {
            let partial = self.elapsed_moves % u64::from(MOVES_PER_TURN);
            let one_turn = moves.min(MOVES_PER_TURN - partial as u32);
            // Advancing time can be interrupted by a fatal wound or enemy attack.
            let slice = if self.oxygen().is_none()
                && self.zombies.is_empty()
                && !self.has_pursuits()
                && !self.has_active_npcs()
                && !self.has_edge_attackers()
                && self.active_explosives().is_empty()
                && !self
                    .injuries
                    .as_ref()
                    .is_some_and(Injuries::has_urgent_effects)
                && !self.vehicles_sounding()
                && !(rooted_act && self.rooted_due())
            {
                moves
            } else {
                one_turn
            };
            let slice = if slice > one_turn {
                let slice = self.until_condition_tick(slice);
                let slice = self.until_needs_tick(slice);
                let slice = self.until_injury_tick(slice);
                let slice = self.until_feature(slice);
                let slice = self.until_light_tick(slice);
                let slice = self.until_tool_tick(slice);
                let slice = self.until_environment_tick(slice);
                let slice = self.until_revival(slice);
                let slice = self.until_horde_tick(slice);
                let slice = self.until_timed_event(slice);
                let slice = self.until_detonation(self.elapsed_moves, slice);
                self.until_implant_event(slice)
            } else {
                let slice = self.until_condition_tick(slice);
                let slice = if self.needs().is_some_and(|n| n.sleeping || n.live.trying) {
                    self.until_sleep_event(slice)
                } else {
                    slice
                };
                let slice = self
                    .until_alarm()
                    .map_or(slice, |left| u64::from(slice).min(left) as u32);
                let slice = self.until_feature(slice);
                let slice = self.until_light_tick(slice);
                let slice = if self.corpses().next().is_some() {
                    self.until_revival(slice)
                } else {
                    slice
                };
                self.until_detonation(self.elapsed_moves, slice)
            };
            // Last, because it feeds the fire at the end of the slice.
            let slice = self.until_refuel(tends, slice);
            let start = self.elapsed_moves;
            self.advance_clock(Outcome::Waited, 0, slice, load);
            if rooted_act {
                self.rooted(start);
            }
            moves -= slice;
            let symptoms = self.symptom_cost_since(start);
            let alarm = self.motion_alarm_since(start);
            let spotted = sighted.as_mut().is_some_and(|before| {
                let now = self.enemies_seen(|m| self.can_see_monster(m));
                std::mem::replace(before, now) < now
            });
            let interrupted = working.is_some_and(|available| {
                alarm
                    || !available(self)
                    || !fallen && self.last_mount_fall().is_some()
                    || symptoms > 0
                    || self.damage_taken > damage
                    || !trapped && self.trap_alert()
                    || self.blocked_damage > blocked
                    || self.nearby_work_threat()
                    || spotted
            });
            let roused = self.woke_up() || self.vomit_woke_sleeper(start) || self.passed_out();
            let stopped = match operated {
                Some(available) => !available(self),
                None => roused || interrupted,
            };
            if stopped {
                return Ok(false);
            }
            if matches!(until, Until::News)
                && (alarm
                    || self.damage_taken > 0
                    || self.rising.is_some()
                    || self.survivor_fought()
                    || self.collapse.is_some()
                    || self.timed_event_report() != noticed
                    || self.active_explosives().len() != explosives)
            {
                break;
            }
        }
        Ok(self.hp > 0)
    }

    /// Pay for an item that has moved already, and keep what the action has
    /// told. False: stop after it. The rest of its time passes also after an
    /// interruption, as BN's debt of moves does.
    pub(super) fn pay_moved(&mut self, moves: u32, available: impl Fn(&Self) -> bool) -> bool {
        if self.hp == 0 {
            return false;
        }
        if moves == 0 {
            return true;
        }
        let start = self.elapsed_moves;
        let explosives = self.active_explosives().len();
        let load = self.load();
        let done = self.spend(moves, Until::Idle(&available), load, explosives);
        if matches!(done, Ok(true)) {
            return true;
        }
        let mut rest = moves;
        let mut since = start;
        // A survivor who is about to pass out stops the clock after each
        // slice, so go on until the whole debt is paid.
        loop {
            let paid = u32::try_from(self.elapsed_moves - since).unwrap_or(u32::MAX);
            rest = rest.saturating_sub(paid);
            if rest == 0 || self.hp == 0 {
                break;
            }
            since = self.elapsed_moves;
            let load = self.load();
            // Nothing can refuse the time of a survivor who lives.
            let _ = self.spend(rest, Until::Done, load, explosives);
            if self.elapsed_moves == since {
                break;
            }
        }
        false
    }

    pub(super) fn advance_injuries(&mut self, moves: u32, now: u64) {
        let turn = u64::from(MOVES_PER_TURN);
        let before = (now - u64::from(moves)) / turn;
        // The bed is asked only when BN's five minutes are over.
        let regen = |s: u64| (self.effect_epoch() + s) / u64::from(REGEN_INTERVAL);
        let due = !self.in_wave(gates::SM_NATURAL_HEALING) || regen(before) != regen(now / turn);
        let treat = self.care(due);
        let epoch_of_care = treat.is_some().then(|| self.effect_epoch());
        let healing = treat.map_or_else(|| self.natural_healing(), |t| t.natural);
        let mending = self.mending_rate();
        let resistant = self.disease_progression_enabled() && self.has_mutation("INFRESIST");
        let phase = self.imported_effects.map_or(0, |e| e.phase());
        #[cfg(feature = "lua")]
        let soul_end = self.lua_rpg().and_then(|r| r.damaged_soul_until);
        let mut care = WoundCare::new(self.needs.as_mut(), resistant, phase);
        let Some(injuries) = &mut self.injuries else {
            return;
        };
        let rules = self.map.catalog().injury_rules();
        let mut injured = false;
        // One entry for each second and part, so that a wait records the same
        // however it was divided.
        let mut happened = Vec::new();
        let epoch = epoch_of_care.unwrap_or_default();
        for second in before + 1..=now / turn {
            // BN pain_amount is applied once. Each subsequent second
            // draws the unresisted modifier between zero and pain_max.
            #[cfg(feature = "lua")]
            let damaged = soul_end.is_some_and(|end| second * turn <= end);
            #[cfg(not(feature = "lua"))]
            let damaged = false;
            if damaged && injuries.pain < 100 {
                injuries.pain = (injuries.pain + self.injury_rolls.below(3) as u16).min(100);
            }
            // With the daily minimum a damaged part waits for midnight.
            let whole = treat.is_none() || injuries.parts.iter().all(|p| p.hp == p.max_hp);
            if !damaged && !injuries.has_effects() && healing == 0. && whole {
                // BN clears the sums of natural healing at each midnight.
                let day = |s: u64| (epoch + s) / 86_400;
                if treat.is_some() && day(second - 1) != day(now / turn) {
                    injuries.mended = 0;
                }
                care.elapse((now / turn - second + 1) as u32);
                break;
            }
            let mut lost = match &treat {
                Some(treat) => injuries.tick_care(
                    second,
                    epoch + second,
                    rules,
                    treat,
                    &mut self.injury_rolls,
                    &mut care,
                    &mut happened,
                ),
                None => injuries.tick(
                    second,
                    rules,
                    &mut self.injury_rolls,
                    Healer {
                        first_aid: self.last_treated.is_some(),
                        mending,
                    },
                    &mut care,
                    &mut happened,
                ),
            };
            care.elapse(1);
            if healing != 0.
                && treat.is_none()
                && second % u64::from(REGEN_INTERVAL) == 0
                && injuries.vital_health() > 0
            {
                let amount = rounded(
                    &mut self.injury_rolls,
                    (healing.abs() * REGEN_INTERVAL as f32 * 1_000_000.).round() as u64,
                    1_000_000,
                );
                for (part, state) in BodyPart::MAIN.into_iter().zip(&mut injuries.parts) {
                    if healing < 0. {
                        let hurt = state.damage(part, amount, rules, None, &mut self.injury_rolls);
                        happened.push(hurt_of(hurt));
                        lost = lost.saturating_add(hurt);
                    } else if state.hp > 0 || (state.fractured && mending == 1.) {
                        happened.push(healed_of(state.heal(amount)));
                    }
                }
            }
            injured |= lost != 0;
            self.damage_taken = self.damage_taken.saturating_add(lost);
            if injuries.vital_health() == 0 {
                break;
            }
        }
        let sepsis = injuries.sepsis_fatal();
        let bled = std::mem::take(&mut care.bled);
        drop(care);
        if sepsis {
            if let Some(needs) = &mut self.needs {
                needs.death.get_or_insert(super::NeedDeath::Sepsis);
            }
        }
        for event in happened {
            self.happened(event);
        }
        self.bleed_iron(&bled);
        if injured {
            self.reset_aim();
        }
        self.sync_injuries();
    }
}

impl Injuries {
    pub(super) fn import_part(&mut self, part: BodyPart) -> &mut PartHealth {
        &mut self.parts[part.main_index()]
    }

    /// Scale a BN health pool onto the local species and strength limits.
    pub(super) fn import_health(&mut self, health: [(u16, u16); 6], pain: u16) {
        self.pain = pain;
        for (dst, (hp, max)) in self.parts.iter_mut().zip(health) {
            dst.hp = (u32::from(hp) * u32::from(dst.max_hp)).div_ceil(u32::from(max)) as u16;
            // An imported broken limb stays broken until its HP is full.
            dst.fractured = dst.hp == 0 || (dst.fractured && dst.hp < dst.max_hp);
        }
    }

    /// Dressing strength is derived locally, never trusted from a save.
    pub(super) fn restore_health(
        &mut self,
        strength: u8,
        rules: &InjuryRules,
        care: Option<&DressingRules>,
    ) -> Result<u16> {
        self.restore_mutated_health(strength, rules, Default::default(), care)
    }
    pub(super) fn restore_mutated_health(
        &mut self,
        strength: u8,
        rules: &InjuryRules,
        e: crate::MutationModifiers,
        care: Option<&DressingRules>,
    ) -> Result<u16> {
        ensure!(
            self.mended < 1 << BodyPart::MAIN.len() && (care.is_some() || self.mended == 0),
            "invalid natural healing marks"
        );
        for (part, state) in BodyPart::MAIN.into_iter().zip(&mut self.parts) {
            ensure!(
                state.max_hp == e.part_limit(rules, part, strength) && state.hp <= state.max_hp,
                "invalid body part health"
            );
            ensure!(
                (!state.fractured || (!part.is_vital() && state.hp < state.max_hp))
                    && (state.hp > 0 || part.is_vital() || state.fractured),
                "invalid fracture"
            );
            ensure!(
                (state.bleeding == 0) == (state.bleed_seconds == 0)
                    && state.bleeding <= u16::from(rules.bleed_max_intensity)
                    && (rules.bleed_max_seconds == 0
                        || state.bleed_seconds <= rules.bleed_max_seconds),
                "invalid bleeding"
            );
            ensure!(
                !(state.bitten && state.infected)
                    && (state.bitten || state.infected) == (state.wound_seconds > 0),
                "invalid wound"
            );
            ensure!(
                state.bandaged == (state.bandage_seconds > 0),
                "invalid dressing"
            );
            ensure!(
                care.is_some()
                    || (state.disinfected_seconds == 0
                        && state.damage_bandaged == 0
                        && state.damage_disinfected == 0),
                "unexpected treatment state"
            );
            ensure!(
                state.damage_bandaged <= state.max_hp
                    && state.damage_disinfected <= state.max_hp
                    && (state.bandaged || state.damage_bandaged == 0)
                    && (state.disinfected_seconds > 0 || state.damage_disinfected == 0)
                    && care.map_or(true, |c| state.disinfected_seconds <= c.max_seconds(true)),
                "invalid disinfection or dressing counter"
            );
            if state.bandaged {
                let treatment = rules
                    .treatment()
                    .context("dressing without treatment rules")?;
                let longest = care.map_or(treatment.duration_seconds, |c| c.max_seconds(false));
                ensure!(
                    state.bandage_seconds <= longest,
                    "invalid dressing duration"
                );
                if care.is_none() {
                    state.set_dressing(state.bandage_seconds, treatment);
                }
            }
        }
        Ok(self.vital_health())
    }
}

impl crate::MutationModifiers {
    /// The strength already contains the change by these mutations.
    pub(in crate::world) fn part_limit(
        self,
        rules: &InjuryRules,
        part: BodyPart,
        strength: u8,
    ) -> u16 {
        self.vitality(rules.max_hp(part, strength))
    }

    /// The health of a part that has `hp` without these mutations.
    pub(in crate::world) fn vitality(self, hp: u16) -> u16 {
        ((f32::from(hp) + f32::from(self.hp_adjustment))
            * (1. + self.hp_modifier + self.hp_modifier_secondary))
            .clamp(1., f32::from(u16::MAX)) as u16
    }
}
