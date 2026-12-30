//! BN `heal_actor` and `cauterize_actor`, the healing by medicine and the
//! daily minimum. Only games with [`gates::SM_TREATMENT`] come here.

use anyhow::{bail, ensure, Context, Result};

use super::super::disease::WoundCare;
use super::super::sleep::Comfort;
use super::super::work::{
    Answer, Ask, Choice, Interruption, Job, Order, Pace, Plan, Target, Words, Worker,
};
use super::{rounded, Injuries, PartHealth, HOUR};
use crate::fingerprint::Fingerprint;
use crate::{
    gates, random::Random, BodyPart, Cauterize, Dose, DressingRules, Heal, Item, Point, UseAction,
    UseDenial, UseReport, UseRule, World, MOVES_PER_TURN,
};

/// BN's `sort_order` of the parts. It is only the order of a traversal; the
/// saved order and the keys stay those of [`BodyPart::MAIN`].
const CARE_ORDER: [BodyPart; 6] = [
    BodyPart::Head,
    BodyPart::Torso,
    BodyPart::ArmL,
    BodyPart::ArmR,
    BodyPart::LegL,
    BodyPart::LegR,
];

const REGEN: u64 = 300;
const DAY: u64 = 86_400;
/// Raw moves that `Character::consume_med` adds after the heal.
const MEDICINE_MOVES: u32 = 250;
/// Fire charges of a flame for one cauterization.
const FLAME: u32 = 4;
/// A bite that stays grows older by 260 minutes.
const BURNT_BITE: u32 = 15_600;

/// What the healing of one stretch of time needs to know.
#[derive(Clone, Copy, Debug)]
pub(super) struct Care {
    pub(super) rules: DressingRules,
    /// Rest, health and traits, which scale the medicine.
    pub(super) factor: f64,
    /// Natural healing in HP per second. Negative is rot.
    pub(super) natural: f32,
    /// The factor of a broken limb without a splint.
    pub(super) mending: f32,
    pub(super) splinted: [bool; BodyPart::MAIN.len()],
    pub(super) painless: bool,
}

impl Care {
    fn mending_of(&self, part: BodyPart, state: &PartHealth) -> f64 {
        if state.fractured && !self.splinted[part.main_index()] {
            f64::from(self.mending)
        } else {
            1.
        }
    }
}

/// `roll_remainder`: the whole part, and one more with the chance of the rest.
/// It draws only if there is a rest.
fn roll(rolls: &mut Random, value: f64) -> u16 {
    let value = value.max(0.);
    let whole = value.floor();
    let ppm = ((value - whole) * 1e6).round() as u64;
    let more = ppm > 0 && rolls.below(1_000_000) < ppm;
    (whole as u64 + u64::from(more)).min(u64::from(u16::MAX)) as u16
}

/// A draw with a chance in millionths. A certain one draws nothing.
pub(in crate::world) fn chance(rolls: &mut Random, ppm: u32) -> bool {
    match ppm {
        0 => false,
        1_000_000.. => true,
        _ => rolls.below(1_000_000) < u64::from(ppm),
    }
}

impl PartHealth {
    pub(super) fn clear_bandage(&mut self) {
        self.bandaged = false;
        self.bandage_seconds = 0;
        self.damage_bandaged = 0;
    }

    fn clear_disinfection(&mut self) {
        self.disinfected_seconds = 0;
        self.damage_disinfected = 0;
    }

    fn drop_dressings_at_full(&mut self) {
        if self.hp == self.max_hp {
            self.clear_bandage();
            self.clear_disinfection();
        }
    }

    /// `Character::reduce_healing_effect`: six hours for each five damage,
    /// first from the bandage, which protects the disinfection below it.
    pub(super) fn spoil(&mut self, damage: u16, rules: &DressingRules, rolls: &mut Random) {
        // Without a dressing there is nothing to draw for, and the stream of
        // a game without medicine stays as it was.
        if !self.bandaged && self.disinfected_seconds == 0 {
            return;
        }
        let mut remove = u32::from(rounded(rolls, u64::from(damage), 5));
        if remove > 0 && self.bandaged {
            let old = rules.intensity(false, self.bandage_seconds);
            self.bandage_seconds = self.bandage_seconds.saturating_sub(remove * 6 * HOUR);
            if self.bandage_seconds == 0 {
                self.clear_bandage();
            }
            remove = remove.saturating_sub(old);
        }
        if remove > 0 && self.disinfected_seconds > 0 {
            self.disinfected_seconds = self.disinfected_seconds.saturating_sub(remove * 6 * HOUR);
            if self.disinfected_seconds == 0 {
                self.clear_disinfection();
            }
        }
    }

    /// `ran_out` tells that the disinfection had time left before this second.
    fn medicine(&mut self, part: BodyPart, care: &Care, ran_out: bool, rolls: &mut Random) -> u16 {
        let bandage = self.bandaged.then_some(self.bandage_seconds);
        let disinfect = (self.disinfected_seconds > 0
            || self.damage_disinfected > 0
            || ran_out && self.hp < self.max_hp)
            .then_some(self.disinfected_seconds);
        if bandage.is_none() && disinfect.is_none() {
            return 0;
        }
        let rate = care.rules.rate_x100(part, bandage, disinfect);
        let amount = f64::from(rate) / 100. * REGEN as f64 / DAY as f64
            * care.factor
            * care.mending_of(part, self);
        let healed = roll(rolls, amount);
        let gained = self.heal(healed);
        if bandage.is_some() && self.damage_bandaged > 0 {
            self.damage_bandaged = self.damage_bandaged.saturating_sub(healed);
            if self.damage_bandaged == 0 {
                self.clear_bandage();
            }
        }
        if disinfect.is_some() && self.damage_disinfected > 0 {
            self.damage_disinfected = self.damage_disinfected.saturating_sub(healed);
            if self.damage_disinfected == 0 {
                self.clear_disinfection();
            }
        }
        self.drop_dressings_at_full();
        gained
    }
}

