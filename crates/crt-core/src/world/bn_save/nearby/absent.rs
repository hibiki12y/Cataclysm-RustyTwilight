//! Followers and active-mission givers saved outside the imported BN areas.
//! They keep their absolute coordinates and imported state until the player
//! reaches the generated area that covers them.

use super::super::super::community::Resident;
use super::{valid_id, Abs, Journal};
use crate::Point;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// One unplaced resident imported from an overmap outside the loaded bubble.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Absent {
    pub abs: Abs,
    pub resident: Resident,
}

/// Whether an out-of-bubble NPC should be kept for later placement: either a
/// follower (`attitude == 3` or listed in `player.followers`) or the giver of
/// one of the player's active missions.
pub(super) fn wanted(journal: &Journal, npc: &Value, id: i32, attitude: i32) -> bool {
    attitude == 3 || journal.is_follower(id) || journal.gives_active_mission(&npc["chatbin"])
}

/// Shared structural check for imported resident records.
pub(super) fn valid_resident(r: &Resident) -> bool {
    (1..=40).contains(&r.strength)
        && r.health[0] > 0
        && r.health[0] <= r.health[1]
        && !r.name.trim().is_empty()
        && [&r.name, &r.class, &r.chat, &r.faction]
            .into_iter()
            .all(|v| valid_id(v))
        && !(r.follows && r.hostile)
        && r.stock.len() <= 256
        && r.stock.iter().all(|(k, n)| valid_id(k) && *n > 0)
        && r.job.as_ref().map_or(true, |(id, _)| valid_id(id))
}

/// Validate unplaced residents stored on the starting area.
pub(super) fn validate(rows: &[Absent], mut seen_id: impl FnMut(i32) -> bool) -> Result<()> {
    let mut local = BTreeSet::new();
    for entry in rows {
        let r = &entry.resident;
        ensure!(
            (-10..=10).contains(&entry.abs[2])
                && r.id > 0
                && local.insert(r.id)
                && seen_id(r.id)
                && r.position == Point { x: 0, y: 0 }
                && valid_resident(r),
            "invalid absent BN resident"
        );
    }
    Ok(())
}
