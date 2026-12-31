//! Defensive and time-dilation combat implants (`bio_ads`, `bio_uncanny_dodge`,
//! `bio_time_freeze`). Every rule is strictly gated on
//! [`gates::SM_BIONIC_COMBAT`].

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::super::{gates, World};
use crate::{catalog::DamageType, BodyPart};

/// BN `bio_ads` energy capacitor constants (`src/bionics.cpp:1964-1985`).
const ADS_MAX_STORED_J: u64 = 150_000;
const ADS_RECHARGE_J_PER_TURN: u64 = 10_000;
const ADS_COST_PER_DAMAGE_J: u64 = 500;
const ADS_HIT_SLOW_TURNS: u8 = 3;

/// Defensive combat implants handled by this module.
/// The implant that only pays for what its shield takes. BN never lets its
/// timer run out, so it has no upkeep.
pub(super) const SHIELD: &str = "bio_ads";
const DEFENSE_SWITCHES: &[&str] = &[SHIELD, "bio_uncanny_dodge"];
const DEFENSE_ONCE: &[&str] = &["bio_time_freeze"];

pub(super) fn supported_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_COMBAT))
        && (DEFENSE_SWITCHES.contains(&id) || DEFENSE_ONCE.contains(&id))
}

pub(super) fn switch_in_wave(id: &str, wave: Option<crate::Wave>) -> bool {
    wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_COMBAT)) && DEFENSE_SWITCHES.contains(&id)
}

/// BN's three warnings when `bio_ads` powers down on a hit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShieldNote {
    /// Stored charge was zero, so the hit bypassed the shield and stopped it.
    Interrupted,
    /// Stored charge softened the hit, then ran empty.
    Depleted,
    /// Stored charge softened a heavy hit, ran empty, and shorted the implant.
    Shorted,
}

/// Optional persisted state for `bio_ads` and `bio_time_freeze`. Omitted from
/// snapshots whenever all fields are zero/empty.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct DefenseState {
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub ads_stored_j: u64,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub ads_hit_timer: u8,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub time_freeze_moves: u32,
    /// Turns for which a shorted-out shield cannot be switched on.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub ads_down: u32,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}
fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}
fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

impl DefenseState {
    pub(super) fn is_empty(self) -> bool {
        self.ads_stored_j == 0
            && self.ads_hit_timer == 0
            && self.time_freeze_moves == 0
            && self.ads_down == 0
    }

    pub(super) fn validate(self, wave: Option<crate::Wave>) -> Result<()> {
        ensure!(
            wave.is_some_and(|w| w.reaches(gates::SM_BIONIC_COMBAT)),
            "combat bionic defense state is not active in this wave"
        );
        ensure!(!self.is_empty(), "empty combat bionic defense state");
        ensure!(
            self.ads_stored_j <= ADS_MAX_STORED_J,
            "ADS stored energy exceeds capacity"
        );
        ensure!(
            self.ads_hit_timer <= ADS_HIT_SLOW_TURNS,
            "invalid ADS hit timer"
        );
        Ok(())
    }
}

impl super::Bionics {
    /// Fill the shield of `bio_ads` from bionic power: 10 kJ/s, halved to
    /// 5 kJ/s while it recovers from a hit.
    pub(super) fn charge_shield(&mut self, seconds: u64) {
        if let Some(def) = &mut self.defense {
            def.ads_down = def
                .ads_down
                .saturating_sub(u32::try_from(seconds).unwrap_or(u32::MAX));
            if def.is_empty() {
                self.defense = None;
            }
        }
        if !self.active.contains(SHIELD) {
            return;
        }
        let mut def = self.defense.unwrap_or_default();
        for _ in 0..seconds {
            let full = def.ads_stored_j >= ADS_MAX_STORED_J || self.power == 0;
            if full && def.ads_hit_timer == 0 {
                break;
            }
            let rate = if def.ads_hit_timer > 0 {
                def.ads_hit_timer -= 1;
                ADS_RECHARGE_J_PER_TURN / 2
            } else {
                ADS_RECHARGE_J_PER_TURN
            };
            let need = ADS_MAX_STORED_J.saturating_sub(def.ads_stored_j);
            let transfer = rate.min(need).min(self.power);
            self.power -= transfer;
            def.ads_stored_j += transfer;
        }
        self.defense = (!def.is_empty()).then_some(def);
    }
}

