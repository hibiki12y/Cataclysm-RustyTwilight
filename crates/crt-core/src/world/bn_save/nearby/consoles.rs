//! savegame_json.cpp writes alternating local points and computer records.
//! A legacy computer without a position cannot identify an interactive tile.

mod actions;

use super::{offset, Abs, Chunk, Nearby, Point, Value, SUB};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Operation {
    DownloadSoftware,
    CompleteDisableExternalPower,
    RepeaterMod,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Console {
    at: [u16; 2],
    mission: i32,
    next_attempt: i64,
    actions: BTreeSet<Operation>,
}

pub(super) fn read(value: &Value) -> Result<Vec<Console>> {
    if value.is_null() || value.is_object() || value.is_string() {
        return Ok(vec![]);
    }
    let rows = value.as_array().context("invalid BN computers")?;
    ensure!(
        rows.len() % 2 == 0 && rows.len() <= 2 * usize::from(SUB * SUB),
        "invalid BN computer positions"
    );
    let mut result = vec![];
    let mut seen = BTreeSet::new();
    for pair in rows.chunks_exact(2) {
        let at = <[u16; 2]>::deserialize(&pair[0])?;
        ensure!(
            at[0] < SUB && at[1] < SUB && seen.insert(at),
            "invalid BN computer position"
        );
        let c = &pair[1];
        if c.is_string() {
            continue;
        }
        let mission = c
            .get("mission")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(-1);
        ensure!(mission == -1 || mission > 0, "invalid BN computer mission");
        if c["security"].as_i64() != Some(0) {
            continue;
        }
        let mut actions = BTreeSet::new();
        for option in c["options"].as_array().into_iter().flatten() {
            if option["security"].as_i64() != Some(0) {
                continue;
            }
            if let Ok(action) = Operation::deserialize(&option["action"]) {
                actions.insert(action);
            }
        }
        if !actions.is_empty() {
            result.push(Console {
                at,
                mission,
                next_attempt: c
                    .get("next_attempt")
                    .map(i64::deserialize)
                    .transpose()?
                    .unwrap_or(0),
                actions,
            });
        }
    }
    Ok(result)
}

impl Chunk {
    fn console_tile(&self, [x, y]: [u16; 2]) -> bool {
        if x >= SUB || y >= SUB {
            return false;
        }
        let mut index = y * SUB + x;
        for (id, count) in &self.terrain {
            if index < *count {
                return id == "t_console";
            }
            index -= *count;
        }
        false
    }
    pub(super) fn validate_consoles(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        ensure!(
            self.consoles
                .iter()
                .all(|c| (c.mission == -1 || c.mission > 0)
                    && c.at[0] < SUB
                    && c.at[1] < SUB
                    && seen.insert(c.at)
                    && !c.actions.is_empty()),
            "invalid BN mission console"
        );
        Ok(())
    }
}

impl Nearby {
    pub(super) fn consoles(
        &self,
        uid: i32,
        action: Operation,
        turn: u32,
    ) -> impl Iterator<Item = Abs> + '_ {
        self.chunks.iter().flat_map(move |chunk| {
            chunk.consoles.iter().filter_map(move |c| {
                if c.next_attempt > i64::from(turn)
                    || !c.actions.contains(&action)
                    || !(c.mission == uid
                        || c.mission == -1 && action != Operation::DownloadSoftware)
                    || !chunk.console_tile(c.at)
                {
                    return None;
                }
                let Point { x, y } = offset(chunk.at, c.at[0], c.at[1]).ok()?;
                Some([
                    self.origin[0] + i32::from(x),
                    self.origin[1] + i32::from(y),
                    self.origin[2],
                ])
            })
        })
    }
}
