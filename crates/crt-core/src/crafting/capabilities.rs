//! Project only the inherited item fields used by the fabrication planner.
use crate::catalog::{optional, records::Record};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub(super) struct Tools {
    pub book_ids: BTreeSet<String>,
    pub books: BTreeMap<String, super::Chapter>,
    pub repairs: BTreeMap<String, Vec<super::service::Repair>>,
    pub repair_difficulty: BTreeMap<String, u8>,
    pub repairs_like: BTreeMap<String, String>,
    pub migrations: BTreeMap<String, String>,
    pub qualities: BTreeMap<String, BTreeMap<String, i16>>,
    pub substitutes: BTreeMap<String, BTreeMap<String, i32>>,
    pub batteries: BTreeMap<String, BTreeSet<String>>,
    /// The `GUN_REPAIR` tools with their `charges_per_use`.
    pub gun_kits: BTreeMap<String, u32>,
    /// The items with `GUN_CLEAN`.
    pub gun_cleaners: BTreeSet<String>,
    /// The cells that fit each gun kit.
    pub kit_cells: BTreeMap<String, BTreeSet<String>>,
}

/// Members of a book that older records keep outside of "book_data".
const BOOK: [&str; 8] = [
    "time",
    "skill",
    "max_level",
    "required_level",
    "intelligence",
    "martial_art",
    "fun",
    "chapters",
];

/// Decode only what `project` looks at. Of an item without any of these
/// members only the id matters, which then stands for the whole row.
pub(super) fn pick(row: Record<'_>) -> Result<Value> {
    let used = |key: &str| kept(key) || BOOK.contains(&key);
    if row.kind() != "BOOK"
        && row
            .keys()
            .all(|key| matches!(key, "type" | "id") || !used(key))
    {
        if let Some(id @ Value::String(_)) = row.get("id").map(serde_json::from_str).transpose()? {
            return Ok(id);
        }
    }
    row.pick(|key| key == "ident" || used(key))
}

fn kept(key: &str) -> bool {
    matches!(
        key,
        "type"
            | "id"
            | "abstract"
            | "copy-from"
            | "qualities"
            | "extend"
            | "delete"
            | "sub"
            | "charge_factor"
            | "magazines"
            | "book_data"
            | "repair_difficulty"
            | "repairs_like"
            | "charges_per_use"
            | "use_action"
            | "reloads_like"
    )
}

pub(super) fn project(mut row: Value) -> Value {
    if row["type"] == "BOOK" || row["book_data"].is_object() {
        let mut book = row
            .get("book_data")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        for key in BOOK {
            if let Some(value) = row.get(key) {
                book[key] = value.clone();
            }
        }
        row["book_data"] = book;
    }
    row.as_object_mut().expect("item").retain(|k, _| kept(k));
    row
}

/// Resolve one layer of quality edits for tools and recipe requirements.
pub(crate) fn quality_edits(
    child: &Value,
    inherited: Vec<(String, i16)>,
) -> Result<Vec<(String, i16)>> {
    let mut list: Vec<(String, i16)> = child
        .get("qualities")
        .map(Vec::deserialize)
        .transpose()?
        .unwrap_or(inherited);
    for key in ["delete", "extend"] {
        if let Some(edit) = child.get(key).and_then(|v| v.get("qualities")) {
            let edits = Vec::<(String, i16)>::deserialize(edit)?;
            if key == "delete" {
                list.retain(|p| !edits.contains(p));
            } else {
                list.extend(edits);
            }
        }
    }
    Ok(list)
}

fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    // Changes only apply to this row. Its descendants inherit the result.
    let edits = child
        .get("delete")
        .and_then(|v| v.get("qualities"))
        .is_some()
        || child
            .get("extend")
            .and_then(|v| v.get("qualities"))
            .is_some();
    if edits {
        let inherited = parent
            .get("qualities")
            .map(Vec::deserialize)
            .transpose()?
            .unwrap_or_default();
        let list = quality_edits(child, inherited)?;
        if !list.is_empty() || parent.get("qualities").is_some() {
            child["qualities"] = serde_json::to_value(list)?;
        }
    } else if child.get("qualities").is_none() {
        if let Some(qualities) = parent.get("qualities") {
            child["qualities"] = qualities.clone();
        }
    }
    if let Some(parent_book) = parent.get("book_data") {
        if let Some(child_book) = child.get_mut("book_data") {
            optional::fill_missing(parent_book, child_book)?;
        } else {
            child["book_data"] = parent_book.clone();
        }
    }
    for key in [
        "sub",
        "charge_factor",
        "repair_difficulty",
        "repairs_like",
        "magazines",
        "charges_per_use",
        "use_action",
    ] {
        if let Some(v) = parent.get(key).filter(|_| child.get(key).is_none()) {
            child[key] = v.clone();
        }
    }
    Ok(())
}