impl Injuries {
    /// One elapsed second of the calendar. It returns the HP that was lost.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn tick_care(
        &mut self,
        elapsed: u64,
        second: u64,
        rules: &crate::InjuryRules,
        care: &Care,
        rolls: &mut Random,
        wounds: &mut WoundCare<'_>,
        happened: &mut Vec<crate::Happening>,
    ) -> u16 {
        let regen = second % REGEN == 0;
        let mut lost = 0_u16;
        for (part, state) in BodyPart::MAIN.into_iter().zip(&mut self.parts) {
            if state.bleeding > 0 {
                if rolls.below((36 / u64::from(state.bleeding)).max(1)) == 0 {
                    let hurt = state.damage(part, 1, rules, Some(&care.rules), rolls);
                    happened.push(super::hurt_of(hurt));
                    lost += hurt;
                    self.pain = self.pain.saturating_add(1);
                    wounds.bled.push(second);
                    if part.is_vital() && state.hp == 0 {
                        return lost;
                    }
                }
                rules.decay_bleed(&mut state.bleeding, &mut state.bleed_seconds, second);
            }
            if state.wound_seconds > 0 && state.progress_wound(rolls, wounds, elapsed) {
                for (target, p) in BodyPart::MAIN.into_iter().zip(&mut self.parts) {
                    happened.push(super::hurt_of(p.hp));
                    lost = lost.saturating_add(p.hp);
                    p.hp = 0;
                    p.fractured = !target.is_vital();
                }
                return lost;
            }
        }
        let mut timed = [false; BodyPart::MAIN.len()];
        for (left, part) in timed.iter_mut().zip(&self.parts) {
            *left = part.disinfected_seconds > 0;
        }
        for state in &mut self.parts {
            state.bandage_seconds = state.bandage_seconds.saturating_sub(1);
            state.disinfected_seconds = state.disinfected_seconds.saturating_sub(1);
        }
        if regen {
            if self.pain > 0 {
                self.pain = self
                    .pain
                    .saturating_sub(rounded(rolls, u64::from(self.pain) + 10, 50));
            }
            lost = lost.saturating_add(self.natural_pass(care, rolls, happened));
            if self.vital_health() == 0 {
                return lost;
            }
            for part in CARE_ORDER {
                let i = part.main_index();
                let gained = self.parts[i].medicine(part, care, timed[i], rolls);
                happened.push(super::healed_of(gained));
            }
        }
        for state in &mut self.parts {
            if state.bandage_seconds == 0 {
                state.clear_bandage();
            }
            if state.disinfected_seconds == 0 {
                state.clear_disinfection();
            }
        }
        if second % DAY == 0 {
            // enforce_minimum_healing.
            for part in CARE_ORDER {
                let state = &mut self.parts[part.main_index()];
                if self.mended & (1 << part.main_index()) == 0 {
                    happened.push(super::healed_of(state.heal(1)));
                    state.drop_dressings_at_full();
                }
            }
            self.mended = 0;
        }
        lost
    }

    fn natural_pass(
        &mut self,
        care: &Care,
        rolls: &mut Random,
        happened: &mut Vec<crate::Happening>,
    ) -> u16 {
        let amount = f64::from(care.natural.abs()) * REGEN as f64;
        let mut lost = 0_u16;
        if care.natural > 0. {
            let all = roll(rolls, amount);
            for part in CARE_ORDER {
                let state = &mut self.parts[part.main_index()];
                let healed = match care.mending_of(part, state) {
                    m if m < 1. => roll(rolls, f64::from(all) * m),
                    _ => all,
                };
                if healed > 0 {
                    self.mended |= 1 << part.main_index();
                }
                happened.push(super::healed_of(state.heal(healed)));
                state.drop_dressings_at_full();
            }
        } else if care.natural < 0. {
            // hurtall(1) for each point: no dressing is spoilt, one pain each.
            for _ in 0..roll(rolls, amount) {
                for part in CARE_ORDER {
                    let hurt = self.parts[part.main_index()].lose_hp(part, 1);
                    happened.push(super::hurt_of(hurt));
                    lost = lost.saturating_add(hurt);
                }
                if !care.painless {
                    self.pain = self.pain.saturating_add(1);
                }
            }
        }
        lost
    }
}

/// The body window uses the same treatment priority for either patient.
pub(in crate::world) struct DressingNeed {
    pub missing: u16,
    pub bleeding: bool,
    pub bitten: bool,
    pub bandage: Option<u32>,
    pub disinfect: Option<u32>,
}

impl DressingNeed {
    pub(in crate::world) fn priority(&self, heal: &Heal, level: u8, rules: &DressingRules) -> i32 {
        let better = |power: i32, second: bool, left: Option<u32>| {
            let Some(left) = left else {
                return 500 + i32::from(self.missing);
            };
            let now = rules.intensity(second, left) as i32;
            if power > now {
                100 + power - now
            } else {
                0
            }
        };
        let (bandage, disinfect) = (heal.bandage.at(level), heal.disinfect.at(level));
        let mut best = 0;
        if bandage > 0 {
            best = if self.bleeding {
                2000
            } else {
                better(bandage, false, self.bandage)
            };
        }
        if disinfect > 0 && !self.bleeding {
            best = best.max(if self.bitten {
                1000
            } else {
                better(disinfect, true, self.disinfect)
            });
        }
        best
    }
}

/// What one remedy did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CareReport {
    pub part: BodyPart,
    /// HP gained at once.
    pub gained: u16,
    /// None if the part had no such wound.
    pub bleed: Option<bool>,
    pub bite: Option<bool>,
    pub infection: Option<bool>,
    /// Levels of the new dressings, zero without one.
    pub bandage: u16,
    pub disinfect: u16,
    /// The part was burnt instead of treated.
    pub cauterized: bool,
    /// The burn gave no pain.
    pub painless: bool,
}

impl CareReport {
    /// Only wounds present at the time of treatment contribute to first aid
    /// practice. A failed cure gives the same practice as a successful one.
    pub(in crate::world) fn practice(self, rule: &Heal, level: u8) -> u32 {
        let mut practice = i64::from(rule.limb_practice);
        for (result, chance) in [
            (self.bleed, rule.bleed),
            (self.bite, rule.bite),
            (self.infection, rule.infect),
        ] {
            if result.is_some() {
                practice += i64::from(chance.practice);
            }
        }
        for strength in [rule.bandage, rule.disinfect] {
            practice += 3000 * i64::from(strength.at(level).max(0));
        }
        (practice / 1000).max(9) as u32
    }

