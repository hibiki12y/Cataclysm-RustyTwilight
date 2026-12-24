//! What BN keeps for its Lua mods: the saved values of each mod in
//! `lua_state.json` and the character variables that a mod set with
//! `set_value`. The import only reads and bounds them. Nothing here runs a
//! script, so an import also works in a build without the `lua` feature.
use super::BnSave;
use crate::world::World;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Mods in one `lua_state.json`.
const MAX_MODS: usize = 256;
/// Table nesting. BN writes mod tables that are a few levels deep.
const MAX_DEPTH: usize = 16;
/// Keys and values of all tables of the file.
const MAX_NODES: usize = 1 << 16;
const MAX_TEXT: usize = 1 << 16;
const MAX_NAME: usize = 128;
const MAX_VARIABLES: usize = 1024;
const MAX_VARIABLE_TEXT: usize = 4096;
/// Dialogue variables belong to the talk of the actors.
const DIALOGUE: &str = "npctalk_var_";

/// One value of a Lua table, as BN writes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(in crate::world) enum LuaValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Table(Vec<(LuaValue, LuaValue)>),
}

type Table = Vec<(LuaValue, LuaValue)>;

/// The saved values of the Lua mods and the variables of the character.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct LuaState {
    /// A mod that saved nothing has no entry.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mods: BTreeMap<String, Table>,
    /// `Character::values` without the dialogue variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    variables: BTreeMap<String, String>,
}

fn name(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_NAME && !text.chars().any(char::is_control)
}

impl LuaState {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.mods.is_empty() && self.variables.is_empty()
    }

    #[cfg(feature = "lua")]
    pub(in crate::world) fn variables(&self) -> &BTreeMap<String, String> {
        &self.variables
    }

    pub(in crate::world) fn mods(&self) -> impl Iterator<Item = &str> {
        self.mods.keys().map(String::as_str)
    }

    /// `state.mods` are never restored into `mod_storage` yet, so keep them
    /// all and name each mod in a notice. Only the character variables are
    /// cleared once `start_rpg` has read them.
    #[cfg(feature = "lua")]
    pub(in crate::world) fn clear_variables(&mut self) {
        self.variables.clear();
    }

    /// Recheck bounds after deserializing a CRT checkpoint directly.
    pub(super) fn validate(&self, in_wave: bool) -> Result<()> {
        ensure!(
            in_wave || self.is_empty(),
            "earlier BN import cannot contain Lua state"
        );
        ensure!(
            self.mods.len() <= MAX_MODS,
            "too many mods in BN lua_state.json"
        );
        let mut nodes = 0;
        for (id, rows) in &self.mods {
            ensure!(name(id), "invalid mod name in BN lua_state.json");
            validate_table(rows, 1, &mut nodes)
                .with_context(|| format!("saved Lua values of the mod {id}"))?;
        }
        ensure!(
            self.variables.len() <= MAX_VARIABLES,
            "too many BN character variables"
        );
        for (key, text) in &self.variables {
            ensure!(
                !key.starts_with(DIALOGUE) && name(key) && text.len() <= MAX_VARIABLE_TEXT,
                "invalid BN character variable"
            );
        }
        Ok(())
    }

    /// The variables that a mod set on the character.
    pub(super) fn read_variables(values: Option<&serde_json::Map<String, Value>>) -> Result<Self> {
        let mut variables = BTreeMap::new();
        for (key, value) in values.into_iter().flatten() {
            if key.starts_with(DIALOGUE) {
                continue;
            }
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => anyhow::bail!("invalid BN character variable {key}"),
            };
            ensure!(
                name(key) && text.len() <= MAX_VARIABLE_TEXT,
                "invalid BN character variable"
            );
            variables.insert(key.clone(), text);
        }
        ensure!(
            variables.len() <= MAX_VARIABLES,
            "too many BN character variables"
        );
        Ok(Self {
            variables,
            ..Self::default()
        })
    }

    /// `lua_state.json`: one table for each active mod. Userdata of a mod,
    /// such as a coordinate, is left out and reported.
    fn read_mods(&mut self, json: &[u8], warnings: &mut BTreeSet<String>) -> Result<()> {
        let root: Value = serde_json::from_slice(json).context("invalid BN lua_state.json")?;
        let root = root
            .as_object()
            .context("BN lua_state.json must be an object")?;
        ensure!(root.len() <= MAX_MODS, "too many mods in BN lua_state.json");
        let mut nodes = 0;
        for (id, table) in root {
            ensure!(name(id), "invalid mod name in BN lua_state.json");
            let mut left_out = false;
            let rows = read_table(table, 1, &mut nodes, &mut left_out)
                .with_context(|| format!("saved Lua values of the mod {id}"))?;
            if left_out {
                warnings.insert(format!("Saved Lua userdata of the mod {id} was omitted."));
            }
            if !rows.is_empty() {
                self.mods.insert(id.clone(), rows);
            }
        }
        Ok(())
    }
}

