//! BN writes world options to a separate, unversioned file, even for
//! SQLite maps. A checkpoint must retain the selected clocks without
//! opening that file again.
mod growth;
use super::options::NativeOptions;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct NativeEvolution {
    pub turn: u32,
    pub calendar_start: i64,
    pub day_offset: i32,
    /// Hundredths of the multiplier, so a disabled world is exactly zero.
    pub factor: u16,
    pub max_iters: u8,
    pub always_evolve: bool,
    /// Percentage, or zero to follow the configured season length.
    pub animal_scaling: u16,
    pub season_days: u8,
    /// Other world options that differ from their default.
    #[serde(default, skip_serializing_if = "NativeOptions::is_default")]
    pub options: NativeOptions,
}

fn factor(value: &str) -> Result<u16> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    ensure!(
        whole.bytes().all(|b| b.is_ascii_digit())
            && fraction.bytes().all(|b| b.is_ascii_digit())
            && fraction.len() <= 2,
        "invalid BN evolution factor"
    );
    let whole = whole.parse::<u16>()?;
    ensure!(whole <= 100, "invalid BN evolution factor");
    let hundredths = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u16>()? * 10,
        _ => fraction.parse::<u16>()?,
    };
    Ok(whole * 100 + hundredths)
}

impl NativeEvolution {
    pub(super) fn read(turn: u32, calendar_start: i64, options: Option<&[u8]>) -> Result<Self> {
        let mut clock = Self {
            turn,
            calendar_start,
            day_offset: 0,
            factor: 200,
            max_iters: 5,
            always_evolve: false,
            animal_scaling: 0,
            season_days: 30,
            options: NativeOptions::default(),
        };
        if let Some(bytes) = options {
            let rows: Vec<Value> =
                serde_json::from_slice(bytes).context("invalid BN world options")?;
            let mut seen = BTreeSet::new();
            for row in &rows {
                let Some(
                    name @ ("MONSTER_UPGRADE_FACTOR"
                    | "EVOLVE_MAX_ITERS"
                    | "ALWAYS_EVOLVE"
                    | "ANIMAL_LIFE_CYCLE_SCALING"
                    | "SEASON_LENGTH"),
                ) = row["name"].as_str()
                else {
                    continue;
                };
                ensure!(seen.insert(name), "duplicate BN world option {name}");
                let value = &row["value"];
                let text = value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string());
                match name {
                    "MONSTER_UPGRADE_FACTOR" => clock.factor = factor(&text)?,
                    "EVOLVE_MAX_ITERS" => clock.max_iters = text.parse()?,
                    "ALWAYS_EVOLVE" => clock.always_evolve = text.parse()?,
                    "ANIMAL_LIFE_CYCLE_SCALING" => {
                        clock.animal_scaling = text.strip_suffix('%').unwrap_or(&text).parse()?
                    }
                    "SEASON_LENGTH" => clock.season_days = text.parse()?,
                    _ => unreachable!(),
                }
            }
        }
        ensure!(
            clock.valid(turn, calendar_start),
            "invalid BN evolution options"
        );
        Ok(clock)
    }

    pub(super) fn valid(self, turn: u32, start: i64) -> bool {
        self.turn == turn
            && self.calendar_start == start
            && (i64::from(i32::MIN)..=i64::from(turn)).contains(&start)
            && (-3650..=3650).contains(&self.day_offset)
            && self.factor <= 10_000
            && self.max_iters <= 200
            && self.animal_scaling <= 1000
            && (14..=127).contains(&self.season_days)
            && self.options.valid()
    }
}