    pub(in crate::world) fn new(part: BodyPart) -> Self {
        Self {
            part,
            gained: 0,
            bleed: None,
            bite: None,
            infection: None,
            bandage: 0,
            disinfect: 0,
            cauterized: false,
            painless: false,
        }
    }
}

impl<'a> World<'a> {
    pub(in crate::world) fn dressing_care(&self) -> Option<DressingRules> {
        self.in_wave(gates::SM_TREATMENT)
            .then(|| *self.map.catalog().dressing_rules())
    }

    /// Whether this game dresses, disinfects and splints as BN does.
    pub fn treats_wounds(&self) -> bool {
        self.injuries.is_some() && self.dressing_care().is_some()
    }

    /// `Character::rest_quality`. In older games every sleep is the best one.
    pub(in crate::world) fn rest_quality(&self) -> f64 {
        let Some(n) = self.needs() else {
            return 0.;
        };
        if !self.in_wave(gates::SM_NATURAL_HEALING) {
            return f64::from(u8::from(n.sleeping));
        }
        // The `rest_amount` of ACT_TRY_SLEEP is 0.2 and 0.1 of all others.
        let rest = match (n.sleeping, n.live.trying, n.live.resting) {
            (true, ..) => 0.85,
            (_, true, _) => 0.2,
            (.., true) => 0.1,
            _ => return 0.,
        };
        rest + match self.sleep_comfort() {
            Comfort::Very => 0.15,
            Comfort::Comfortable => 0.1,
            Comfort::Slight => 0.05,
            Comfort::Neutral | Comfort::Uncomfortable => 0.,
        }
    }

