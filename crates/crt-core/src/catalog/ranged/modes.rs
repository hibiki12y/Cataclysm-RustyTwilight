//! BN uses case-sensitive mode keys. A MELEE quantity is a reach distance,
//! never a number of projectiles to fire from the parent gun.
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn read(data: &Value) -> Result<BTreeMap<String, u16>> {
    let mut modes = BTreeMap::new();
    for row in data.as_array().context("invalid gun modes")? {
        let fields = row.as_array().context("invalid gun mode")?;
        ensure!((3..=4).contains(&fields.len()), "invalid gun mode length");
        let name = row[0]
            .as_str()
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            .context("invalid gun mode id")?;
        let count = row[2]
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|&n| n > 0)
            .context("invalid gun mode count")?;
        if let Some(flags) = fields.get(3) {
            if super::super::string_set(flags)?.contains("MELEE") {
                continue;
            }
        }
        modes.entry(name.to_owned()).or_insert(count);
    }
    Ok(modes)
}

pub(super) fn base(data: &Value) -> Result<BTreeMap<String, u16>> {
    let mut modes = data.get("modes").map(read).transpose()?.unwrap_or_default();
    modes.entry("DEFAULT".to_owned()).or_insert(1);
    if let Some(burst) = data.get("burst") {
        let qty = burst
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|&n| n > 0)
            .context("invalid burst size")?;
        if qty > 1 {
            modes.entry("AUTO".to_owned()).or_insert(qty);
        }
    }
    Ok(modes)
}
