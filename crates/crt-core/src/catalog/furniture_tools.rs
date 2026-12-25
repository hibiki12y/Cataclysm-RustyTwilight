//! The tools that furniture lends to crafting: `crafting_pseudo_item` of BN.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::Serialize;
use serde_json::Value;

use super::optional;
use super::records::Record;

const MEMBER: &str = "crafting_pseudo_item";

/// Furniture id to the item ids of its tools.
#[derive(Debug, Default, Serialize)]
pub(crate) struct FurnitureTools {
    rows: BTreeMap<String, BTreeSet<String>>,
    /// Records that could not be read, for [`crate::Catalog::tolerated_rows`].
    #[serde(skip)]
    pub tolerated: Vec<String>,
}

impl FurnitureTools {
    /// The tools of this furniture, ordered by id.
    pub fn of(&self, furniture: &str) -> impl Iterator<Item = &str> {
        self.rows
            .get(furniture)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }

    /// Every tool of any furniture, some more than once.
    pub fn tools(&self) -> impl Iterator<Item = &str> {
        self.rows.values().flatten().map(String::as_str)
    }

    /// The furniture that has tools.
    #[cfg(test)]
    pub(crate) fn furniture(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(String::as_str)
    }
}

/// What one record does to the set that it got from its parent.
#[derive(Clone, Debug, Default)]
struct Step {
    own: Option<BTreeSet<String>>,
    extend: BTreeSet<String>,
    delete: BTreeSet<String>,
}

#[derive(Debug)]
struct Row {
    parent: Option<String>,
    template: bool,
    /// Oldest first. A record that copies its own id keeps the older steps.
    steps: Vec<Step>,
}

#[derive(Debug, Default)]
pub(super) struct Loader {
    rows: BTreeMap<String, Row>,
}

/// A string or a list of strings.
fn ids(value: &Value) -> Result<BTreeSet<String>> {
    let list = value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice);
    list.iter()
        .map(|id| {
            let id = id.as_str().filter(|id| !id.is_empty());
            id.map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("invalid {MEMBER}"))
        })
        .collect()
}

fn field<T: serde::de::DeserializeOwned>(record: Record<'_>, key: &str) -> Result<Option<T>> {
    Ok(record
        .get(key)
        .map(serde_json::from_str::<Option<T>>)
        .transpose()?
        .flatten())
}

impl Loader {
    pub fn add_furniture(&mut self, input: &optional::Row<'_>) -> Result<()> {
        match input.checked() {
            Some(record) => self.add_record(record),
            None => {
                let optional::Row::Whole(text) = input else {
                    anyhow::bail!("missing record");
                };
                let value: Value = serde_json::from_str(text)?;
                let field_str = |key: &str| -> Result<Option<String>> {
                    Ok(value
                        .get(key)
                        .map(|v| serde_json::from_value::<Option<String>>(v.clone()))
                        .transpose()?
                        .flatten())
                };
                let id = field_str("id")?;
                let template = id.is_none();
                let Some(id) = id.or(field_str("abstract")?) else {
                    return Ok(());
                };
                let member = |key: &str| -> Result<Option<BTreeSet<String>>> {
                    value
                        .get(key)
                        .and_then(|v| v.get(MEMBER))
                        .map(ids)
                        .transpose()
                };
                let step = Step {
                    own: value
                        .get(MEMBER)
                        .filter(|v| !v.is_null())
                        .map(ids)
                        .transpose()?,
                    extend: member("extend")?.unwrap_or_default(),
                    delete: member("delete")?.unwrap_or_default(),
                };
                let parent = field_str("copy-from")?;
                self.push(id, parent, template, step);
                Ok(())
            }
        }
    }

    fn add_record(&mut self, record: Record<'_>) -> Result<()> {
        let id: Option<String> = field(record, "id")?;
        let template = id.is_none();
        let Some(id) = id.or(field(record, "abstract")?) else {
            // The table of furniture reports a record without an id.
            return Ok(());
        };
        let member = |key: &str| -> Result<Option<BTreeSet<String>>> {
            let Some(raw) = record.get(key) else {
                return Ok(None);
            };
            if !raw.contains(MEMBER) && !raw.contains("\\u") {
                return Ok(None);
            }
            let value: Option<Value> = serde_json::from_str(raw)?;
            value
                .as_ref()
                .and_then(|v| v.get(MEMBER))
                .map(ids)
                .transpose()
        };
        let own = field::<Value>(record, MEMBER)?
            .as_ref()
            .map(ids)
            .transpose()?;
        let step = Step {
            own,
            extend: member("extend")?.unwrap_or_default(),
            delete: member("delete")?.unwrap_or_default(),
        };
        let parent = field(record, "copy-from")?;
        self.push(id, parent, template, step);
        Ok(())
    }

