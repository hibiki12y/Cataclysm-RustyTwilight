//! BN recipes, reusable requirements, and the capabilities of real tools.
//! These records are loaded only for sessions that use crafting.
mod capabilities;
mod categories;
pub(crate) use capabilities::quality_edits;
pub use categories::RecipeCategory;
mod gunsmith;
pub(crate) use gunsmith::mend;
pub use gunsmith::{fault_left, GunRepairDenial, GunRepairPreview, GunRepairResult, GunRepairStep};
pub(crate) mod instalments;
mod learning;
pub use learning::{Guide, Lesson, Recall};
mod maintenance;
pub use maintenance::{Fault, FaultMethod, GunMaintenance, GunService};
mod recipe;
pub(crate) mod salvage;
mod service;
pub(crate) use service::RepairChoice;
pub use service::{
    Adjustment, Alterations, Chapter, GarmentSize, ItemWork, Recovery, RepairChance, RepairOutcome,
    RepairResult, TailoringPreview, WorkReport,
};
mod requirements;
use requirements::Needs;

use crate::catalog::{
    additions,
    optional::{self, Layers, Selection},
};
use anyhow::{ensure, Context, Result};
pub use recipe::Recipe;
pub use requirements::{Component, Quality, Requirements};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const RECORDS: Selection<Row> = Selection {
    kinds: KINDS,
    project: |row| match row.kind() {
        "recipe" | "uncraft" => {
            let needs = Needs::read(row);
            let known = |key: &str| needs.is_some() && Needs::holds(key);
            let value = row.pick(|key| !known(key) && !key.starts_with("//"))?;
            Ok(Some(Row { value, needs }))
        }
        "fault" | "material" | "MIGRATION" | "requirement" | "recipe_category" => {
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
    "recipe_category",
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

#[derive(Clone, Default, Debug)]
pub struct RecipeCatalog {
    pub recipes: BTreeMap<String, Recipe>,
    /// UI order from BN and active mods, independent of the recipe rules hash.
    pub categories: Vec<RecipeCategory>,
    by_result: BTreeMap<String, Vec<String>>,
    by_component: BTreeMap<String, Vec<String>>,
    dismantle: BTreeMap<String, Recipe>,
    pub(crate) reversible: BTreeSet<String>,
    pub(crate) workshop_rules: u64,
    /// The workshop rules of games that learn recipes from parts and books.
    learning_rules: u64,
    pub(crate) gun_methods: BTreeMap<GunMaintenance, GunService>,
    pub(crate) maintenance_rules: u64,
    /// Every fault record, not only those of guns.
    faults: BTreeMap<String, Fault>,
    /// Records and methods that the table above left out, with the reason.
    pub fault_errors: BTreeMap<String, String>,
    repair_parts: BTreeMap<String, String>,
    requirements: BTreeMap<String, Requirements>,
    raw: BTreeMap<String, Value>,
    tools: capabilities::Tools,
    by_quality: BTreeMap<String, Vec<(String, i16)>>,
    /// The catalog of games that began before some recipes were there.
    earlier: OnceLock<Option<Box<RecipeCatalog>>>,
}

impl RecipeCatalog {
    /// The id that a `MIGRATION` record gives an obsolete item.
    pub(crate) fn replacement(&self, id: &str) -> Option<&str> {
        self.tools.migrations.get(id).map(String::as_str)
    }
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
    /// The `GUN_REPAIR` tools and the charges that one use costs.
    pub fn gun_kits(&self) -> impl Iterator<Item = (&str, u32)> {
        let kits = self.tools.gun_kits.iter();
        kits.map(|(id, &cost)| (id.as_str(), cost))
    }

    pub fn gun_kit_charges(&self, id: &str) -> Option<u32> {
        self.tools.gun_kits.get(id).copied()
    }

    /// Whether a cell of this type can power the kit.
    pub fn gun_kit_takes(&self, kit: &str, cell: &str) -> bool {
        self.gun_kit_cells(kit).is_some_and(|c| c.contains(cell))
    }

    pub(crate) fn gun_kit_cells(&self, id: &str) -> Option<&BTreeSet<String>> {
        self.tools.kit_cells.get(id)
    }

    pub fn gun_cleaner(&self, id: &str) -> bool {
        self.tools.gun_cleaners.contains(id)
    }

    pub fn load(root: &Path) -> Result<Self> {
        Self::build(optional::load(root, &RECORDS)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let rows = optional::parse(text, KINDS)?;
        Self::build(rows.into_iter().map(Row::from).collect())
    }
    fn build(rows: Vec<Row>) -> Result<Self> {
        let mut categories = Vec::new();
        let mut faults = BTreeMap::new();
        let mut all_faults = Vec::new();
        // Inline requirements of methods, unless a later record replaces one.
        let mut inline = BTreeMap::new();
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
                Some("recipe_category") => RecipeCategory::append(&mut categories, &row)?,
                Some("fault") => {
                    for method in row["mending_methods"].as_array().into_iter().flatten() {
                        if let (Some(id), true) =
                            (method["id"].as_str(), method["requirements"].is_object())
                        {
                            inline.insert(id.to_owned(), method["requirements"].clone());
                        }
                    }
                    all_faults.push(row.clone());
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
                    inline.remove(optional::id(&row)?);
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
            categories,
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
            catalog.load_gun_methods(fault);
        }
        catalog.load_faults(all_faults, &inline);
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
        for (id, recipe) in &catalog.recipes {
            catalog
                .by_result
                .entry(recipe.result.clone())
                .or_default()
                .push(id.clone());
            for part in recipe.requirements.components.iter().flatten() {
                let ids = catalog.by_component.entry(part.id.clone()).or_default();
                if ids.last() != Some(id) {
                    ids.push(id.clone());
                }
            }
        }
        for (item_id, qualities) in &catalog.tools.qualities {
            for (quality, &level) in qualities {
                catalog
                    .by_quality
                    .entry(quality.clone())
                    .or_default()
                    .push((item_id.clone(), level));
            }
        }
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
        catalog.bind_rules()?;
        Ok(catalog)
    }

    /// The catalog of a game with the rules of `wave`, without the recipes that
    /// are newer than it.
    pub fn of_wave(&self, wave: Option<crate::Wave>) -> &Self {
        let newer = |r: &Recipe| additions::is_newer(&r.result, wave);
        let earlier = self.earlier.get_or_init(|| {
            let any = |r: &Recipe| additions::is_newer(&r.result, None);
            if !self.recipes.values().any(any) {
                return None;
            }
            let mut old = self.clone();
            old.recipes.retain(|_, r| !any(r));
            old.dismantle.retain(|_, r| !any(r));
            old.reversible.retain(|id| old.recipes.contains_key(id));
            old.by_result
                .retain(|item, _| !additions::is_newer(item, None));
            old.bind_rules().ok()?;
            Some(Box::new(old))
        });
        match earlier {
            Some(old) if self.recipes.values().any(newer) => old,
            _ => self,
        }
    }

    /// Set the fingerprints that a workshop keeps.
    fn bind_rules(&mut self) -> Result<()> {
        let catalog = self;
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
        let mut rules = crate::fingerprint::Fingerprint::new();
        rules.record(&(
            catalog.workshop_rules,
            catalog
                .dismantle
                .values()
                .filter(|r| !r.decomp_learn.is_empty())
                .map(|r| (&r.id, &r.decomp_learn))
                .collect::<Vec<_>>(),
            catalog
                .tools
                .books
                .iter()
                .map(|(id, chapter)| (id, chapter.required))
                .collect::<Vec<_>>(),
        ))?;
        catalog.learning_rules = rules.finish();
        Ok(())
    }
    /// Every book, also one without a chapter.
    pub(crate) fn is_book(&self, id: &str) -> bool {
        self.tools.book_ids.contains(id)
    }
    /// The fingerprint that a workshop keeps.
    pub(crate) fn rules(&self, learning: bool) -> u64 {
        if learning {
            self.learning_rules
        } else {
            self.workshop_rules
        }
    }
    pub fn get(&self, id: &str) -> Option<&Recipe> {
        self.recipes.get(id)
    }
    pub fn for_result<'a>(&'a self, result: &'a str) -> impl Iterator<Item = &'a Recipe> + 'a {
        self.by_result
            .get(result)
            .into_iter()
            .flat_map(|ids| ids.iter())
            .filter_map(|id| self.recipes.get(id))
    }
    /// Recipes that consume this component, once each even if it occurs
    /// in multiple groups. A tool alone does not make an ingredient.
    pub fn for_component<'a>(&'a self, item: &str) -> impl Iterator<Item = &'a Recipe> + 'a {
        self.by_component
            .get(item)
            .into_iter()
            .flatten()
            .filter_map(|id| self.recipes.get(id))
    }
    pub fn requirements(&self, id: &str) -> Option<&Requirements> {
        self.requirements.get(id)
    }
    /// Whether this recipe can be taken back apart (`reversible: true` or an `uncraft` recipe).
    pub fn is_reversible(&self, id: &str) -> bool {
        self.reversible.contains(id)
    }
    pub fn quality(&self, item: &str, quality: &str) -> Option<i16> {
        self.tools.qualities.get(item)?.get(quality).copied()
    }
    /// All qualities of an item with their levels, in the order of the ids.
    pub fn qualities<'a>(&'a self, item: &str) -> impl Iterator<Item = (&'a str, i16)> {
        let found = self.tools.qualities.get(item);
        found.into_iter().flatten().map(|(id, n)| (id.as_str(), *n))
    }
    /// Every item with the quality, in the order of the ids.
    pub(crate) fn with_quality<'a>(
        &'a self,
        quality: &'a str,
    ) -> impl Iterator<Item = (&'a str, i16)> {
        self.by_quality
            .get(quality)
            .into_iter()
            .flat_map(|rows| rows.iter())
            .map(|(id, level)| (id.as_str(), *level))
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
    /// What tools of furniture took from the grid or from their fuel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<Fixture>,
}

/// Energy or fuel that a tool of a piece of furniture used.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub at: crate::Point,
    pub tool: String,
    #[serde(default, skip_serializing_if = "no_kj")]
    pub kj: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fuel: Vec<Usage>,
}

