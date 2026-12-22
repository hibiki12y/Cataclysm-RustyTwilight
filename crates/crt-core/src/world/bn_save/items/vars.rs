//! `item_vars` hold whatever BN code and mods attach to a single item. The
//! other steps read the variables that CRT has rules for. All others go into
//! the item's [`NativeItemState`] with the value BN wrote.
use super::{Inventory, Row};
use crate::character::{NativeItemState, RobotItemState, StartingItem};
use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, str::FromStr};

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

    fn iter(self) -> impl Iterator<Item = (&'r String, &'r Value)> {
        self.0.into_iter().flatten()
    }
}

/// BN's cable_connection_data and the older names that reset_cable erases.
const CABLE_ENDS: [&str; 8] = [
    "p1",
    "p2",
    "source_p1",
    "source_p2",
    "state",
    "source_x",
    "source_y",
    "source_z",
];

impl Inventory<'_> {
    /// Another step turns this variable into state of its own, or BN itself
    /// drops it. A second copy would go stale during play.
    fn reads(&self, row: &Row<'_>, name: &str) -> bool {
        match name {
            // item::io erases both after loading.
            "item_label_type" | "item_note_type" => true,
            "item::mode" | "dirt" => self.data.gun_stats(row.kind).is_some(),
            "gas_absorbed" | "overwrite_env_resist" => {
                self.data.gas_mask_filter(row.kind).is_some()
            }
            "last_relic_process" | "relic_was_in_inventory" => row.def.self_charge.is_some(),
            "item_label" => row.robot,
            // Marks armor that an animal wears, until it is taken off.
            "pet_armor" => row.def.pet_armor.is_some(),
            // contain_monster describes the captive with these. CRT computes
            // the weight, and release_monster erases both.
            "name" | "weight" => row.def.use_actions.contains("CAPTURE_MONSTER_ACT"),
            // Loose cables start disconnected.
            _ => CABLE_ENDS.contains(&name) && row.def.use_actions.contains("CABLE_ATTACH"),
        }
    }

    /// Collect what no other step reads.
    pub(super) fn unread_state(&mut self, row: &Row<'_>) -> Option<NativeItemState> {
        let mut vars = BTreeMap::new();
        for (name, value) in row.vars.iter() {
            if self.reads(row, name) {
                continue;
            }
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(_) | Value::Bool(_) => value.to_string(),
                _ => {
                    self.warnings
                        .insert("Item variables that BN cannot read were omitted.".into());
                    continue;
                }
            };
            vars.insert(name.clone(), text);
        }
        let state = NativeItemState {
            vars,
            ..Default::default()
        }
        .nonempty()?;
        // Poured charges merge and split. They have no lasting identity.
        let omitted = if row.def.liquid && row.def.count_by_charges {
            "Variables saved on a liquid were omitted."
        } else if !state.valid() {
            "Oversized item variables were omitted."
        } else {
            return Some(state);
        };
        self.warnings.insert(omitted.into());
        None
    }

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
