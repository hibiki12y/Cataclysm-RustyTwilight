//! Separate passes for data used only when building a character or crafting.
//! Keep the ordinary mission and preview loaders independent of these records.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde_json::{value::RawValue, Value};

use super::{collect_files, read_data_file, Header};

pub(crate) fn layers(
    root: &Path,
    extra: &[std::path::PathBuf],
    kinds: &[&str],
) -> Result<Vec<Value>> {
    Ok(rows_and_base_len(root, extra, kinds)?.0)
}

/// The base game keeps its duplicate-id checks even when a mod is enabled.
pub(crate) fn rows_and_base_len(
    root: &Path,
    extra: &[std::path::PathBuf],
    kinds: &[&str],
) -> Result<(Vec<Value>, usize)> {
    let mut rows = load(root, kinds)?;
    let base_len = rows.len();
    for path in extra {
        rows.extend(
            parse(&read_data_file(path)?, kinds).with_context(|| path.display().to_string())?,
        );
    }
    Ok((rows, base_len))
}

pub(crate) fn load(root: &Path, kinds: &[&str]) -> Result<Vec<Value>> {
    let mut files = Vec::new();
    collect_files(root, &mut files)?;
    files.sort();
    let mut records = Vec::new();
    for path in files {
        let rows = read_data_file(&path)
            .and_then(|text| parse(&text, kinds))
            .with_context(|| path.display().to_string())?;
        records.extend(rows);
    }
    Ok(records)
}

pub(crate) fn parse(text: &str, kinds: &[&str]) -> Result<Vec<Value>> {
    let raw: Vec<&RawValue> = if text.trim_start().starts_with('[') {
        serde_json::from_str(text)?
    } else {
        vec![serde_json::from_str(text)?]
    };
    let mut result = Vec::new();
    for row in raw {
        let header: Header = serde_json::from_str(row.get())?;
        if kinds.contains(&header.kind.as_ref()) {
            result.push(serde_json::from_str(row.get())?);
        }
    }
    Ok(result)
}

pub(crate) fn id(row: &Value) -> Result<&str> {
    row.get("id")
        .or_else(|| row.get("ident"))
        .or_else(|| row.get("abstract"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .context("missing record id")
}

/// Resolve forward references in parent-first order. Keep the stack explicit
/// so a very long chain of copies does not overflow the process stack.
pub(crate) fn inherit(
    mut records: BTreeMap<String, Value>,
    merge: fn(&Value, &mut Value) -> Result<()>,
) -> Result<BTreeMap<String, Value>> {
    let mut ready = BTreeMap::new();
    while let Some((name, row)) = records.pop_first() {
        let mut visiting = BTreeSet::from([name.clone()]);
        let mut chain = vec![(name, row)];
        while let Some(parent) = chain.last().and_then(|(_, row)| row.get("copy-from")) {
            let parent = parent.as_str().context("invalid copy-from")?;
            if ready.contains_key(parent) {
                break;
            }
            ensure!(
                visiting.insert(parent.to_owned()),
                "copy-from cycle at {parent}"
            );
            let row = records
                .remove(parent)
                .with_context(|| format!("missing copy-from parent {parent}"))?;
            chain.push((parent.to_owned(), row));
        }
        for (name, mut row) in chain.into_iter().rev() {
            if let Some(parent) = row.get("copy-from").and_then(Value::as_str) {
                merge(&ready[parent], &mut row).with_context(|| format!("copying {name}"))?;
            }
            ready.insert(name, row);
        }
    }
    Ok(ready)
}

/// Preserve a self-copy as a reference to the preceding revision. Keep the
/// older row abstract so callers only see the final public id.
pub(crate) fn insert_revision(
    records: &mut BTreeMap<String, Value>,
    id: String,
    mut row: Value,
) -> Result<()> {
    if row["copy-from"].as_str() == Some(&id) {
        if let Some(mut old) = records.remove(&id) {
            let key = format!("\0prior:{}:{id}", records.len());
            ensure!(!records.contains_key(&key), "invalid revision id");
            let old_map = old.as_object_mut().context("expected parent record")?;
            old_map.remove("id");
            old["abstract"] = Value::String(key.clone());
            records.insert(key.clone(), old);
            row["copy-from"] = Value::String(key);
        }
    }
    records.insert(id, row);
    Ok(())
}

pub(crate) fn fill_missing(parent: &Value, child: &mut Value) -> Result<()> {
    let object = child.as_object_mut().context("expected object")?;
    for (key, value) in parent.as_object().context("expected parent object")? {
        if !matches!(
            key.as_str(),
            "copy-from" | "id" | "abstract" | "ident" | "type"
        ) {
            object.entry(key).or_insert_with(|| value.clone());
        }
    }
    Ok(())
}