impl World<'_> {
    /// Current `bio_ads` shield charge in joules.
    pub fn ads_stored_j(&self) -> u64 {
        self.bionics
            .as_ref()
            .and_then(|b| b.defense)
            .map_or(0, |d| d.ads_stored_j)
    }

    /// Remaining bonus moves granted by `bio_time_freeze`.
    pub fn time_freeze_moves(&self) -> u32 {
        self.bionics
            .as_ref()
            .and_then(|b| b.defense)
            .map_or(0, |d| d.time_freeze_moves)
    }

    /// The shield of a BN save.
    pub(in crate::world) fn import_shield(&mut self, stored: u64, slowed: u8) -> Result<()> {
        let state = DefenseState {
            ads_stored_j: stored,
            ads_hit_timer: slowed,
            time_freeze_moves: 0,
            ads_down: 0,
        };
        state.validate(self.wave())?;
        if let Some(b) = &mut self.bionics {
            b.defense = Some(state);
        }
        Ok(())
    }

    /// `bio_time_freeze` (BN `src/bionics.cpp:797`): after the activation
    /// cost, every whole kilojoule left becomes a move that takes no time.
    /// The strain can tear muscles and draws the attention of the other side.
    pub(super) fn activate_time_freeze(&mut self) -> Result<u32> {
        ensure!(
            !self.is_riding(),
            "cannot activate time freeze while mounted"
        );
        self.pay_activation("bio_time_freeze")?;
        let bonus = (self.bionic_power_j() / 1000).min(u64::from(u32::MAX)) as u32;
        if let Some(b) = &mut self.bionics {
            b.power = 0;
            if bonus > 0 {
                let mut def = b.defense.unwrap_or_default();
                def.time_freeze_moves = def.time_freeze_moves.saturating_add(bonus);
                b.defense = Some(def);
            }
        }
        if self.implant_roll(3) == 0 && self.injuries.is_some() {
            for (part, low, high) in [
                (BodyPart::ArmL, 5, 10),
                (BodyPart::ArmR, 5, 10),
                (BodyPart::LegL, 7, 12),
                (BodyPart::LegR, 7, 12),
                (BodyPart::Torso, 5, 15),
            ] {
                let amount = low + self.implant_roll((high - low + 1) as u64) as i32;
                self.effect_damage(part, amount, true);
            }
        }
        if self.implant_roll(5) == 0 {
            let seconds = 300 + self.implant_roll(2101) as u32;
            self.apply_timed("teleglow", seconds, 1);
        }
        Ok(bonus)
    }

    /// The part of `elapsed` that still passes after the moves of
    /// `bio_time_freeze` paid for the rest.
    pub(in crate::world) fn thaw(&mut self, elapsed: u32) -> u32 {
        let Some(def) = self.bionics.as_mut().and_then(|b| b.defense.as_mut()) else {
            return elapsed;
        };
        let used = def.time_freeze_moves.min(elapsed);
        def.time_freeze_moves -= used;
        if def.is_empty() {
            if let Some(b) = &mut self.bionics {
                b.defense = None;
            }
        }
        elapsed - used
    }

    /// BN's three warnings when `bio_ads` powers down on a hit.
    pub fn shield_note(&self) -> Option<ShieldNote> {
        self.shield_note
    }

    /// Whether a shorted-out `bio_ads` still refuses to start.
    pub(super) fn shield_shorted(&self) -> bool {
        self.bionics
            .as_ref()
            .and_then(|b| b.defense)
            .is_some_and(|d| d.ads_down > 0)
    }

    /// Switching `bio_ads` off returns what its capacitor holds.
    pub(super) fn discharge_shield(&mut self) {
        let Some(b) = &mut self.bionics else {
            return;
        };
        let Some(mut def) = b.defense else {
            return;
        };
        let stored = std::mem::take(&mut def.ads_stored_j);
        b.defense = (!def.is_empty()).then_some(def);
        self.change_implant_power(stored as i64);
    }

    /// What `bio_ads` lets through of one blow that already passed the armor
    /// (BN `src/character.cpp:9753`). A shield that cannot pay for the whole
    /// blow still softens it, empties and switches off.
    pub(in crate::world) fn shield_absorb(&mut self, kind: DamageType, amount: u16) -> u16 {
        if amount == 0 || !self.combat_bionics() || !self.bionic_active(SHIELD) {
            return amount;
        }
        let (percent, shatter_j) = match kind {
            DamageType::Bash => (80, 15_000),
            DamageType::Cut => (70, 15_000),
            DamageType::Stab => (55, 15_000),
            DamageType::Bullet => (25, 20_000),
            _ => return amount,
        };
        let Some(b) = &mut self.bionics else {
            return amount;
        };
        let note = &mut self.shield_note;
        let mut def = b.defense.unwrap_or_default();
        let cost = u64::from(amount) * ADS_COST_PER_DAMAGE_J;
        def.ads_hit_timer = ADS_HIT_SLOW_TURNS;
        let softened = (u32::from(amount) * percent / 100) as u16;
        let out = if def.ads_stored_j >= cost {
            def.ads_stored_j -= cost;
            softened
        } else {
            b.active.remove(SHIELD);
            if def.ads_stored_j == 0 {
                *note = Some(ShieldNote::Interrupted);
                amount
            } else {
                def.ads_stored_j = 0;
                if cost >= shatter_j {
                    if def.ads_down == 0 {
                        *note = Some(ShieldNote::Shorted);
                    }
                    let over = (cost - (shatter_j - 5_000)) / 1000 / 5;
                    def.ads_down = def.ads_down.saturating_add(over as u32);
                } else {
                    *note = Some(ShieldNote::Depleted);
                }
                softened
            }
        };
        b.defense = (!def.is_empty()).then_some(def);
        out
    }

    /// `bio_uncanny_dodge` against a shot or a special attack (BN
    /// `src/character_functions.cpp:702`). Each try costs the trigger power.
    /// A free dodge comes by chance, else it takes a dodge of this turn.
    pub(in crate::world) fn uncanny_evade(&mut self, now: u64) -> bool {
        const ID: &str = "bio_uncanny_dodge";
        if !self.combat_bionics() || !self.bionic_active(ID) {
            return false;
        }
        let cost = self
            .map
            .catalog()
            .bionic(ID)
            .map_or(0, |b| u64::from(b.trigger_j));
        if self.bionic_power_j() < cost {
            return false;
        }
        self.change_implant_power(-(cost as i64));
        let buffs = self.martial_bonuses(self.weapon(), now);
        let dodge = self.survivor_avoidance(now, &buffs);
        if (self.implant_roll(1000) as f32) < dodge * 100. {
            return true;
        }
        let bonus_dodge = self.relic_bonus_dodges();
        let allowed = 1 + (buffs.dodges + bonus_dodge).max(0) as u32;
        let state = self.combat_state();
        let left = state.dodges < allowed;
        if left {
            state.dodges = state.dodges.saturating_add(1);
        }
        left
    }
}
