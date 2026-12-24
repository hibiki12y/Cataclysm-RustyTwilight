//! What BN's metal compactor makes of each material: `compacts_into` and
//! `compact_accepts` of the material records. No save records them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::Catalog;

/// A material that the compactor can press.
#[derive(Clone, Debug, Default)]
pub struct Compaction {
    pub name: String,
    /// The items that it becomes, the largest first.
    pub into: Vec<String>,
    /// Other materials that may be in the load.
    pub accepts: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub(super) struct Compactions(BTreeMap<String, Compaction>);

impl Compactions {
    /// Read a material record over what an earlier one of its id said.
    pub(super) fn add(&mut self, record: &Value) {
        let Some(id) = record["ident"].as_str().or_else(|| record["id"].as_str()) else {
            return;
        };
        let strings = |key: &str| {
            record[key].as_array().map(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
        };
        let entry = self.0.entry(id.to_owned()).or_default();
        if let Some(name) = record["name"].as_str() {
            entry.name = name.to_owned();
        }
        if let Some(into) = strings("compacts_into") {
            entry.into = into;
        }
        if let Some(accepts) = strings("compact_accepts") {
            entry.accepts = accepts.into_iter().collect();
        }
    }
}

impl Catalog {
    /// The materials that the compactor can press, in the order of their ids.
    pub fn compactions(&self) -> impl Iterator<Item = (&str, &Compaction)> {
        self.compactions
            .0
            .iter()
            .filter(|(_, c)| !c.into.is_empty())
            .map(|(id, c)| (id.as_str(), c))
    }
}
