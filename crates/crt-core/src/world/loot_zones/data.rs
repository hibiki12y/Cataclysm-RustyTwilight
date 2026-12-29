//! The BN records that decide where an item belongs: zone types, their
//! groups, item categories and the constructions of a blueprint. They are
//! read when a game first needs them.
use super::{BlueprintLayout, ZoneOptions};
use crate::catalog::optional::{self, Layers, Selection};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const RECORDS: Selection = optional::all(&[
    "AMMO",
    "ARMOR",
    "BATTERY",
    "BIONIC_ITEM",
    "BOOK",
    "COMESTIBLE",
    "CONTAINER",
    "ENGINE",
    "FUEL",
    "GENERIC",
    "GUN",
    "GUNMOD",
    "MAGAZINE",
    "PET_ARMOR",
    "TOOL",
    "TOOLMOD",
    "TOOL_ARMOR",
    "WHEEL",
    "LOOT_ZONE",
    "LOOT_ZONE_GROUP",
    "ITEM_CATEGORY",
    "construction",
    "construction_group",
    "material",
    "tool_quality",
    "skill",
]);

/// A kind of zone, such as "Loot: Food".
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneType {
    pub id: String,
    pub name: String,
    pub description: String,
}

/// Kinds that a zone for several categories takes together.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneGroup {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
}

/// What a blueprint of one construction group builds in the end.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Blueprint {
    pub group: String,
    pub name: String,
    pub(super) index: String,
    pub(super) mark: String,
}

