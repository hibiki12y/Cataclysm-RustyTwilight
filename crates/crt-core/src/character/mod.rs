//! Character creation from BN scenarios, professions and mutation records.
//! Load this catalog explicitly so existing saves and previews do not pay for it.
mod bionics;
mod gear;
mod location;
mod select;
mod styles;
mod training;
mod unfinished;
pub(crate) use training::Predator;
pub(crate) use training::Rust;
pub use training::{
    equilibrium, fatigue_cap, rust_rate, GrowableStat, SkillGain, SkillRust, StatGrowth, Training,
    DEFAULT_XP_COEFF,
};
pub(crate) use training::{FungicideMorale, Ledger, MoodRules, PetPlayMorale};
pub use training::{MoraleGain, MoraleSource, MoraleSubject};

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    catalog::optional::{self, Layers, Selection},
    mapgen::ItemGroups,
    Calendar, Catalog, MapLibrary, Survivor,
};
pub use gear::{
    CorpseState, CuffsState, DropToken, FittedToolMod, ItemBonuses, ItemComponent, ItemLight,
    NativeItemState, RadioChannel, RobotItemState, StartingItem,
};
pub use location::{OvermapOrigin, StartLocation};
pub use select::{Attributes, CharacterOptions, CharacterPreview, CreationRules, Points};
pub use unfinished::{CachedTool, UnfinishedCraft};

pub(crate) const RECORDS: Selection = optional::all(KINDS);

const KINDS: &[&str] = &[
    "start_location",
    "profession",
    "scenario",
    "mutation",
    "mutation_type",
    "skill",
    "profession_item_substitutions",
    "item_group",
    "SCENARIO_BLACKLIST",
];

/// A BN profession may grant several companions of the same species.
#[derive(Debug, Deserialize)]
pub struct StartingPet {
    pub name: String,
    pub amount: u16,
}

/// A profession grants this intensity directly, without rolling for a dose.
#[derive(Debug, Deserialize)]
pub struct StartingAddiction {
    #[serde(rename = "type")]
    pub kind: String,
    pub intensity: i32,
}