fn no_kj(kj: &u32) -> bool {
    *kj == 0
}

impl Consumption {
    /// Charges of all tools, wherever they came from.
    pub fn charges(&self) -> u32 {
        u32::try_from(self.total_charges()).unwrap_or(u32::MAX)
    }

    /// As [`Consumption::charges`], exact also for the numbers of a forged
    /// report.
    pub fn total_charges(&self) -> u64 {
        let fuel = self.fixtures.iter().flat_map(|f| &f.fuel);
        self.tools
            .iter()
            .chain(fuel)
            .map(|used| used.count)
            .chain(self.fixtures.iter().map(|f| f.kj))
            .fold(0, |sum, n| sum.saturating_add(u64::from(n)))
    }

    /// The entry of this tool of furniture, added at the end if it is new.
    pub(crate) fn fixture(&mut self, at: crate::Point, tool: &str) -> &mut Fixture {
        let found = self
            .fixtures
            .iter()
            .position(|f| f.at == at && f.tool == tool);
        let index = found.unwrap_or_else(|| {
            self.fixtures.push(Fixture {
                at,
                tool: tool.to_owned(),
                kj: 0,
                fuel: Vec::new(),
            });
            self.fixtures.len() - 1
        });
        &mut self.fixtures[index]
    }

    /// Add the tools of a later payment. A tool that already paid keeps one
    /// entry.
    pub(crate) fn add_tools(&mut self, more: Consumption) {
        let add = |list: &mut Vec<Usage>, used: Usage| match list
            .iter_mut()
            .find(|old| old.id == used.id)
        {
            Some(old) => old.count = old.count.saturating_add(used.count),
            None => list.push(used),
        };
        for used in more.tools {
            add(&mut self.tools, used);
        }
        for fixture in more.fixtures {
            let into = self.fixture(fixture.at, &fixture.tool);
            into.kj = into.kj.saturating_add(fixture.kj);
            for used in fixture.fuel {
                add(&mut into.fuel, used);
            }
        }
        self.reusable.extend(more.reusable);
        self.implant_j = self.implant_j.saturating_add(more.implant_j);
    }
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
    /// Losses and the reason for a stop. Games before wave 2 have neither.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub outcome: Option<CraftOutcome>,
    /// What a finished craft of a recipe that was not known taught.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub recall: Option<Recall>,
}