impl Blueprint {
    pub fn options(&self, layout: BlueprintLayout) -> ZoneOptions {
        ZoneOptions::Blueprint {
            group: self.group.clone(),
            index: self.index.clone(),
            mark: self.mark.clone(),
            layout,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Category {
    pub name: String,
    /// The order of the headings in an inventory.
    pub rank: i64,
    pub zone: Option<String>,
    /// Zones that items with one of these flags prefer, in order.
    pub priority: Vec<(String, BTreeSet<String>)>,
}

/// The parts of an item type that choose its category.
#[derive(Debug, Default)]
struct Sorted {
    category: Option<String>,
    medicine: bool,
    skill: Option<String>,
    slots: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct LootCatalog {
    types: BTreeMap<String, ZoneType>,
    groups: Vec<ZoneGroup>,
    blueprints: BTreeMap<String, Blueprint>,
    categories: BTreeMap<String, Category>,
    items: BTreeMap<String, Sorted>,
    pub(super) materials: BTreeMap<String, String>,
    pub(super) qualities: BTreeMap<String, String>,
    pub(super) skills: BTreeMap<String, String>,
}

/// A number for a zone type that no other type of the data has and that new
/// types do not change. Recorded commands contain it.
pub(super) fn code(kind: &str) -> u32 {
    kind.bytes().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// These kinds have options of their own, so a group cannot contain them.
pub(super) fn has_options(kind: &str) -> bool {
    matches!(
        kind,
        "FARM_PLOT" | "CONSTRUCTION_BLUEPRINT" | "LOOT_CUSTOM" | "LOOT_CATEGORIES"
    )
}

fn text(value: &Value) -> &str {
    value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .unwrap_or_default()
}

fn names(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// Keep only what chooses the category. As in Item_factory, the type of a
/// record and its nested slots both add a slot to the item.
fn project(row: &Value) -> Value {
    let kind = row["type"].as_str().unwrap_or_default();
    let mut slots: BTreeSet<&str> = match kind {
        "TOOL_ARMOR" => BTreeSet::from(["TOOL", "ARMOR"]),
        _ => BTreeSet::from([kind]),
    };
    for (key, slot) in [
        ("armor_data", "ARMOR"),
        ("book_data", "BOOK"),
        ("gun_data", "GUN"),
        ("bionic_data", "BIONIC_ITEM"),
        ("ammo_data", "AMMO"),
        ("artifact_data", "ARTIFACT"),
        ("gunmod_data", "GUNMOD"),
    ] {
        if row.get(key).is_some_and(Value::is_object) {
            slots.insert(slot);
        }
    }
    let mut kept = json!({ "slots": slots });
    for key in ["id", "abstract", "copy-from", "category", "comestible_type"] {
        if let Some(value) = row.get(key) {
            kept[key] = value.clone();
        }
    }
    let skill = if kind == "BOOK" {
        row.get("skill")
    } else {
        None
    };
    if let Some(skill) = skill.or_else(|| row["book_data"].get("skill")) {
        kept["skill"] = skill.clone();
    }
    kept
}

fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    let slots: BTreeSet<_> = names(&parent["slots"])
        .chain(names(&child["slots"]))
        .collect();
    let slots = json!(slots);
    child["slots"] = slots;
    optional::fill_missing(parent, child)
}

struct Step {
    group: String,
    /// Terrain and furniture that must be there before.
    from: [Option<String>; 2],
    to: [Option<String>; 2],
    shown: bool,
}

impl Step {
    fn read(row: &Value) -> Self {
        let pair = |terrain: &str, furniture: &str| {
            let id = |key| {
                row[key]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned)
            };
            match id(terrain) {
                // BN moves a furniture id out of the terrain field.
                Some(id) if id.starts_with("f_") => [None, Some(id)],
                terrain => [terrain, id(furniture)],
            }
        };
        Self {
            group: row["group"].as_str().unwrap_or_default().to_owned(),
            from: pair("pre_terrain", "pre_furniture"),
            to: pair("post_terrain", "post_furniture"),
            shown: row["on_display"] != false,
        }
    }

    /// blueprint_options::get_final_construction compares terrain and
    /// furniture separately, and two empty fields are equal.
    fn continues(&self, before: &Self) -> bool {
        self.group == before.group && (0..2).any(|i| before.to[i] == self.from[i])
    }
}

fn blueprints(
    steps: &BTreeMap<String, Step>,
    names: &BTreeMap<String, String>,
) -> BTreeMap<String, Blueprint> {
    let mut found = BTreeMap::new();
    for (first, step) in steps {
        if found.contains_key(&step.group)
            || !steps.values().any(|s| s.shown && s.group == step.group)
        {
            continue;
        }
        let mut index = first;
        let mut skip = BTreeSet::new();
        while steps[index].to != [None, None] {
            let next = steps.iter().find(|(id, next)| {
                *id != index && !skip.contains(*id) && next.continues(&steps[index])
            });
            let Some((next, _)) = next else { break };
            skip.insert(index);
            index = next;
        }
        let [terrain, furniture] = &steps[index].to;
        let blueprint = Blueprint {
            group: step.group.clone(),
            name: names.get(&step.group).unwrap_or(&step.group).clone(),
            index: index.clone(),
            mark: terrain
                .as_ref()
                .or(furniture.as_ref())
                .cloned()
                .unwrap_or_default(),
        };
        found.insert(step.group.clone(), blueprint);
    }
    found
}

impl LootCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        Self::build(data.rows_and_base_len(&RECORDS)?.0)
    }

    fn build(rows: Vec<Value>) -> Result<Self> {
        let mut catalog = Self::default();
        let mut items = BTreeMap::new();
        let mut steps = BTreeMap::new();
        let mut titles = BTreeMap::new();
        for row in rows {
            let id = optional::id(&row).map(str::to_owned);
            let name = text(&row["name"]).to_owned();
            match row["type"].as_str().unwrap_or_default() {
                "LOOT_ZONE" => {
                    let id = id?;
                    // BN repeats LOOT_TOOLS. The last record counts.
                    let kind = ZoneType {
                        id: id.clone(),
                        name,
                        description: text(&row["description"]).to_owned(),
                    };
                    catalog.types.insert(id, kind);
                }
                "LOOT_ZONE_GROUP" => {
                    let group = ZoneGroup {
                        id: id?,
                        name,
                        members: names(&row["categories"]).map(str::to_owned).collect(),
                    };
                    catalog.groups.retain(|old| old.id != group.id);
                    catalog.groups.push(group);
                }
                "ITEM_CATEGORY" => {
                    let priority = row["priority_zones"].as_array().into_iter().flatten();
                    let category = Category {
                        name,
                        rank: row["sort_rank"].as_i64().unwrap_or(0),
                        zone: row["zone"].as_str().map(str::to_owned),
                        priority: priority
                            .map(|entry| {
                                let zone = entry["id"].as_str().context("missing priority zone")?;
                                let flags = names(&entry["flags"]).map(str::to_owned).collect();
                                Ok((zone.to_owned(), flags))
                            })
                            .collect::<Result<_>>()?,
                    };
                    catalog.categories.insert(id?, category);
                }
                "construction" => optional::insert_revision(&mut steps, id?, row)?,
                // The placeholder for "no group" has an empty id.
                "construction_group" => {
                    if let Ok(id) = id {
                        titles.insert(id, name);
                    }
                }
                "material" => _ = catalog.materials.insert(id?, name),
                "tool_quality" => _ = catalog.qualities.insert(id?, name),
                "skill" => _ = catalog.skills.insert(id?, name),
                _ => optional::insert_revision(&mut items, id?, project(&row))?,
            }
        }
        let types = &catalog.types;
        for group in &mut catalog.groups {
            group
                .members
                .retain(|kind| types.contains_key(kind) && !has_options(kind));
        }
        catalog.groups.retain(|group| !group.members.is_empty());
        let codes: BTreeSet<_> = types.keys().map(|kind| code(kind)).collect();
        ensure!(codes.len() == types.len(), "two zone types share a number");
        let steps = optional::inherit(steps, optional::fill_missing)?;
        let steps = steps
            .iter()
            .filter(|(_, row)| row.get("abstract").is_none());
        let steps = steps
            .map(|(id, row)| (id.clone(), Step::read(row)))
            .collect();
        catalog.blueprints = blueprints(&steps, &titles);
        for (id, row) in optional::inherit(items, inherit)? {
            if row.get("abstract").is_none() {
                let kept = |key: &str| row[key].as_str().map(str::to_owned);
                let item = Sorted {
                    category: kept("category").filter(|id| !id.is_empty()),
                    medicine: row["comestible_type"] == "MED",
                    skill: kept("skill"),
                    slots: names(&row["slots"]).map(str::to_owned).collect(),
                };
                catalog.items.insert(id, item);
            }
        }
        Ok(catalog)
    }

    /// Every kind of zone in the order of its id.
    pub fn types(&self) -> impl Iterator<Item = &ZoneType> {
        self.types.values()
    }

    pub fn zone_type(&self, id: &str) -> Option<&ZoneType> {
        self.types.get(id)
    }

    pub fn groups(&self) -> &[ZoneGroup] {
        &self.groups
    }

    pub fn blueprints(&self) -> impl Iterator<Item = &Blueprint> {
        self.blueprints.values()
    }

    pub fn blueprint(&self, group: &str) -> Option<&Blueprint> {
        self.blueprints.get(group)
    }

    /// The category of an item type: its own, or the one that calc_category
    /// finds from the slots. The caller knows whether it is a weapon.
    pub(super) fn category(&self, item: &str, weapon: bool) -> (&str, Option<&Category>) {
        let sorted = self.items.get(item);
        let has = |slot: &str| sorted.is_some_and(|item| item.slots.contains(slot));
        let id = match sorted.and_then(|item| item.category.as_deref()) {
            Some(id) => id,
            None if has("ARTIFACT") => "artifacts",
            None if has("GUN") && !has("GUNMOD") => "guns",
            None if has("MAGAZINE") => "magazines",
            None if has("AMMO") => "ammo",
            None if has("TOOL") => "tools",
            None if has("ARMOR") => "clothing",
            None if has("COMESTIBLE") && sorted.is_some_and(|item| item.medicine) => "drugs",
            None if has("COMESTIBLE") => "food",
            None if has("BOOK") => "books",
            None if has("GUNMOD") => "mods",
            None if has("BIONIC_ITEM") => "bionics",
            None if weapon => "weapons",
            None => "other",
        };
        (id, self.categories.get(id))
    }

    /// The name of the skill that a book teaches.
    pub(super) fn taught(&self, item: &str) -> Option<&str> {
        let skill = self.items.get(item)?.skill.as_ref()?;
        Some(self.skills.get(skill).unwrap_or(skill))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rows: Value) -> Result<LootCatalog> {
        LootCatalog::build(rows.as_array().unwrap().clone())
    }

    /// BN takes the category of an item from its record, or from the slots
    /// that the record and its parents fill. Check each step of that order
    /// with small records, also through copy-from and nested slots.
    #[test]
    fn categories_follow_the_slots_and_the_parents() {
        let data = read(json!([
            {"type":"ITEM_CATEGORY","id":"food","name":{"str":"FOOD"},"sort_rank":1},
            {"type":"TOOL","abstract":"base","category":"tools_cooking"},
            {"type":"GENERIC","id":"pan","copy-from":"base"},
            {"type":"GENERIC","id":"pan","copy-from":"pan","name":"later"},
            {"type":"GENERIC","id":"own","copy-from":"base","category":"other"},
            {"type":"TOOL_ARMOR","id":"lamp"},
            {"type":"ARMOR","id":"shirt"},
            {"type":"GENERIC","id":"rag","armor_data":{}},
            {"type":"GUN","id":"gun"},
            {"type":"GENERIC","id":"bayonet","copy-from":"gun","gunmod_data":{}},
            {"type":"MAGAZINE","id":"mag"},
            {"type":"COMESTIBLE","id":"pill","comestible_type":"MED"},
            {"type":"COMESTIBLE","id":"bread","comestible_type":"FOOD"},
            {"type":"GENERIC","id":"relic","artifact_data":{},"gun_data":{}},
            {"type":"BIONIC_ITEM","id":"bio"},
            {"type":"BOOK","id":"novel","skill":"survival"},
            {"type":"skill","id":"survival","name":{"str":"survival skill"}},
            {"type":"GENERIC","id":"brick"}
        ]))
        .unwrap();
        for (item, category) in [
            ("pan", "tools_cooking"),
            ("own", "other"),
            ("lamp", "tools"),
            ("shirt", "clothing"),
            ("rag", "clothing"),
            ("gun", "guns"),
            ("bayonet", "mods"),
            ("mag", "magazines"),
            ("pill", "drugs"),
            ("bread", "food"),
            ("relic", "artifacts"),
            ("bio", "bionics"),
            ("novel", "books"),
            ("brick", "other"),
        ] {
            assert_eq!(data.category(item, false).0, category, "{item}");
        }
        assert_eq!(data.category("brick", true).0, "weapons");
        assert_eq!(data.category("bread", false).1.unwrap().name, "FOOD");
        assert_eq!(data.taught("novel"), Some("survival skill"));
        assert_eq!(data.taught("pan"), None);
    }

    /// The last of two records with one id counts, a group drops unknown
    /// kinds and kinds with options, and a blueprint names the last step of
    /// its group.
    #[test]
    fn types_groups_and_blueprints_are_resolved() {
        let data = read(json!([
            {"type":"LOOT_ZONE","id":"LOOT_TOOLS","name":"Loot: Tools"},
            {"type":"LOOT_ZONE","id":"LOOT_TOOLS","name":"Loot: Other Tools"},
            {"type":"LOOT_ZONE","id":"FARM_PLOT","name":"Farm: Plot"},
            {"type":"LOOT_ZONE_GROUP","id":"a","name":"A","categories":["LOOT_TOOLS","FARM_PLOT","NONE"]},
            {"type":"LOOT_ZONE_GROUP","id":"b","name":"B","categories":["NONE"]},
            {"type":"construction_group","id":"wall","name":"Build Wall"},
            {"type":"construction","id":"wall_1","group":"wall","post_terrain":"t_half"},
            {"type":"construction","id":"wall_2","group":"wall","pre_terrain":"t_half","post_terrain":"t_wall"},
            {"type":"construction","id":"bench","group":"bench","post_terrain":"f_bench"},
            {"type":"construction","id":"old","group":"old","on_display":false,"post_terrain":"t_old"}
        ]))
        .unwrap();
        assert_eq!(
            data.zone_type("LOOT_TOOLS").unwrap().name,
            "Loot: Other Tools"
        );
        assert_eq!(data.types().count(), 2);
        let [group] = data.groups() else {
            panic!("one group")
        };
        assert_eq!(group.members, ["LOOT_TOOLS"]);
        let wall = data.blueprint("wall").unwrap();
        assert_eq!(
            (&*wall.index, &*wall.mark, &*wall.name),
            ("wall_2", "t_wall", "Build Wall")
        );
        assert_eq!(data.blueprint("bench").unwrap().mark, "f_bench");
        assert!(data.blueprint("old").is_none());
    }
}