/// A BN profession's starting spell entry (`{"id": ..., "level": ...}`).
#[derive(Clone, Debug, Deserialize)]
pub struct StartingSpell {
    pub id: String,
    pub level: u8,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Profession {
    #[serde(alias = "ident")]
    pub id: String,
    pub name: String,
    pub female_name: String,
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub female_description: String,
    pub points: i16,
    pub age: Option<AgeRange>,
    pub starting_cash: Option<i32>,
    #[serde(default, skip_serializing)]
    pub missions: Vec<String>,
    #[serde(default, skip_serializing)]
    pub vehicle: Option<String>,
    #[serde(default, skip_serializing)]
    pub pets: Vec<StartingPet>,
    #[serde(default, skip_serializing)]
    pub addictions: Vec<StartingAddiction>,
    #[serde(
        default,
        skip_serializing,
        deserialize_with = "crate::catalog::string_set"
    )]
    pub perks: BTreeSet<String>,
    /// One NPC class per teammate, including repeated classes.
    #[serde(default, skip_serializing)]
    pub npcs: Vec<String>,
    #[serde(default)]
    pub flags: BTreeSet<String>,
    #[serde(default)]
    pub traits: BTreeSet<String>,
    #[serde(default)]
    pub forbidden_traits: BTreeSet<String>,
    #[serde(default)]
    pub allowed_traits: BTreeSet<String>,
    #[serde(default, deserialize_with = "crate::catalog::string_set")]
    pub no_bonus: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub forbids_bionics: bool,
    #[serde(default, skip_serializing)]
    pub forbidden_bionics: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub allowed_bionics: BTreeSet<String>,
    /// Keep duplicate storage modules. Each installed copy adds capacity.
    #[serde(default, rename = "CBMs", skip_serializing_if = "Vec::is_empty")]
    pub bionics: Vec<String>,
    #[serde(default)]
    pub skills: BTreeMap<String, u8>,
    #[serde(default, skip_serializing)]
    pub spells: Vec<StartingSpell>,
    #[serde(default, skip_serializing)]
    items: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct AgeRange {
    pub min: u8,
    pub max: u8,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Scenario {
    pub id: String,
    #[serde(skip)]
    pub description: String,
    pub name: String,
    pub points: i16,
    pub allowed_locs: Vec<String>,
    /// Inherited BN rolls can repeat a slot that the legacy menu coalesced.
    #[serde(skip)]
    weighted_locs: Option<Vec<String>>,
    #[serde(default, skip_serializing)]
    pub forbids_bionics: bool,
    #[serde(default, skip_serializing)]
    pub forbidden_bionics: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub forced_bionics: BTreeSet<String>,
    #[serde(default, rename = "bionics", skip_serializing)]
    pub allowed_bionics: BTreeSet<String>,
    #[serde(default, rename = "spells", skip_serializing)]
    pub allowed_spells: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub forbidden_spells: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub missions: Vec<String>,
    #[serde(default, skip_serializing)]
    pub vehicle: Option<String>,
    #[serde(default, skip_serializing)]
    pub surround_groups: Vec<(String, f32)>,
    #[serde(default, skip_serializing)]
    pub map_extra: Option<String>,
    #[serde(default)]
    pub flags: BTreeSet<String>,
    #[serde(default)]
    pub professions: BTreeSet<String>,
    #[serde(default)]
    pub blacklist_professions: bool,
    #[serde(default)]
    pub add_professions: bool,
    #[serde(default)]
    pub traits: BTreeSet<String>,
    #[serde(default)]
    pub forced_traits: BTreeSet<String>,
    #[serde(default)]
    pub forbidden_traits: BTreeSet<String>,
    /// Excluded by a mod's `SCENARIO_BLACKLIST` whitelist/blacklist rules.
    #[serde(skip)]
    pub blacklisted: bool,
}

impl Scenario {
    /// A world without cities cannot offer a scenario that requires one, and
    /// active `SCENARIO_BLACKLIST` records restrict the remaining choices.
    pub fn selectable(&self, data: &Catalog) -> bool {
        !self.blacklisted
            && (!self.flags.contains("CITY_START") || data.options().int("CITY_SIZE") != Some(0))
    }

    /// This controls the extra resident. A profession's own group is independent.
    pub fn starting_resident(&self, data: &Catalog) -> bool {
        let options = data.options();
        options.bool("STATIC_NPC") != Some(false)
            && match options.text("STARTING_NPC") {
                Some("always") => true,
                Some("never") => false,
                _ => !self.flags.contains("LONE_START"),
            }
    }

    /// A siege can come from either the scenario or the world's Black Road option.
    pub fn surrounded(&self, data: &Catalog) -> bool {
        !self.surround_groups.is_empty() || data.options().bool("BLACK_ROAD") == Some(true)
    }

    /// Keep BN assignment order. A profession may add a destination even
    /// when the scenario already supplies an item objective or a hunt.
    pub fn opening_missions<'a>(
        &self,
        job: &Profession,
        data: &'a Catalog,
    ) -> Vec<&'a crate::community::MissionDefinition> {
        let Ok(catalog) = data.community_catalog() else {
            return Vec::new();
        };
        let mut goals = Vec::new();
        for id in self.missions.iter().chain(&job.missions) {
            let Some(goal) = catalog.missions().get(id) else {
                continue;
            };
            if goals.is_empty() {
                if goal.scenario_goal() || goal.scenario_hunt() {
                    goals.push(goal);
                }
            } else if goal.profession_visit() && goals[0].id != goal.id {
                goals.push(goal);
                break;
            }
        }
        goals
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Trait {
    pub id: String,
    pub name: String,
    pub points: i16,
    #[serde(default)]
    pub starting_trait: bool,
    /// BN can offer a trait for manual selection but exclude it from rolls.
    #[serde(default, skip_serializing)]
    pub random_starting_trait: Option<bool>,
    #[serde(default)]
    pub flags: BTreeSet<String>,
    #[serde(default)]
    pub types: BTreeSet<String>,
    #[serde(default, deserialize_with = "crate::catalog::string_set")]
    pub cancels: BTreeSet<String>,
    #[serde(default, deserialize_with = "crate::catalog::string_set")]
    pub prereqs: BTreeSet<String>,
    #[serde(default)]
    pub changes_to: BTreeSet<String>,
    #[serde(default, skip_serializing)]
    pub spells_learned: Vec<(String, u8)>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Skill {
    pub id: String,
    #[serde(skip)]
    pub description: String,
    pub name: String,
    #[serde(default)]
    pub tags: BTreeSet<String>,
    /// The heading of the skill on the character screen.
    #[serde(default, skip_serializing)]
    pub display_category: String,
}

#[derive(Debug, Default)]
pub struct CharacterCatalog {
    pub professions: BTreeMap<String, Profession>,
    profession_order: Vec<String>,
    locations: BTreeMap<String, Vec<Value>>,
    placement: BTreeMap<String, StartLocation>,
    boarded_locations: BTreeSet<String>,
    pub scenarios: BTreeMap<String, Scenario>,
    scenario_order: Vec<String>,
    pub traits: BTreeMap<String, Trait>,
    pub skills: BTreeMap<String, Skill>,
    mandatory: BTreeSet<String>,
    groups: ItemGroups,
    substitutions: gear::Substitutions,
}

/// A resolved start is safe to inspect or serialize without holding on to
/// the character catalog. Keep ids so future saves can re-check their rules.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterProfile {
    pub scenario: String,
    pub profession: String,
    pub title: String,
    pub female: bool,
    pub age: u8,
    pub cash: i32,
    pub start_day: u16,
    pub location: String,
    pub stats: Attributes,
    pub traits: BTreeSet<String>,
    pub skills: BTreeMap<String, u8>,
    pub items: Vec<StartingItem>,
    pub known_books: BTreeSet<String>,
    pub points: Points,
}

/// Reproduce the placement of a scenario's original equipment before play.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScenarioOutfit {
    /// Earlier starts left even explicitly holstered guns loose.
    pub loose_guns: bool,
    /// Some starts holstered guns but left the pouch's magazines loose.
    pub loose_magazines: bool,
    /// Earlier starts issued the batteries outside the devices they power.
    pub loose_cells: bool,
    /// The items of the profile hold everything that BN puts inside them.
    pub packed: bool,
    /// Earlier starts issued the whole load loose if it exceeded a fixed magazine.
    pub reject_overfilled_guns: bool,
    /// Carry overflow to the actual starting floor before dropping it.
    pub transfer_overflow: bool,
}

