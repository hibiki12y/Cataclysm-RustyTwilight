//! Optional BN survivor, camp faction, conversation and mission records.
use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::{catalog::optional, fingerprint::Fingerprint, Point};

const KINDS: &[&str] = &[
    "npc",
    "npc_class",
    "mission_definition",
    "faction",
    "talk_topic",
    "mapgen",
];

#[derive(Debug, Clone, Serialize)]
pub struct NpcTemplate {
    pub id: String,
    pub name: String,
    pub class: String,
    pub chat: String,
    pub faction: String,
    pub mission: Option<String>,
    pub hostile: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Class {
    pub name: String,
    pub description: String,
    pub shop: Option<String>,
    pub(crate) strength: [i16; 2],
}

#[derive(Debug, Clone, Serialize)]
pub struct Faction {
    pub name: String,
    pub likes: i16,
    pub respect: i16,
    pub hostile: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Goal {
    Item { item: String, count: u16 },
    Skill { skill: String, level: u8 },
    KillType(String),
    KillSpecies(String),
    Any(Vec<Goal>),
    All(Vec<Goal>),
    Unsupported,
}

#[derive(Debug, Clone, Serialize)]
pub struct Gift {
    pub item: String,
    pub count: u16,
    pub container: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MissionDefinition {
    pub id: String,
    pub name: String,
    pub goal: Goal,
    pub kills: u32,
    pub value: u32,
    pub followup: Option<String>,
    /// BN missiondef.cpp reads legacy numeric deadlines in days.
    pub deadline_days: Option<[u32; 2]>,
    pub offer: String,
    pub advice: String,
    pub success: String,
    pub supplies: Vec<Gift>,
    pub rewards: Vec<Gift>,
    pub recipes: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Rules {
    pub templates: BTreeMap<String, NpcTemplate>,
    pub classes: BTreeMap<String, Class>,
    pub factions: BTreeMap<String, Faction>,
    pub missions: BTreeMap<String, MissionDefinition>,
    pub greetings: BTreeMap<String, String>,
    pub placements: BTreeMap<String, Vec<(String, Point)>>,
    #[serde(skip)]
    pub hash: u64,
}

#[derive(Debug, Clone)]
pub struct CommunityCatalog(pub(super) Arc<Rules>);

fn text(v: &Value) -> &str {
    v.as_str()
        .or_else(|| v["str"].as_str())
        .or_else(|| v["str_sp"].as_str())
        .unwrap_or_default()
}

fn line(v: &Value) -> &str {
    if let Some(values) = v.as_array() {
        return values
            .iter()
            .map(line)
            .find(|s| !s.is_empty())
            .unwrap_or_default();
    }
    if let Some(no) = v.get("no") {
        return line(no);
    }
    text(v)
}

fn optional_text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn quantity(row: &Value) -> Option<u16> {
    let count = row.get("count").map_or(Some(1), Value::as_u64)?;
    u16::try_from(count).ok().filter(|&n| n > 0)
}

fn condition(v: &Value) -> Goal {
    for kind in ["and", "or"] {
        if let Some(values) = v[kind].as_array() {
            let goals: Vec<_> = values.iter().map(condition).collect();
            if goals.is_empty() || goals.contains(&Goal::Unsupported) {
                return Goal::Unsupported;
            }
            return if kind == "and" {
                Goal::All(goals)
            } else {
                Goal::Any(goals)
            };
        }
    }
    if let Some(item) = optional_text(&v["u_has_item"]) {
        return Goal::Item { item, count: 1 };
    }
    let part = &v["u_has_items"];
    if let (Some(item), Some(count)) = (optional_text(&part["item"]), quantity(part)) {
        return Goal::Item { item, count };
    }
    let part = &v["u_has_skill"];
    if let (Some(skill), Some(level)) = (
        optional_text(&part["skill"]),
        part["level"].as_u64().and_then(|n| u8::try_from(n).ok()),
    ) {
        return Goal::Skill { skill, level };
    }
    Goal::Unsupported
}

fn effects(value: &Value) -> impl Iterator<Item = &Value> {
    value
        .as_array()
        .map_or_else(|| std::slice::from_ref(value), Vec::as_slice)
        .iter()
}

fn gifts(value: &Value) -> Vec<Gift> {
    effects(&value["effect"])
        .filter_map(|effect| {
            Some(Gift {
                item: optional_text(&effect["u_buy_item"])?,
                count: quantity(effect)?,
                container: optional_text(&effect["container"]),
            })
        })
        .collect()
}

fn mission(id: &str, row: &Value) -> Result<MissionDefinition> {
    let kills = row["monster_kill_goal"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0);
    let goal = match text(&row["goal"]) {
        "MGOAL_FIND_ITEM" => match (optional_text(&row["item"]), quantity(row)) {
            (Some(item), Some(count)) => Goal::Item { item, count },
            _ => Goal::Unsupported,
        },
        "MGOAL_CONDITION" => condition(&row["goal_condition"]),
        "MGOAL_KILL_MONSTER_TYPE" if kills > 0 => {
            Goal::KillType(text(&row["monster_type"]).to_owned())
        }
        "MGOAL_KILL_MONSTER_SPEC" if kills > 0 => {
            Goal::KillSpecies(text(&row["monster_species"]).to_owned())
        }
        _ => Goal::Unsupported,
    };
    let deadline_days = match (row["deadline_low"].as_u64(), row["deadline_high"].as_u64()) {
        (Some(low), Some(high)) => {
            ensure!(low <= high && low > 0, "invalid deadline for {id}");
            Some([u32::try_from(low)?, u32::try_from(high)?])
        }
        _ => None,
    };
    let dialogue = &row["dialogue"];
    Ok(MissionDefinition {
        id: id.to_owned(),
        name: text(&row["name"]).to_owned(),
        goal,
        kills,
        value: u32::try_from(row["value"].as_u64().context("invalid mission value")?)?,
        followup: optional_text(&row["followup"]),
        deadline_days,
        offer: text(&dialogue["offer"]).to_owned(),
        advice: text(&dialogue["advice"]).to_owned(),
        success: text(&dialogue["success"]).to_owned(),
        supplies: gifts(&row["start"]),
        rewards: gifts(&row["end"]),
        recipes: effects(&row["end"]["effect"])
            .filter_map(|e| optional_text(&e["u_learn_recipe"]))
            .collect(),
    })
}

fn coordinate(v: &Value) -> Option<u16> {
    u16::try_from(v.as_u64().or_else(|| v.get(0)?.as_u64())?).ok()
}

/// Project explicit placements and row symbols into the same 24-square
/// section coordinates that MapLibrary uses for multi-tile buildings.
fn placements(rules: &mut Rules, row: &Value) {
    let object = &row["object"];
    let tiles = &row["om_terrain"];
    let mut place = |npc: &Value, x: u16, y: u16| {
        let Some(template) = optional_text(&npc["class"]) else {
            return;
        };
        let pos = Point {
            x: x % 24,
            y: y % 24,
        };
        let id = if tiles.get(0).is_some_and(Value::is_array) {
            &tiles[usize::from(y / 24)][usize::from(x / 24)]
        } else {
            tiles
        };
        for name in effects(id)
            .filter_map(Value::as_str)
            .filter(|&n| n != "null")
        {
            let group = rules.placements.entry(name.to_owned()).or_default();
            if !group.iter().any(|(t, p)| *p == pos && t == &template) {
                group.push((template.clone(), pos));
            }
        }
    };
    for npc in object["place_npcs"].as_array().into_iter().flatten() {
        if let (Some(x), Some(y)) = (coordinate(&npc["x"]), coordinate(&npc["y"])) {
            place(npc, x, y);
        }
    }
    if let Some(symbols) = object["npcs"].as_object() {
        for (y, line) in object["rows"].as_array().into_iter().flatten().enumerate() {
            for (x, glyph) in text(line).chars().enumerate() {
                if let Some(npc) = symbols.get(&glyph.to_string()) {
                    place(npc, x as u16, y as u16);
                }
            }
        }
    }
}

impl CommunityCatalog {
    pub(crate) fn load_layers(root: &Path, extra: &[std::path::PathBuf]) -> Result<Self> {
        let (rows, base_len) = optional::rows_and_base_len(root, extra, KINDS)?;
        Self::build_layers(rows, base_len)
    }
    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, KINDS)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        Self::build(optional::parse(text, KINDS)?)
    }
    pub fn templates(&self) -> &BTreeMap<String, NpcTemplate> {
        &self.0.templates
    }
    pub fn classes(&self) -> &BTreeMap<String, Class> {
        &self.0.classes
    }
    pub fn factions(&self) -> &BTreeMap<String, Faction> {
        &self.0.factions
    }
    pub fn missions(&self) -> &BTreeMap<String, MissionDefinition> {
        &self.0.missions
    }
    fn build(rows: Vec<Value>) -> Result<Self> {
        let n = rows.len();
        Self::build_layers(rows, n)
    }
    fn build_layers(rows: Vec<Value>, base_len: usize) -> Result<Self> {
        let mut rules = Rules::default();
        for (index, row) in rows.into_iter().enumerate() {
            let kind = text(&row["type"]);
            if kind == "mapgen" {
                placements(&mut rules, &row);
                continue;
            }
            if kind == "talk_topic" {
                let greeting = line(&row["dynamic_line"]);
                if !greeting.is_empty() {
                    for id in effects(&row["id"]).filter_map(Value::as_str) {
                        rules
                            .greetings
                            .entry(id.to_owned())
                            .or_insert_with(|| greeting.to_owned());
                    }
                }
                continue;
            }
            let id = optional::id(&row)?.to_owned();
            let duplicate = match kind {
                "npc" => {
                    let name = [text(&row["name_unique"]), text(&row["name_suffix"])]
                        .into_iter()
                        .find(|s| !s.is_empty())
                        .unwrap_or(&id)
                        .to_owned();
                    rules
                        .templates
                        .insert(
                            id.clone(),
                            NpcTemplate {
                                id: id.clone(),
                                name,
                                class: text(&row["class"]).into(),
                                chat: text(&row["chat"]).into(),
                                faction: text(&row["faction"]).into(),
                                mission: optional_text(&row["mission_offered"]),
                                hostile: row["attitude"] == 10,
                            },
                        )
                        .is_some()
                }
                "npc_class" => {
                    let bonus = &row["bonus_str"];
                    let fixed = bonus.as_i64().unwrap_or_default().clamp(-7, 32) as i16;
                    let mut strength = serde_json::from_value::<[i16; 2]>(bonus["rng"].clone())
                        .unwrap_or([fixed; 2]);
                    strength.sort();
                    rules
                        .classes
                        .insert(
                            id.clone(),
                            Class {
                                name: text(&row["name"]).into(),
                                description: text(&row["job_description"]).into(),
                                shop: optional_text(&row["shopkeeper_item_group"]),
                                strength,
                            },
                        )
                        .is_some()
                }
                "faction" => rules
                    .factions
                    .insert(
                        id.clone(),
                        Faction {
                            name: text(&row["name"]).into(),
                            likes: serde_json::from_value(row["likes_u"].clone())?,
                            respect: serde_json::from_value(row["respects_u"].clone())?,
                            hostile: row["relations"]["your_followers"]["kill on sight"] == true,
                        },
                    )
                    .is_some(),
                "mission_definition" => rules
                    .missions
                    .insert(id.clone(), mission(&id, &row)?)
                    .is_some(),
                _ => false,
            };
            ensure!(index >= base_len || !duplicate, "duplicate {kind} {id}");
        }
        for npc in rules.templates.values() {
            ensure!(
                rules.classes.contains_key(&npc.class) && rules.factions.contains_key(&npc.faction),
                "missing class or faction for {}",
                npc.id
            );
            if let Some(id) = &npc.mission {
                ensure!(rules.missions.contains_key(id), "missing mission {id}");
            }
        }
        let mut fingerprint = Fingerprint::new();
        fingerprint.record(&rules)?;
        rules.hash = fingerprint.finish();
        Ok(Self(Arc::new(rules)))
    }
}
