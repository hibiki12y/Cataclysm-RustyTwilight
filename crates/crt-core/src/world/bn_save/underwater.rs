//! BN avatar `underwater` and `oxygen` import (`S14`, `sm-diving`).
//! Omitted from `BnSave` when the avatar is not submerged, and rejected on
//! waves before `gates::SM_DIVING` or when `oxygen` exceeds `30 + 2 * str`.

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Saved underwater breath state imported from a BN avatar.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Underwater {
    pub(in crate::world) oxygen: u8,
}

impl Underwater {
    /// Maximum breath matching BN (`30 + 2 * str`) and `mobility.rs:229`.
    pub(super) fn max_oxygen(strength: u8) -> u8 {
        30_u8.saturating_add(strength.saturating_mul(2))
    }

    pub(super) fn valid(self, in_wave: bool, strength: u8) -> bool {
        in_wave && self.oxygen <= Self::max_oxygen(strength)
    }
}

/// Build an `Underwater` value from pre-parsed BN fields using validated `strength`.
pub(in crate::world) fn read_for(
    underwater: bool,
    raw_oxygen: i64,
    strength: u8,
) -> Result<Option<Underwater>> {
    if !underwater {
        return Ok(None);
    }
    let max = i64::from(Underwater::max_oxygen(strength));
    ensure!(raw_oxygen >= 0, "negative BN oxygen value");
    let oxygen = raw_oxygen.min(max) as u8;
    Ok(Some(Underwater { oxygen }))
}

/// Read `underwater` and `oxygen` from a BN `player` object.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::world) fn read(player: &Value, strength: u8) -> Result<Option<Underwater>> {
    let underwater = player
        .get("underwater")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let raw = player.get("oxygen").and_then(Value::as_i64).unwrap_or(0);
    read_for(underwater, raw, strength)
}
