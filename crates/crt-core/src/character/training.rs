//! SkillLevel::train and the morale/fatigue curve from character_effects.cpp.
//! Practice has a separate random stream so studying cannot reroll a hit.
mod growth;
mod ledger;
mod play;
mod rust;
mod taste;
pub use growth::{GrowableStat, StatGrowth, DEFAULT_XP_COEFF};
pub(crate) use ledger::{Ledger, MoodRules};
pub use ledger::{MoraleGain, MoraleSource, MoraleSubject};
pub(crate) use play::PetPlayMorale;
pub(crate) use rust::Rust;
pub use rust::{rust_rate, SkillRust};
pub(crate) use taste::FungicideMorale;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Attributes, CharacterProfile, Points};
use crate::{random::Random, Survivor};

pub(super) const MAX_LEVEL: u8 = 10;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub skills: BTreeMap<String, u8>,
    pub practice: BTreeMap<String, u32>,
    /// Original BN peak for skills that still earn the rust recovery bonus.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub recovery: BTreeMap<String, u8>,
    /// Optional BN `SKILL_RUST` mode. Omitted when off (the default).
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) rust_mode: Option<SkillRust>,
    /// The player changed SKILL_RUST during the game, so the skills may show
    /// the losses of a mode that is over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) rust_changed: bool,
    /// The turn of the last practice of each skill, while skills rust.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    practiced: BTreeMap<String, u64>,
    /// BN's per-skill switch applies to practice, including spell study.
    /// A teacher can still grant exercise directly via SkillLevel::train.
    #[serde(
        default,
        deserialize_with = "Training::read_disabled",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub(crate) disabled_training: BTreeSet<String>,
    pub experience: u64,
    pub focus: u16,
    pub morale: i16,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) fungicide_morale: Option<FungicideMorale>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) pet_play_morale: Option<PetPlayMorale>,
    /// Every reason for the mood from wave 2 on. The two fields above then
    /// stay empty and `morale` holds only what has no entry of its own.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) ledger: Option<Ledger>,
    /// Derived from the campaign revision when the snapshot is restored.
    #[serde(skip)]
    pub(crate) temper_morale: bool,
    /// Player gender from the starting character profile. Never serialized.
    #[serde(skip)]
    pub(crate) female: bool,
    #[cfg(feature = "lua")]
    #[serde(skip)]
    pub(crate) damaged_soul: bool,
    pub(crate) stats: Attributes,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) stat_growth: Option<StatGrowth>,
    traits: BTreeSet<String>,
    rolls: Random,
    next_decay: u8,
    /// Levels gained by practice during the last action, for its messages.
    #[serde(skip)]
    pub(crate) gains: Vec<SkillGain>,
}

/// The mutation flags PRED2, PRED3 and PRED4.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Predator {
    pub two: bool,
    pub three: bool,
    pub four: bool,
}

/// A level that practice has just given.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkillGain {
    pub skill: String,
    pub level: u8,
    /// The level is above what the practice could teach.
    pub trivial: bool,
}

/// BN marks these with `combat_skill`. PACIFIST and the PRED flags ask.
fn combat_skill(id: &str) -> bool {
    matches!(
        id,
        "melee"
            | "unarmed"
            | "bashing"
            | "cutting"
            | "stabbing"
            | "gun"
            | "pistol"
            | "rifle"
            | "archery"
            | "shotgun"
            | "smg"
            | "throw"
            | "launcher"
    )
}

/// The normal valley start uses its existing starter pile. Choosing a BN
/// profession instead materializes all the items from its resolved profile.
impl CharacterProfile {
    pub fn valley(survivor: Survivor, day: u16) -> Self {
        let stats = Attributes {
            strength: survivor.strength,
            dexterity: survivor.dexterity,
            ..Attributes::default()
        };
        Self {
            scenario: "evacuee".into(),
            profession: "unemployed".into(),
            title: "Survivor".into(),
            female: false,
            age: 25,
            cash: 0,
            start_day: day,
            location: "shelter".into(),
            stats,
            skills: BTreeMap::from([("melee".into(), survivor.melee)]),
            traits: BTreeSet::new(),
            items: Vec::new(),
            known_books: BTreeSet::new(),
            points: Points {
                stats: 0,
                traits: 0,
                skills: 0,
            },
        }
    }
}

/// BN imposes an upper bound on focus as the character gets tired.
pub fn fatigue_cap(fatigue: i32) -> u16 {
    match fatigue {
        1000.. => 20,
        575.. => 40,
        383.. => 60,
        191.. => 80,
        _ => 0,
    }
}

