//! The `description` texts of the data, read on first use. The main load
//! drops them, so no rule and no fingerprint depends on them.
use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::Value;

use super::optional::{self, Layers, Selection};
use super::Catalog;

/// The record groups that share one id space for descriptions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Described {
    Terrain,
    Furniture,
    Monster,
    Item,
}

/// The record groups whose display names are read lazily for translation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Named {
    Quality,
    Material,
    Skill,
    StartLocation,
    Profession,
    Scenario,
    OvermapTerrain,
    Construction,
    NpcClass,
    Faction,
}

/// One translatable string from JSON data, with its optional gettext context.
#[derive(Clone, Debug, Eq, PartialEq)]
struct EntryText {
    text: String,
    context: Option<String>,
}

const RECORDS: Selection = Selection {
    kinds: &[
        "terrain",
        "furniture",
        "MONSTER",
        "field_type",
        "tool_quality",
        "material",
        "skill",
        "start_location",
        "profession",
        "scenario",
        "overmap_terrain",
        "construction_group",
        "construction",
        "npc_class",
        "faction",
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
        "type"
            | "id"
            | "ident"
            | "abstract"
            | "copy-from"
            | "name"
            | "description"
            | "intensity_levels"
            | "group"
    )
}

#[derive(Debug, Default)]
pub(crate) struct Descriptions {
    tables: [BTreeMap<String, EntryText>; 4],
    fields: BTreeMap<String, Vec<EntryText>>,
    names: [BTreeMap<String, EntryText>; 10],
}

