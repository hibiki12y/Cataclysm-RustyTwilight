//! Separate passes for data used only when building a character or crafting.
//! Keep the ordinary mission and preview loaders independent of these records.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{ensure, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{value::RawValue, Value};

use super::records::{Record, Records};
use super::{collect_files, read_data_file, Header};

/// The records that a catalog reads, and the form in which it wants them.
/// Both functions see only records of these kinds.
pub(crate) struct Selection<T: 'static = Value> {
    pub kinds: &'static [&'static str],
    /// Leave out members that the catalog never looks at, and even the record
    /// if it has no effect at all.
    pub project: fn(Record<'_>) -> Result<Option<T>>,
    /// The same for a record from a file that `serde_json` had to decode.
    pub whole: fn(Value) -> T,
}

/// One data file. Unusual text stays whole and is decoded by `serde_json`.
#[derive(Debug)]
pub(crate) enum DataFile {
    Split(Records),
    Whole(String),
}

impl DataFile {
    pub(crate) fn new(text: String) -> Self {
        Records::split(text).map_or_else(Self::Whole, Self::Split)
    }

    pub(crate) fn select<T>(&self, only: &Selection<T>, rows: &mut Vec<T>) -> Result<()> {
        match self {
            Self::Split(file) => {
                for record in file.of(only.kinds) {
                    rows.extend((only.project)(record)?);
                }
            }
            Self::Whole(text) => {
                rows.extend(parse(text, only.kinds)?.into_iter().map(only.whole));
            }
        }
        Ok(())
    }

    /// A record of a split file.
    pub(crate) fn record(&self, index: usize) -> Option<Record<'_>> {
        match self {
            Self::Split(file) => file.get(index),
            Self::Whole(_) => None,
        }
    }

    fn holds(&self, kinds: &[&str]) -> bool {
        match self {
            Self::Split(file) => file.of(kinds).next().is_some(),
            Self::Whole(_) => true,
        }
    }
}

/// One record of a file while the main catalog is loading.
pub(crate) enum Row<'a> {
    /// A file that the scanner has checked, and the index of the record in it.
    Split(&'a Arc<DataFile>, usize),
    Whole(&'a str),
}

impl Row<'_> {
    /// The record, if the scanner has checked its JSON. Only then can a typed
    /// reader skip members: `serde_json` does not report a number out of range
    /// or half a surrogate in a value that it skips.
    pub(crate) fn checked(&self) -> Option<Record<'_>> {
        match self {
            Self::Split(file, index) => file.record(*index),
            Self::Whole(_) => None,
        }
    }

    /// Decode a typed record, if possible without the members that no field of
    /// it holds. The error is the one for the whole record.
    pub(crate) fn typed_without<T: DeserializeOwned>(
        &self,
        unused: impl Fn(&str) -> bool,
    ) -> serde_json::Result<T> {
        let text = match self {
            Self::Split(file, index) => {
                let Some(record) = file.record(*index) else {
                    return serde_json::from_str("");
                };
                if let Ok(value) = record.typed(|key| !unused(key)) {
                    return Ok(value);
                }
                record.text()
            }
            Self::Whole(text) => text,
        };
        serde_json::from_str(text)
    }

    /// Decode a record. Skip members that the caller never reads, where the
    /// scanner has already checked their JSON.
    pub(crate) fn value_without(&self, unused: impl Fn(&str) -> bool) -> Result<Value> {
        match self {
            Self::Split(file, index) => file
                .record(*index)
                .map_or(Ok(Value::Null), |record| record.pick(|key| !unused(key))),
            Self::Whole(text) => Ok(serde_json::from_str(text)?),
        }
    }
}

/// The files that a catalog was loaded from. The optional catalogs of the same
/// session take their records from here instead of reading the disk again.
#[derive(Debug, Default)]
pub(crate) struct DataFiles {
    base: Vec<(PathBuf, Arc<DataFile>)>,
    extra: Vec<(PathBuf, Arc<DataFile>)>,
}