    fn push(&mut self, id: String, parent: Option<String>, template: bool, step: Step) {
        let mut row = Row {
            parent,
            template,
            steps: Vec::new(),
        };
        if let Some(old) = self
            .rows
            .remove(&id)
            .filter(|_| row.parent.as_deref() == Some(&*id))
        {
            row.parent = old.parent;
            row.steps = old.steps;
        }
        row.steps.push(step);
        self.rows.insert(id, row);
    }

    /// Releases before this table ignored the member, so a broken chain of
    /// copies loses its tools instead of refusing the campaign of a mod.
    pub fn finish(self) -> FurnitureTools {
        let mut table = FurnitureTools::default();
        for (id, row) in self.rows.iter().filter(|(_, row)| !row.template) {
            match self.resolve(id, row) {
                Ok(tools) if !tools.is_empty() => _ = table.rows.insert(id.clone(), tools),
                Ok(_) => {}
                Err(e) => table
                    .tolerated
                    .push(format!("furniture {id} {MEMBER}: {e:#}")),
            }
        }
        table
    }

    fn resolve(&self, id: &str, row: &Row) -> Result<BTreeSet<String>> {
        let (mut chain, mut seen) = (vec![row], BTreeSet::from([id]));
        let mut current = row;
        while let Some((name, parent)) = current
            .parent
            .as_deref()
            .and_then(|name| self.rows.get_key_value(name))
        {
            ensure!(seen.insert(name), "copy-from cycle at {name}");
            chain.push(parent);
            current = parent;
        }
        let mut tools = BTreeSet::new();
        for step in chain.iter().rev().flat_map(|row| &row.steps) {
            if let Some(own) = &step.own {
                tools.clone_from(own);
            }
            tools.extend(step.extend.iter().cloned());
            tools.retain(|tool| !step.delete.contains(tool));
        }
        Ok(tools)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&str]) -> FurnitureTools {
        let mut loader = Loader::default();
        for row in rows {
            let with_type = row.replacen('{', r#"{"type":"furniture","#, 1);
            let parsed = super::super::records::Records::split(format!("[{with_type}]")).unwrap();
            loader.add_record(parsed.get(0).unwrap()).unwrap();
        }
        loader.finish()
    }

    fn of<'a>(table: &'a FurnitureTools, id: &str) -> Vec<&'a str> {
        table.of(id).collect()
    }

    /// The member follows BN's `copy-from`: a child inherits the set, its own
    /// member replaces it, `extend` adds and `delete` removes. Each case is one
    /// child of the same parent.
    #[test]
    fn copies_inherit_replace_extend_and_delete() {
        let t = table(&[
            r#"{"id":"p","crafting_pseudo_item":["b","a"]}"#,
            r#"{"id":"same","copy-from":"p"}"#,
            r#"{"id":"own","copy-from":"p","crafting_pseudo_item":"c"}"#,
            r#"{"id":"more","copy-from":"p","extend":{"crafting_pseudo_item":["c"]}}"#,
            r#"{"id":"less","copy-from":"p","delete":{"crafting_pseudo_item":["a"]}}"#,
            r#"{"abstract":"base","crafting_pseudo_item":"z"}"#,
            r#"{"id":"leaf","copy-from":"base"}"#,
        ]);
        assert_eq!(of(&t, "same"), ["a", "b"]);
        assert_eq!(of(&t, "own"), ["c"]);
        assert_eq!(of(&t, "more"), ["a", "b", "c"]);
        assert_eq!(of(&t, "less"), ["b"]);
        assert_eq!(of(&t, "leaf"), ["z"]);
        assert!(of(&t, "base").is_empty());
    }

    /// A mod layer that copies its own id keeps what the older record did, and
    /// a cycle of two records is reported and gives no tools.
    #[test]
    fn a_layer_keeps_the_older_record_and_cycles_are_dropped() {
        let t = table(&[
            r#"{"id":"p","crafting_pseudo_item":["a"]}"#,
            r#"{"id":"q","copy-from":"p","extend":{"crafting_pseudo_item":["b"]}}"#,
            r#"{"id":"q","copy-from":"q","extend":{"crafting_pseudo_item":["c"]}}"#,
            r#"{"id":"x","copy-from":"y","crafting_pseudo_item":"a"}"#,
            r#"{"id":"y","copy-from":"x"}"#,
        ]);
        assert_eq!(of(&t, "q"), ["a", "b", "c"]);
        assert!(of(&t, "x").is_empty() && of(&t, "y").is_empty());
        assert_eq!(t.tolerated.len(), 2);
    }
}
