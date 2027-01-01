//! Every game option by name, in the order of the active mods.
//!
//! BN keeps EXTERNAL_OPTION rows above the settings of the world and of the
//! player: options_manager::get_option looks at external_overrides first,
//! and load_external_option lets the last row win. The readers in the other
//! catalog modules see one final row per name.
//!
//! A row that BN would reject must not stop the load when no reader needs it:
//! earlier releases ignored every option without a reader, and their campaigns
//! must resume. A reader that cannot use its row stops the load and names it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod built_in;
mod misfit;
#[cfg(test)]
mod tests;

pub use misfit::{OptionFault, OptionMisfit, Wanted};

/// The default that BN declares for a world setting, if CRT knows the name.
pub fn world_default(name: &str) -> Option<OptionValue> {
    built_in::default(name)
}

/// Options that change play in CRT. Add a name together with its rule.
/// SKILL_TRAINING_SPEED depends on its value, see [`GameOption::applied`],
/// and the spawn rates of items are named in `mapgen::spawn_rates`.
const APPLIED: [&str; 39] = [
    "ALWAYS_SHOW_MANA",
    "BALANCED_MUTATIONS",
    "CBM_SLOTS_ENABLED",
    "DISABLE_ROBOT_RESPONSE",
    "DISPERSION_PER_GUN_DAMAGE",
    "FUNGUS_ADVANCED_CREATURES_THRESHOLD",
    "FUNGUS_SPORE_CHANCE",
    "FUNGUS_SPORE_CREATURES_THRESHOLD",
    "FUNGUS_SPREAD_ON_FLAT_TILES_ALLOWED",
    "GUN_DISPERSION_DIVIDER",
    "MAGIC_STAT_SCALING_PERCENT",
    "MANA_REGEN_FLAT",
    "MANA_REGEN_HOURS_RATE",
    "MANA_REGEN_IS_FLAT",
    "MANUAL_BIONIC_INSTALLATION",
    "MIN_MOVE_COST",
    "MON_FUNGALOID_YOUNG_ALLOWED",
    "MON_FUNGALOID_YOUNG_SPAWN_BASE_RATE",
    "MON_FUNGALOID_YOUNG_SPAWN_BUBBLE_CREATURES_DIVIDER",
    "NO_NPC_FOOD",
    "NO_VITAMINS",
    "NPC_HEALING_RATE",
    "PATHFINDING_ALPHA_DEFAULT",
    "PATHFINDING_DEFAULT_IS_OVERRIDE",
    "PATHFINDING_H_COEFF_DEFAULT",
    "PATHFINDING_MAX_F_COEFF_DEFAULT",
    "PATHFINDING_MAX_F_LIMIT_BASED_ON_MAX_DIST",
    "PATHFINDING_MOB_PRESENCE_PENALTY_DEFAULT",
    "PATHFINDING_RANGE_MULT",
    "PLAYER_BASE_STAMINA_BURN_RATE",
    "PLAYER_BASE_STAMINA_REGEN_RATE",
    "PLAYER_FATIGUE_RATE",
    "PLAYER_HEALING_RATE",
    "PLAYER_HUNGER_RATE",
    "PLAYER_MAX_STAMINA",
    "PLAYER_THIRST_RATE",
    "RESTOCK_DELAY_MULT",
    "STATS_THROUGH_KILLS",
    "UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE",
];

/// World settings that an imported BN world applies, see
/// `world::bn_save::options`. They are not in [`APPLIED`], because a new
/// campaign has no world file and its mods still have no effect on them.
const WORLD_APPLIED: [&str; 11] = [
    "ALWAYS_EVOLVE",
    "ANIMAL_LIFE_CYCLE_SCALING",
    "CONSTRUCTION_SCALING",
    "CRAFTING_SPEED_MULT",
    "ETERNAL_SEASON",
    "EVOLVE_MAX_ITERS",
    "MONSTER_UPGRADE_FACTOR",
    "RAD_MUTATION",
    "ROT_RATE",
    "SEASON_LENGTH",
    "SKILL_RUST",
];

/// Data and mods set these, but no BN code reads them.
const UNUSED: [&str; 3] = ["CRAZY", "DISABLE_ANIMAL_CLASH", "SKILLS_THROUGH_KILLS"];

/// Two rows in one mod are a mistake here, because the file order would
/// decide. CRT has always refused them. Other options take the last row.
const ONCE: [&str; 9] = [
    "DISPERSION_PER_GUN_DAMAGE",
    "GUN_DISPERSION_DIVIDER",
    "MIN_MOVE_COST",
    "PLAYER_BASE_STAMINA_BURN_RATE",
    "PLAYER_BASE_STAMINA_REGEN_RATE",
    "PLAYER_FATIGUE_RATE",
    "PLAYER_HUNGER_RATE",
    "PLAYER_MAX_STAMINA",
    "PLAYER_THIRST_RATE",
];

