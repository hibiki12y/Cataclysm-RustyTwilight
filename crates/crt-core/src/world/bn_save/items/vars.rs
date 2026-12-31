//! `item_vars` hold whatever BN code and mods attach to a single item. The
//! other steps read the variables that CRT has rules for. All others go into
//! the item's [`NativeItemState`] with the value BN wrote, unless every new
//! item of the type has the same one.
use super::{Inventory, Row};
use crate::character::{NativeItemState, RobotItemState, StartingItem};
use crate::Catalog;
use anyhow::{ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    str::FromStr,
};

/// Limit for the records that one importer keeps, counted as JSON text. The
/// survivor's own items and the world have one importer each. A checkpoint
/// holds the import and the live copy, so at most half of its size limit is
/// used even when both importers reach theirs.
pub(in crate::world::bn_save) const MAX_STATE_BYTES: usize = 4 << 20;

impl Row<'_> {
    /// BN `item::burnt`, which it leaves out when zero. A loose liquid has no
    /// state in CRT, and fire never asks for the value of its charges.
    fn burnt(&self) -> Result<u32> {
        if self.def.liquid && self.def.count_by_charges {
            return Ok(0);
        }
        let burnt = self.raw.get("burnt").map(i32::deserialize).transpose();
        let burnt = burnt.context("invalid BN item: burnt")?;
        Ok(burnt.unwrap_or(0).max(0) as u32)
    }
}

/// The variables of one item. BN has written each value as a string. Numbers
/// come from edited saves.
#[derive(Clone, Copy)]
pub(super) struct Vars<'r>(Option<&'r Map<String, Value>>);

impl<'r> Vars<'r> {
    /// Without variables if the value is not an object. A step that would
    /// then assume a default for required state calls [`Vars::well_formed`].
    pub(super) fn read(raw: &'r Value) -> Self {
        Self(raw["item_vars"].as_object())
    }