    /// Run an activity to which BN gives a `rest_amount` of 0.1.
    pub(in crate::world) fn restful<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        if let Some(n) = &mut self.needs {
            n.live.resting = true;
        }
        let done = act(self);
        if let Some(n) = &mut self.needs {
            n.live.resting = false;
        }
        done
    }

    /// `due` tells that the time to heal has come. Otherwise nothing heals.
    pub(super) fn care(&self, due: bool) -> Option<Care> {
        let rules = self.dressing_care()?;
        let e = self.mutation_modifiers();
        let health = self.needs.as_ref().map_or(0, |n| n.health);
        let health = f64::from(health);
        let rest = if due { self.rest_quality() } else { 0. };
        let factor = (1. + f64::from(e.healing_resting))
            * (1. + rest)
            * (1. + health / if health > 0. { 200. } else { 400. })
            * (1. + f64::from(e.hp_modifier.min(0.)));
        let mut splinted = [false; BodyPart::MAIN.len()];
        for part in BodyPart::MAIN {
            splinted[part.main_index()] = self.splinted(part);
        }
        Some(Care {
            rules,
            factor: factor.max(0.),
            natural: if due { self.natural_healing() } else { 0. },
            mending: self.mending_rate(),
            splinted,
            painless: self.has_mutation("NOPAIN"),
        })
    }

    /// BN `calc_mutation_value`: the highest value above zero and the lowest
    /// below zero, not the sum.
    pub(in crate::world) fn trait_mending(&self) -> f32 {
        let values = self.mutations().map(|m| m.traits.values.mending_modifier);
        #[cfg(feature = "lua")]
        let values = values.chain(
            self.selected_rpg_mutations()
                .map(|m| m.selection.mending_modifier),
        );
        let (low, high) = values.fold((0_f32, 0_f32), |(lo, hi), v| (lo.min(v), hi.max(v)));
        (0.25 + high + low).clamp(0., 1.)
    }

    /// `Character::mod_pain` for pain that a treatment causes.
    pub(super) fn feel_pain(&mut self, amount: u16) {
        // No narcosis yet: sm-bionic-survival plans it.
        if self.has_mutation("NOPAIN") {
            return;
        }
        let gain: f32 = self.mutations().map(|m| m.traits.values.pain_gain).sum();
        let felt = (f32::from(amount) + f32::from(amount) * gain).max(0.) as u16;
        if let Some(health) = &mut self.injuries {
            health.pain = health.pain.saturating_add(felt);
        }
    }

    /// The parts that `Character::body_window` lets the player choose.
    pub fn remedy_parts(&self, rule: &UseRule) -> Vec<BodyPart> {
        let Some(health) = &self.injuries else {
            return Vec::new();
        };
        CARE_ORDER
            .into_iter()
            .filter(|&part| {
                let p = health.part(part);
                match rule {
                    UseRule::Heal(heal) => {
                        (heal.bleed.ppm > 0 && p.bleeding > 0)
                            || (heal.bite.ppm > 0 && p.bitten)
                            || (heal.infect.ppm > 0 && p.infected)
                            || (p.hp < p.max_hp && heal.mends())
                    }
                    UseRule::Cauterize(_) => p.bleeding > 0 || p.bitten,
                    _ => false,
                }
            })
            .collect()
    }

    /// The preselected part of `get_best_selection_index`.
    pub fn remedy_choice(&self, rule: &UseRule) -> Option<BodyPart> {
        let health = self.injuries.as_ref()?;
        let parts = self.remedy_parts(rule);
        let UseRule::Heal(heal) = rule else {
            return parts
                .iter()
                .find(|&&p| health.part(p).bleeding > 0)
                .or(parts.first())
                .copied();
        };
        let rules = self.map.catalog().dressing_rules();
        let level = self.skill("firstaid");
        let score = |part: BodyPart| {
            let p = health.part(part);
            DressingNeed {
                missing: p.max_hp - p.hp,
                bleeding: p.bleeding > 0,
                bitten: p.bitten,
                bandage: p.bandaged.then_some(p.bandage_seconds),
                disinfect: (p.disinfected_seconds > 0).then_some(p.disinfected_seconds),
            }
            .priority(heal, level, rules)
        };
        // The first of the highest values wins.
        parts
            .into_iter()
            .map(|part| (score(part), part))
            .reduce(|best, next| if next.0 > best.0 { next } else { best })
            .map(|(_, part)| part)
    }

    /// `heal_actor::finish_using`, without the item that pays for it.
    pub(in crate::world) fn apply_heal(&mut self, rule: &Heal, part: BodyPart) -> CareReport {
        let level = self.skill("firstaid");
        self.apply_heal_at(rule, part, level, true)
    }

    /// The same with the first aid level of whoever treats. Only a survivor
    /// who treats gets the practice.
    pub(in crate::world) fn apply_heal_at(
        &mut self,
        rule: &Heal,
        part: BodyPart,
        level: u8,
        practise: bool,
    ) -> CareReport {
        let dressings = *self.map.catalog().dressing_rules();
        let mut report = CareReport::new(part);
        let value = match part {
            BodyPart::Head => rule.head,
            BodyPart::Torso => rule.torso,
            _ => rule.limb,
        }
        .at(level);
        let alive = self.injuries.as_ref().is_some_and(|h| h.part(part).hp >= 1);
        if alive && value < 0 {
            self.effect_damage(part, -value, false);
        }
        let health = self.injuries.as_mut().expect("native injuries");
        let state = &mut health.parts[part.main_index()];
        if alive && value > 0 {
            report.gained = state.heal(value.min(i32::from(u16::MAX)) as u16);
        }
        let rolls = &mut self.injury_rolls;
        if state.bleeding > 0 {
            let stopped = chance(rolls, rule.bleed.ppm);
            if stopped {
                state.bleeding = 0;
                state.bleed_seconds = 0;
            }
            report.bleed = Some(stopped);
        }
        if state.bitten {
            let cleaned = chance(rolls, rule.bite.ppm);
            if cleaned {
                state.clear_wound();
            }
            report.bite = Some(cleaned);
        }
        let mut recover = 0;
        if state.infected {
            let cured = chance(rolls, rule.infect.ppm);
            if cured {
                recover = state.wound_seconds;
                state.clear_wound();
            }
            report.infection = Some(cured);
        }
        let missing = state.max_hp - state.hp;
        for disinfect in [false, true] {
            let strength = if disinfect {
                rule.disinfect
            } else {
                rule.bandage
            };
            let power = strength.at(level);
            if power <= 0 {
                continue;
            }
            let seconds = dressings.duration(power, disinfect);
            let shown = power.min(i32::from(u16::MAX)) as u16;
            if disinfect {
                state.disinfected_seconds = seconds;
                state.damage_disinfected = missing;
                report.disinfect = shown;
            } else {
                state.bandage_seconds = seconds;
                state.bandaged = seconds > 0;
                state.damage_bandaged = missing;
                report.bandage = shown;
            }
        }
        if recover > 0 {
            if let Some(timers) = self.needs.as_mut().and_then(|n| n.disease.as_mut()) {
                timers.recover_seconds = timers
                    .recover_seconds
                    .saturating_add(recover)
                    .min(i32::MAX as u32);
            }
        }
        self.sync_injuries();
        self.happened(super::healed_of(report.gained));
        if self.ailments_enabled() {
            let data = self.map.catalog();
            for effect in &rule.effects {
                let played = data
                    .effect_rule(&effect.id)
                    .is_some_and(|r| self.in_wave(r.wave));
                let Ok(seconds) = u32::try_from(effect.seconds) else {
                    continue;
                };
                if played && self.hp > 0 && seconds > 0 {
                    // A dose that another effect blocks changes nothing.
                    let _ = self.take_dose(Dose {
                        id: &effect.id,
                        seconds,
                        part: effect.part.as_deref(),
                        intensity: 0,
                    });
                }
            }
        }
        if practise {
            self.practice("firstaid", report.practice(rule, level), 10);
        }
        report
    }

    /// `cauterize_actor::cauterize_effect`. All steps run, also after the
    /// burn has killed the survivor.
    fn burn(&mut self, part: BodyPart) -> CareReport {
        let mut report = CareReport::new(part);
        report.cauterized = true;
        report.painless = self.has_mutation("NOPAIN");
        if self.injuries.as_ref().is_some_and(|h| h.part(part).hp >= 1) {
            self.feel_pain(1);
            self.effect_damage(part, 2, false);
        }
        let health = self.injuries.as_mut().expect("native injuries");
        let state = &mut health.parts[part.main_index()];
        if state.bleeding > 0 {
            state.bleeding = 0;
            state.bleed_seconds = 0;
            report.bleed = Some(true);
        }
        if state.bitten {
            let cleaned = chance(&mut self.injury_rolls, 500_000);
            if cleaned {
                state.clear_wound();
            }
            report.bite = Some(cleaned);
        }
        self.practice("firstaid", 9, 10);
        self.feel_pain(15);
        let health = self.injuries.as_mut().expect("native injuries");
        let state = &mut health.parts[part.main_index()];
        if state.bitten {
            state.wound_seconds = state.wound_seconds.saturating_add(BURNT_BITE);
        }
        report
    }

    /// `Action::Treat` in a game with these rules: the bandages of the use
    /// menu by another door.
    pub(super) fn treat_remedy(
        &mut self,
        requested: Option<BodyPart>,
    ) -> Result<u32, crate::Outcome> {
        use crate::Outcome;
        if self.injuries.is_none() {
            return Err(Outcome::Blocked);
        }
        let (kind, action) = self.bandage_choice().ok_or(Outcome::NoBandage)?;
        let UseRule::Heal(rule) = &action.rule else {
            return Err(Outcome::NoBandage);
        };
        if self.dressing_refusal().is_some() {
            return Err(Outcome::Blocked);
        }
        let part = requested
            .map(BodyPart::main)
            .or_else(|| self.remedy_choice(&action.rule))
            .ok_or(Outcome::FullHealth)?;
        if !self.remedy_parts(&action.rule).contains(&part) {
            return Err(Outcome::FullHealth);
        }
        let report = self.apply_heal(rule, part);
        self.healed = report.gained;
        self.last_treated = Some(part);
        if kind == Item::Bandage {
            self.consume(Item::Bandage);
        } else {
            let id = self
                .instances()
                .filter(|it| it.position.is_none() && it.kind == kind && !it.equipped)
                .map(|it| it.id)
                .last()
                .ok_or(Outcome::NoBandage)?;
            self.consume_material(id, 1);
        }
        Ok(rule.moves.saturating_add(MEDICINE_MOVES))
    }

    /// Why `heal_actor::use` refuses every part: under water or mounted.
    pub fn dressing_refusal(&self) -> Option<UseDenial> {
        if !self.treats_wounds() {
            None
        } else if self.oxygen().is_some() {
            Some(UseDenial::Underwater)
        } else if self.is_riding() {
            Some(UseDenial::Mounted)
        } else {
            None
        }
    }

    /// The HP that the dressings of a part give in a day, in hundredths, with
    /// rest, health, traits and a break that has no splint.
    pub fn medicine_per_day_x100(&self, part: BodyPart) -> Option<u32> {
        let care = self.care(true)?;
        let state = self.injuries.as_ref()?.part(part);
        let bandage = state.bandaged.then_some(state.bandage_seconds);
        let disinfect = (state.disinfected_seconds > 0).then_some(state.disinfected_seconds);
        let rate = care.rules.rate_x100(part, bandage, disinfect);
        Some((f64::from(rate) * care.factor * care.mending_of(part, state)).round() as u32)
    }

    fn is_bandage_heal(heal: &Heal) -> bool {
        heal.bandage.any() && heal.leaves.is_none()
    }

    fn allows_remedy_bandages(&self) -> bool {
        self.treats_wounds() && self.in_wave(gates::ITEMS_RECIPE_LEARNING)
    }

    fn bandage_use(&self, kind: Item) -> Option<&'a UseAction> {
        let def = self.item_definition(kind)?;
        if kind != Item::Bandage
            && (def.liquid || def.tool_capacity > 0 || !def.tool_cells.is_empty())
        {
            return None;
        }
        self.uses_of(kind)?.values().find(|a| {
            matches!(&a.rule, UseRule::Heal(heal) if kind == Item::Bandage || Self::is_bandage_heal(heal))
        })
    }

    /// Total carried bandage charges usable from the wound treatment menu.
    /// Legacy campaigns before `ITEMS_RECIPE_LEARNING` keep counting `Item::Bandage` alone.
    pub fn bandage_count(&self) -> u32 {
        let mut total = self.count(Item::Bandage);
        if !self.allows_remedy_bandages() {
            return total;
        }
        for it in self.instances() {
            if it.position.is_some() || it.equipped || it.kind == Item::Bandage {
                continue;
            }
            if self.bandage_use(it.kind).is_some() {
                total = total.saturating_add(u32::from(self.pack_charges(it.id).unwrap_or(1)));
            }
        }
        total
    }

    /// Select the carried bandage for `Action::Treat`: keep `Item::Bandage`
    /// first for replay compatibility, then pick the strongest carried remedy
    /// that bandages (excluding plain rags and byproduct-leaving mod items).
    fn bandage_choice(&self) -> Option<(Item, &'a UseAction)> {
        if self.count(Item::Bandage) > 0 {
            return self
                .bandage_use(Item::Bandage)
                .map(|action| (Item::Bandage, action));
        }
        if !self.allows_remedy_bandages() {
            return None;
        }
        let level = self.skill("firstaid");
        self.instances()
            .filter(|it| it.position.is_none() && !it.equipped && it.kind != Item::Bandage)
            .filter_map(|it| {
                let action = self.bandage_use(it.kind)?;
                let UseRule::Heal(heal) = &action.rule else {
                    return None;
                };
                let score = (
                    heal.bandage.at(level),
                    heal.bleed.ppm,
                    std::cmp::Reverse(self.item_id(it.kind)),
                );
                Some((score, it.kind, action))
            })
            .max_by_key(|&(score, _, _)| score)
            .map(|(_, kind, action)| (kind, action))
    }

    /// The `heal` action of the selected bandage (or `Item::Bandage` when empty).
    pub fn bandage_action(&self) -> Option<&'a UseAction> {
        self.bandage_choice()
            .map(|(_, action)| action)
            .or_else(|| self.bandage_use(Item::Bandage))
    }

    fn is_disinfectant_heal(heal: &Heal) -> bool {
        heal.disinfect.any() || heal.bite.ppm > 0
    }

    /// True if `rule` is a `UseRule::Heal` action that disinfects or cleans bites.
    pub fn remedy_disinfects(&self, rule: &UseRule) -> bool {
        matches!(rule, UseRule::Heal(heal) if Self::is_disinfectant_heal(heal))
    }

    fn disinfectant_use(&self, kind: Item) -> Option<(usize, &'a UseAction)> {
        let def = self.item_definition(kind)?;
        if def.flags.contains("CANT_HEAL_EVERYONE")
            || def.tool_capacity > 0
            || !def.tool_cells.is_empty()
        {
            return None;
        }
        self.uses_of(kind)?.values().enumerate().find(
            |(_, a)| matches!(&a.rule, UseRule::Heal(heal) if Self::is_disinfectant_heal(heal)),
        )
    }

    fn carried_disinfectants(&self) -> Vec<(u64, usize, Item, &'a UseAction, u32)> {
        let mut found = Vec::new();
        for it in self.instances() {
            if it.position.is_some() {
                continue;
            }
            if let Some((slot, action)) = self.disinfectant_use(it.kind) {
                let charges = u32::from(self.pack_charges(it.id).unwrap_or(it.count));
                if charges > 0 {
                    found.push((it.id, slot, it.kind, action, charges));
                }
            }
            if let Some(liquid) = self.contents(it.id) {
                if liquid.charges > 0 {
                    if let Some((slot, action)) = self.disinfectant_use(liquid.kind) {
                        found.push((
                            it.id,
                            LIQUID_SLOT + slot,
                            liquid.kind,
                            action,
                            u32::from(liquid.charges),
                        ));
                    }
                }
            }
        }
        found
    }

    /// Total carried disinfectant doses usable from the wound treatment menu
    /// (both solid packs and liquids inside carried vessels). Gated on
    /// `ITEMS_RECIPE_LEARNING` so `0.209.0` keeps legacy behavior.
    pub fn disinfectant_count(&self) -> u32 {
        if !self.allows_remedy_bandages() {
            return 0;
        }
        self.carried_disinfectants()
            .into_iter()
            .fold(0_u32, |total, (_, _, _, _, charges)| {
                total.saturating_add(charges)
            })
    }

    /// Select the strongest carried disinfectant `(item_id, slot, kind, action)`
    /// for wound treatment (`LIQUID_SLOT + slot` for liquids in a carried
    /// vessel), ranked deterministically by bite cure chance, disinfect power,
    /// item id, and physical instance id.
    pub fn disinfectant_choice(&self) -> Option<(u64, usize, Item, &'a UseAction)> {
        if !self.allows_remedy_bandages() {
            return None;
        }
        let level = self.skill("firstaid");
        self.carried_disinfectants()
            .into_iter()
            .filter_map(|(id, slot, kind, action, _)| {
                let UseRule::Heal(heal) = &action.rule else {
                    return None;
                };
                let score = (
                    heal.bite.ppm,
                    heal.disinfect.at(level),
                    std::cmp::Reverse(self.item_id(kind)),
                    std::cmp::Reverse(id),
                );
                Some((score, id, slot, kind, action))
            })
            .max_by_key(|&(score, ..)| score)
            .map(|(_, id, slot, kind, action)| (id, slot, kind, action))
    }

    /// Carried `UseRule::Heal` action directly attached to item `id` (solid
    /// remedy or liquid inside carried vessel `id`) when `id` is not edible.
    /// Gated on `ITEMS_RECIPE_LEARNING` so `0.209.0` keeps legacy `!` behavior.
    pub fn carried_remedy_use(&self, id: u64) -> Option<(usize, Item, &'a UseAction)> {
        if !self.allows_remedy_bandages() || self.food(id).is_some() {
            return None;
        }
        self.carried_heal_use(id)
    }

    /// NPC treatment checks the heal actor even on edible items.
    pub(in crate::world) fn carried_heal_use(
        &self,
        id: u64,
    ) -> Option<(usize, Item, &'a UseAction)> {
        let it = self.instance(id)?;
        if it.position.is_some() {
            return None;
        }
        let own = self
            .uses_of(it.kind)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(slot, (_, action))| (slot, it.kind, action));
        let liquid = self.contents(id).into_iter().flat_map(|c| {
            self.uses_of(c.kind)
                .into_iter()
                .flatten()
                .enumerate()
                .map(move |(slot, (_, action))| (LIQUID_SLOT + slot, c.kind, action))
        });
        own.chain(liquid)
            .find(|&(_, _, action)| matches!(action.rule, UseRule::Heal(_)))
    }

    /// Why a carried remedy `(id, slot)` cannot be applied right now, if any.
    pub fn carried_remedy_denial(&self, id: u64, slot: usize) -> Option<UseDenial> {
        let (kind, action) = self.use_action(id, slot)?;
        self.remedy_denial(id, kind, action).err()
    }

    /// Elapsed move cost to apply a `UseRule::Heal` item of type `kind`.
    pub fn remedy_elapsed_cost(&self, kind: Item, action: &UseAction) -> Option<u32> {
        let UseRule::Heal(rule) = &action.rule else {
            return None;
        };
        let def = self.item_definition(kind)?;
        let extra = if def.kind == "COMESTIBLE" {
            MEDICINE_MOVES
        } else {
            0
        };
        Some(self.elapsed_cost(rule.moves.saturating_add(extra)))
    }

    /// Immediate HP a `UseRule::Heal` remedy restores on `part` at the
    /// survivor's current first-aid skill.
    pub fn remedy_healing(&self, action: &UseAction, part: BodyPart) -> u16 {
        let UseRule::Heal(rule) = &action.rule else {
            return 0;
        };
        let Some(state) = self.injuries.as_ref().map(|h| h.part(part)) else {
            return 0;
        };
        if state.hp == 0 {
            return 0;
        }
        let level = self.skill("firstaid");
        let value = match part.main() {
            BodyPart::Head => rule.head,
            BodyPart::Torso => rule.torso,
            _ => rule.limb,
        }
        .at(level);
        if value <= 0 {
            return 0;
        }
        let gain = value.min(i32::from(u16::MAX)) as u16;
        state.max_hp.saturating_sub(state.hp).min(gain)
    }

    /// The integrated tools: one row for each action of the fake item of an
    /// installed bionic with BIONIC_TOOLS. BN takes no power for them,
    /// because the spawned tool has no charges of its own.
    pub(in crate::world) fn remedy_implants(&self) -> Vec<(Item, &'a UseAction)> {
        let data = self.map.catalog();
        let mut tools = Vec::new();
        for (bionic, _) in self.installed_bionics() {
            if !bionic.flags.contains("BIONIC_TOOLS") {
                continue;
            }
            let Some(kind) = bionic
                .fake_item
                .as_deref()
                .and_then(|id| data.item_kind(id))
            else {
                continue;
            };
            let uses = self.uses_of(kind).into_iter().flatten();
            tools.extend(
                uses.filter(|(_, a)| matches!(a.rule, UseRule::Cauterize(_)))
                    .map(|(_, a)| (kind, a)),
            );
        }
        tools
    }

    /// The numbers that a resumed game of these rules must find again.
    pub(in crate::world) fn record_treatment_rules(&self, hash: &mut Fingerprint) -> Result<()> {
        let data = self.map.catalog();
        // Data that keeps BN's numbers adds nothing, so a game without any
        // of these things keeps the fingerprint of its item rules.
        if *data.dressing_rules() != DressingRules::default() {
            hash.record(&("BN treatment", data.dressing_rules()))?;
        }
        for def in data.item_definitions() {
            if let Some(splint) = def.splint {
                hash.record(&("splint", &def.id, splint))?;
            }
            for action in def.uses.values() {
                if matches!(action.rule, UseRule::Cauterize(_)) {
                    hash.record(&(&def.id, &action.rule, def.charges_per_use, &def.tool_cells))?;
                }
            }
        }
        for m in data.mutations() {
            let values = &m.traits.values;
            if values.mending_modifier != 0. || values.pain_gain != 0. {
                hash.record(&(&m.id, values.mending_modifier, values.pain_gain))?;
            }
        }
        for b in data.bionics().filter(|b| b.flags.contains("BIONIC_TOOLS")) {
            hash.record(&(&b.id, &b.fake_item))?;
        }
        for (id, tools) in data.furniture_pseudo_tools() {
            hash.record(&(id, tools))?;
        }
        Ok(())
    }

    /// The type and the action of one row of the use menu. Slots from 32 on
    /// are those of the liquid in the item; item 0 stands for the implants.
    pub fn use_action(&self, id: u64, slot: usize) -> Option<(Item, &'a UseAction)> {
        if id == 0 {
            return self.remedy_implants().into_iter().nth(slot);
        }
        let (kind, slot) = if slot < LIQUID_SLOT {
            (self.instance(id)?.kind, slot)
        } else {
            (self.contents(id)?.kind, slot - LIQUID_SLOT)
        };
        Some((kind, self.uses_of(kind)?.values().nth(slot)?))
    }

    /// Why a remedy cannot be used now. It throws no dice.
    pub(in crate::world) fn remedy_denial(
        &self,
        id: u64,
        kind: Item,
        action: &UseAction,
    ) -> Result<(), UseDenial> {
        let def = self.item_definition(kind).ok_or(UseDenial::NoPartHelped)?;
        match &action.rule {
            UseRule::Heal(_) => {
                if let Some(denial) = self.dressing_refusal() {
                    return Err(denial);
                }
                if def.flags.contains("CANT_HEAL_EVERYONE") {
                    return Err(UseDenial::Incompatible);
                }
                let powered = def.tool_capacity > 0 || !def.tool_cells.is_empty();
                if powered && self.power(id).map_or(0, |p| p.1) < def.charges_per_use {
                    return Err(UseDenial::NeedsCharges(def.charges_per_use));
                }
                if self.remedy_parts(&action.rule).is_empty() {
                    return Err(UseDenial::NoPartHelped);
                }
            }
            UseRule::Cauterize(rule) => {
                let needed = def.charges_per_use;
                let held = if id == 0 {
                    u32::try_from(self.bionic_power_j() / 1000).unwrap_or(u32::MAX)
                } else {
                    self.power(id).map_or(0, |p| p.1)
                };
                if needed > 0 && held < needed {
                    return Err(UseDenial::NeedsCharges(needed));
                }
                self.may_cauterize(action, *rule)?;
            }
            _ => return Err(UseDenial::NoPartHelped),
        }
        Ok(())
    }

    fn may_cauterize(&self, action: &UseAction, rule: Cauterize) -> Result<(), UseDenial> {
        if self.remedy_parts(&action.rule).is_empty() {
            return Err(UseDenial::NoWound);
        }
        if self.is_riding() {
            return Err(UseDenial::Mounted);
        }
        if rule.flame && !self.clone().take_fire(FLAME) {
            return Err(UseDenial::NoFire);
        }
        if self.oxygen().is_some() {
            return Err(UseDenial::Underwater);
        }
        Ok(())
    }

    /// Perform a `heal` or `cauterize` row on a copy of the world.
    pub(in crate::world) fn use_remedy(
        &mut self,
        id: u64,
        slot: usize,
        part: Option<BodyPart>,
    ) -> Result<UseReport> {
        let (kind, action) = self
            .use_action(id, slot)
            .context("the item has no such action")?;
        if let Err(denial) = self.remedy_denial(id, kind, action) {
            bail!("the item cannot be used now: {denial:?}");
        }
        let part = part
            .or_else(|| self.remedy_choice(&action.rule))
            .context("no part to treat")?;
        ensure!(
            self.remedy_parts(&action.rule).contains(&part),
            "that part needs no such remedy"
        );
        let def = self.item_definition(kind).context("unknown item")?;
        let mut next = self.clone();
        next.clear_action_feedback();
        let (care, moves, time) = match &action.rule {
            UseRule::Heal(rule) => {
                // Tool charges leave first: a battery gives nothing to a
                // survivor whom the remedy has killed.
                let powered = def.tool_capacity > 0 || !def.tool_cells.is_empty();
                if powered && slot < LIQUID_SLOT {
                    let (holder, _) = next.power(id).context("no charges")?;
                    ensure!(next.drain(holder, def.charges_per_use), "no charges");
                }
                let care = next.apply_heal(rule, part);
                if let Some(leaves) = &rule.leaves {
                    next.leave_behind(leaves, id)?;
                }
                if slot >= LIQUID_SLOT {
                    next.remove_liquid_portions(id, 1);
                } else if !powered {
                    next.consume_material(id, 1);
                }
                let extra = if def.kind == "COMESTIBLE" {
                    MEDICINE_MOVES
                } else {
                    0
                };
                let moves = rule.moves.saturating_add(extra);
                (care, moves, next.elapsed_cost(moves))
            }
            UseRule::Cauterize(rule) => {
                // As above: the burn can kill, so the fuel leaves first.
                if rule.flame {
                    ensure!(next.take_fire(FLAME), "no fire");
                } else if id != 0 {
                    if let Some((holder, held)) = next.power(id) {
                        let cost = rule.cost.unwrap_or(def.charges_per_use).min(held);
                        if cost > 0 {
                            ensure!(next.drain(holder, cost), "no charges");
                        }
                    }
                }
                let care = next.burn(part);
                // The rest of the turn is the whole price.
                let turn = u64::from(MOVES_PER_TURN);
                let rest = turn - next.elapsed_moves % turn;
                (care, 0, rest as u32)
            }
            _ => bail!("no rule for {}", action.action),
        };
        next.healed = care.gained;
        if next.hp > 0 {
            next.work_on(time)?;
        }
        let after = next.instance(id).map_or(kind, |it| it.kind);
        *self = next;
        Ok(UseReport {
            before: kind,
            after,
            moves,
            care: Some(care),
        })
    }
}

