//! Optional skill rust from BN `src/character.cpp` (`rust_rate`,
//! `do_skill_rust`) and `src/options.cpp` (`SKILL_RUST`, default `"off"`).

use serde::{Deserialize, Serialize};

use super::Training;

/// BN's `SKILL_RUST` option values. Defaults to [`SkillRust::Off`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillRust {
    #[default]
    Off,
    /// Skills lose XP and can drop levels (recording the peak for 2x recovery).
    Vanilla,
    /// Skills lose XP down to 0 without dropping levels.
    Capped,
    /// As `Vanilla`, scaled by `100 + 10 * (int - 8)`.
    Int,
    /// As `Capped`, scaled by `100 + 10 * (int - 8)`.
    IntCap,
}

impl SkillRust {
    /// Parse a BN `SKILL_RUST` option string.
    pub fn from_option(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "vanilla" => Some(Self::Vanilla),
            "capped" => Some(Self::Capped),
            "int" => Some(Self::Int),
            "intcap" => Some(Self::IntCap),
            _ => None,
        }
    }

    /// Whether this mode can reduce a skill's integer level.
    pub const fn drops_levels(self) -> bool {
        matches!(self, Self::Vanilla | Self::Int)
    }
}

/// BN `Character::rust_rate()`: returns percent rust speed (0 = disabled).
pub fn rust_rate(mode: SkillRust, intelligence: u8) -> u32 {
    match mode {
        SkillRust::Off => 0,
        SkillRust::Vanilla | SkillRust::Capped => 100,
        SkillRust::Int | SkillRust::IntCap => {
            (100 + 10 * (i32::from(intelligence) - 8)).max(0) as u32
        }
    }
}

impl Training {
    /// Current `SKILL_RUST` mode. Defaults to [`SkillRust::Off`].
    pub fn rust_mode(&self) -> SkillRust {
        self.rust_mode.unwrap_or(SkillRust::Off)
    }

    /// Set the `SKILL_RUST` mode. `Off` is stored as `None` so saves omit it.
    pub(crate) fn set_rust_mode(&mut self, mode: SkillRust) {
        self.rust_mode = (mode != SkillRust::Off).then_some(mode);
    }

    /// Apply one hour of BN skill rust in deterministic `BTreeMap` order.
    /// Does nothing (and never touches RNG) when `SKILL_RUST` is off.
    pub(crate) fn rust_hour(&mut self, intelligence: u8) {
        let mode = self.rust_mode();
        let rate = rust_rate(mode, intelligence);
        if rate == 0 {
            return;
        }
        let drops = mode.drops_levels();
        let keys: Vec<String> = self.skills.keys().cloned().collect();
        for skill in keys {
            let level = self.level(&skill);
            if level == 0 {
                continue;
            }
            // BN rust probability scales linearly with `rust_rate`.
            // At rate == 100, each elapsed hour applies `rust_loss` XP.
            let loss = (rate / 100) + u32::from(self.rolls.below(100) < u64::from(rate % 100));
            if loss == 0 {
                continue;
            }
            let xp = self.practice.get(&skill).copied().unwrap_or(0);
            if xp >= loss {
                let left = xp - loss;
                if left == 0 {
                    self.practice.remove(&skill);
                } else {
                    self.practice.insert(skill, left);
                }
            } else if drops {
                // Record peak level so `Training::award` grants 2x XP during recovery.
                let entry = self.recovery.entry(skill.clone()).or_insert(level);
                *entry = (*entry).max(level);
                let new_level = level - 1;
                self.skills.insert(skill.clone(), new_level);
                let new_max = 100 * (u32::from(new_level) + 1).pow(2);
                self.practice.insert(skill, new_max.saturating_sub(1));
            } else {
                self.practice.remove(&skill);
            }
        }
    }
}
