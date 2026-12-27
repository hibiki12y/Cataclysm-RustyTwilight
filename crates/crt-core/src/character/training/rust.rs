//! Optional skill rust from BN `src/character.cpp` (`rust_rate`,
//! `do_skill_rust`) and `src/options.cpp` (`SKILL_RUST`, default `"off"`).

use serde::{Deserialize, Serialize};

use super::{combat_skill, Training};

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
        if self.rust_mode.is_none() {
            self.practiced.clear();
        }
    }

    /// BN `SkillLevel::practice`: note the turn, which puts off the rust.
    pub(crate) fn practiced_at(&mut self, skill: &str, turn: u64) {
        if self.rust_mode.is_some() && self.skills.contains_key(skill) {
            self.practiced.insert(skill.to_owned(), turn);
        }
    }

    /// The next turn on which a coprocessor might need to spend power.
    pub(crate) fn next_skill_rust(&self, from: u64, rust: &Rust) -> Option<u64> {
        self.skills
            .iter()
            .filter_map(|(skill, &level)| {
                let last = self.practiced.get(skill).copied().unwrap_or(0);
                rust.next_turn(skill, level, last, from)
            })
            .min()
    }

    /// BN `do_skill_rust` for the turns after `from` up to `to`. A skill
    /// rusts each time its interval since the last practice has passed.
    /// Returns how often the Memory Coprocessor spent power to keep one.
    pub(crate) fn rust(&mut self, from: u64, to: u64, rust: &Rust) -> u32 {
        let drops = self.rust_mode().drops_levels();
        let mut saves = 0;
        if rust.rate == 0 {
            return saves;
        }
        let keys: Vec<String> = self.skills.keys().cloned().collect();
        for skill in keys {
            let last = self.practiced.get(&skill).copied().unwrap_or(0);
            let mut turn = from;
            loop {
                let level = self.level(&skill);
                let Some(next) = rust.next_turn(&skill, level, last, turn) else {
                    break;
                };
                if next > to {
                    break;
                }
                turn = next;
                // A charged coprocessor keeps the skill and, at times, pays.
                if u64::from(saves) < rust.coprocessor_saves {
                    saves += u32::from(self.rolls.below(5) == 0);
                    continue;
                }
                self.rust_once(&skill, level, drops);
            }
        }
        saves
    }

    /// One loss of `level` exercise, as BN `SkillLevel::rust`.
    fn rust_once(&mut self, skill: &str, level: u8, drops: bool) {
        let loss = u32::from(level);
        let xp = self.practice.get(skill).copied().unwrap_or(0);
        let left = if xp >= loss {
            xp - loss
        } else if drops {
            // Record the peak so `Training::award` grants 2x XP on the way back.
            let peak = self.recovery.entry(skill.to_owned()).or_insert(level);
            *peak = (*peak).max(level);
            self.skills.insert(skill.to_owned(), level - 1);
            100 * u32::from(level).pow(2) - 1
        } else {
            0
        };
        if left == 0 {
            self.practice.remove(skill);
        } else {
            self.practice.insert(skill.to_owned(), left);
        }
    }
}

/// What the character adds to the rust of each skill.
pub(crate) struct Rust {
    /// BN `rust_rate()` with the mutations, in percent.
    pub rate: u32,
    /// How many triggered memory saves the current charge can fund.
    pub coprocessor_saves: u64,
    /// `PRED2` to `PRED4` never forget a combat skill.
    pub predator: bool,
}

impl Rust {
    fn next_turn(&self, skill: &str, level: u8, last: u64, from: u64) -> Option<u64> {
        if level == 0 || self.predator && combat_skill(skill) {
            return None;
        }
        let interval = (1u64 << (18 - level.min(7))) * u64::from(self.rate) / 100;
        let after = from.max(last);
        let partial = (after - last).checked_rem(interval)?;
        after.checked_add(interval - partial)
    }
}