/// What went wrong in one work interval.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftOutcome {
    /// Destroyed ingredients by item id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lost: BTreeMap<String, u32>,
    /// Progress lost to mistakes, in hundredths of a percent of the job.
    #[serde(default, skip_serializing_if = "no_setback")]
    pub setback: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<CraftStop>,
}

fn no_setback(n: &u32) -> bool {
    *n == 0
}

/// Why the work ended before the product was finished.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CraftStop {
    Dark,
    Morale,
    Bench,
    /// A mistake destroyed ingredients that the job still needs.
    Materials,
    /// The product is ready but has nowhere to go.
    Storage,
    /// Nothing is left of the job.
    Ruined,
    /// The next twentieth of the charges could not be paid.
    Charges,
    /// A tool of the job is gone.
    Tool,
}

impl CraftStop {
    /// The error of a request that would stop before it begins.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Dark => "too dark to craft",
            Self::Morale => "morale is too low to craft",
            Self::Bench => "the work is too large for this place",
            Self::Materials => "ingredients were destroyed",
            Self::Storage => "no place for products",
            Self::Ruined => "nothing is left of the work",
            Self::Charges => "not enough charges to go on",
            Self::Tool => "a tool of the work is gone",
        }
    }
}

/// Where the work lies, as chosen by find_best_bench.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkPlace {
    Hands,
    Ground,
    Bench,
}

