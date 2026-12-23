//! Movement and recovery options from game_balance.jsonc.

use serde::Serialize;
use serde_json::Value;

use super::{OptionFault, Wanted};

/// Whole stamina points, with regeneration per turn and full-strength burn per 100 moves.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct StaminaRules {
    pub maximum: u32,
    pub regen: u32,
    pub walk_burn: u32,
    /// Minimum paid moves before restoring a diagonal's length.
    pub min_move_cost: u32,
}

#[derive(Default)]
pub(super) struct Options {
    maximum: Option<u32>,
    regen: Option<u32>,
    walk_burn: Option<u32>,
    min_move_cost: Option<u32>,
}

impl Options {
    pub(super) fn option(&mut self, name: &str, record: &Value) -> Result<(), OptionFault> {
        let (slot, kind) = match name {
            "PLAYER_MAX_STAMINA" => (&mut self.maximum, "int"),
            "PLAYER_BASE_STAMINA_REGEN_RATE" => (&mut self.regen, "float"),
            "PLAYER_BASE_STAMINA_BURN_RATE" => (&mut self.walk_burn, "int"),
            "MIN_MOVE_COST" => (&mut self.min_move_cost, "int"),
            _ => return Ok(()),
        };
        if record["stype"] != kind {
            return Err(OptionFault::Stype(kind));
        }
        if name == "MIN_MOVE_COST" {
            // Character::run_cost clamps the option at one. Bound the time spent
            // processing enemy turns from a single custom movement setting.
            let n = record["value"]
                .as_i64()
                .and_then(|v| u16::try_from(v.max(1)).ok())
                .ok_or(OptionFault::Value(Wanted::Whole {
                    min: None,
                    max: u32::from(u16::MAX),
                }))?;
            *slot = Some(u32::from(n));
            return Ok(());
        }
        // BN declares regeneration as a float. CRT supports deterministic whole points.
        let value = if kind == "float" {
            record["value"]
                .as_f64()
                .filter(|n| n.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(n))
                .map(|n| n as u32)
        } else {
            record["value"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n > 0)
        };
        let wanted = Wanted::Whole {
            min: Some(1),
            max: u32::MAX,
        };
        *slot = Some(value.ok_or(OptionFault::Value(wanted))?);
        Ok(())
    }

    /// Tile-only and partial catalogs inherit each omitted option from the BN baseline.
    pub(super) fn resolve(self) -> StaminaRules {
        StaminaRules {
            maximum: self.maximum.unwrap_or(10_000),
            regen: self.regen.unwrap_or(20),
            walk_burn: self.walk_burn.unwrap_or(15),
            min_move_cost: self.min_move_cost.unwrap_or(20),
        }
    }
}
