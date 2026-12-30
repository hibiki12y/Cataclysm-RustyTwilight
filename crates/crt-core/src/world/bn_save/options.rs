//! The world options of a BN world that change the rules of CRT. A setting
//! comes from the same list as every other option, see
//! [`crate::catalog::GameOptions`]: the data and mods outrank the file
//! `worldoptions.json`, which only arrives as text.

use crate::catalog::{world_default, GameOptions};
use crate::character::SkillRust;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// Settings that differ from the defaults of BN. The whole value is left out
/// of a checkpoint while every setting has its default.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(in crate::world) struct NativeOptions {
    /// ROT_RATE in hundredths. Zero stops spoilage.
    pub rot: u16,
    /// CONSTRUCTION_SCALING in percent. Zero makes a building instant.
    pub construction: u16,
    /// CRAFTING_SPEED_MULT in percent. Zero makes a recipe instant.
    pub crafting: u16,
    /// SKILL_RUST, unless it is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rust: Option<SkillRust>,
    /// ETERNAL_SEASON, with the initial season of the world.
    pub eternal: Option<u8>,
    /// RAD_MUTATION off means that radiation never mutates the survivor.
    pub no_radiation_mutation: bool,
    /// NPC_DENSITY in thousandths, if RANDOM_NPC is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub random_npcs: Option<u32>,
}

impl Default for NativeOptions {
    fn default() -> Self {
        Self {
            rot: 100,
            construction: 100,
            crafting: 100,
            eternal: None,
            rust: None,
            no_radiation_mutation: false,
            random_npcs: None,
        }
    }
}

/// BN's spelling of "instant": a multiplier of 9999 for a setting of zero.
const INSTANT: u64 = 9999;

impl NativeOptions {
    pub(in crate::world) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The settings that a new world of CRT was set up with. The calendar
    /// and the start of residents read theirs elsewhere.
    pub(in crate::world) fn of_new_world(options: &GameOptions, mods: bool) -> Self {
        let scaled = |name: &str, scale: f64, default: u16| {
            options
                .asked_number(name, mods)
                .map_or(default, |n| (n * scale).round() as u16)
        };
        let plain = Self::default();
        Self {
            rot: scaled("ROT_RATE", 100., plain.rot),
            construction: scaled("CONSTRUCTION_SCALING", 1., plain.construction),
            crafting: scaled("CRAFTING_SPEED_MULT", 1., plain.crafting),
            ..plain
        }
    }

    pub(in crate::world) fn valid(self) -> bool {
        self.rot <= 10_000
            && self.construction <= 1000
            && self.crafting <= 1000
            && self.eternal.map_or(true, |season| season < 4)
            && self.random_npcs.map_or(true, |d| d <= 100_000)
    }

