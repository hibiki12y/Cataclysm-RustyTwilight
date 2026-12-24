//! BN `faction::serialize` extra fields: `food_supply` and `relations`.
//! Stored per faction on `Journal::faction_records`, omitted when empty.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const MAX_RELATIONS: usize = 256;
pub(super) const MAX_FLAGS: usize = 64;
pub(super) const UNDEFINED_FACTION: &str =
    "A faction relation pointing to an undefined faction was omitted.";

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct FactionState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub food_supply: Option<i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub relations: BTreeMap<String, BTreeMap<String, bool>>,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
}

/// Read `food_supply` and `relations` from one BN faction JSON object.
/// Relations targeting an undefined faction (not in `known`) emit a warning
/// and are omitted. Returns `None` when neither field is present.
pub(super) fn read(
    row: &Value,
    known: &BTreeSet<String>,
    warnings: &mut BTreeSet<String>,
) -> Result<Option<FactionState>> {
    let food_supply = row
        .get("food_supply")
        .filter(|v| !v.is_null())
        .map(i64::deserialize)
        .transpose()
        .context("invalid BN faction food_supply")?;
    let mut relations = BTreeMap::new();
    if let Some(raw_rel) = row.get("relations").filter(|v| !v.is_null()) {
        let obj = raw_rel
            .as_object()
            .context("invalid BN faction relations")?;
        ensure!(obj.len() <= MAX_RELATIONS, "too many BN faction relations");
        for (target, raw_flags) in obj {
            ensure!(valid_id(target), "invalid BN faction relation target");
            if !known.contains(target) {
                warnings.insert(UNDEFINED_FACTION.into());
                continue;
            }
            let flag_obj = raw_flags
                .as_object()
                .context("invalid BN faction relation flags")?;
            ensure!(
                flag_obj.len() <= MAX_FLAGS,
                "too many BN faction relation flags"
            );
            let mut flags = BTreeMap::new();
            for (name, val) in flag_obj {
                ensure!(valid_id(name), "invalid BN faction relation flag");
                let set = bool::deserialize(val).context("invalid BN faction relation bool")?;
                flags.insert(name.clone(), set);
            }
            relations.insert(target.clone(), flags);
        }
    }
    if food_supply.is_none() && relations.is_empty() {
        return Ok(None);
    }
    Ok(Some(FactionState {
        food_supply,
        relations,
    }))
}

pub(super) fn valid(state: &FactionState) -> bool {
    state.relations.len() <= MAX_RELATIONS
        && state.relations.iter().all(|(target, flags)| {
            valid_id(target) && flags.len() <= MAX_FLAGS && flags.keys().all(|name| valid_id(name))
        })
}
