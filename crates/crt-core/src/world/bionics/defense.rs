//! Defensive and time-dilation combat implants (`bio_ads`, `bio_uncanny_dodge`,
//! `bio_time_freeze`). Every rule is strictly gated on
//! [`gates::SM_BIONIC_COMBAT`].

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::super::{gates, World};
use crate::{Direction, Point};

/// BN `bio_ads` energy capacitor constants (`src/bionics.cpp:1964-1985`).
const ADS_MAX_STORED_J: u64 = 150_000;
const ADS_RECHARGE_J_PER_TURN: u64 = 10_000;
const ADS_BLOCK_COST_J: u64 = 10_000;
const ADS_HIT_SLOW_TURNS: u8 = 3;

/// BN `bio_uncanny_dodge` default trigger cost when absent in data.
const UNCANNY_DODGE_DEFAULT_J: u64 = 100_000;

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
        self.ads_stored_j == 0 && self.ads_hit_timer == 0 && self.time_freeze_moves == 0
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
        };
        state.validate(self.wave())?;
        if let Some(b) = &mut self.bionics {
            b.defense = Some(state);
        }
        Ok(())
    }

    /// Activate `bio_time_freeze` (`src/bionics.cpp:797-807`): grants moves
    /// proportional to bionic power (1 move per kJ, finite and non-negative),
    /// draining the bionic reserve to zero.
    pub fn activate_time_freeze(&mut self) -> Result<u32> {
        ensure!(self.combat_bionics(), "combat bionics are not active");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            self.has_bionic("bio_time_freeze"),
            "bio_time_freeze is not installed"
        );
        ensure!(
            !self.is_riding(),
            "cannot activate time freeze while mounted"
        );
        let power = self.bionic_power_j();
        let bonus = (power / 1000).min(u64::from(u32::MAX)) as u32;
        if let Some(b) = &mut self.bionics {
            b.power = 0;
            if bonus > 0 {
                let mut def = b.defense.unwrap_or_default();
                def.time_freeze_moves = def.time_freeze_moves.saturating_add(bonus);
                b.defense = Some(def);
            }
        }
        Ok(bonus)
    }

    /// Absorb incoming damage with `bio_ads` capacitor charge, returning the
    /// damage remaining after deflection.
    pub fn ads_absorb(&mut self, incoming_damage: u32) -> u32 {
        if incoming_damage == 0 || !self.combat_bionics() || !self.bionic_active("bio_ads") {
            return incoming_damage;
        }
        let Some(b) = &mut self.bionics else {
            return incoming_damage;
        };
        let mut def = b.defense.unwrap_or_default();
        if def.ads_stored_j < ADS_BLOCK_COST_J {
            return incoming_damage;
        }
        let max_blocks = (def.ads_stored_j / ADS_BLOCK_COST_J).min(u64::from(u32::MAX)) as u32;
        let absorbed = incoming_damage.min(max_blocks);
        def.ads_stored_j -= u64::from(absorbed) * ADS_BLOCK_COST_J;
        def.ads_hit_timer = ADS_HIT_SLOW_TURNS;
        b.defense = (!def.is_empty()).then_some(def);
        incoming_damage - absorbed
    }

    /// Attempt `bio_uncanny_dodge` (`src/character_functions.cpp:702-720`):
    /// steps onto the first open, unoccupied adjacent tile and spends trigger
    /// power only when such a tile exists.
    pub fn try_uncanny_dodge(&mut self) -> Result<bool> {
        if !self.combat_bionics() || !self.bionic_active("bio_uncanny_dodge") {
            return Ok(false);
        }
        if self.is_riding() || self.boarded_vehicle().is_some() {
            return Ok(false);
        }
        let cost = self
            .map
            .catalog()
            .bionic("bio_uncanny_dodge")
            .map_or(UNCANNY_DODGE_DEFAULT_J, |b| {
                u64::from(b.activation_j.max(1))
            });
        if self.bionic_power_j() < cost {
            return Ok(false);
        }
        let origin = self.player;
        let open_tile: Option<Point> = Direction::ALL.into_iter().find_map(|d| {
            let next = origin.neighbor(d)?;
            let passable = self.map.at(next).is_some_and(|c| c.move_cost().is_some());
            let occupied = self.zombies.iter().any(|m| m.hp > 0 && m.position == next)
                || self.npc_at(next).is_some()
                || self.vehicle_at(next).is_some();
            (passable && !occupied).then_some(next)
        });
        let Some(dest) = open_tile else {
            return Ok(false);
        };
        if let Some(b) = &mut self.bionics {
            b.power = b.power.saturating_sub(cost);
        }
        self.player = dest;
        self.stop_haul();
        self.reset_aim();
        self.enter_player_web();
        self.refresh_senses();
        Ok(true)
    }
}