/// Physical ids issued by World::equip_profile. Each outer object occurs
/// once. Installed magazines and liquid stacks have their own nested ids.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StartingEquipment {
    pub worn: Vec<u64>,
    pub wielded: Option<u64>,
    pub carried: Vec<u64>,
    pub ground: Vec<u64>,
    pub installed: Vec<u64>,
    pub liquids: Vec<u64>,
    /// Physical (holster, gun) pairs in the order of the profession's items.
    pub holstered: Vec<(u64, u64)>,
    /// Physical (pouch, magazine) pairs, including each identical spare.
    pub pouched: Vec<(u64, u64)>,
    /// Physical (device, cell) pairs before any tool has been switched on.
    pub device_cells: Vec<(u64, u64)>,
    /// Guns whose requested load exceeded capacity, with the rounds actually issued.
    pub capped_loads: Vec<(u64, u16)>,
}

impl CharacterProfile {
    pub fn survivor(&self, data: &Catalog) -> Survivor {
        Survivor {
            strength: self.stats.strength,
            dexterity: self.stats.dexterity,
            melee: self
                .skills
                .get("melee")
                .copied()
                .unwrap_or_default()
                .min(10),
            ..Survivor::new(data)
        }
    }

    pub fn calendar(&self) -> Calendar {
        Calendar::new(self.start_day, 8, 30).expect("valid default hour and season")
    }
}

fn label(value: &Value) -> Result<&str> {
    value
        .as_str()
        .or_else(|| value["str"].as_str())
        .or_else(|| value["str_sp"].as_str())
        .filter(|s| !s.is_empty())
        .context("missing name")
}

fn description(row: &Value, gender: &str) -> String {
    let text = &row["description"];
    label(text.get(gender).unwrap_or(text))
        .unwrap_or_default()
        .to_owned()
}

fn profession(mut row: Value) -> Result<Profession> {
    let name = &row["name"];
    let male = label(name.get("male").unwrap_or(name))?.to_owned();
    row["female_name"] = Value::from(label(name.get("female").unwrap_or(name))?);
    row["name"] = Value::from(male);
    if let Some(value) = row.get("skills") {
        let mut skills = BTreeMap::new();
        for entry in value
            .as_array()
            .map_or(std::slice::from_ref(value), Vec::as_slice)
        {
            let name = entry["name"].as_str().context("missing skill id")?;
            let level: u8 = serde_json::from_value(entry["level"].clone())?;
            ensure!(
                skills.insert(name, level).is_none(),
                "duplicate skill {name}"
            );
        }
        row["skills"] = serde_json::to_value(skills)?;
    }
    if let Some(age) = row["age"].as_u64() {
        row["age"] = serde_json::json!({"min":age,"max":age});
    }
    let male_description = description(&row, "male");
    let female_description = description(&row, "female");
    let mut result: Profession = serde_json::from_value(row)?;
    result.description = male_description;
    result.female_description = female_description;
    if let Some(age) = &mut result.age {
        if age.max < age.min {
            std::mem::swap(&mut age.min, &mut age.max);
        }
    }
    Ok(result)
}

