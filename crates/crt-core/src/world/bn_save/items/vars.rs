//! `item_vars` hold whatever BN code and mods attach to a single item. The
//! other steps read the variables that CRT has rules for.
use super::{Inventory, Row};
use crate::character::{RobotItemState, StartingItem};
use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::str::FromStr;

/// The variables of one item. BN has written each value as a string. Numbers
/// come from edited saves.
#[derive(Clone, Copy)]
pub(super) struct Vars<'r>(Option<&'r Map<String, Value>>);

impl<'r> Vars<'r> {
    /// Like BN, ignore a value that is not an object.
    pub(super) fn read(raw: &'r Value) -> Self {
        Self(raw["item_vars"].as_object())
    }

    pub(super) fn get(self, name: &str) -> Option<&'r Value> {
        self.0?.get(name)
    }

    /// A number, or None when the item has no such variable.
    pub(super) fn number<T>(self, name: &str, error: &'static str) -> Result<Option<T>>
    where
        T: DeserializeOwned + FromStr,
        T::Err: std::error::Error + Send + Sync + 'static,
    {
        match self.get(name) {
            None => Ok(None),
            Some(Value::String(n)) => Ok(Some(n.parse().context(error)?)),
            Some(n) => Ok(Some(T::deserialize(n).context(error)?)),
        }
    }
}

impl Inventory<'_> {
    /// The native robot item rules keep the state of monster::to_item on one
    /// loose item without contents. Any other item loses it. Damage past BN's
    /// limit, or a label CRT cannot show, is left out alone.
    pub(super) fn read_robot(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        if !row.robot {
            return Ok(());
        }
        let mut robot = RobotItemState {
            damage: row.robot_damage()?.unwrap_or(0),
            label: None,
            friendly: row.tagged(&["SPAWN_FRIENDLY"]),
            hostile: row.tagged(&["SPAWN_HOSTILE"]),
            unavailable: row.active
                || row.tagged(&["RADIO_MOD"])
                || row.vars.get("place_monster_override").is_some(),
        };
        if let Some(label) = row.vars.get("item_label") {
            // BN's rename_pet accepts a blank name. Keep the rest of
            // the state, as damage past the limit keeps the rest too.
            let named = RobotItemState {
                label: Some(label.as_str().context("invalid BN item label")?.to_owned()),
                ..Default::default()
            };
            if named.valid() {
                robot.label = named.label;
            } else {
                self.warnings
                    .insert("A robot item name CRT cannot show was omitted.".into());
            }
        }
        gear.robot = robot.nonempty();
        Ok(())
    }
}
