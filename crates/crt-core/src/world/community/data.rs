//! Optional BN survivor, camp faction, conversation and mission records.
mod assignments;
pub use assignments::{Assignment, Objective};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::{
    catalog::{
        optional::{self, Layers, Selection},
        records::Record,
    },
    fingerprint::Fingerprint,
    mapgen::ItemGroups,
    Point,
};

pub(crate) const RECORDS: Selection = Selection {
    kinds: KINDS,
    project: |row| match row.kind() {
        "mapgen" => section(row),
        // A talk can use every line of a snippet.
        "snippet" => row
            .pick(|key| matches!(key, "type" | "category" | "text"))
            .map(Some),
        // Only the talk topics read these, and only a few members of each.
        "mutation" => row
            .pick(|key| matches!(key, "type" | "id" | "flags"))
            .map(Some),
        "effect_type" => row.pick(super::talk::times_effect).map(Some),
        _ => row.value().map(Some),
    },
    whole: |row| row,
};

/// Of a map, only the target sections and the survivors matter here.
fn section(row: Record<'_>) -> Result<Option<Value>> {
    if row.get("om_terrain").is_none() {
        return Ok(None);
    }
    let mut map = row.pick(|key| matches!(key, "type" | "om_terrain"))?;
    let glyphs = row.inner("npcs").is_some();
    if glyphs || row.inner("place_npcs").is_some() {
        map["object"] = row.pick_inner(|key| match key {
            "place_npcs" | "npcs" => true,
            "rows" => glyphs,
            _ => false,
        })?;
    }
    Ok(Some(map))
}

