//! BN recipes, reusable requirements, and the capabilities of real tools.
//! These records are loaded only for sessions that use crafting.
mod capabilities;
pub(crate) use capabilities::quality_edits;
mod maintenance;
pub use maintenance::{GunMaintenance, GunService};
mod recipe;
mod service;
pub(crate) use service::RepairChoice;
pub use service::{
    Adjustment, Alterations, Chapter, GarmentSize, ItemWork, Recovery, RepairChance, RepairOutcome,
    RepairResult, TailoringPreview, WorkReport,
};
mod requirements;
use requirements::Needs;

use crate::catalog::optional::{self, Layers, Selection};
use anyhow::{ensure, Context, Result};
pub use recipe::Recipe;
pub use requirements::{Component, Quality, Requirements};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(crate) const RECORDS: Selection<Row> = Selection {
    kinds: KINDS,
    project: |row| match row.kind() {
        "recipe" | "uncraft" => {
            let needs = Needs::read(row);
            let known = |key: &str| needs.is_some() && Needs::holds(key);
            let value = row.pick(|key| !known(key) && !key.starts_with("//"))?;
            Ok(Some(Row { value, needs }))
        }
        "fault" | "material" | "MIGRATION" | "requirement" => {
            let value = row.pick(|key| !key.starts_with("//"))?;
            Ok(Some(value.into()))
        }
        _ => Ok(Some(capabilities::pick(row)?.into())),
    },
    whole: |mut row| {
        if let Some(members) = row.as_object_mut() {
            members.retain(|key, _| !key.starts_with("//"));
        }
        row.into()
    },
};

/// A record. The usual form of its own requirements is already decoded and
/// not in the value. No other record inherits them.
#[derive(Debug)]
pub(crate) struct Row {
    value: Value,
    needs: Option<Needs>,
}

impl From<Value> for Row {
    fn from(value: Value) -> Self {
        Self { value, needs: None }
    }
}

const KINDS: &[&str] = &[
    "recipe",
    "fault",
    "uncraft",
    "material",
    "MIGRATION",
    "requirement",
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
];

#[derive(Default, Debug)]
pub struct RecipeCatalog {
    pub recipes: BTreeMap<String, Recipe>,
    dismantle: BTreeMap<String, Recipe>,
    pub(crate) reversible: BTreeSet<String>,
    pub(crate) workshop_rules: u64,
    pub(crate) gun_methods: BTreeMap<GunMaintenance, GunService>,
    pub(crate) maintenance_rules: u64,
    repair_parts: BTreeMap<String, String>,
    requirements: BTreeMap<String, Requirements>,
    raw: BTreeMap<String, Value>,
    tools: capabilities::Tools,
}

fn ensure_reversible(recipe: &Recipe) -> Result<()> {
    anyhow::ensure!(
        recipe.time_moves > 0 && recipe.byproducts.is_empty(),
        "invalid disassembly recipe {}",
        recipe.id
    );
    Ok(())
}

