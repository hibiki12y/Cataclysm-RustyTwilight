//! Project only the inherited item fields used by the fabrication planner.
use crate::catalog::optional;
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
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
}

pub(super) fn project(mut row: Value) -> Value {
    if row["type"] == "BOOK" || row["book_data"].is_object() {
        let mut book = row
            .get("book_data")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({}));
        for key in [
            "time",
            "skill",
            "max_level",
            "required_level",
            "intelligence",
            "martial_art",
        ] {
            if let Some(value) = row.get(key) {
                book[key] = value.clone();
            }
        }
        row["book_data"] = book;
    }
    row.as_object_mut().expect("item").retain(|k, _| {
        matches!(
            k.as_str(),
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
        )
    });
    row
}

/// Resolve one layer of quality edits for tools and recipe requirements.
pub(crate) fn quality_edits(
    child: &Value,
    inherited: Vec<(String, i16)>,
) -> Result<Vec<(String, i16)>> {
    let mut list: Vec<(String, i16)> = child
        .get("qualities")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or(inherited);
    for key in ["delete", "extend"] {
        if let Some(edit) = child.get(key).and_then(|v| v.get("qualities")) {
            let edits: Vec<(String, i16)> = serde_json::from_value(edit.clone())?;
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
    let inherited = parent
        .get("qualities")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()?
        .unwrap_or_default();
    let list = quality_edits(child, inherited)?;
    if !list.is_empty() || parent.get("qualities").is_some() {
        child["qualities"] = serde_json::to_value(list)?;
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
                let list: Vec<(String, i16)> = serde_json::from_value(v.clone())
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
            if !matches!(row["type"].as_str(), Some("TOOL" | "TOOL_ARMOR")) {
                continue;
            }
            for action in row["use_action"]
                .as_array()
                .map_or(std::slice::from_ref(&row["use_action"]), Vec::as_slice)
            {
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
                    let mags: BTreeSet<String> = serde_json::from_value(group[1].clone())?;
                    result.batteries.entry(id.clone()).or_default().extend(mags);
                }
            }
        }
        Ok(result)
    }
}
