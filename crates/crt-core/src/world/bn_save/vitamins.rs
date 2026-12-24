//! The vitamins of a BN survivor: `vitamin_levels` and what is still in the
//! stomach.

use crate::world::vitamins::Vitamins;
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn read(player: &Value) -> Result<Vitamins> {
    let table = |value: &Value| -> Result<BTreeMap<String, i32>> {
        if value.is_null() {
            return Ok(BTreeMap::new());
        }
        serde_json::from_value(value.clone()).context("invalid BN vitamins")
    };
    Vitamins::imported(
        table(&player["vitamin_levels"])?,
        table(&player["stomach"]["vitamins"])?,
    )
}