fn validate_table(rows: &Table, depth: usize, nodes: &mut usize) -> Result<()> {
    ensure!(depth <= MAX_DEPTH, "Lua table is nested too deep");
    for (key, value) in rows {
        *nodes = nodes
            .checked_add(2)
            .filter(|&n| n <= MAX_NODES)
            .context("too many values in BN lua_state.json")?;
        validate_value(key, depth, nodes)?;
        validate_value(value, depth, nodes)?;
    }
    Ok(())
}

fn validate_value(value: &LuaValue, depth: usize, nodes: &mut usize) -> Result<()> {
    match value {
        LuaValue::Bool(_) | LuaValue::Int(_) => Ok(()),
        LuaValue::Float(n) => {
            ensure!(n.is_finite(), "invalid Lua float");
            Ok(())
        }
        LuaValue::Text(text) => {
            ensure!(text.len() <= MAX_TEXT, "oversize Lua string");
            Ok(())
        }
        LuaValue::Table(rows) => validate_table(rows, depth + 1, nodes),
    }
}

fn read_table(data: &Value, depth: usize, nodes: &mut usize, left_out: &mut bool) -> Result<Table> {
    ensure!(depth <= MAX_DEPTH, "Lua table is nested too deep");
    let object = data
        .as_object()
        .context("recursive or malformed Lua table")?;
    ensure!(
        object.keys().all(|k| k == "entries"),
        "unknown member of a Lua table"
    );
    let Some(entries) = object.get("entries") else {
        return Ok(Vec::new());
    };
    let entries = entries.as_array().context("malformed Lua table entries")?;
    ensure!(entries.len() % 2 == 0, "Lua table with a key and no value");
    let mut rows = Vec::with_capacity(entries.len() / 2);
    for pair in entries.chunks(2) {
        *nodes += 2;
        ensure!(*nodes <= MAX_NODES, "too many values in BN lua_state.json");
        let key = read_value(&pair[0], depth, nodes, left_out)?;
        let value = read_value(&pair[1], depth, nodes, left_out)?;
        match (key, value) {
            (Some(key), Some(value)) => rows.push((key, value)),
            _ => *left_out = true,
        }
    }
    Ok(rows)
}

/// None for what a mod table can hold in BN and this program cannot.
fn read_value(
    value: &Value,
    depth: usize,
    nodes: &mut usize,
    left_out: &mut bool,
) -> Result<Option<LuaValue>> {
    let object = value.as_object().context("malformed Lua value")?;
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .context("Lua value without a type")?;
    let data = object.get("data");
    let wrong = || format!("invalid Lua {kind}");
    Ok(Some(match kind {
        "bool" => LuaValue::Bool(data.and_then(Value::as_bool).with_context(wrong)?),
        "int" => LuaValue::Int(data.and_then(Value::as_i64).with_context(wrong)?),
        "float" => {
            let n = data.and_then(Value::as_f64).with_context(wrong)?;
            ensure!(n.is_finite(), "invalid Lua float");
            LuaValue::Float(n)
        }
        "string" => {
            let text = data.and_then(Value::as_str).with_context(wrong)?;
            ensure!(text.len() <= MAX_TEXT, "oversize Lua string");
            LuaValue::Text(text.to_owned())
        }
        "lua_table" => LuaValue::Table(read_table(
            data.with_context(wrong)?,
            depth + 1,
            nodes,
            left_out,
        )?),
        "userdata" => return Ok(None),
        other => anyhow::bail!("unknown Lua value type {other}"),
    }))
}

impl BnSave {
    /// The saved values of the mods of a world import.
    pub(super) fn read_lua_mods(&mut self, json: Option<&[u8]>) -> Result<()> {
        if let Some(json) = json {
            self.lua_state.read_mods(json, &mut self.warnings)?;
        }
        Ok(())
    }
}

impl World<'_> {
    /// What the import could not do with the saved values of the Lua mods:
    /// a mod that is not enabled never runs, and a mod that runs may keep
    /// values that this game cannot restore. Names the mod each time.
    pub fn lua_import_notices(&self) -> Vec<String> {
        let Some(state) = &self.lua_import else {
            return Vec::new();
        };
        state
            .mods()
            .map(|id| {
                if self.lua_runs(id) {
                    format!("Saved Lua values of the mod {id} are not restored.")
                } else {
                    format!(
                        "Saved Lua values of the mod {id} were not run: the mod is not enabled."
                    )
                }
            })
            .collect()
    }

    #[cfg(feature = "lua")]
    fn lua_runs(&self, id: &str) -> bool {
        self.lua_session.as_ref().is_some_and(|s| s.runs(id))
    }

    #[cfg(not(feature = "lua"))]
    fn lua_runs(&self, _id: &str) -> bool {
        false
    }
}