impl CharacterCatalog {
    /// BN breaks ties between equally priced jobs by first declaration,
    /// including when it picks the default profession for a scenario.
    pub fn professions_in_order(&self) -> impl Iterator<Item = &Profession> {
        self.profession_order
            .iter()
            .filter_map(|id| self.professions.get(id))
    }

    /// Keep BN's declaration order for scenarios with the same point cost.
    pub fn scenarios_in_order(&self) -> impl Iterator<Item = &Scenario> {
        self.scenario_order
            .iter()
            .filter_map(|id| self.scenarios.get(id))
    }

    pub fn start_locations(&self) -> impl ExactSizeIterator<Item = &str> {
        self.locations.keys().map(String::as_str)
    }

    /// Start locations can inherit a house layout and add the BOARDED flag.
    pub fn boarded_start(&self, location: &str) -> bool {
        self.boarded_locations.contains(location)
    }

    /// Resolve exact overmap ids and the distinct BN terrain match modes.
    /// PREFIX consumes the base token and requires the following underscore.
    pub fn start_maps(&self, location: &str, catalog: &Catalog, maps: &MapLibrary) -> Vec<String> {
        let Some(targets) = self.locations.get(location) else {
            return Vec::new();
        };
        maps.candidates()
            .filter(|id| {
                targets.iter().any(|entry| {
                    if let Some(exact) = entry.as_str() {
                        return *id == exact;
                    }
                    let Some(base) = entry["om_terrain"].as_str() else {
                        return false;
                    };
                    match entry["om_terrain_match_type"].as_str() {
                        Some("PREFIX") => id.strip_prefix(base).is_some_and(|s| s.starts_with('_')),
                        Some("CONTAINS") => id.contains(base),
                        Some("TYPE") => {
                            *id == base
                                || id.strip_prefix(base).is_some_and(|s| {
                                    matches!(s, "_north" | "_south" | "_east" | "_west")
                                })
                        }
                        _ => *id == base,
                    }
                })
            })
            .filter(|id| maps.has_map(catalog, id))
            .map(str::to_owned)
            .collect()
    }