    pub(super) fn well_formed(raw: &Value, error: &'static str) -> Result<()> {
        ensure!(raw.get("item_vars").map_or(true, Value::is_object), error);
        Ok(())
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

/// The JSON text of a record. CRT divides a large stack into packs, and each
/// of them has a copy.
fn state_size(row: &Row<'_>, data: &Catalog, state: &NativeItemState) -> usize {
    // The same pack size as the placement, which copies the record.
    let packs = row.raw["charges"]
        .as_u64()
        .filter(|_| row.def.count_by_charges)
        .map_or(1, |n| {
            n.div_ceil(u64::from(crate::world::items::pack_size(data, row.kind)))
                .max(1)
        });
    serde_json::to_string(state)
        .map_or(usize::MAX, |text| text.len())
        .saturating_mul(usize::try_from(packs).unwrap_or(usize::MAX))
}

impl Inventory<'_> {
    /// Another step turns this variable into state of its own, or BN itself
    /// drops it. A second copy would go stale during play.
    fn reads(&self, row: &Row<'_>, name: &str) -> bool {
        match name {
            // item::io erases both after loading.
            "item_label_type" | "item_note_type" => true,
            // The constructor marks every gun and tool without a built-in
            // magazine. BN never reads the mark.
            "magazine_converted" => true,
            "craft_tools_fully_prepaid" => row.unfinished(),
            // CRT cannot fire some guns, and then neither has a meaning.
            "item::mode" | "dirt" => {
                row.def.kind == "GUN" || self.data.gun_stats(row.kind).is_some()
            }
            "gas_absorbed" | "overwrite_env_resist" => {
                self.data.gas_mask_filter(row.kind).is_some()
            }
            "last_relic_process" | "relic_was_in_inventory" => row.def.self_charge.is_some(),
            "item_label" => row.robot,
            "ethereal" => row.conjured().is_some(),
            // Marks armor that an animal wears, until it is taken off.
            "pet_armor" => row.def.pet_armor.is_some(),
            // contain_monster describes the captive with these. The animal is
            // read before its carrier, CRT computes the weight, and
            // release_monster erases them all.
            "contained_json" | "contained_name" | "name" | "weight" => {
                row.def.use_actions.contains("CAPTURE_MONSTER_ACT")
            }
            // Loose cables start disconnected.
            _ => CABLE_ENDS.contains(&name) && row.def.use_actions.contains("CABLE_ATTACH"),
        }
    }

    /// The variables that no other step reads and that a new item of this
    /// type does not have. A value that BN cannot read has no text.
    fn unread<'r>(
        &'r self,
        row: &'r Row<'_>,
    ) -> impl Iterator<Item = (&'r String, Option<String>)> + 'r {
        row.vars.iter().filter_map(move |(name, value)| {
            let text = match value {
                Value::String(text) => Some(text.clone()),
                Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
                _ => None,
            };
            let own = !self.reads(row, name)
                && (text.is_none() || row.def.item_vars.get(name) != text.as_ref());
            own.then_some((name, text))
        })
    }

    /// Whether the variables of this item need a record, so that a mere
    /// count cannot stand for it.
    pub(in crate::world::bn_save) fn keeps_state(&self, raw: &Value) -> Result<bool> {
        let row = Row::read(raw, self.data, self.native_world, 0)?;
        let keeps = row.unfinished()
            || row.conjured().is_some()
            || row.burnt()? > 0
            || (self.import_state && super::super::item_state::has_item_extras(raw))
            // A stock count has no record for the fault "Dusty".
            || self.dusty_row(&row)
            || !self.sewn_mods(&row).is_empty()
            || self.unread(&row).any(|(_, text)| text.is_some());
        Ok(keeps)
    }

    /// The clothing mods of this garment, which BN saves as tags of the item.
    fn sewn_mods(&self, row: &Row<'_>) -> BTreeSet<String> {
        row.tags
            .iter()
            .filter(|tag| {
                self.tailoring_enabled && self.data.clothing_mods().iter().any(|m| m.flag == **tag)
            })
            .cloned()
            .collect()
    }

    /// How far fire has damaged this item. A body keeps its own count.
    pub(super) fn read_burnt(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let burnt = row.burnt()?;
        if burnt > 0 {
            gear.native.get_or_insert_with(Default::default).burnt = burnt;
        }
        Ok(())
    }

    /// Collect what no other step reads.
    pub(super) fn unread_state(&mut self, row: &Row<'_>) -> Option<NativeItemState> {
        let mut vars = BTreeMap::new();
        let mut unreadable = false;
        for (name, text) in self.unread(row) {
            match text {
                Some(mut text) => {
                    if name == "activity_var" && self.owner == Some(text.as_str()) {
                        text = crate::world::chores::SURVIVOR_MARK.into();
                    }
                    vars.insert(name.clone(), text);
                }
                None => unreadable = true,
            }
        }
        if unreadable {
            self.warnings
                .insert("Item variables that BN cannot read were omitted.".into());
        }
        let faction = |field: &str| {
            row.raw[field]
                .as_str()
                .filter(|id| self.ownership && crate::world::ownership::foreign_faction(id))
                .map(str::to_owned)
        };
        let state = NativeItemState {
            vars,
            owner: faction("owner"),
            old_owner: faction("old_owner"),
            conjured: row.conjured(),
            clothing_mods: self.sewn_mods(row),
            ..Default::default()
        }
        .nonempty()?;
        // Poured charges merge and split. They have no lasting identity.
        let omitted = if row.def.liquid && row.def.count_by_charges {
            "Variables saved on a liquid were omitted."
        } else if !state.valid() {
            "Oversized item variables were omitted."
        } else if let Some(left) = self
            .state_bytes
            .checked_sub(state_size(row, self.data, &state))
        {
            self.state_bytes = left;
            return Some(state);
        } else {
            "Item variables beyond the limit for one save were omitted."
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::bn_save::nearby::{Budget, ImportLimit};
    use serde_json::json;

    /// Releases before wave 1 ignored `item_vars` of a type. A mod with a
    /// number, a list or no table there must still load, or a campaign that
    /// uses it could not resume. The texts beside a bad value still count.
    #[test]
    fn a_type_with_variables_that_bn_cannot_read_still_loads() {
        for (vars, known) in [
            (json!({"a":"1","b":2,"c":null,"d":["x"]}), vec!["a"]),
            (json!([["a", "1"]]), vec![]),
            (json!("a"), vec![]),
        ] {
            let rows = json!([
                {"type":"terrain","id":"t_dirt","name":"dirt","symbol":".","move_cost":2},
                {"type":"GENERIC","id":"odd","name":"odd","item_vars":vars}
            ]);
            let data = Catalog::from_json(&rows.to_string()).unwrap();
            let def = data.item_definition("odd").unwrap();
            assert_eq!(def.item_vars.keys().collect::<Vec<_>>(), known, "{vars}");
        }
    }

    /// Every item that BN creates starts with some variables: those of its
    /// type, the mark of the constructor, and for a gun the dirt that
    /// item_group.cpp rolls. None of them makes the item special, so no
    /// definition may need a record for them. A label on top always does.
    #[test]
    fn a_new_item_as_bn_writes_it_keeps_no_record() {
        let data = crate::catalog::checkout::data();
        let mut warnings = Default::default();
        let inventory = Inventory {
            turn: 0,
            native_world: true,
            carriers_enabled: false,
            keep_resident_gear: false,
            vehicle_contents_enabled: false,
            flight_enabled: false,
            active_tools_enabled: false,
            emitters_enabled: false,
            suits_enabled: false,
            rebreathers_run: false,
            tailoring_enabled: false,
            import_state: false,
            runs_enabled: false,
            bags_enabled: false,
            ownership: false,
            traps_enabled: false,
            cataclysm: 0,
            data,
            warnings: &mut warnings,
            items: Budget::new(ImportLimit::WorldItems),
            read: Budget::new(ImportLimit::ReadRecords),
            state_bytes: 0,
            parts: Inventory::part_room(),
            owner: None,
            shooting: false,
            carrier_scope: None,
            carrier_path: Vec::new(),
            carried: Vec::new(),
        };
        let (mut guns, mut typed) = (0, 0);
        for id in data.item_ids() {
            let def = data.item_definition(id).unwrap();
            let mut vars = json!(def.item_vars);
            typed += usize::from(!def.item_vars.is_empty());
            if matches!(def.kind.as_str(), "GUN" | "TOOL" | "TOOL_ARMOR") {
                vars["magazine_converted"] = json!("1");
            }
            if def.kind == "GUN" {
                guns += 1;
                vars["dirt"] = json!("900");
            }
            let mut raw = json!({"typeid": id, "item_vars": vars});
            assert!(!inventory.keeps_state(&raw).unwrap(), "{id}");
            raw["item_vars"]["item_note"] = json!("Mine");
            assert!(inventory.keeps_state(&raw).unwrap(), "{id}");
        }
        assert!(guns > 100 && typed > 20, "{guns} guns, {typed} with values");
    }

    /// Why: the mark of the survivor becomes the mark of CRT, so that "tidy
    /// up" finds the item after the import. Other names and earlier campaigns
    /// keep the text of BN. How: read one item with and without an owner.
    #[test]
    fn the_mark_of_the_survivor_is_renamed() {
        let data = crate::catalog::checkout::data();
        for (owner, name, mark) in [
            (Some("Kim"), "Kim", "@survivor"),
            (Some("Kim"), "Ann", "Ann"),
            (None, "Kim", "Kim"),
        ] {
            let mut warnings = Default::default();
            let mut inventory = Inventory {
                turn: 0,
                native_world: true,
                carriers_enabled: false,
                keep_resident_gear: false,
                vehicle_contents_enabled: false,
                flight_enabled: false,
                active_tools_enabled: false,
                emitters_enabled: false,
                suits_enabled: false,
                rebreathers_run: false,
                tailoring_enabled: false,
                import_state: false,
                runs_enabled: false,
                bags_enabled: false,
                ownership: false,
                traps_enabled: false,
                cataclysm: 0,
                data,
                warnings: &mut warnings,
                items: Budget::new(ImportLimit::WorldItems),
                read: Budget::new(ImportLimit::ReadRecords),
                state_bytes: usize::MAX,
                parts: Inventory::part_room(),
                owner,
                shooting: false,
                carrier_scope: None,
                carrier_path: Vec::new(),
                carried: Vec::new(),
            };
            let raw = json!({"typeid":"hammer","item_vars":{"activity_var":name}});
            let row = Row::read(&raw, data, true, 0).unwrap();
            let state = inventory.unread_state(&row).unwrap();
            let text = serde_json::to_string(&state).unwrap();
            assert!(
                text.contains(&format!(r#""activity_var":"{mark}""#)),
                "{text}"
            );
        }
    }
}