pub fn equilibrium(morale: i32, fatigue: i32) -> u16 {
    let mut target = 100;
    let mut left = morale.max(-99);
    let mut multiplier = 1;
    while left > 50 * multiplier && target < 400 {
        left -= 50 * multiplier;
        multiplier *= 2;
        target += 50;
    }
    let value = (target + left / multiplier).clamp(1, 400) as u16;
    let cap = fatigue_cap(fatigue);
    if cap == 0 {
        value
    } else {
        value.min(cap)
    }
}

impl Training {
    /// The record of another body in the same game. It has learned these
    /// levels and nothing else.
    pub(crate) fn for_body(
        &self,
        skills: BTreeMap<String, u8>,
        strength: u8,
        dexterity: u8,
    ) -> Self {
        let mut next = self.clone();
        next.skills = skills;
        next.practice.clear();
        next.recovery.clear();
        next.practiced.clear();
        next.experience = 0;
        next.focus = 100;
        next.morale = 0;
        next.fungicide_morale = None;
        next.pet_play_morale = None;
        next.ledger = next.ledger.map(|_| Default::default());
        next.stats.strength = strength;
        next.stats.dexterity = dexterity;
        next.stat_growth = None;
        next.traits.clear();
        next.next_decay = 10;
        next.gains.clear();
        next
    }

    pub fn new(profile: &CharacterProfile, seed: u64) -> Self {
        let mut state = Self {
            skills: profile.skills.clone(),
            practice: BTreeMap::new(),
            recovery: BTreeMap::new(),
            rust_mode: None,
            rust_changed: false,
            practiced: BTreeMap::new(),
            disabled_training: BTreeSet::new(),
            stats: profile.stats,
            stat_growth: None,
            traits: profile.traits.clone(),
            experience: 0,
            focus: 100,
            morale: 0,
            fungicide_morale: None,
            pet_play_morale: None,
            ledger: None,
            temper_morale: false,
            female: profile.female,
            #[cfg(feature = "lua")]
            damaged_soul: false,
            rolls: Random(seed ^ 0x6c65_6172_6e69_6e67),
            next_decay: 10,
            gains: Vec::new(),
        };
        for level in state.skills.values_mut() {
            *level = (*level).min(MAX_LEVEL);
        }
        state.morale = state.baseline();
        state
    }

    /// The levels that practice gave during the last action.
    pub fn skill_gains(&self) -> &[SkillGain] {
        &self.gains
    }

    /// One number of practice. Both ends are included.
    pub(crate) fn roll(&mut self, lo: u32, hi: u32) -> u32 {
        lo + self.rolls.below(u64::from(hi - lo + 1)) as u32
    }

    pub fn level(&self, id: &str) -> u8 {
        self.skills.get(id).copied().unwrap_or_default()
    }