    /// Resolve the scenario projections independently of the frozen preview index.
    /// BN PREFIX includes the base and requires an underscore before any suffix.
    pub fn projected_start_maps(
        &self,
        location: &str,
        catalog: &Catalog,
        maps: &MapLibrary,
    ) -> Vec<String> {
        let Some(targets) = self.locations.get(location) else {
            return Vec::new();
        };
        maps.start_candidates()
            .filter(|&id| {
                targets.iter().any(|entry| {
                    let Some(base) = entry.as_str().or_else(|| entry["om_terrain"].as_str()) else {
                        return false;
                    };
                    match entry["om_terrain_match_type"].as_str().unwrap_or("TYPE") {
                        "EXACT" => id == base,
                        "PREFIX" => id
                            .strip_prefix(base)
                            .is_some_and(|s| s.is_empty() || s.starts_with('_')),
                        "CONTAINS" => id.contains(base),
                        "TYPE" => id.strip_prefix(base).is_some_and(|s| {
                            matches!(s, "" | "_north" | "_south" | "_east" | "_west")
                        }),
                        _ => false,
                    }
                })
            })
            .filter(|id| maps.has_start(catalog, id))
            .map(str::to_owned)
            .collect()
    }

    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base_len) = data.rows_and_base_len(&RECORDS)?;
        Self::build_layers(rows, base_len)
    }
    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, &RECORDS)?)
    }

    pub fn from_json(text: &str) -> Result<Self> {
        Self::build(optional::parse(text, KINDS)?)
    }

    fn build(rows: Vec<Value>) -> Result<Self> {
        let n = rows.len();
        Self::build_layers(rows, n)
    }
    fn build_layers(rows: Vec<Value>, base_len: usize) -> Result<Self> {
        let mut data = Self::default();
        let mut tables = BTreeMap::<String, BTreeMap<String, Value>>::new();
        let mut scenario_whitelist = BTreeSet::<String>::new();
        let mut scenario_blacklist = BTreeSet::<String>::new();
        for (index, mut row) in rows.into_iter().enumerate() {
            let kind = row["type"]
                .as_str()
                .context("missing character data type")?
                .to_owned();
            match kind.as_str() {
                "item_group" => data.groups.insert(&row, true)?,
                "profession_item_substitutions" => data.substitutions.add(&row)?,
                "mutation_type" => {
                    if row["mandatory_one"] == true {
                        data.mandatory.insert(optional::id(&row)?.to_owned());
                    }
                }
                "SCENARIO_BLACKLIST" => {
                    let subtype = row["subtype"]
                        .as_str()
                        .context("missing SCENARIO_BLACKLIST subtype")?;
                    let target = match subtype {
                        "whitelist" => &mut scenario_whitelist,
                        "blacklist" => &mut scenario_blacklist,
                        other => anyhow::bail!("invalid SCENARIO_BLACKLIST subtype {other}"),
                    };
                    if !row["scenarios"].is_null() {
                        target.extend(crate::catalog::string_set(&row["scenarios"])?);
                    }
                }
                _ => {
                    let id = optional::id(&row)?.to_owned();
                    if kind == "profession" {
                        gear::normalize(&mut row)?;
                    }
                    let table = tables.entry(kind.clone()).or_default();
                    let known = table.contains_key(&id);
                    ensure!(index >= base_len || !known, "duplicate {kind} {id}");
                    // A mod can replace a record without moving its menu entry.
                    if !known {
                        match kind.as_str() {
                            "profession" => data.profession_order.push(id.clone()),
                            "scenario" => data.scenario_order.push(id.clone()),
                            _ => {}
                        }
                    }
                    optional::insert_revision(table, id, row)?;
                }
            }
        }
        for (kind, table) in tables {
            let mut weights = match kind.as_str() {
                "scenario" => location::inherited_weights(&table)?,
                _ => BTreeMap::new(),
            };
            if kind == "start_location" {
                data.placement = location::load(&table)?;
            }
            for (id, mut row) in optional::inherit(table, gear::inherit)? {
                if row.get("abstract").is_some() {
                    continue;
                }
                if kind != "profession" {
                    row["name"] = Value::from(label(&row["name"])?);
                }
                match kind.as_str() {
                    "start_location" => {
                        if row["flags"]
                            .as_array()
                            .is_some_and(|flags| flags.iter().any(|f| f == "BOARDED"))
                        {
                            data.boarded_locations.insert(id.clone());
                        }
                        data.locations
                            .insert(id, serde_json::from_value(row["terrain"].clone())?);
                    }
                    "profession" => {
                        let job = profession(row).with_context(|| format!("profession {id}"))?;
                        data.professions.insert(id, job);
                    }
                    "scenario" => {
                        let text = description(&row, "male");
                        let mut scenario: Scenario = serde_json::from_value(row)?;
                        scenario.description = text;
                        scenario.weighted_locs =
                            weights.remove(&id).filter(|w| w != &scenario.allowed_locs);
                        ensure!(!scenario.allowed_locs.is_empty(), "no locations for {id}");
                        data.scenarios.insert(id, scenario);
                    }
                    "mutation" => {
                        data.traits.insert(id, serde_json::from_value(row)?);
                    }
                    "skill" => {
                        let text = description(&row, "male");
                        let mut skill: Skill = serde_json::from_value(row)?;
                        skill.description = text;
                        data.skills.insert(id, skill);
                    }
                    _ => unreachable!(),
                }
            }
        }
        for job in data.professions.values() {
            for id in job.skills.keys() {
                ensure!(
                    data.skills.contains_key(id),
                    "{}: unknown skill {id}",
                    job.id
                );
            }
            for id in job
                .traits
                .iter()
                .chain(&job.forbidden_traits)
                .chain(&job.allowed_traits)
            {
                ensure!(
                    data.traits.contains_key(id),
                    "{}: unknown trait {id}",
                    job.id
                );
            }
        }
        for scenario in data.scenarios.values() {
            for id in &scenario.professions {
                ensure!(
                    data.professions.contains_key(id),
                    "{}: unknown profession {id}",
                    scenario.id
                );
            }
            for id in scenario
                .traits
                .iter()
                .chain(&scenario.forced_traits)
                .chain(&scenario.forbidden_traits)
            {
                ensure!(
                    data.traits.contains_key(id),
                    "{}: unknown trait {id}",
                    scenario.id
                );
            }
        }
        for (id, scenario) in &mut data.scenarios {
            let allowed = scenario_whitelist.is_empty() || scenario_whitelist.contains(id);
            scenario.blacklisted = !allowed || scenario_blacklist.contains(id);
        }
        Ok(data)
    }
}