impl DataFiles {
    /// Keep a file if a later pass can use one of its records.
    pub(crate) fn push(&mut self, path: PathBuf, file: Arc<DataFile>, overlay: bool) {
        let used = [
            crate::crafting::RECORDS.kinds,
            crate::character::RECORDS.kinds,
            crate::community::RECORDS.kinds,
            crate::vehicles::RECORDS.kinds,
            crate::world::LOOT_RECORDS.kinds,
            crate::mapgen::SITE_RECORDS.kinds,
            crate::overmap::geography::RECORDS.kinds,
            super::activity::RECORDS.kinds,
            crate::crafting::salvage::RECORDS.kinds,
            crate::world::STATISTIC_RECORDS.kinds,
            super::achievements::RECORDS.kinds,
            super::scores::RECORDS.kinds,
            super::perks::RECORDS.kinds,
        ];
        if used.iter().any(|&only| file.holds(only)) {
            let list = if overlay {
                &mut self.extra
            } else {
                &mut self.base
            };
            list.push((path, file));
        }
    }

    fn select<T>(
        files: &[(PathBuf, Arc<DataFile>)],
        only: &Selection<T>,
        rows: &mut Vec<T>,
    ) -> Result<()> {
        for (path, file) in files {
            file.select(only, rows)
                .with_context(|| path.display().to_string())?;
        }
        Ok(())
    }
}

/// The base game and the files of the active mods, in their loading order.
#[derive(Clone, Copy)]
pub(crate) enum Layers<'a> {
    Files(&'a DataFiles),
    Disk(&'a Path, &'a [PathBuf]),
}

impl Layers<'_> {
    /// The base game keeps its duplicate-id checks even when a mod is enabled.
    pub(crate) fn rows_and_base_len<T>(self, only: &Selection<T>) -> Result<(Vec<T>, usize)> {
        match self {
            Self::Files(files) => {
                let mut rows = Vec::new();
                DataFiles::select(&files.base, only, &mut rows)?;
                let base_len = rows.len();
                DataFiles::select(&files.extra, only, &mut rows)?;
                Ok((rows, base_len))
            }
            Self::Disk(root, extra) => {
                let mut rows = load(root, only)?;
                let base_len = rows.len();
                for path in extra {
                    DataFile::new(read_data_file(path)?)
                        .select(only, &mut rows)
                        .with_context(|| path.display().to_string())?;
                }
                Ok((rows, base_len))
            }
        }
    }
}

pub(crate) fn load<T>(root: &Path, only: &Selection<T>) -> Result<Vec<T>> {
    let mut files = Vec::new();
    collect_files(root, &mut files)?;
    let mut records = Vec::new();
    for path in files {
        read_data_file(&path)
            .and_then(|text| DataFile::new(text).select(only, &mut records))
            .with_context(|| path.display().to_string())?;
    }
    Ok(records)
}

/// Complete records of the given kinds.
pub(crate) const fn all(kinds: &'static [&'static str]) -> Selection {
    Selection {
        kinds,
        project: |row| row.value().map(Some),
        whole: |row| row,
    }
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
    let copies = |(name, row): (&String, &Value)| row.get("copy-from").map(|_| name.clone());
    let names: Vec<_> = records.iter().filter_map(copies).collect();
    let mut waiting: BTreeSet<_> = names.iter().map(String::as_str).collect();
    for name in &names {
        if !waiting.contains(name.as_str()) {
            continue;
        }
        // Names from the child up to the copy of a complete record.
        let mut chain = vec![name.as_str()];
        loop {
            let parent = records[*chain.last().expect("a child")]["copy-from"]
                .as_str()
                .context("invalid copy-from")?;
            let next = waiting.get(parent).copied();
            ensure!(
                next.map_or(true, |parent| !chain.contains(&parent)),
                "copy-from cycle at {parent}"
            );
            ensure!(
                records.contains_key(parent),
                "missing copy-from parent {parent}"
            );
            match next {
                Some(parent) => chain.push(parent),
                None => break,
            }
        }
        for name in chain.into_iter().rev() {
            let mut row = records.get_mut(name).map(Value::take).expect("a child");
            let parent = row["copy-from"].as_str().and_then(|id| records.get(id));
            merge(parent.expect("a complete parent"), &mut row)
                .with_context(|| format!("copying {name}"))?;
            records.entry(name.to_owned()).and_modify(|old| *old = row);
            waiting.remove(name);
        }
    }
    Ok(records)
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

#[cfg(test)]
mod tests;