/// A value with the type that its `stype` declares.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OptionValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

impl fmt::Display for OptionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => value.fmt(f),
            Self::Int(value) => value.fmt(f),
            Self::Float(value) => value.fmt(f),
            Self::Text(value) => value.fmt(f),
        }
    }
}

impl OptionValue {
    /// The value of a row, or None if it does not match the declared type.
    /// Like JsonIn::get_int, cut the fraction of a whole number.
    fn read(name: &str, record: &Value) -> Option<Self> {
        let value = &record["value"];
        // CRT has always read these by their value, whatever the stype says.
        let stype = match name {
            "PLAYER_HEALING_RATE" | "SKILL_TRAINING_SPEED" => "float",
            "MANA_REGEN_IS_FLAT" => "bool",
            "MAGIC_STAT_SCALING_PERCENT" | "MANA_REGEN_FLAT" | "MANA_REGEN_HOURS_RATE" => "int",
            _ => record["stype"].as_str()?,
        };
        match stype {
            "bool" => value.as_bool().map(Self::Bool),
            "int" => value
                .as_i64()
                .or_else(|| value.as_f64().filter(|n| n.abs() < 9e15).map(|n| n as i64))
                .map(Self::Int),
            "float" => value.as_f64().map(Self::Float),
            "string" => value.as_str().map(|text| Self::Text(text.to_owned())),
            _ => None,
        }
    }

    /// Read the text form of worldoptions.json with the type of `self`, as
    /// cOpt::setValue( std::string ) does. Unlike BN, reject a malformed number.
    pub fn parse(&self, text: &str) -> Result<Self> {
        Ok(match self {
            Self::Bool(_) => Self::Bool(matches!(text, "True" | "true" | "T" | "t")),
            Self::Int(_) => {
                let text = text.trim();
                Self::Int(text.strip_suffix('%').unwrap_or(text).trim_end().parse()?)
            }
            Self::Float(_) => Self::Float(
                text.trim()
                    .parse()
                    .ok()
                    .filter(|n: &f64| n.is_finite())
                    .context("expected a finite number")?,
            ),
            Self::Text(_) => Self::Text(text.to_owned()),
        })
    }

    fn same_type(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    /// BN's string selectors leave the previous setting untouched when a
    /// later mod supplies a choice outside the list.
    fn recognized_choice(&self, name: &str) -> bool {
        match (name, self) {
            ("CHARACTER_POINT_POOLS", Self::Text(value)) => {
                matches!(value.as_str(), "any" | "multi_pool" | "no_freeform")
            }
            ("STARTING_NPC", Self::Text(value)) => {
                matches!(value.as_str(), "always" | "never" | "scenario")
            }
            _ => true,
        }
    }
}

/// The final value of one option and where it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct GameOption {
    pub value: OptionValue,
    /// The value without mods or world settings. None if only a mod names it
    /// and BN has no default for it.
    pub default: Option<OptionValue>,
    /// The mod that set the value last. None for the core data and the world.
    pub mod_id: Option<String>,
    origin: Origin,
}

/// Who set an option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    /// A row in the data, which outranks every setting of the world.
    Data,
    /// The files of an imported BN world.
    World,
    /// The player, when they set up a world of CRT. The setup offers only
    /// options that have an effect.
    Setup,
}

impl GameOption {
    fn is_from_data(&self) -> bool {
        self.origin == Origin::Data
    }

