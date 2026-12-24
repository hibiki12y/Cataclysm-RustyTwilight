//! BN `STATS_THROUGH_KILLS` stat growth (`src/avatar.cpp:1264-1323`,
//! `src/event/kill_tracker.cpp:48-59`, `data/json/game_balance.jsonc`).

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// BN default `AVATAR_LEVEL_XP_COEFF`.
pub const DEFAULT_XP_COEFF: u64 = 400;

/// Maximum accepted custom `AVATAR_LEVEL_XP_COEFF` on restore.
const MAX_XP_COEFF: u64 = 1_000_000;

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

/// The four base stats upgradable by kill XP (`character_stat`).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum GrowableStat {
    Strength,
    Dexterity,
    Intelligence,
    Perception,
}

/// Persisted `STATS_THROUGH_KILLS` experience and spent upgrade points.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatGrowth {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub kill_xp: u64,
    /// `0` means [`DEFAULT_XP_COEFF`] (`400`).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub xp_coeff: u64,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub str_upgrade: u16,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub dex_upgrade: u16,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub int_upgrade: u16,
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub per_upgrade: u16,
}

impl StatGrowth {
    /// BN `xp_cutoffs(level) = level * level * coeff`.
    pub fn xp_cutoff(level: u64, coeff: u64) -> u64 {
        level.saturating_mul(level).saturating_mul(coeff)
    }

    pub fn coeff(&self) -> u64 {
        if self.xp_coeff == 0 {
            DEFAULT_XP_COEFF
        } else {
            self.xp_coeff
        }
    }

    /// Total spent stat upgrade points.
    pub fn spent(&self) -> u32 {
        u32::from(self.str_upgrade)
            + u32::from(self.dex_upgrade)
            + u32::from(self.int_upgrade)
            + u32::from(self.per_upgrade)
    }

    /// Total earned upgrade levels at the current `kill_xp` and `coeff`.
    pub fn total_levels(&self) -> u32 {
        let coeff = self.coeff();
        let mut level: u64 = 0;
        while Self::xp_cutoff(level + 1, coeff) <= self.kill_xp {
            level += 1;
            if level >= u64::from(u32::MAX) {
                break;
            }
        }
        level as u32
    }

    /// BN `avatar::free_upgrade_points()`: earned levels minus spent points.
    pub fn free_points(&self) -> i32 {
        self.total_levels() as i32 - self.spent() as i32
    }

    /// BN `avatar::kill_xp_for_next_point()`.
    pub fn xp_for_next_point(&self) -> u64 {
        let next = u64::from(self.total_levels()) + 1;
        Self::xp_cutoff(next, self.coeff()).saturating_sub(self.kill_xp)
    }

    /// Record a killed monster's `difficulty + difficulty_base` XP.
    pub fn add_monster_kill(&mut self, difficulty: i32, difficulty_base: i32) {
        if !self.enabled {
            return;
        }
        let gain = i64::from(difficulty).saturating_add(i64::from(difficulty_base));
        if gain > 0 {
            self.kill_xp = self.kill_xp.saturating_add(gain as u64);
        }
    }

    /// Record a killed NPC (`+10` XP per BN `kill_tracker.cpp:53`).
    pub fn add_npc_kill(&mut self) {
        if self.enabled {
            self.kill_xp = self.kill_xp.saturating_add(10);
        }
    }

    /// Spend one free upgrade point on `stat`.
    pub fn upgrade(&mut self, stat: GrowableStat) -> Result<()> {
        ensure!(self.enabled, "stats through kills is disabled");
        ensure!(self.free_points() > 0, "no stat upgrade points available");
        let counter = match stat {
            GrowableStat::Strength => &mut self.str_upgrade,
            GrowableStat::Dexterity => &mut self.dex_upgrade,
            GrowableStat::Intelligence => &mut self.int_upgrade,
            GrowableStat::Perception => &mut self.per_upgrade,
        };
        *counter = counter
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("stat upgrade overflow"))?;
        Ok(())
    }

    /// Validate restored `StatGrowth` bounds and invariants.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.xp_coeff <= MAX_XP_COEFF,
            "invalid stat growth xp_coeff {}",
            self.xp_coeff
        );
        ensure!(
            self.enabled || (self.kill_xp == 0 && self.spent() == 0),
            "disabled stat growth cannot hold experience or upgrades"
        );
        Ok(())
    }
}