impl RecipeCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        Self::build(data.rows_and_base_len(&RECORDS)?.0)
    }
    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, &RECORDS)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let rows = optional::parse(text, KINDS)?;
        Self::build(rows.into_iter().map(Row::from).collect())
    }
    fn build(rows: Vec<Row>) -> Result<Self> {
        let mut faults = BTreeMap::new();
        let mut recipes = BTreeMap::new();
        let mut explicit = BTreeMap::new();
        let mut repair_parts = BTreeMap::new();
        let mut raw = BTreeMap::new();
        let mut items = BTreeMap::new();
        let mut migrations = BTreeMap::new();
        // The requirements of each recipe and each explicit disassembly.
        let mut own = [BTreeMap::new(), BTreeMap::new()];
        for Row { value: row, needs } in rows {
            if let Value::String(id) = row {
                ensure!(!id.is_empty(), "missing record id");
                items.insert(id, Value::Object(Map::new()));
                continue;
            }
            match row["type"].as_str() {
                Some("fault") => {
                    if let Some(id) = row["id"].as_str().filter(|id| id.starts_with("fault_gun_")) {
                        faults.insert(id.to_owned(), row);
                    }
                }
                Some("material") => {
                    if let Some(part) = row["repaired_with"].as_str() {
                        repair_parts.insert(optional::id(&row)?.to_owned(), part.to_owned());
                    }
                }
                Some("uncraft") => {
                    if row["obsolete"] != true {
                        let id = recipe::id(&row)?;
                        own[1].insert(id.clone(), needs);
                        explicit.insert(id, row);
                    }
                }
                Some("recipe") => {
                    if row["obsolete"] == true {
                        recipes.remove(&recipe::id(&row)?);
                    } else {
                        let id = recipe::id(&row)?;
                        own[0].insert(id.clone(), needs);
                        optional::insert_revision(&mut recipes, id, row)?;
                    }
                }
                Some("MIGRATION") => {
                    let replacement = row["replace"]
                        .as_str()
                        .context("missing replacement item")?;
                    let ids = crate::catalog::string_set(&row["id"])?;
                    for old in ids {
                        migrations.insert(old, replacement.to_owned());
                    }
                }
                Some("requirement") => {
                    raw.insert(optional::id(&row)?.to_owned(), row);
                }
                _ => {
                    optional::insert_revision(
                        &mut items,
                        optional::id(&row)?.to_owned(),
                        capabilities::project(row),
                    )?;
                }
            }
        }
        // Obsolete suits can still have an uncraft row after the item has
        // been migrated. BN drops these during dictionary finalization.
        explicit.retain(|id, _| items.contains_key(id) || !migrations.contains_key(id));
        let mut catalog = Self {
            tools: capabilities::Tools::read(items)?,
            repair_parts,
            ..Self::default()
        };
        catalog.tools.migrations = migrations;
        for (id, row) in &raw {
            let needs = Requirements::read(row, None, &raw, &catalog.tools)
                .with_context(|| format!("requirement {id}"))?;
            catalog.requirements.insert(id.clone(), needs);
        }
        catalog.raw = raw;
        for fault in faults.into_values() {
            catalog.load_gun_methods(fault)?;
        }
        // A separate fingerprint keeps pre-maintenance workshop saves stable.
        let mut rules = crate::fingerprint::Fingerprint::new();
        rules.record(&(&catalog.gun_methods, &catalog.tools.qualities))?;
        catalog.maintenance_rules = rules.finish();
        // Fill the table at once. Its nodes are large, and the ids are sorted.
        let mut known = Vec::with_capacity(recipes.len());
        for (id, row) in optional::inherit(recipes, recipe::inherit)? {
            if row.get("abstract").is_some() {
                continue;
            }
            let needs = catalog
                .resolve_needs(&row, own[0].remove(&id).flatten())
                .with_context(|| format!("requirements for {id}"))?;
            let reversible = row["reversible"] == true;
            let recipe =
                Recipe::read(id.clone(), row, needs).with_context(|| format!("recipe {id}"))?;
            if reversible {
                ensure_reversible(&recipe)?;
                catalog.reversible.insert(id.clone());
                catalog
                    .dismantle
                    .entry(recipe.result.clone())
                    .or_insert_with(|| recipe.clone());
            }
            known.push((id, recipe));
        }
        catalog.recipes = known.into_iter().collect();
        for (id, row) in optional::inherit(explicit, recipe::inherit)? {
            if row.get("abstract").is_some() {
                continue;
            }
            let needs = catalog
                .resolve_needs(&row, own[1].remove(&id).flatten())
                .with_context(|| format!("uncraft requirements for {id}"))?;
            let recipe =
                Recipe::read(id.clone(), row, needs).with_context(|| format!("uncraft {id}"))?;
            ensure_reversible(&recipe)?;
            catalog.dismantle.insert(id, recipe);
        }
        let mut rules = crate::fingerprint::Fingerprint::new();
        rules.record(&(
            &catalog.tools.repairs,
            &catalog.tools.repair_difficulty,
            &catalog.tools.repairs_like,
            &catalog.repair_parts,
            &catalog.reversible,
            &catalog.recipes,
            &catalog.dismantle,
        ))?;
        catalog.workshop_rules = rules.finish();
        Ok(catalog)
    }
    pub fn get(&self, id: &str) -> Option<&Recipe> {
        self.recipes.get(id)
    }
    pub fn for_result<'a>(&'a self, result: &'a str) -> impl Iterator<Item = &'a Recipe> + 'a {
        self.recipes.values().filter(move |r| r.result == result)
    }
    pub fn requirements(&self, id: &str) -> Option<&Requirements> {
        self.requirements.get(id)
    }
    pub fn quality(&self, item: &str, quality: &str) -> Option<i16> {
        self.tools.qualities.get(item)?.get(quality).copied()
    }
    pub fn batteries(&self, tool: &str) -> Option<&BTreeSet<String>> {
        self.tools.batteries.get(tool)
    }
    /// Character creation also teaches non-secret recipes whose regular
    /// skill requirements are met, even without an autolearn entry.
    pub fn known_at_start(&self, skills: &BTreeMap<String, u8>) -> BTreeSet<String> {
        self.recipes
            .values()
            .filter(|r| r.can_learn(skills))
            .map(|r| r.id.clone())
            .collect()
    }
}

/// A consumed input or a power source. A liquid id belongs to its host vessel.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    pub id: u64,
    pub kind: String,
    pub count: u32,
    pub holder: Option<u64>,
    pub recoverable: bool,
}

fn no_implant_power(value: &u64) -> bool {
    *value == 0
}

/// The exact physical choices for one operation. Reusable tools are never
/// consumed as components, even when listed under both roles.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consumption {
    pub components: Vec<Usage>,
    pub tools: Vec<Usage>,
    pub reusable: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "no_implant_power")]
    pub implant_j: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftReport {
    pub recipe: String,
    pub moves: u32,
    /// Output ids include loose objects and nested liquid stacks.
    pub produced: Vec<u64>,
    pub byproducts: Vec<u64>,
    pub consumption: Consumption,
    pub completed: bool,
}

/// Work done at a particular square. Ingredients remain physical and are
/// rechecked at the work site on each continuation, then consumed once.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftActivity {
    pub recipe: String,
    pub batch: u16,
    /// Actual paid time, including intervals before changing class.
    pub worked: u32,
    /// Additional work in hundredths of a move. Keeping the fraction makes
    /// one-move continuations equivalent to one uninterrupted job.
    #[serde(default, skip_serializing_if = "no_adjustment")]
    pub(crate) adjustment: i64,
    pub total: u32,
    pub zone: String,
    pub origin: crate::Point,
    pub(crate) started: u64,
    pub(crate) rules: u64,
}

fn no_adjustment(n: &i64) -> bool {
    *n == 0
}

impl CraftActivity {
    pub fn remaining(&self) -> u32 {
        self.remaining_at(100)
    }
    pub(crate) fn remaining_at(&self, rate: u32) -> u32 {
        let left = (i64::from(self.total) - i64::from(self.worked)) * 100;
        let nominal = left.saturating_sub(self.adjustment).max(0) as u64;
        nominal.div_ceil(u64::from(rate)).min(u64::from(u32::MAX)) as u32
    }
}