/// The multipliers of crafting speed. One is normal speed. The factors of BN
/// for fast tools and for assistants are not part of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CraftSpeed {
    pub light: f32,
    pub place: WorkPlace,
    pub bench: f32,
    pub morale: f32,
    /// Mutations and RPG classes.
    pub traits: f32,
    /// The walking speed of the survivor: load, pain, hunger and so on.
    pub body: f32,
    /// World option `CRAFTING_SPEED_MULT`: `9999.0` for `0` (instant),
    /// otherwise `100.0 / setting`.
    pub game_option: f32,
}

impl CraftSpeed {
    /// Progress in ten-thousandths of a normal move for each move.
    pub fn rate(&self) -> u32 {
        let rate = f64::from(self.ability()) * f64::from(self.body) * 10_000.;
        (rate.round() as u32).max(1)
    }

    /// The part that BN compares with the limits below.
    fn ability(&self) -> f32 {
        self.light * self.bench * self.morale * self.traits * self.game_option
    }

    /// crafting_speed_multiplier gives up when one cause is too strong.
    pub fn stop(&self) -> Option<CraftStop> {
        let low = |n: f32, floor: f32| n <= floor || (n <= 0.33 && self.ability() <= 0.2);
        if self.light <= 0. {
            Some(CraftStop::Dark)
        } else if low(self.bench, 0.1) {
            Some(CraftStop::Bench)
        } else if low(self.morale, 0.2) {
            Some(CraftStop::Morale)
        } else {
            None
        }
    }

    /// Moves that `base` moves of normal work take at this speed.
    pub fn time(&self, base: u32) -> u32 {
        (u64::from(base) * 10_000)
            .div_ceil(u64::from(self.rate()))
            .min(u64::from(u32::MAX)) as u32
    }
}

