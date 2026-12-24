//! Import BN `player.addictions` array (`src/savegame_json.cpp:4162-4184`).

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use crate::world::addiction::{AddictionEntry, MAX_ADDICTION_LEVEL};

/// Legacy BN `enum add_type` integer mapping (`src/addiction.cpp:104-126`).
fn legacy_kind(code: i64) -> Option<&'static str> {
    Some(match code {
        1 => "caffeine",
        2 => "alcohol",
        3 => "sleeping pill",
        4 => "opiate",
        5 => "amphetamine",
        6 => "nicotine",
        7 => "cocaine",
        8 => "crack",
        9 => "mutagen",
        10 => "diazepam",
        11 => "marloss_r",
        12 => "marloss_b",
        13 => "marloss_y",
        _ => return None,
    })
}

/// Read BN's `player.addictions` JSON array into [`AddictionEntry`] records.
pub(super) fn read(value: &Value) -> Result<Vec<AddictionEntry>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let list = value.as_array().context("invalid BN addictions array")?;
    let mut entries = Vec::with_capacity(list.len());
    for row in list {
        ensure!(row.is_object(), "invalid BN addiction entry");
        let kind = match row.get("type").and_then(Value::as_str) {
            Some(id) if !id.is_empty() => id.to_owned(),
            _ => match row
                .get("type_enum")
                .and_then(Value::as_i64)
                .and_then(legacy_kind)
            {
                Some(id) => id.to_owned(),
                None => bail!("unknown BN addiction type in save"),
            },
        };
        let raw_intensity = row["intensity"]
            .as_i64()
            .context("invalid BN addiction intensity")?;
        let intensity = i32::try_from(raw_intensity).context("BN addiction intensity overflow")?;
        ensure!(
            (0..=MAX_ADDICTION_LEVEL).contains(&intensity),
            "invalid BN addiction intensity {intensity}"
        );
        if intensity == 0 {
            continue;
        }
        let sated_secs = row["sated"].as_i64().unwrap_or(0);
        let withdrawal_timer_secs = row["withdrawal_timer"].as_i64().unwrap_or(0).max(0);
        entries.push(AddictionEntry {
            kind,
            intensity,
            sated_secs,
            withdrawal_timer_secs,
        });
    }
    Ok(entries)
}