/// The first slot of the actions of a liquid.
pub(crate) const LIQUID_SLOT: usize = 32;

pub(super) fn part_words(part: BodyPart) -> (&'static str, &'static str) {
    match part.main() {
        BodyPart::Head => ("머리", "head"),
        BodyPart::ArmL => ("왼팔", "left arm"),
        BodyPart::ArmR => ("오른팔", "right arm"),
        BodyPart::LegL => ("왼다리", "left leg"),
        BodyPart::LegR => ("오른다리", "right leg"),
        _ => ("상체", "torso"),
    }
}

/// The furniture tool and part that a pick names, on a square in reach that
/// BN examines with `use_furn_fake_item`.
impl<'a> World<'a> {
    fn furniture_cauterizers(&self, at: Point) -> Vec<(Item, &'a UseAction)> {
        let beside = at.x.abs_diff(self.player.x) <= 1 && at.y.abs_diff(self.player.y) <= 1;
        let furniture = self.map.at(at).and_then(|cell| cell.furniture);
        let Some(furniture) =
            furniture.filter(|f| beside && f.site.examine.as_deref() == Some("use_furn_fake_item"))
        else {
            return Vec::new();
        };
        let data = self.map.catalog();
        furniture
            .site
            .pseudo_tools
            .iter()
            .filter_map(|id| data.item_kind(id))
            .filter_map(|kind| {
                let mut uses = self.uses_of(kind)?.values();
                Some((
                    kind,
                    uses.find(|a| matches!(a.rule, UseRule::Cauterize(_)))?,
                ))
            })
            .collect()
    }

