//! The `description` texts of the data, read on first use. The main load
//! drops them, so no rule and no fingerprint depends on them.
use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::Value;

use super::optional::{self, Layers, Selection};
use super::Catalog;

/// The record groups that share one id space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Described {
    Terrain,
    Furniture,
    Monster,
    Item,
}

const RECORDS: Selection = Selection {
    kinds: &[
        "terrain",
        "furniture",
        "MONSTER",
        "field_type",
        "MAGAZINE",
        "COMESTIBLE",
        "GENERIC",
        "ARMOR",
        "AMMO",
        "GUN",
        "PET_ARMOR",
        "TOOL",
        "TOOLMOD",
        "TOOL_ARMOR",
        "BOOK",
        "CONTAINER",
        "ENGINE",
        "WHEEL",
        "FUEL",
        "GUNMOD",
        "BATTERY",
        "BIONIC_ITEM",
    ],
    project: |row| row.pick(wanted).map(Some),
    whole: |mut row| {
        if let Some(members) = row.as_object_mut() {
            members.retain(|key, _| wanted(key));
        }
        row
    },
};

fn wanted(key: &str) -> bool {
    matches!(
        key,
        "type" | "id" | "abstract" | "copy-from" | "description" | "intensity_levels"
    )
}

#[derive(Debug, Default)]
pub(crate) struct Descriptions {
    tables: [BTreeMap<String, String>; 4],
    fields: BTreeMap<String, Vec<String>>,
}

/// A plain string, or an object with `str` or `str_sp`.
fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .map(str::to_owned)
}

/// Apply records as BN does: in load order, a child takes the parent as it is
/// at that moment, and a record that waits for a parent is tried again. What
/// never finds its parent is dropped.
fn resolve<T: Clone>(
    mut waiting: Vec<(String, bool, Option<String>, &Value)>,
    read: impl Fn(&Value, Option<&T>) -> Option<T>,
) -> BTreeMap<String, T> {
    let mut concrete = BTreeMap::<String, Option<T>>::new();
    let mut templates = BTreeMap::<String, Option<T>>::new();
    loop {
        let count = waiting.len();
        let mut later = Vec::new();
        for (id, template, parent, row) in waiting {
            let base = match &parent {
                Some(parent) => match concrete.get(parent).or_else(|| templates.get(parent)) {
                    Some(base) => base.clone(),
                    None => {
                        later.push((id, template, Some(parent.clone()), row));
                        continue;
                    }
                },
                None => None,
            };
            let value = read(row, base.as_ref());
            if template {
                templates.insert(id, value);
            } else {
                concrete.insert(id, value);
            }
        }
        if later.is_empty() || later.len() == count {
            break;
        }
        waiting = later;
    }
    concrete
        .into_iter()
        .filter_map(|(id, value)| Some((id, value?)))
        .collect()
}

/// An id, whether it is abstract, its parent and the record.
type Entry<'v> = (String, bool, Option<String>, &'v Value);

impl Descriptions {
    pub(crate) fn load(layers: Layers) -> Result<Self> {
        let (rows, _) = layers.rows_and_base_len(&RECORDS)?;
        Ok(Self::read(&rows))
    }

    fn read(rows: &[Value]) -> Self {
        let mut groups: [Vec<Entry>; 5] = Default::default();
        for row in rows {
            let group = match row["type"].as_str() {
                Some("terrain") => 0,
                Some("furniture") => 1,
                Some("MONSTER") => 2,
                Some("field_type") => 4,
                Some(_) => 3,
                None => continue,
            };
            let template = row.get("id").is_none();
            // A record that cannot be read is skipped.
            let Ok(id) = optional::id(row) else { continue };
            let parent = row["copy-from"].as_str().map(str::to_owned);
            groups[group].push((id.to_owned(), template, parent, row));
        }
        let [terrain, furniture, monsters, items, fields] = groups;
        let own = |row: &Value, base: Option<&String>| {
            row.get("description")
                .and_then(text)
                .or_else(|| base.cloned())
        };
        let levels = |row: &Value, base: Option<&Vec<String>>| {
            let Some(levels) = row["intensity_levels"].as_array() else {
                return base.cloned();
            };
            let mut names = Vec::<String>::new();
            for (n, level) in levels.iter().enumerate() {
                let name = level
                    .get("name")
                    .and_then(text)
                    .or_else(|| names.last().cloned())
                    .or_else(|| base.and_then(|b| b.get(n).cloned()))?;
                names.push(name);
            }
            Some(names)
        };
        Self {
            tables: [
                resolve(terrain, own),
                resolve(furniture, own),
                resolve(monsters, own),
                resolve(items, own),
            ],
            fields: resolve(fields, levels),
        }
    }
}

impl Catalog {
    /// Read once. A failed read leaves empty tables, so a picture does not
    /// read the disk again.
    fn descriptions(&self) -> &Descriptions {
        self.descriptions.get_or_init(|| {
            self.source()
                .and_then(|root| Descriptions::load(Layers::Disk(root, &self.mod_files)).ok())
                .unwrap_or_default()
        })
    }

    /// The English description of a record. None without a text.
    pub fn description(&self, of: Described, id: &str) -> Option<&str> {
        self.descriptions().tables[of as usize]
            .get(id)
            .map(String::as_str)
            .filter(|text| !text.is_empty())
    }

    /// The English name of a field at this intensity, from 1.
    pub fn field_level_name(&self, id: &str, intensity: u8) -> Option<&str> {
        let levels = self.descriptions().fields.get(id)?;
        let level = usize::from(intensity.checked_sub(1)?).min(levels.len().checked_sub(1)?);
        Some(levels[level].as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A child takes the text of its parent as it is when the child is loaded,
    /// and a bad chain does not spoil a good record. Small records, no files.
    #[test]
    fn descriptions_follow_the_load_order() {
        let row = |id: &str, more: Value| {
            let mut row = json!({"type": "terrain", "id": id});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let rows = [
            row("t_a", json!({"description": "old"})),
            row("t_early", json!({"copy-from": "t_a"})),
            row("t_a", json!({"copy-from": "t_a", "description": "new"})),
            row("t_late", json!({"copy-from": "t_a"})),
            row("t_lost", json!({"copy-from": "t_nothing"})),
            row("t_c", json!({"copy-from": "t_d"})),
            row("t_d", json!({"copy-from": "t_c"})),
            row("t_tuba", json!({"description": {"str": "object"}})),
            json!({"type": "field_type", "id": "fd_x", "intensity_levels":
                [{"name": "thin"}, {"name": {"str": "thick"}}, {}]}),
        ];
        let all = Descriptions::read(&rows);
        let terrain = &all.tables[0];
        assert_eq!(terrain["t_early"], "old");
        assert_eq!(terrain["t_late"], "new");
        assert_eq!(terrain["t_tuba"], "object");
        assert!(!terrain.contains_key("t_lost") && !terrain.contains_key("t_c"));
        assert_eq!(all.fields["fd_x"], ["thin", "thick", "thick"]);
        let empty = Catalog::from_json(
            r#"{"type":"terrain","id":"t_a","name":"a","symbol":".","move_cost":2,"description":"x"}"#,
        );
        if let Ok(empty) = empty {
            assert_eq!(empty.description(Described::Terrain, "t_a"), None);
        }
    }
}