    /// CRT can only switch training off, and only while the scripts of the
    /// mod that asks for it run.
    fn applied(&self, name: &str, scripts: &[String]) -> bool {
        // Scenario geography reads these data overrides. They cannot
        // rearrange an imported world's already generated terrain.
        match name {
            "CITY_SIZE" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Int(0..=16))
            }
            "CITY_SPACING" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Int(0..=8))
            }
            "SPECIALS_SPACING" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Int(-1..=72))
            }
            "SPECIALS_DENSITY" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Float(n) if (0.01..=10.0).contains(&n));
            }
            "DISTANCE_INITIAL_VISIBILITY" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Int(3..=20));
            }
            "CIRCLEDIST" if self.is_from_data() => {
                return matches!(self.value, OptionValue::Bool(_))
            }
            "BLACK_ROAD" | "STATIC_NPC" | "ENFORCE_PROFESSION_AGE_RANGE" => {
                return matches!(self.value, OptionValue::Bool(_));
            }
            "CHARACTER_POINT_POOLS" | "STARTING_NPC" => {
                return matches!(self.value, OptionValue::Text(_))
                    && self.value.recognized_choice(name);
            }
            "INITIAL_STAT_POINTS"
            | "INITIAL_TRAIT_POINTS"
            | "INITIAL_SKILL_POINTS"
            | "MAX_TRAIT_POINTS" => {
                return matches!(self.value, OptionValue::Int(0..=1000));
            }
            _ => {}
        }
        if name == "SKILL_TRAINING_SPEED" {
            return cfg!(feature = "lua")
                && self.value == OptionValue::Float(0.0)
                && self.mod_id.as_ref().is_some_and(|id| scripts.contains(id));
        }
        if name == "SKILL_RUST" {
            let mode = |v| crate::character::SkillRust::from_option(v).is_some();
            return matches!(&self.value, OptionValue::Text(value) if mode(value));
        }
        APPLIED.contains(&name)
            || crate::mapgen::spawn_rates::reads(name)
            || self.is_from_data() && crate::setup::fits(name, &self.value)
    }
}

/// All options of a catalog. A world can take a copy and add its own settings.
#[derive(Clone, Debug, Default)]
pub struct GameOptions {
    entries: BTreeMap<String, GameOption>,
    ignored: BTreeSet<String>,
}

impl GameOptions {
    /// Use the same radius when generating neighboring overmaps and
    /// revealing the survivor's starting surroundings in the client.
    pub fn initial_visibility(&self) -> u32 {
        self.int("DISTANCE_INITIAL_VISIBILITY")
            .unwrap_or(15)
            .clamp(3, 20) as u32
    }