/// The item groups come first, so that they are easy to leave out.
const KINDS: &[&str] = &[
    "item_group",
    "npc",
    "npc_class",
    "skill",
    "mission_definition",
    "faction",
    "talk_topic",
    "snippet",
    "mapgen",
    "trait_group",
    "mutation",
    "effect_type",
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
    /// The BN mission number of the template is SHOPKEEP.
    #[serde(skip)]
    pub(super) shopkeeper: bool,
    /// An imported class lost its stock group, which also gives BN room.
    #[serde(skip)]
    pub(super) shop_class: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Class {
    pub name: String,
    pub description: String,
    pub shop: Option<String>,
    pub(crate) strength: [i16; 2],
    /// A resident at random can be of this class.
    #[serde(skip)]
    pub(super) common: bool,
    #[serde(skip)]
    pub(super) teacher: super::teachers::Teacher,
    #[serde(skip)]
    pub(super) dexterity: super::defense::Dexterity,
    #[serde(skip)]
    pub(super) instructor: super::events::tuition::Instructor,
    /// The saved bravery of an imported person. Others roll theirs.
    #[serde(skip)]
    pub(super) bravery: Option<i8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Faction {
    pub name: String,
    /// Display metadata never changes a saved world's rules fingerprint.
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub known_by_u: bool,
    pub likes: i16,
    pub respect: i16,
    // Included only in the mission standing fingerprint.
    #[serde(skip)]
    pub power: i32,
    // What the shops of the faction spend and hand out. Outside the rules
    // hash, so that earlier campaigns still load.
    #[serde(skip)]
    pub(super) wealth: i32,
    #[serde(skip)]
    pub(super) currency: Option<String>,
    pub hostile: bool,
    /// The factions whose back this one watches.
    #[serde(skip)]
    pub(crate) guards: BTreeSet<String>,
    /// How monsters see the members. Not part of the released fingerprint.
    #[serde(skip)]
    pub(crate) monsters: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Goal {
    Item {
        item: String,
        count: u32,
    },
    ItemGroup {
        group: String,
        count: u32,
        choices: Vec<String>,
    },
    Days(u32),
    Visit(String),
    /// Confirm a completed BN step or recheck the imported location on report.
    NativeReport,
    Person {
        action: PersonGoal,
        site: Option<String>,
        template: String,
        map: String,
        at: Point,
    },
    Skill {
        skill: String,
        level: u8,
    },
    Assignment(Assignment),
    KillType(String),
    KillSpecies(String),
    Any(Vec<Goal>),
    All(Vec<Goal>),
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonGoal {
    Talk,
    Recruit,
    Eliminate,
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
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) mission_identities: bool,
    #[serde(skip)]
    pub(in crate::world) native_goal: String,
    /// Saved overmap labels do not require a procedural map generator.
    #[serde(skip)]
    pub(in crate::world) native_destination: Option<String>,
    pub kills: u32,
    pub value: u32,
    #[serde(skip)]
    pub(super) generic_rewards: bool,
    pub followup: Option<String>,
    /// BN missiondef.cpp reads legacy numeric deadlines in days.
    pub deadline_days: Option<[u32; 2]>,
    // These topics enter the event fingerprint only for new campaigns.
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub describe: String,
    #[serde(skip)]
    pub rejected: String,
    #[serde(skip)]
    pub success_lie: String,
    pub offer: String,
    pub advice: String,
    pub success: String,
    pub supplies: Vec<Gift>,
    pub rewards: Vec<Gift>,
    pub recipes: Vec<String>,
    /// Versioned independently so old campaigns keep their original hash.
    #[serde(skip)]
    pub events: super::MissionEvents,
    #[serde(skip)]
    pub(super) site: super::sites::SitePlan,
    /// `origins` names `ORIGIN_ANY_NPC`.
    #[serde(skip)]
    pub(super) any_npc: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(super) struct Rules {
    pub templates: BTreeMap<String, NpcTemplate>,
    pub classes: BTreeMap<String, Class>,
    #[serde(skip)]
    pub skills: BTreeMap<String, String>,
    pub factions: BTreeMap<String, Faction>,
    // A native journal overrides live standings, never the template from
    // which a newly independent survivor creates their own faction.
    #[serde(skip)]
    pub solo_template: Option<Faction>,
    pub missions: BTreeMap<String, MissionDefinition>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub native_reports: BTreeMap<i32, super::NativeReport>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub native_tracker_destinations: BTreeMap<i32, [i32; 3]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub native_horde_destinations: BTreeMap<i32, [i32; 3]>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub native_animal_destinations: BTreeMap<i32, [i32; 3]>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub native_animals: bool,
    pub greetings: BTreeMap<String, String>,
    #[serde(skip)]
    pub mission_snippets: BTreeMap<String, String>,
    // Only conversations of a later wave read these, so no fingerprint does.
    #[serde(skip)]
    pub topics: super::talk::Topics,
    /// What a Korean player calls the residents with a rolled name.
    #[serde(skip)]
    pub korean_names: BTreeMap<String, String>,
    pub placements: BTreeMap<String, Vec<(String, Point)>>,
    #[serde(skip)]
    pub supply_topic: Option<Value>,
    #[serde(skip)]
    pub roof_effects: BTreeMap<String, Value>,
    #[serde(skip)]
    pub dave_topics: BTreeMap<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dave_offer: Option<super::dave::Offer>,
    #[serde(skip)]
    pub trade_topics: super::chains::TradeTopics,
    #[serde(skip)]
    pub payment_terms: Option<super::events::payment::Terms>,
    #[serde(skip)]
    pub scripted_terms: Option<super::events::payment::Terms>,
    #[serde(skip)]
    pub companion_rewards: bool,
    #[serde(skip)]
    pub training_reward: bool,
    #[serde(skip)]
    pub tuition: super::events::tuition::Topics,
    #[serde(skip)]
    pub claims: super::events::claims::Topics,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mission_chains: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub native_provision: bool,
    #[serde(skip)]
    pub hash: u64,
    #[serde(skip)]
    legacy_hash: u64,
    #[serde(skip)]
    standard_hash: u64,
}

#[derive(Debug, Clone)]
pub struct CommunityCatalog(pub(super) Arc<Rules>);

pub(super) fn text(v: &Value) -> &str {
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
        return Goal::Item {
            item,
            count: u32::from(count),
        };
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

pub(super) fn effects(value: &Value) -> impl Iterator<Item = &Value> {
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
            (Some(item), Some(count)) => Goal::Item {
                item,
                count: u32::from(count),
            },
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
        mission_identities: false,
        native_goal: text(&row["goal"]).into(),
        native_destination: optional_text(&row["destination"]),
        kills,
        value: u32::try_from(row["value"].as_u64().context("invalid mission value")?)?,
        generic_rewards: row.get("has_generic_rewards").map_or(true, |v| v == true),
        followup: optional_text(&row["followup"]),
        deadline_days,
        description: text(&row["description"]).to_owned(),
        describe: text(&dialogue["describe"]).to_owned(),
        rejected: text(&dialogue["rejected"]).to_owned(),
        success_lie: text(&dialogue["success_lie"]).to_owned(),
        offer: text(&dialogue["offer"]).to_owned(),
        advice: text(&dialogue["advice"]).to_owned(),
        success: text(&dialogue["success"]).to_owned(),
        events: super::MissionEvents::read(row),
        site: super::sites::SitePlan::read(row),
        any_npc: row["origins"]
            .as_array()
            .is_some_and(|o| o.iter().any(|v| v == "ORIGIN_ANY_NPC")),
        supplies: gifts(&row["start"]),
        rewards: gifts(&row["end"]),
        recipes: effects(&row["end"]["effect"])
            .filter_map(|e| optional_text(&e["u_learn_recipe"]))
            .collect(),
    })
}

/// Accept only objectives that have enough data for the game to resolve.
/// In particular, a named NPC anywhere on the map is not proof of a rescue.
fn extended_goal(row: &Value, rules: &Rules, groups: &ItemGroups) -> Option<Goal> {
    let count = || {
        u32::try_from(row.get("count").map_or(Some(1), Value::as_u64)?)
            .ok()
            .filter(|&n| n > 0)
    };
    match text(&row["goal"]) {
        "MGOAL_FIND_ITEM" => Some(Goal::Item {
            item: optional_text(&row["item"])?,
            count: count()?,
        }),
        "MGOAL_FIND_ITEM_GROUP"
            if row.get("container").is_none() && row["remove_container"] != true =>
        {
            let group = optional_text(&row["item_group"])?;
            let choices = groups.members(&group)?;
            Some(Goal::ItemGroup {
                group,
                count: count()?,
                choices,
            })
        }
        "MGOAL_CONDITION" => {
            let condition = row["goal_condition"].as_object()?;
            if condition.len() != 1 {
                return None;
            }
            let days = u32::try_from(condition.get("days_since_cataclysm")?.as_u64()?).ok()?;
            Some(Goal::Days(days))
        }
        "MGOAL_GO_TO_TYPE" | "MGOAL_GO_TO" => optional_text(&row["destination"]).map(Goal::Visit),
        kind @ ("MGOAL_TALK_TO_NPC" | "MGOAL_RECRUIT_NPC" | "MGOAL_ASSASSINATE") => {
            let action = match kind {
                "MGOAL_TALK_TO_NPC" => PersonGoal::Talk,
                "MGOAL_RECRUIT_NPC" => PersonGoal::Recruit,
                _ => PersonGoal::Eliminate,
            };
            let start = &row["start"];
            let mut targets = effects(&start["update_mapgen"]).flat_map(|update| {
                effects(&update["place_npcs"])
                    .filter(|n| n["target"] == true)
                    .map(move |n| (update, n))
            });
            let (update, npc) = targets.next()?;
            if targets.next().is_some() {
                return None;
            }
            let template = optional_text(&npc["class"])?;
            let rule = rules.templates.get(&template)?;
            let hostile = rule.hostile || rules.factions.get(&rule.faction)?.hostile;
            if hostile != (action == PersonGoal::Eliminate) {
                return None;
            }
            let map = optional_text(&update["om_terrain"])
                .or_else(|| optional_text(&start["assign_mission_target"]["om_terrain"]))?;
            let at = Point {
                x: coordinate(&npc["x"])?,
                y: coordinate(&npc["y"])?,
            };
            (at.x < 24 && at.y < 24).then_some(Goal::Person {
                action,
                site: optional_text(&start["assign_mission_target"]["om_special"]),
                template,
                map,
                at,
            })
        }
        _ => None,
    }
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
    /// `groups` are the item groups that the catalog has read from the same
    /// files. Without them they are part of the rows.
    pub(crate) fn load_layers(data: Layers, groups: Option<&ItemGroups>) -> Result<Self> {
        let mut records = RECORDS;
        if groups.is_some() {
            records.kinds = &KINDS[1..];
        }
        let (rows, base_len) = data.rows_and_base_len(&records)?;
        Self::build_shared(rows, base_len, groups)
    }
    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, &RECORDS)?)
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
    /// Recreate the exact v29 goal table and fingerprint for older campaigns.
    pub fn legacy(&self) -> Self {
        let mut rules = self.standard().0.as_ref().clone();
        for def in rules.missions.values_mut() {
            if matches!(
                def.goal,
                Goal::ItemGroup { .. } | Goal::Visit(_) | Goal::Days(_) | Goal::Person { .. }
            ) || matches!(def.goal, Goal::Item{count,..} if count > u32::from(u16::MAX))
            {
                def.goal = Goal::Unsupported;
            }
        }
        rules.hash = rules.legacy_hash;
        Self(Arc::new(rules))
    }
    fn build(rows: Vec<Value>) -> Result<Self> {
        let n = rows.len();
        Self::build_layers(rows, n)
    }
    fn build_layers(rows: Vec<Value>, base_len: usize) -> Result<Self> {
        Self::build_shared(rows, base_len, None)
    }
    fn build_shared(
        rows: Vec<Value>,
        base_len: usize,
        shared: Option<&ItemGroups>,
    ) -> Result<Self> {
        let mut rules = Rules {
            mission_snippets: super::dialogue::snippets(&rows),
            topics: super::talk::Topics::read(&rows),
            ..Rules::default()
        };
        let mut groups = ItemGroups::default();
        let mut pending = BTreeMap::new();
        let mut maps = std::collections::BTreeSet::new();
        for (index, row) in rows.into_iter().enumerate() {
            let kind = text(&row["type"]);
            if kind == "skill" {
                let id = optional::id(&row)?;
                if effects(&row["tags"]).any(|v| v == "contextual_skill") {
                    rules.skills.remove(id);
                } else {
                    rules
                        .skills
                        .insert(id.to_owned(), text(&row["name"]).to_owned());
                }
                continue;
            }
            if matches!(kind, "snippet" | "trait_group" | "mutation" | "effect_type") {
                continue;
            }
            if kind == "item_group" {
                groups.insert(&row, false)?;
                continue;
            }
            if kind == "mapgen" {
                for id in effects(&row["om_terrain"])
                    .flat_map(effects)
                    .filter_map(optional_text)
                {
                    maps.insert(id);
                }
                placements(&mut rules, &row);
                continue;
            }
            if kind == "talk_topic" {
                rules.trade_topics.read(&row);
                if let Some(topic) = row["id"]
                    .as_str()
                    .filter(|id| super::dave::TOPICS.contains(id))
                {
                    rules.dave_topics.insert(topic.into(), row.clone());
                }
                rules.tuition.read(&row);
                rules.claims.read(&row);
                if effects(&row["id"]).any(|id| id == "TALK_MISSION_SUCCESS") {
                    rules.payment_terms = super::events::payment::Terms::read(&row, true);
                    rules.scripted_terms = super::events::payment::Terms::read(&row, false);
                    rules.companion_rewards = effects(&row["responses"]).any(|reply| {
                        reply["topic"] == "TALK_MISSION_REWARD"
                            && reply["effect"] == "mission_reward"
                            && reply["condition"]
                                == serde_json::json!({
                                    "and": ["mission_has_generic_rewards", {"not":"npc_friend"}]
                                })
                    });
                    // Accept the stock skill-training condition. A modified
                    // response with extra effects requires its own handler.
                    rules.training_reward = effects(&row["responses"]).any(|reply| {
                        reply["topic"] == "TALK_TRAIN"
                            && reply.get("effect").is_none()
                            && reply["condition"]
                                == serde_json::json!({
                                    "and": ["mission_has_generic_rewards",
                                        {"or": ["npc_train_skills", "npc_train_styles"]}]
                                })
                    });
                }
                for id in effects(&row["id"]).filter_map(Value::as_str) {
                    if matches!(
                        id,
                        super::roof_permission::REPLY | super::roof_permission::APPROVAL
                    ) {
                        rules
                            .roof_effects
                            .insert(id.into(), row["speaker_effect"]["effect"].clone());
                    }
                }
                if effects(&row["id"]).any(|id| id == "TALK_DESCRIBE_SUPPLYDROP_CHECK") {
                    rules.supply_topic = Some(row.clone());
                }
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
                                shopkeeper: row["mission"] == 3,
                                shop_class: false,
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
                                teacher: super::teachers::Teacher::class(&row),
                                dexterity: super::defense::Dexterity::class(&row),
                                instructor: super::events::tuition::Instructor::class(&row),
                                bravery: None,
                                common: row["common"] != false,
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
                            description: text(&row["description"]).into(),
                            known_by_u: row["known_by_u"] == true,
                            likes: serde_json::from_value(row["likes_u"].clone())?,
                            respect: serde_json::from_value(row["respects_u"].clone())?,
                            power: row
                                .get("power")
                                .map(|p| serde_json::from_value(p.clone()))
                                .transpose()?
                                .unwrap_or_default(),
                            wealth: row["wealth"]
                                .as_i64()
                                .unwrap_or_default()
                                .clamp(i32::MIN.into(), i32::MAX.into())
                                as i32,
                            currency: optional_text(&row["currency"]),
                            hostile: row["relations"]["your_followers"]["kill on sight"] == true,
                            guards: row["relations"]
                                .as_object()
                                .into_iter()
                                .flatten()
                                .filter(|(_, r)| r["watch your back"] == true)
                                .map(|(id, _)| id.clone())
                                .collect(),
                            monsters: optional_text(&row["mon_faction"])
                                .unwrap_or_else(|| "human".to_owned()),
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
            if kind == "mission_definition" {
                // Only resolve the last definition of an overridden mission.
                if rules.missions[&id].goal == Goal::Unsupported {
                    pending.insert(id, row);
                } else {
                    pending.remove(&id);
                }
            }
        }
        rules.solo_template = rules.factions.get("no_faction").cloned();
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
        rules.legacy_hash = fingerprint.finish();
        let groups = shared.unwrap_or(&groups);
        for (id, row) in &pending {
            if let Some(goal) = extended_goal(row, &rules, groups) {
                // A target in a procedural wilderness needs the corresponding
                // generator before a player can actually enter its section.
                if matches!(&goal, Goal::Visit(map) | Goal::Person{map,..} if !maps.contains(map)) {
                    continue;
                }
                rules.missions.get_mut(id).expect("pending mission").goal = goal;
            }
        }
        let mut fingerprint = Fingerprint::new();
        fingerprint.record(&rules)?;
        rules.standard_hash = fingerprint.finish();
        for (id, row) in pending {
            if rules.missions[&id].goal == Goal::Unsupported {
                if let Some(task) = Assignment::read(&id, &row, &rules) {
                    rules.missions.get_mut(&id).expect("known").goal = Goal::Assignment(task);
                }
            }
        }
        let mut fp = Fingerprint::new();
        fp.record(&rules)?;
        rules.hash = fp.finish();
        Ok(Self(Arc::new(rules)))
    }
}

#[cfg(test)]
mod tests {
    use super::{CommunityCatalog, Goal};
    use serde_json::json;

    /// A mod can replace a deferred objective with an ordinary item request
    /// or remove it entirely. Resolve just the final row in each layer.
    #[test]
    fn overridden_objectives_do_not_survive_later_layers() {
        let days = json!({
            "type":"mission_definition", "id":"job", "value":1,
            "goal":"MGOAL_CONDITION", "goal_condition":{"days_since_cataclysm":7}
        });
        let item = json!({
            "type":"mission_definition", "id":"job", "value":5,
            "goal":"MGOAL_FIND_ITEM", "item":"rock", "count":2
        });
        let unknown = json!({
            "type":"mission_definition", "id":"job", "value":0,
            "goal":"MGOAL_UNKNOWN"
        });
        let load = |rows| CommunityCatalog::build_layers(rows, 1).unwrap();
        let updated = load(vec![days.clone(), item.clone()]);
        let expected = Goal::Item {
            item: "rock".into(),
            count: 2,
        };
        assert_eq!(updated.missions()["job"].goal, expected);
        assert_eq!(updated.legacy().missions()["job"].goal, expected);
        let timed = load(vec![item, days.clone()]);
        assert_eq!(timed.missions()["job"].goal, Goal::Days(7));
        assert_eq!(timed.legacy().missions()["job"].goal, Goal::Unsupported);
        let removed = load(vec![days.clone(), unknown.clone()]);
        assert_eq!(removed.missions()["job"].goal, Goal::Unsupported);
        assert!(CommunityCatalog::build_layers(vec![days, unknown], 2).is_err());
    }

    /// Over `data/json`, `mon_faction` is `player` for `your_followers`,
    /// `robofac` for `robofac` and `robofac_auxiliaries`, and `human` for the
    /// remaining 14 factions, without changing the released fingerprint.
    #[test]
    fn mon_faction_defaults_and_keeps_released_fingerprint() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = CommunityCatalog::load(&root).unwrap();
        assert_eq!(data.factions().len(), 17);
        for (id, fac) in data.factions() {
            let expected = match id.as_str() {
                "your_followers" => "player",
                "robofac" | "robofac_auxiliaries" => "robofac",
                _ => "human",
            };
            assert_eq!(fac.monsters, expected, "{id}");
        }
        let with_mon = json!({
            "type": "faction", "id": "f", "name": "F",
            "likes_u": 0, "respects_u": 0, "mon_faction": "robofac"
        });
        let without_mon = json!({
            "type": "faction", "id": "f", "name": "F",
            "likes_u": 0, "respects_u": 0
        });
        let a = CommunityCatalog::build(vec![with_mon]).unwrap();
        let b = CommunityCatalog::build(vec![without_mon]).unwrap();
        assert_eq!(a.0.legacy_hash, b.0.legacy_hash);
        assert_eq!(a.0.standard_hash, b.0.standard_hash);
        assert_eq!(a.0.hash, b.0.hash);
    }

    /// Older worlds never hashed the description or the initial discovery flag.
    /// Verify that adding both changes only the faction browser.
    #[test]
    fn faction_display_metadata_keeps_released_fingerprints() {
        let mut row = json!({
            "type": "faction", "id": "readers", "name": "Readers",
            "likes_u": 0, "respects_u": 0
        });
        let old = CommunityCatalog::build(vec![row.clone()]).unwrap();
        assert!(!old.factions()["readers"].known_by_u);
        row["known_by_u"] = json!(true);
        row["description"] = json!("Lending library");
        let new = CommunityCatalog::build(vec![row]).unwrap();
        assert!(new.factions()["readers"].known_by_u);
        assert_eq!(new.factions()["readers"].description, "Lending library");
        assert_eq!(old.0.legacy_hash, new.0.legacy_hash);
        assert_eq!(old.0.standard_hash, new.0.standard_hash);
        assert_eq!(old.0.hash, new.0.hash);
    }
}