impl Tools {
    pub(super) fn read(items: BTreeMap<String, Value>) -> Result<Self> {
        let mut result = Self::default();
        // BN registers `reloads_like` from each record itself, not by copy-from.
        let mut like: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (id, row) in &items {
            if let Some(base) = row["reloads_like"].as_str() {
                like.entry(base.to_owned()).or_default().push(id.clone());
            }
        }
        for (id, row) in optional::inherit(items, inherit)? {
            if row.get("abstract").is_some() {
                continue;
            }
            if let Some(v) = row
                .get("repair_difficulty")
                .filter(|v| v.as_i64() != Some(-1))
            {
                result
                    .repair_difficulty
                    .insert(id.clone(), serde_json::from_value(v.clone())?);
            }
            if let Some(v) = row["repairs_like"].as_str() {
                result.repairs_like.insert(id.clone(), v.to_owned());
            }
            if let Some(v) = row.get("qualities") {
                let list = Vec::<(String, i16)>::deserialize(v)
                    .with_context(|| format!("item qualities for {id}"))?;
                result
                    .qualities
                    .insert(id.clone(), list.into_iter().collect());
            }
            if let Some(slot) = row.get("book_data") {
                result.book_ids.insert(id.clone());
                if let Some(book) = super::Chapter::read(slot)? {
                    result.books.insert(id.clone(), book);
                }
            }
            // Any item type can carry these two, such as `pipe_cleaner`.
            for action in actions(&row) {
                match action.as_str().or_else(|| action["type"].as_str()) {
                    Some("GUN_REPAIR") => {
                        let cost = row["charges_per_use"].as_u64().unwrap_or(0);
                        result.gun_kits.insert(id.clone(), u32::try_from(cost)?);
                    }
                    Some("GUN_CLEAN") => {
                        result.gun_cleaners.insert(id.clone());
                    }
                    _ => {}
                }
            }
            if !matches!(row["type"].as_str(), Some("TOOL" | "TOOL_ARMOR")) {
                continue;
            }
            for action in actions(&row) {
                if action["type"] == "repair_item" {
                    let repair = super::service::Repair::read(action, &row)?;
                    result.repairs.entry(id.clone()).or_default().push(repair);
                }
            }
            if let Some(base) = row["sub"].as_str() {
                let factor: i32 = row
                    .get("charge_factor")
                    .map(|v| serde_json::from_value(v.clone()))
                    .transpose()?
                    .unwrap_or(1);
                ensure!(factor > 0, "invalid charge_factor for {id}");
                result
                    .substitutes
                    .entry(base.to_owned())
                    .or_default()
                    .insert(id.clone(), factor);
            }
            for group in row["magazines"].as_array().into_iter().flatten() {
                if group[0] == "battery" {
                    let mags = BTreeSet::<String>::deserialize(&group[1])?;
                    result.batteries.entry(id.clone()).or_default().extend(mags);
                }
            }
        }
        for kit in result.gun_kits.keys() {
            let mut cells = result.batteries.get(kit).cloned().unwrap_or_default();
            let extra: Vec<_> = cells
                .iter()
                .filter_map(|cell| like.get(cell))
                .flatten()
                .cloned()
                .collect();
            cells.extend(extra);
            result.kit_cells.insert(kit.clone(), cells);
        }
        Ok(result)
    }
}

/// One `use_action`, or each entry of a list of them.
fn actions(row: &Value) -> &[Value] {
    row["use_action"]
        .as_array()
        .map_or(std::slice::from_ref(&row["use_action"]), Vec::as_slice)
}