    /// Read the settings of `worldoptions.json` over the options of the data
    /// and return the notices for settings that CRT reads and does not play.
    /// `initial_season` is the `initial_season` of the BN save.
    pub(super) fn read(
        data: &GameOptions,
        file: Option<&[u8]>,
        initial_season: u8,
    ) -> Result<(Self, BTreeSet<String>)> {
        let mut options = data.clone();
        if let Some(bytes) = file {
            let rows: Vec<Value> =
                serde_json::from_slice(bytes).context("invalid BN world options")?;
            for row in &rows {
                let Some(name) = row["name"].as_str() else {
                    continue;
                };
                let Some(default) = world_default(name) else {
                    continue;
                };
                let value = &row["value"];
                let text = value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_owned);
                match default.parse(&text) {
                    Ok(value) => {
                        options.set_world(name, value, default);
                    }
                    Err(_) if Self::NAMES.contains(&name) => {
                        bail!("invalid BN world option {name}")
                    }
                    Err(_) => {}
                }
            }
        }
        let scaled = |name: &str, scale: f64, default: u16, limit: u16| -> Result<u16> {
            let Some(n) = options.number(name) else {
                return Ok(default);
            };
            ensure!(n.is_finite() && n >= 0., "invalid BN world option {name}");
            let value = (n * scale).round();
            ensure!(value <= f64::from(limit), "invalid BN world option {name}");
            Ok(value as u16)
        };
        let mut read = Self::default();
        read.rot = scaled("ROT_RATE", 100., read.rot, 10_000)?;
        read.construction = scaled("CONSTRUCTION_SCALING", 1., read.construction, 1000)?;
        read.crafting = scaled("CRAFTING_SPEED_MULT", 1., read.crafting, 1000)?;
        read.eternal = options
            .bool("ETERNAL_SEASON")
            .filter(|eternal| *eternal)
            .map(|_| initial_season);
        read.no_radiation_mutation = options.bool("RAD_MUTATION") == Some(false);
        ensure!(read.valid(), "invalid BN world options");
        let notices = options
            .world_without_effect()
            .map(|name| format!("The world option {name} is read, but it has no effect here."))
            .collect();
        Ok((read, notices))
    }

    /// NPC_DENSITY in thousandths, if the world file or the data turns
    /// RANDOM_NPC on. As in BN, a row of the data outranks the file.
    pub(super) fn random_npcs(data: &GameOptions, file: Option<&[u8]>) -> Result<Option<u32>> {
        let rows: Vec<Value> = match file {
            Some(bytes) => serde_json::from_slice(bytes).context("invalid BN world options")?,
            None => Vec::new(),
        };
        let mut options = data.clone();
        for row in &rows {
            let Some(name @ ("RANDOM_NPC" | "NPC_DENSITY")) = row["name"].as_str() else {
                continue;
            };
            let default = world_default(name).context("unknown world option")?;
            let value = &row["value"];
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            let value = default
                .parse(&text)
                .map_err(|_| anyhow::anyhow!("invalid BN world option {name}"))?;
            options.set_world(name, value, default);
        }
        if options.bool("RANDOM_NPC") != Some(true) {
            return Ok(None);
        }
        let density = options.number("NPC_DENSITY").unwrap_or(0.1);
        ensure!(
            (0. ..=100.).contains(&density),
            "invalid BN world option NPC_DENSITY"
        );
        Ok(Some((density * 1000.).round() as u32))
    }

    /// SKILL_RUST of the world file, else of the data.
    pub(super) fn skill_rust(data: &GameOptions, file: Option<&[u8]>) -> Result<Option<SkillRust>> {
        let rows: Vec<Value> = match file {
            Some(bytes) => serde_json::from_slice(bytes).context("invalid BN world options")?,
            None => Vec::new(),
        };
        let world = rows
            .iter()
            .find(|row| row["name"] == "SKILL_RUST")
            .and_then(|row| row["value"].as_str());
        Ok(world
            .or_else(|| data.text("SKILL_RUST"))
            .and_then(SkillRust::from_option)
            .filter(|mode| *mode != SkillRust::Off))
    }

    /// The options that only this module reads. The season length and the
    /// options of the monsters have their own readers.
    const NAMES: [&'static str; 5] = [
        "CONSTRUCTION_SCALING",
        "CRAFTING_SPEED_MULT",
        "ETERNAL_SEASON",
        "RAD_MUTATION",
        "ROT_RATE",
    ];

    /// The speed of crafting for a plain speed, both in hundredths. BN
    /// divides by the setting, so zero is a very fast action.
    pub(in crate::world) fn crafting_speed(self, plain: u32) -> u32 {
        let speed = match self.crafting {
            0 => u64::from(plain) * INSTANT,
            percent => u64::from(plain) * 100 / u64::from(percent),
        };
        speed.clamp(1, u64::from(u32::MAX)) as u32
    }

    /// The moves of a building project. Zero scaling leaves one move.
    pub(in crate::world) fn construction_moves(self, moves: u32) -> u32 {
        if self.construction == 100 {
            return moves;
        }
        let scaled = u64::from(moves) * u64::from(self.construction);
        scaled.div_ceil(100).clamp(1, u64::from(u32::MAX)) as u32
    }

    /// Rot seconds an hour at `rate`, after ROT_RATE.
    pub(in crate::world) fn rot_rate(self, rate: u32) -> u32 {
        (u64::from(rate) * u64::from(self.rot) / 100).min(u64::from(u32::MAX)) as u32
    }
}