/// Work done at a particular square. Up to wave 1 the ingredients remain
/// physical and are consumed once at the end. From wave 2 the job holds them.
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
    /// The number of the unfinished item that became this job. The item is
    /// gone. Such a job may have done no work yet.
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) imported: Option<u64>,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `for_result` and `with_quality` return the exact same entries and
    /// order as linear scans over `recipes` and `tools.qualities`.
    /// Why: secondary indexes replace O(N) lookups during repair and crafting.
    /// How: compare indexed iterators against naive filters across the real BN catalog.
    #[test]
    fn recipe_indexes_match_full_scans() {
        let data = crate::catalog::checkout::data();
        let catalog =
            RecipeCatalog::load(&crate::catalog::checkout::data_root().join("json")).unwrap();
        let results: BTreeSet<&str> = catalog
            .recipes
            .values()
            .map(|r| r.result.as_str())
            .chain(["no_such_item"])
            .collect();
        for result in results {
            let indexed: Vec<&str> = catalog.for_result(result).map(|r| r.id.as_str()).collect();
            let scanned: Vec<&str> = catalog
                .recipes
                .values()
                .filter(|r| r.result == result)
                .map(|r| r.id.as_str())
                .collect();
            assert_eq!(indexed, scanned, "for_result({result})");
        }
        let qualities: BTreeSet<&str> = catalog
            .tools
            .qualities
            .values()
            .flat_map(|m| m.keys().map(String::as_str))
            .chain(["NO_SUCH_QUALITY"])
            .collect();
        for quality in qualities {
            let indexed: Vec<(&str, i16)> = catalog.with_quality(quality).collect();
            let scanned: Vec<(&str, i16)> = catalog
                .tools
                .qualities
                .iter()
                .filter_map(|(id, all)| Some((id.as_str(), *all.get(quality)?)))
                .collect();
            assert_eq!(indexed, scanned, "with_quality({quality})");
        }
        assert!(data.item_definitions().next().is_some());
    }

    /// What: `CraftSpeed::rate`, `time`, and `stop` apply `game_option` without
    /// capping workbench + instant speed or bypassing hard stop floors.
    /// Why: BN multiplies `game_opt_multi` into `total_multi` (`src/crafting.cpp`)
    /// before checking stop thresholds and computing crafting progress.
    /// How: test `game_option` values for `0`, `50`, `100`, `200`, `1000` and
    /// stop boundaries for dark, bench, and morale.
    #[test]
    fn craft_speed_scales_with_game_option_and_respects_stop_floors() {
        let plain = |game_option: f32| CraftSpeed {
            light: 1.,
            place: WorkPlace::Hands,
            bench: 1.,
            morale: 1.,
            traits: 1.,
            body: 1.,
            game_option,
        };
        for (opt, rate, moves) in [
            (9999., 99_990_000, 1),
            (2., 20_000, 2_400),
            (1., 10_000, 4_800),
            (0.5, 5_000, 9_600),
            (0.1, 1_000, 48_000),
        ] {
            let s = plain(opt);
            assert_eq!(s.rate(), rate, "opt={opt}");
            assert_eq!(s.time(4_800), moves, "opt={opt}");
            assert_eq!(s.stop(), None, "opt={opt}");
        }
        let bench_instant = CraftSpeed {
            place: WorkPlace::Bench,
            bench: 1.25,
            ..plain(9999.)
        };
        assert_eq!(bench_instant.rate(), 124_987_500);
        assert_eq!(bench_instant.time(540_000), 44);

        // Hard floors still stop even with instant game_option.
        assert_eq!(
            CraftSpeed {
                light: 0.,
                ..plain(9999.)
            }
            .stop(),
            Some(CraftStop::Dark)
        );
        assert_eq!(
            CraftSpeed {
                bench: 0.1,
                ..plain(9999.)
            }
            .stop(),
            Some(CraftStop::Bench)
        );
        assert_eq!(
            CraftSpeed {
                morale: 0.2,
                ..plain(9999.)
            }
            .stop(),
            Some(CraftStop::Morale)
        );
        // Combined low bench (<= 0.33) + slow game_option pushes ability <= 0.2.
        assert_eq!(
            CraftSpeed {
                bench: 0.3,
                ..plain(1.)
            }
            .stop(),
            None
        );
        assert_eq!(
            CraftSpeed {
                bench: 0.3,
                ..plain(0.1)
            }
            .stop(),
            Some(CraftStop::Bench)
        );
    }
}