    /// The charges of a furniture tool are the whole kJ of its grid.
    fn furniture_denial(&self, at: Point, kind: Item, action: &UseAction) -> Result<(), UseDenial> {
        let UseRule::Cauterize(rule) = action.rule else {
            return Err(UseDenial::NoPartHelped);
        };
        let needed = self.item_definition(kind).map_or(0, |d| d.charges_per_use);
        let stored = self.grid_at(at).map_or(0, |g| g.available_kj());
        if u64::from(needed) > stored {
            return Err(UseDenial::NeedsCharges(needed));
        }
        self.may_cauterize(action, rule)
    }

    fn cauterize_order(
        &self,
        order: &Order,
    ) -> Result<(Point, Item, &'a UseAction, Option<BodyPart>), Words> {
        let gone = || {
            Words::new(
                "지질 도구가 없습니다.",
                "There is nothing to cauterize with.",
            )
        };
        let (Worker::Survivor, Target::Square(at)) = (order.worker, &order.target) else {
            return Err(gone());
        };
        let (tool, part) = order.pick.split_once('/').ok_or_else(gone)?;
        let (kind, action) = self
            .furniture_cauterizers(*at)
            .into_iter()
            .find(|&(kind, _)| self.item_id(kind) == tool)
            .ok_or_else(gone)?;
        Ok((*at, kind, action, BodyPart::from_id(part)))
    }
}