    pub fn get(&self, name: &str) -> Option<&GameOption> {
        self.entries.get(name)
    }

    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.get(name)?.value {
            OptionValue::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub fn int(&self, name: &str) -> Option<i64> {
        match self.get(name)?.value {
            OptionValue::Int(value) => Some(value),
            _ => None,
        }
    }

    /// A whole number is a number too.
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.get(name)?.value {
            OptionValue::Float(value) => Some(value),
            OptionValue::Int(value) => Some(value as f64),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match &self.get(name)?.value {
            OptionValue::Text(value) => Some(value),
            _ => None,
        }
    }

    /// Add a setting of the world and say whether it counts. As in BN, a row
    /// in the core data or in a mod outranks it.
    pub fn set_world(&mut self, name: &str, value: OptionValue, default: OptionValue) -> bool {
        self.set(name, value, default, Origin::World)
    }

    /// The same options under what a player chose for a new world. A choice
    /// that an earlier setup made does not remain.
    pub(crate) fn chosen<'a>(
        &self,
        choices: impl IntoIterator<Item = (&'a str, OptionValue, OptionValue)>,
    ) -> Self {
        let mut options = self.clone();
        options
            .entries
            .retain(|_, option| option.origin != Origin::Setup);
        for (name, value, default) in choices {
            options.set(name, value, default, Origin::Setup);
        }
        options
    }

    /// A setting that a new world applies only if somebody set it: the player,
    /// or with `mods` a row in the data. A world with BN's default keeps the
    /// rules that CRT had before the setting.
    pub(crate) fn asked(&self, name: &str, mods: bool) -> Option<&OptionValue> {
        self.get(name)
            .filter(|option| match option.origin {
                Origin::Setup => true,
                Origin::Data => mods && crate::setup::fits(name, &option.value),
                Origin::World => false,
            })
            .map(|option| &option.value)
    }

    pub(crate) fn asked_number(&self, name: &str, mods: bool) -> Option<f64> {
        match self.asked(name, mods)? {
            OptionValue::Float(value) => Some(*value),
            OptionValue::Int(value) => Some(*value as f64),
            _ => None,
        }
    }

    pub(crate) fn asked_int(&self, name: &str, mods: bool) -> Option<i64> {
        match self.asked(name, mods)? {
            OptionValue::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn asked_bool(&self, name: &str, mods: bool) -> Option<bool> {
        match self.asked(name, mods)? {
            OptionValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The mod or the core data that fixes this option.
    pub(crate) fn fixed(&self, name: &str) -> Option<&GameOption> {
        self.get(name).filter(|option| option.is_from_data())
    }

    fn set(
        &mut self,
        name: &str,
        value: OptionValue,
        default: OptionValue,
        origin: Origin,
    ) -> bool {
        if self.get(name).is_some_and(|option| option.is_from_data()) {
            return false;
        }
        self.entries.insert(
            name.to_owned(),
            GameOption {
                value,
                default: Some(default),
                mod_id: None,
                origin,
            },
        );
        true
    }

    /// Options that differ from their default, matter in BN and have no
    /// effect in CRT. Each name appears once, however many mods set it.
    /// `scripts` lists the mods whose Lua scripts run.
    pub fn without_effect<'a>(
        &'a self,
        scripts: &'a [String],
    ) -> impl Iterator<Item = (&'a str, &'a GameOption)> {
        self.entries
            .iter()
            .map(|(name, option)| (name.as_str(), option))
            .filter(|(name, option)| {
                option.default.as_ref() != Some(&option.value)
                    && option.origin != Origin::Setup
                    && !option.applied(name, scripts)
                    && !UNUSED.contains(name)
            })
    }

    /// Settings of the world that differ from their default, matter in BN and
    /// are neither played by an imported world nor by a new campaign.
    pub fn world_without_effect(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|(name, option)| {
                !option.is_from_data()
                    && option.default.as_ref() != Some(&option.value)
                    && !option.applied(name, &[])
                    && !UNUSED.contains(&name.as_str())
                    && !WORLD_APPLIED.contains(&name.as_str())
            })
            .map(|(name, _)| name.as_str())
    }

    /// Options with a row that was left out, because its value or its stype
    /// does not match the type of the option. If a reader checks the type, such
    /// a row stops the load unless a later mod replaces it.
    pub fn ignored(&self) -> impl Iterator<Item = &str> {
        self.ignored.iter().map(String::as_str)
    }
}

/// The final row of a name and where it comes from.
struct Row {
    record: Value,
    layer: usize,
    mod_id: Option<String>,
    file: PathBuf,
    entry: usize,
}

impl Row {
    fn misfit(&self, name: &str, fault: OptionFault) -> OptionMisfit {
        OptionMisfit {
            name: name.to_owned(),
            fault,
            mod_id: self.mod_id.clone(),
            file: self.file.clone(),
            entry: self.entry,
        }
    }
}

/// Collects the rows while the files are read. `begin_mod` starts the next
/// layer, and without it all rows belong to the core data.
#[derive(Default)]
pub(super) struct Loader {
    options: GameOptions,
    rows: BTreeMap<String, Row>,
    /// The first option that one mod sets twice although the rule forbids it.
    twice: Option<OptionMisfit>,
    layer: usize,
    mod_id: Option<String>,
}

impl Loader {
    pub(super) fn begin_mod(&mut self, id: Option<&str>) {
        self.layer += 1;
        self.mod_id = id.map(str::to_owned);
    }

    /// Add entry number `entry` of a file. A row without a name has no effect.
    pub(super) fn add(&mut self, record: Value, file: &Path, entry: usize) {
        let Some(name) = record["name"].as_str().map(str::to_owned) else {
            return;
        };
        let row = Row {
            layer: self.layer,
            mod_id: self.mod_id.clone(),
            file: file.to_owned(),
            entry,
            record,
        };
        let repeated = self.rows.get(&name).is_some_and(|r| r.layer == self.layer);
        if repeated && ONCE.contains(&name.as_str()) {
            self.twice
                .get_or_insert_with(|| row.misfit(&name, OptionFault::Twice));
        }
        let previous = self.options.entries.get(&name).cloned();
        let default = match &previous {
            Some(option) => option.default.clone(),
            None => built_in::default(&name),
        };
        let known = previous.map(|option| option.value).or(default.clone());
        let value = OptionValue::read(&name, &row.record)
            .filter(|value| known.map_or(true, |known| known.same_type(value)));
        if let Some(value) = value {
            if !value.recognized_choice(&name) {
                return;
            }
            let default = match self.mod_id {
                None => Some(value.clone()),
                Some(_) => default,
            };
            self.options.entries.insert(
                name.clone(),
                GameOption {
                    value,
                    default,
                    mod_id: self.mod_id.clone(),
                    origin: Origin::Data,
                },
            );
        } else {
            self.options.ignored.insert(name.clone());
            if name == "SKILL_TRAINING_SPEED" {
                // Earlier releases trained as usual after an unreadable speed.
                self.options.entries.remove(&name);
            }
        }
        self.rows.insert(name, row);
    }

    /// Hand the final row of each option to a reader that keeps its own rules.
    pub(super) fn each(
        &self,
        mut read: impl FnMut(&str, &Value) -> Result<(), OptionFault>,
    ) -> Result<(), OptionMisfit> {
        if let Some(misfit) = &self.twice {
            return Err(misfit.clone());
        }
        for (name, row) in &self.rows {
            read(name, &row.record).map_err(|fault| row.misfit(name, fault))?;
        }
        Ok(())
    }

    pub(super) fn finish(self) -> GameOptions {
        self.options
    }
}
