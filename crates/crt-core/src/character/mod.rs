//! Character creation from BN scenarios, professions and mutation records.
//! Load this catalog explicitly so existing saves and previews do not pay for it.
mod gear;
mod select;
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
    CorpseState, CuffsState, FittedToolMod, HeatedFood, ItemBonuses, ItemComponent, ItemLight,
    NativeItemState, RadioChannel, RobotItemState, StartingItem,
};
pub use select::{Attributes, CharacterOptions, Points};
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
];

#[derive(Debug, Deserialize, Serialize)]
pub struct Profession {
    #[serde(alias = "ident")]
    pub id: String,
    pub name: String,
    pub female_name: String,
    pub points: i16,
    pub age: Option<AgeRange>,
    pub starting_cash: Option<i32>,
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
    /// Keep duplicate storage modules. Each installed copy adds capacity.
    #[serde(default, rename = "CBMs", skip_serializing_if = "Vec::is_empty")]
    pub bionics: Vec<String>,
    #[serde(default)]
    pub skills: BTreeMap<String, u8>,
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
    pub name: String,
    pub points: i16,
    pub allowed_locs: Vec<String>,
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
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Trait {
    pub id: String,
    pub name: String,
    pub points: i16,
    #[serde(default)]
    pub starting_trait: bool,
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
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct CharacterCatalog {
    pub professions: BTreeMap<String, Profession>,
    locations: BTreeMap<String, Vec<Value>>,
    pub scenarios: BTreeMap<String, Scenario>,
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
    let mut result: Profession = serde_json::from_value(row)?;
    if let Some(age) = &mut result.age {
        if age.max < age.min {
            std::mem::swap(&mut age.min, &mut age.max);
        }
    }
    Ok(result)
}

impl CharacterCatalog {
    pub fn start_locations(&self) -> impl ExactSizeIterator<Item = &str> {
        self.locations.keys().map(String::as_str)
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
                _ => {
                    let id = optional::id(&row)?.to_owned();
                    if kind == "profession" {
                        gear::normalize(&mut row)?;
                    }
                    let table = tables.entry(kind.clone()).or_default();
                    ensure!(
                        index >= base_len || !table.contains_key(&id),
                        "duplicate {kind} {id}"
                    );
                    optional::insert_revision(table, id, row)?;
                }
            }
        }
        for (kind, table) in tables {
            for (id, mut row) in optional::inherit(table, gear::inherit)? {
                if row.get("abstract").is_some() {
                    continue;
                }
                if kind != "profession" {
                    row["name"] = Value::from(label(&row["name"])?);
                }
                match kind.as_str() {
                    "start_location" => {
                        data.locations
                            .insert(id, serde_json::from_value(row["terrain"].clone())?);
                    }
                    "profession" => {
                        let job = profession(row).with_context(|| format!("profession {id}"))?;
                        data.professions.insert(id, job);
                    }
                    "scenario" => {
                        let scenario: Scenario = serde_json::from_value(row)?;
                        ensure!(!scenario.allowed_locs.is_empty(), "no locations for {id}");
                        data.scenarios.insert(id, scenario);
                    }
                    "mutation" => {
                        data.traits.insert(id, serde_json::from_value(row)?);
                    }
                    "skill" => {
                        data.skills.insert(id, serde_json::from_value(row)?);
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
        Ok(data)
    }
}
