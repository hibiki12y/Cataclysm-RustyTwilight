//! Movement and recovery options from game_balance.jsonc.

use anyhow::{Context, Result};
use serde::Serialize;

use super::options::{GameOptions, OptionValue};

/// Whole stamina points, with regeneration per turn and full-strength burn per 100 moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StaminaRules {
    pub maximum: u32,
    pub regen: u32,
    pub walk_burn: u32,
    /// Minimum paid moves before restoring a diagonal's length.
    pub min_move_cost: u32,
}

impl StaminaRules {
    /// Tile-only and partial catalogs inherit each omitted option from the BN baseline.
    pub(super) fn read(options: &GameOptions) -> Result<Self> {
        Ok(Self {
            maximum: points(options, "PLAYER_MAX_STAMINA", 10_000)?,
            regen: regen(options)?,
            walk_burn: points(options, "PLAYER_BASE_STAMINA_BURN_RATE", 15)?,
            min_move_cost: min_move_cost(options)?,
        })
    }
}

fn integer(options: &GameOptions, name: &str) -> Result<Option<i64>> {
    match options.get(name).map(|option| &option.value) {
        None => Ok(None),
        Some(OptionValue::Int(value)) => Ok(Some(*value)),
        Some(_) => anyhow::bail!("{name} expected stype int"),
    }
}

fn points(options: &GameOptions, name: &str, default: u32) -> Result<u32> {
    integer(options, name)?.map_or(Ok(default), |value| {
        u32::try_from(value)
            .ok()
            .filter(|&n| n > 0)
            .with_context(|| format!("{name} expected a positive whole value in range"))
    })
}

/// BN declares regeneration as a float. CRT supports deterministic whole points.
fn regen(options: &GameOptions) -> Result<u32> {
    let name = "PLAYER_BASE_STAMINA_REGEN_RATE";
    match options.get(name).map(|option| &option.value) {
        None => Ok(20),
        Some(OptionValue::Float(n)) => Some(*n)
            .filter(|n| n.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(n))
            .map(|n| n as u32)
            .with_context(|| format!("{name} expected a positive whole value in range")),
        Some(_) => anyhow::bail!("{name} expected stype float"),
    }
}

/// Character::run_cost clamps the option at one. Bound the time spent
/// processing enemy turns from a single custom movement setting.
fn min_move_cost(options: &GameOptions) -> Result<u32> {
    let name = "MIN_MOVE_COST";
    integer(options, name)?.map_or(Ok(20), |value| {
        u16::try_from(value.max(1))
            .map(u32::from)
            .with_context(|| format!("{name} expected an integer up to 65535"))
    })
}