fn refusal(denial: UseDenial) -> Words {
    match denial {
        UseDenial::NeedsCharges(_) => Words::new(
            "전력망의 전력이 부족합니다.",
            "The grid holds too little power.",
        ),
        UseDenial::NoFire => Words::new("불이 필요합니다.", "You need a source of flame."),
        UseDenial::Mounted => Words::new(
            "탑승 중에는 소작을 시도할 수 없습니다.",
            "You cannot cauterize while mounted.",
        ),
        UseDenial::Underwater => Words::new(
            "수중에서는 할 수 없습니다.",
            "You can't do that while underwater.",
        ),
        _ => Words::new(
            "출혈이나 물린 상처가 없습니다.",
            "You are not bleeding or bitten.",
        ),
    }
}

/// `iexamine::use_furn_fake_item` for a tool that cauterizes.
pub(in crate::world) const CAUTERIZE_AT: Job = Job {
    id: "cauterize_at",
    wave: gates::SM_TREATMENT,
    name: ("지지기", "Cauterize"),
    // BN sets the moves of the turn to zero and starts no activity, so the
    // pain of the burn itself cannot end it.
    interruption: Interruption::Ignore,
    choices: |world, worker, target| {
        let (Worker::Survivor, Target::Square(at)) = (worker, target) else {
            return Vec::new();
        };
        let mut choices = Vec::new();
        for (kind, action) in world.furniture_cauterizers(*at) {
            let tool = world.item_id(kind);
            let name = world.item_definition(kind).map_or(tool, |d| &d.name);
            let parts = world.remedy_parts(&action.rule);
            if parts.is_empty() {
                choices.push(Choice {
                    pick: format!("{tool}/"),
                    label: Some(Words::new(name, name)),
                    ask: Ask::Nothing,
                });
            }
            for part in parts {
                let (ko, en) = part_words(part);
                choices.push(Choice {
                    pick: format!("{tool}/{}", part.id()),
                    label: Some(Words::new(
                        format!("{ko} ({name})"),
                        format!("{en} ({name})"),
                    )),
                    ask: Ask::Nothing,
                });
            }
        }
        choices
    },
    plan: |world, order| {
        let (at, kind, action, part) = world.cauterize_order(order)?;
        world.furniture_denial(at, kind, action).map_err(refusal)?;
        if !part.is_some_and(|p| world.remedy_parts(&action.rule).contains(&p)) {
            return Err(refusal(UseDenial::NoWound));
        }
        let turn = u64::from(MOVES_PER_TURN);
        Ok(Plan {
            moves: (turn - world.elapsed_moves % turn) as u32,
            note: None,
        })
    },
    start: |world, work| {
        let (at, kind, action, part) = world.cauterize_order(&work.order)?;
        let part = part.context("no part to cauterize")?;
        let UseRule::Cauterize(rule) = action.rule else {
            bail!("no cauterization");
        };
        if rule.flame {
            ensure!(world.take_fire(FLAME), "no fire");
        } else {
            let used = world.item_definition(kind).map_or(0, |d| d.charges_per_use);
            let cost = rule.cost.unwrap_or(used);
            let stored = world.grid_at(at).map_or(0, |g| g.available_kj());
            let cost = u64::from(cost).min(stored);
            if cost > 0 {
                world.draw_at(at, cost as u32);
            }
        }
        world.burn(part);
        Ok(())
    },
    pace: |_, _| Pace::Fixed(100),
    check: |world, work| {
        let order = &work.order;
        ensure!(work.notes.is_null(), "unexpected notes of {}", work.job);
        ensure!(
            matches!(order.target, Target::Square(_))
                && order.answer == Answer::None
                && (1..=MOVES_PER_TURN).contains(&work.total),
            "impossible cauterization"
        );
        let (tool, part) = order.pick.split_once('/').context("no tool and part")?;
        let burns = world.map.catalog().item_kind(tool).is_some_and(|kind| {
            let mut uses = world.uses_of(kind).into_iter().flatten();
            uses.any(|(_, a)| matches!(a.rule, UseRule::Cauterize(_)))
        });
        ensure!(
            burns && BodyPart::from_id(part).is_some_and(|p| p.main() == p),
            "impossible choice of cauterization"
        );
        Ok(())
    },
    ..Job::PLAIN
};

#[cfg(test)]
mod tests;