    /// Older saves omit the list. Reject duplicates instead of letting a
    /// set silently merge two entries in a checkpoint.
    pub(crate) fn read_disabled<'de, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<BTreeSet<String>, D::Error> {
        let ids = Vec::<String>::deserialize(input)?;
        if !(1..=4096).contains(&ids.len()) || !ids.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(serde::de::Error::custom("invalid disabled skill list"));
        }
        Ok(ids.into_iter().collect())
    }

    /// The switch is independent of rank, focus and the current activity's cap.
    pub fn is_training(&self, skill: &str) -> bool {
        !self.disabled_training.contains(skill)
    }

    pub(crate) fn recovery_target(&self, id: &str) -> u8 {
        self.recovery.get(id).copied().unwrap_or(0)
    }

    // BN SkillLevel::train applies this after focus, trait penalties and
    // the practice cap. Direct instruction bypasses focus but uses it too.
    fn award(amount: u32, level: u8, peak: u8) -> u32 {
        if level < peak {
            amount.saturating_mul(2)
        } else {
            amount
        }
    }

    pub(crate) fn lesson_award(level: u8, peak: u8) -> u32 {
        Self::award(100 * (u32::from(level) + 1), level, peak)
    }

    pub(crate) fn update_recovery(&mut self, skill: &str) {
        if self
            .recovery
            .get(skill)
            .is_some_and(|&peak| self.level(skill) >= peak)
        {
            self.recovery.remove(skill);
        }
    }

    pub fn required(&self, id: &str) -> u32 {
        100 * (u32::from(self.level(id)) + 1).pow(2)
    }

    pub fn has_trait(&self, id: &str) -> bool {
        self.traits.contains(id)
    }

    pub fn traits(&self) -> impl Iterator<Item = &str> + '_ {
        self.traits.iter().map(String::as_str)
    }

    /// The ledger has entries for both traits instead.
    fn baseline(&self) -> i16 {
        if self.ledger.is_some() {
            return 0;
        }
        9 * (i16::from(self.has_trait("OPTIMISTIC")) - i16::from(self.has_trait("BADTEMPER")))
    }

    pub fn effective_focus(&self) -> u16 {
        self.focus_with_bonus(0)
    }

    pub(crate) fn focus_with_bonus(&self, bonus: i16) -> u16 {
        let learner =
            i32::from(self.has_trait("FASTLEARNER")) - i32::from(self.has_trait("SLOWLEARNER"));
        (i32::from(self.focus)
            + i32::from(bonus)
            + 15 * learner
            + (i32::from(self.stats.intelligence) - 8) * 5)
            .max(0) as u16
    }

    /// Permanent effects have their own lifetime and do not distort the
    /// decay of ordinary morale while they are active.
    pub fn effective_morale(&self) -> i16 {
        if let Some(ledger) = &self.ledger {
            return self.ledger_level(ledger);
        }
        #[cfg(feature = "lua")]
        if self.damaged_soul {
            return self.morale_with_taste().saturating_sub(20);
        }
        self.morale_with_taste()
    }
    pub fn adjust_morale(&mut self, amount: i16) {
        self.morale = self.morale.saturating_add(amount).clamp(-200, 400);
    }

    pub(crate) fn minute(&mut self, fatigue: i32, pain: u16) {
        let penalty = if self.has_trait("CENOBITE") {
            0
        } else {
            i32::from(pain)
        };
        let target = equilibrium(i32::from(self.effective_morale()) - penalty, fatigue);
        let gap = i32::from(target) - i32::from(self.focus);
        if gap != 0 {
            let magnitude = gap.unsigned_abs();
            let roll = self.rolls.below(100) < u64::from(magnitude % 100);
            self.focus = (i32::from(self.focus)
                + gap.signum() * (magnitude as i32 / 10 + i32::from(roll)))
            .clamp(1, 400) as u16;
        }
        self.next_decay -= 1;
        if self.next_decay == 0 {
            self.morale += (self.baseline() - self.morale).signum();
            self.next_decay = 10;
        }
    }

    /// One award can grant one level. BN resets the exercise counter on
    /// level-up, without carrying leftover exercise into the next level.
    pub fn gain(&mut self, skill: &str, amount: u32, cap: u8) -> u32 {
        self.gain_as(skill, amount, cap, None)
    }

    /// `predator` is given by the rules of combat practice, which also follow
    /// BN for the PRED flags and for the SAVANT choice of an unknown skill.
    pub(crate) fn gain_as(
        &mut self,
        skill: &str,
        amount: u32,
        cap: u8,
        predator: Option<Predator>,
    ) -> u32 {
        self.gain_with_focus(skill, amount, cap, predator, self.effective_focus())
    }

    pub(crate) fn gain_with_focus(
        &mut self,
        skill: &str,
        amount: u32,
        cap: u8,
        predator: Option<Predator>,
        focus: u16,
    ) -> u32 {
        let level = self.level(skill);
        if level >= MAX_LEVEL
            || level > cap
            || amount == 0
            || skill.is_empty()
            || skill.len() > 128
            || !self.is_training(skill)
        {
            return 0;
        }
        let scaled = u64::from(amount) * u64::from(focus);
        let mut earned = (scaled / 100 + u64::from(self.rolls.below(100) < scaled % 100))
            .min(u64::from(u32::MAX)) as u32;
        if self.has_trait("PACIFIST") && combat_skill(skill) && self.rolls.below(3) != 0 {
            return 0;
        }
        let hunter = predator.unwrap_or_default();
        if combat_skill(skill) {
            if hunter.two && self.rolls.below(3) == 0 {
                earned = earned.saturating_mul(2);
            }
            if hunter.three {
                earned = earned.saturating_mul(2);
            }
            if hunter.four {
                earned = earned.saturating_mul(3);
            }
        }
        if self.has_trait("SAVANT") {
            // BN enters the practiced skill before it picks the best one.
            let unknown = (predator.is_some() && !self.skills.contains_key(skill)).then_some(0);
            let skill_name = skill.to_owned();
            let best = self
                .skills
                .iter()
                .map(|(id, level)| (id, *level))
                .chain(unknown.iter().map(|&level| (&skill_name, level)))
                .min_by_key(|&(id, level)| (std::cmp::Reverse(level), id));
            if best.is_some_and(|(id, _)| id != skill) {
                earned /= 2;
            }
        }
        if earned == 0 {
            return 0;
        }
        let earned = Self::award(earned, level, self.recovery_target(skill));
        self.experience = self.experience.saturating_add(u64::from(earned));
        self.apply_exercise(skill, earned);
        // PRED4 spares the fraction of a combat lesson.
        let extra = self.rolls.below(100) < u64::from(self.focus % 100);
        let spared = hunter.four && combat_skill(skill);
        let drain = self.focus / 100 + u16::from(extra && !spared);
        self.focus = self.focus.saturating_sub(drain).max(1);
        earned
    }

    /// Apply one already-priced award. SkillLevel::train discards any
    /// excess exercise when this award crosses the next rank threshold.
    pub(crate) fn apply_exercise(&mut self, skill: &str, earned: u32) {
        let needed = self.required(skill);
        let progress = self.practice.entry(skill.to_owned()).or_default();
        *progress = progress.saturating_add(earned);
        let rank = self.skills.entry(skill.to_owned()).or_default();
        if *progress >= needed {
            *rank += 1;
            *progress = 0;
            self.update_recovery(skill);
        }
    }

    pub(crate) fn validate(&self, initial: &Self) -> Result<()> {
        self.validate_training(initial, None)
    }

    /// Imported saves retain their original flags. Only a new scenario can
    /// change training, and each changed ID must be a real selectable skill.
    pub(crate) fn validate_training(
        &self,
        initial: &Self,
        scenario: Option<&crate::Catalog>,
    ) -> Result<()> {
        if self.disabled_training != initial.disabled_training {
            let data = scenario.context("unexpected change to disabled skills")?;
            let available = data.character_catalog()?;
            ensure!(
                self.disabled_training
                    .iter()
                    .all(|id| available.skills.contains_key(id)),
                "invalid training selection"
            );
        }
        ensure!(
            !matches!(self.rust_mode, Some(SkillRust::Off)),
            "invalid skill rust mode"
        );
        let rusts = self.rust_mode.is_some() || self.rust_changed;
        ensure!(
            (rusts || self.practiced.is_empty())
                && self.practiced.len() <= 4096
                && self.practiced.keys().all(|id| self.skills.contains_key(id)),
            "invalid practice times"
        );
        let drops = self.rust_changed || self.rust_mode.is_some_and(SkillRust::drops_levels);
        // Promotions are irreversible unless optional skill rust drops levels.
        // A rusted skill records its peak in `recovery` for 2x recovery XP.
        ensure!(
            self.recovery.iter().all(|(id, &peak)| {
                (drops || initial.recovery.get(id) == Some(&peak))
                    && self.skills.contains_key(id)
                    && self.level(id) < peak
                    && peak <= 10
            }) && initial.recovery.iter().all(|(id, &peak)| {
                self.level(id) >= peak || self.recovery.get(id).is_some_and(|&p| p >= peak)
            }),
            "invalid skill recovery target"
        );
        ensure!(self.valid_ledger(initial), "invalid morale ledger");
        if let Some(growth) = &self.stat_growth {
            growth.validate()?;
        }
        ensure!(
            self.stats == initial.stats
                && self.traits == initial.traits
                && (1..=400).contains(&self.focus)
                && (-200..=400).contains(&self.morale)
                && (1..=10).contains(&self.next_decay)
                && self.skills.len() <= 4096
                && self.experience >= initial.experience
                && (rusts
                    || initial.practice.iter().all(|(id, xp)| {
                        self.level(id) > initial.level(id)
                            || self.practice.get(id).is_some_and(|n| n >= xp)
                    }))
                && (drops
                    || initial.skills.iter().all(|(id, &level)| {
                        self.level(id) >= level && self.skills.contains_key(id)
                    }))
                && self
                    .skills
                    .iter()
                    .all(|(id, &level)| !id.is_empty() && id.len() <= 128 && level <= MAX_LEVEL)
                && self
                    .practice
                    .iter()
                    .all(|(id, &xp)| self.skills.contains_key(id) && xp < self.required(id)),
            "invalid saved skill or focus"
        );
        if !rusts {
            let mut minimum = 0u64;
            for (id, &level) in &self.skills {
                for earned in initial.level(id)..level {
                    minimum += 100 * (1 + u64::from(earned)).pow(2);
                }
                minimum += u64::from(self.practice.get(id).copied().unwrap_or(0));
            }
            ensure!(minimum <= self.experience, "unearned skill levels");
        }
        Ok(())
    }
}