/// A plain string, or an object with `str`, `str_sp`, or `male` (professions).
fn text_entry(value: &Value) -> Option<EntryText> {
    let text = value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .or_else(|| {
            let male = value.get("male")?;
            male.as_str()
                .or_else(|| male["str"].as_str())
                .or_else(|| male["str_sp"].as_str())
        })?;
    let context = value["ctxt"]
        .as_str()
        .or_else(|| value.get("male").and_then(|m| m["ctxt"].as_str()))
        .map(str::to_owned);
    Some(EntryText {
        text: text.to_owned(),
        context,
    })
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
        let mut names: [BTreeMap<String, EntryText>; 10] = Default::default();
        let mut construction_groups: BTreeMap<String, EntryText> = BTreeMap::new();
        let mut constructions: Vec<(String, String)> = Vec::new();
        let mut overmap = Vec::new();
        for row in rows {
            match row["type"].as_str() {
                Some("tool_quality") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Quality as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("material") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Material as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("skill") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Skill as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("start_location") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::StartLocation as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("profession") => {
                    let id = row["id"].as_str().or_else(|| row["ident"].as_str());
                    if let (Some(id), Some(entry)) = (id, row.get("name").and_then(text_entry)) {
                        names[Named::Profession as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("scenario") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Scenario as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("overmap_terrain") => {
                    let template = row.get("id").is_none();
                    let parent = row["copy-from"].as_str().map(str::to_owned);
                    let ids = row.get("id").unwrap_or(&row["abstract"]);
                    if let Some(id) = ids.as_str() {
                        overmap.push((id.to_owned(), template, parent, row));
                    } else if let Some(ids) = ids.as_array() {
                        for id in ids.iter().filter_map(Value::as_str) {
                            overmap.push((id.to_owned(), template, parent.clone(), row));
                        }
                    }
                    continue;
                }
                Some("construction_group") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        construction_groups.insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("construction") => {
                    if let (Some(id), Some(group)) = (row["id"].as_str(), row["group"].as_str()) {
                        constructions.push((id.to_owned(), group.to_owned()));
                    }
                    continue;
                }
                Some("npc_class") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::NpcClass as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                Some("faction") => {
                    if let (Ok(id), Some(entry)) =
                        (optional::id(row), row.get("name").and_then(text_entry))
                    {
                        names[Named::Faction as usize].insert(id.to_owned(), entry);
                    }
                    continue;
                }
                _ => {}
            }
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
        names[Named::OvermapTerrain as usize] = resolve(overmap, |row, base| {
            row.get("name")
                .and_then(text_entry)
                .or_else(|| base.cloned())
        });
        for (id, group_id) in constructions {
            if let Some(entry) = construction_groups.get(&group_id) {
                names[Named::Construction as usize].insert(id, entry.clone());
            }
        }
        for (id, entry) in construction_groups {
            names[Named::Construction as usize]
                .entry(id)
                .or_insert(entry);
        }
        let [terrain, furniture, monsters, items, fields] = groups;
        let own = |row: &Value, base: Option<&EntryText>| {
            row.get("description")
                .and_then(text_entry)
                .or_else(|| base.cloned())
        };
        let levels = |row: &Value, base: Option<&Vec<EntryText>>| {
            let Some(levels) = row["intensity_levels"].as_array() else {
                return base.cloned();
            };
            let mut names = Vec::<EntryText>::new();
            for (n, level) in levels.iter().enumerate() {
                let name = level
                    .get("name")
                    .and_then(text_entry)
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
            names,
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
        self.description_entry(of, id).map(|(text, _)| text)
    }

    /// The English description and optional gettext context of a record.
    pub fn description_entry(&self, of: Described, id: &str) -> Option<(&str, Option<&str>)> {
        let entry = self.descriptions().tables[of as usize].get(id)?;
        (!entry.text.is_empty()).then_some((entry.text.as_str(), entry.context.as_deref()))
    }

    /// The English name of a field at this intensity, from 1.
    pub fn field_level_name(&self, id: &str, intensity: u8) -> Option<&str> {
        self.field_level_entry(id, intensity).map(|(text, _)| text)
    }

    /// The English name and optional gettext context of a field at this intensity.
    pub fn field_level_entry(&self, id: &str, intensity: u8) -> Option<(&str, Option<&str>)> {
        let levels = self.descriptions().fields.get(id)?;
        let level = usize::from(intensity.checked_sub(1)?).min(levels.len().checked_sub(1)?);
        let entry = &levels[level];
        Some((entry.text.as_str(), entry.context.as_deref()))
    }

    /// Lazy BN display name and optional gettext context for a record id.
    pub fn display_name_entry(&self, kind: Named, id: &str) -> Option<(&str, Option<&str>)> {
        let entry = self.descriptions().names[kind as usize].get(id)?;
        (!entry.text.is_empty()).then_some((entry.text.as_str(), entry.context.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Starting missions point at individual sections. Resolve a shared
    /// name and its translation context through both IDs of a child record.
    #[test]
    fn starting_mission_sections_inherit_the_terrain_name() {
        let all = Descriptions::read(&[
            json!({"type": "overmap_terrain", "id": ["pad_ne", "pad_se"], "copy-from": "pad"}),
            json!({"type": "overmap_terrain", "abstract": "pad", "name": {"str": "helipad", "ctxt": "place"}}),
            json!({"type": "overmap_terrain", "id": "pad_nw", "copy-from": "pad", "name": "tower"}),
        ]);
        let sections = &all.names[Named::OvermapTerrain as usize];
        assert_eq!(sections["pad_ne"].text, "helipad");
        assert_eq!(sections["pad_se"].context.as_deref(), Some("place"));
        assert_eq!(sections["pad_nw"].text, "tower");
        assert!(!sections.contains_key("pad"));
    }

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
            row(
                "t_tuba",
                json!({"description": {"str": "object", "ctxt": "musical"}}),
            ),
            json!({"type": "field_type", "id": "fd_x", "intensity_levels":
                [{"name": "thin"}, {"name": {"str": "thick", "ctxt": "fog"}}, {}]}),
            json!({"type": "tool_quality", "id": "CUT", "name": {"str": "cutting", "ctxt": "tool quality name"}}),
            json!({"type": "construction_group", "id": "cg_a", "name": "Build Wall"}),
            json!({"type": "construction", "id": "constr_wall", "group": "cg_a"}),
        ];
        let all = Descriptions::read(&rows);
        let terrain = &all.tables[0];
        assert_eq!(terrain["t_early"].text, "old");
        assert_eq!(terrain["t_late"].text, "new");
        assert_eq!(terrain["t_tuba"].text, "object");
        assert_eq!(terrain["t_tuba"].context.as_deref(), Some("musical"));
        assert!(!terrain.contains_key("t_lost") && !terrain.contains_key("t_c"));
        assert_eq!(
            all.fields["fd_x"]
                .iter()
                .map(|e| (e.text.as_str(), e.context.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                ("thin", None),
                ("thick", Some("fog")),
                ("thick", Some("fog"))
            ]
        );
        assert_eq!(
            all.names[Named::Quality as usize]["CUT"],
            EntryText {
                text: "cutting".into(),
                context: Some("tool quality name".into()),
            }
        );
        assert_eq!(
            all.names[Named::Construction as usize]["constr_wall"].text,
            "Build Wall"
        );
        let empty = Catalog::from_json(
            r#"{"type":"terrain","id":"t_a","name":"a","symbol":".","move_cost":2,"description":"x"}"#,
        );
        if let Ok(empty) = empty {
            assert_eq!(empty.description(Described::Terrain, "t_a"), None);
        }
    }
}
