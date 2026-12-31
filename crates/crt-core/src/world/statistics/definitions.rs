//! BN's `event_statistic` and `event_transformation` records, and their value
//! for the counters of a survivor (`src/event/event_statistics.cpp`,
//! `src/event_field_transformations.cpp`). No world is needed.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use super::ledger::{Happening, Statistics};
use crate::catalog::{
    optional::{self, Layers},
    Catalog,
};

pub(crate) static RECORDS: optional::Selection =
    optional::all(&["event_statistic", "event_transformation"]);

/// Every event type of BN (`src/event/event.h`).
const EVENTS: [&str; 62] = [
    "activates_artifact",
    "activates_mininuke",
    "administers_mutagen",
    "angers_amigara_horrors",
    "avatar_moves",
    "awakes_dark_wyrms",
    "becomes_wanted",
    "broken_bone_mends",
    "buries_corpse",
    "causes_resonance_cascade",
    "character_gains_effect",
    "character_gets_headshot",
    "character_heals_damage",
    "character_kills_character",
    "character_kills_monster",
    "character_loses_effect",
    "character_takes_damage",
    "character_triggers_trap",
    "character_wakes_up",
    "consumes_marloss_item",
    "crosses_marloss_threshold",
    "crosses_mutation_threshold",
    "crosses_mycus_threshold",
    "dermatik_eggs_hatch",
    "dermatik_eggs_injected",
    "destroys_triffid_grove",
    "dies_from_asthma_attack",
    "dies_from_drug_overdose",
    "dies_of_infection",
    "dies_of_starvation",
    "dies_of_thirst",
    "digs_into_lava",
    "disarms_nuke",
    "eats_sewage",
    "evolves_mutation",
    "exhumes_grave",
    "fails_to_install_cbm",
    "fails_to_remove_cbm",
    "falls_asleep_from_exhaustion",
    "fuel_tank_explodes",
    "gains_addiction",
    "gains_mutation",
    "gains_skill_level",
    "game_over",
    "game_start",
    "installs_cbm",
    "installs_faulty_cbm",
    "learns_martial_art",
    "loses_addiction",
    "npc_becomes_hostile",
    "opens_portal",
    "opens_temple",
    "player_levels_spell",
    "releases_subspace_specimens",
    "removes_cbm",
    "seals_hazardous_material_sarcophagus",
    "telefrags_creature",
    "teleglow_teleports",
    "teleports_into_wall",
    "terminates_subspace_specimens",
    "throws_up",
    "triggers_alarm",
];

/// The events that CRT counts. A statistic that needs another one has no value.
const RECORDED: [&str; 15] = [
    "avatar_moves",
    "character_gets_headshot",
    "character_heals_damage",
    "character_kills_character",
    "character_kills_monster",
    "character_takes_damage",
    "character_wakes_up",
    "consumes_marloss_item",
    "crosses_marloss_threshold",
    "crosses_mutation_threshold",
    "crosses_mycus_threshold",
    "exhumes_grave",
    "gains_skill_level",
    "game_start",
    "triggers_alarm",
];

/// The survivor is the only character whose deeds are counted.
const AVATAR: i64 = 1;

/// A value of a field or of a statistic, as BN's `cata_variant`.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum StatisticValue {
    Number(i64),
    Flag(bool),
    Text(String),
}

impl StatisticValue {
    /// The text that BN stores for the value.
    fn text(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Flag(b) => u8::from(*b).to_string(),
            Self::Text(s) => s.clone(),
        }
    }

    fn number(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }
}

type Fields = BTreeMap<String, StatisticValue>;
type Table = BTreeMap<Fields, u64>;

impl Happening {
    /// The BN event and its fields under their BN names.
    fn event(&self) -> (&'static str, Fields) {
        use StatisticValue::{Flag, Number, Text};
        let who = ("character", Number(AVATAR));
        let text = |s: &str| Text(s.to_owned());
        let (kind, fields) = match self {
            Self::Move {
                terrain,
                mount,
                gait,
                underwater,
                z,
            } => (
                "avatar_moves",
                vec![
                    ("mount", text(mount)),
                    ("terrain", text(terrain)),
                    ("movement_mode", text(gait.id())),
                    ("underwater", Flag(*underwater)),
                    ("z", Number(i64::from(*z))),
                ],
            ),
            Self::Kill { monster } => (
                "character_kills_monster",
                vec![("killer", Number(AVATAR)), ("victim_type", text(monster))],
            ),
            Self::KillPerson { name } => (
                "character_kills_character",
                vec![("killer", Number(AVATAR)), ("victim_name", text(name))],
            ),
            Self::Hurt { amount } => (
                "character_takes_damage",
                vec![who, ("damage", Number(i64::from(*amount)))],
            ),
            Self::Healed { amount } => (
                "character_heals_damage",
                vec![who, ("damage", Number(*amount))],
            ),
            Self::Headshot => ("character_gets_headshot", vec![who]),
            Self::WokeUp => ("character_wakes_up", vec![who]),
            Self::SkillLevel { skill, level } => (
                "gains_skill_level",
                vec![
                    who,
                    ("skill", text(skill)),
                    ("new_level", Number(i64::from(*level))),
                ],
            ),
            Self::Threshold { category } => (
                "crosses_mutation_threshold",
                vec![who, ("category", text(category))],
            ),
            Self::MycusThreshold => ("crosses_mycus_threshold", vec![who]),
            Self::MarlossItem { item } => {
                ("consumes_marloss_item", vec![who, ("itype", text(item))])
            }
            Self::MarlossThreshold => ("crosses_marloss_threshold", vec![who]),
            Self::ExhumesGrave => ("exhumes_grave", vec![who]),
            Self::TriggersAlarm => ("triggers_alarm", vec![who]),
            Self::DestroysTriffidGrove => ("destroys_triffid_grove", vec![]),
        };
        let fields = fields.into_iter().map(|(k, v)| (k.to_owned(), v));
        (kind, fields.collect())
    }
}

#[derive(Clone, Debug)]
enum Source {
    Event(&'static str),
    Transformation(String),
}

#[derive(Clone, Copy, Debug)]
enum Function {
    FlagsOfTerrain,
    IsMounted,
    IsSwimmingTerrain,
    SpeciesOfMonster,
}

impl Function {
    fn apply(self, input: &StatisticValue, data: &Catalog) -> Vec<StatisticValue> {
        use StatisticValue::{Flag, Text};
        let id = input.text();
        match self {
            Self::FlagsOfTerrain => data
                .terrain(&id)
                .into_iter()
                .flat_map(|t| t.flags.iter().cloned().map(Text))
                .collect(),
            Self::IsMounted => vec![Flag(!id.is_empty())],
            Self::IsSwimmingTerrain => {
                vec![Flag(data.terrain(&id).is_some_and(|t| {
                    t.flags.contains("DEEP_WATER") && t.flags.contains("SWIMMABLE")
                }))]
            }
            Self::SpeciesOfMonster => data
                .monster_definition(&id)
                .into_iter()
                .flat_map(|m| m.species.iter().cloned().map(Text))
                .collect(),
        }
    }
}

/// One entry of `value_constraints`. All members that it names must hold.
#[derive(Clone, Debug, Default)]
struct Constraint {
    equals: Option<StatisticValue>,
    equals_text: Option<String>,
    equals_statistic: Option<String>,
}

#[derive(Clone, Debug)]
struct Transformation {
    source: Source,
    /// New field name, its function and the field that it reads.
    new_fields: BTreeMap<String, (Function, String)>,
    constraints: BTreeMap<String, Constraint>,
    drop_fields: Vec<String>,
}

#[derive(Clone, Debug)]
enum Kind {
    Count,
    Total(String),
    Minimum(String),
    Maximum(String),
    UniqueValue(String),
}

#[derive(Clone, Debug)]
struct Statistic {
    source: Source,
    kind: Kind,
}

/// The statistics and transformations of the loaded data.
#[derive(Debug, Default)]
pub struct StatisticsCatalog {
    statistics: BTreeMap<String, Statistic>,
    transformations: BTreeMap<String, Transformation>,
    counted: BTreeSet<String>,
}

fn text<'v>(row: &'v Value, key: &str) -> Result<Option<&'v str>> {
    row.get(key)
        .map(|v| v.as_str().with_context(|| format!("{key} is not a text")))
        .transpose()
}

fn source(row: &Value) -> Result<Source> {
    match (text(row, "event_type")?, text(row, "event_transformation")?) {
        (Some(event), None) => EVENTS
            .iter()
            .find(|&&known| known == event)
            .map(|&known| Source::Event(known))
            .with_context(|| format!("unknown event type {event}")),
        (None, Some(id)) => Ok(Source::Transformation(id.to_owned())),
        _ => bail!("must specify exactly one of 'event_type' or 'event_transformation'"),
    }
}

fn object<'v>(row: &'v Value, key: &str) -> Result<Vec<(&'v String, &'v Value)>> {
    match row.get(key) {
        None => Ok(Vec::new()),
        Some(v) => Ok(v
            .as_object()
            .with_context(|| format!("{key} is not an object"))?
            .iter()
            .collect()),
    }
}

fn transformation(row: &Value) -> Result<Transformation> {
    let mut new_fields = BTreeMap::new();
    for (name, spec) in object(row, "new_fields")? {
        let spec = spec.as_object().context("invalid new field")?;
        ensure!(spec.len() == 1, "a new field needs one function");
        let (function, input) = spec.iter().next().context("missing function")?;
        let function = match function.as_str() {
            "flags_of_terrain" => Function::FlagsOfTerrain,
            "is_mounted" => Function::IsMounted,
            "is_swimming_terrain" => Function::IsSwimmingTerrain,
            "species_of_monster" => Function::SpeciesOfMonster,
            other => bail!("unknown field function {other}"),
        };
        let input = input.as_str().context("invalid function input")?;
        new_fields.insert(name.clone(), (function, input.to_owned()));
    }
    let mut constraints = BTreeMap::new();
    for (field, spec) in object(row, "value_constraints")? {
        let mut constraint = Constraint::default();
        match spec.get("equals") {
            Some(Value::Bool(b)) => constraint.equals = Some(StatisticValue::Flag(*b)),
            Some(Value::String(s)) => constraint.equals_text = Some(s.clone()),
            Some(n) => constraint.equals = n.as_i64().map(StatisticValue::Number),
            None => {}
        }
        constraint.equals_statistic = text(spec, "equals_statistic")?.map(str::to_owned);
        ensure!(
            constraint.equals.is_some()
                || constraint.equals_text.is_some()
                || constraint.equals_statistic.is_some(),
            "no valid value constraint for {field}"
        );
        constraints.insert(field.clone(), constraint);
    }
    let drop_fields: Vec<String> = match row.get("drop_fields") {
        Some(v) => serde_json::from_value(v.clone()).context("invalid drop_fields")?,
        None => Vec::new(),
    };
    ensure!(
        !(new_fields.is_empty() && constraints.is_empty() && drop_fields.is_empty()),
        "event transformation is a no-op"
    );
    Ok(Transformation {
        source: source(row)?,
        new_fields,
        constraints,
        drop_fields,
    })
}

fn statistic(row: &Value) -> Result<Statistic> {
    let kind = text(row, "stat_type")?.context("missing stat_type")?;
    let field =
        || -> Result<String> { Ok(text(row, "field")?.context("missing field")?.to_owned()) };
    let kind = match kind {
        "count" => Kind::Count,
        "total" => Kind::Total(field()?),
        "minimum" => Kind::Minimum(field()?),
        "maximum" => Kind::Maximum(field()?),
        "unique_value" => Kind::UniqueValue(field()?),
        other => bail!("invalid stat_type {other}"),
    };
    Ok(Statistic {
        source: source(row)?,
        kind,
    })
}

/// A record of the dependency graph: a statistic or a transformation.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Node<'a> {
    Statistic(&'a str),
    Transformation(&'a str),
}

impl StatisticsCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base) = data.rows_and_base_len(&RECORDS)?;
        Self::from_rows(&rows, base)
    }

    /// The first `base` rows are the base game, where an id is unique. A mod
    /// that repeats an id replaces the record.
    fn from_rows(rows: &[Value], base: usize) -> Result<Self> {
        let mut result = Self::default();
        let mut seen = BTreeSet::new();
        for (at, row) in rows.iter().enumerate() {
            let id = optional::id(row)?;
            let is_statistic = row["type"] == "event_statistic";
            let add = |result: &mut Self| -> Result<()> {
                ensure!(row.get("copy-from").is_none(), "copy-from is not supported");
                if is_statistic {
                    result.statistics.insert(id.to_owned(), statistic(row)?);
                } else {
                    let entry = transformation(row)?;
                    result.transformations.insert(id.to_owned(), entry);
                }
                Ok(())
            };
            ensure!(
                seen.insert((is_statistic, id.to_owned())) || at >= base,
                "duplicate event statistic record {id}"
            );
            add(&mut result).with_context(|| format!("event statistic record {id}"))?;
        }
        result.resolve()?;
        Ok(result)
    }

    /// Check all references and find the statistics that CRT can calculate.
    fn resolve(&mut self) -> Result<()> {
        let mut done = BTreeMap::new();
        let nodes = self.statistics.keys().map(|id| Node::Statistic(id)).chain(
            self.transformations
                .keys()
                .map(|id| Node::Transformation(id)),
        );
        for node in nodes {
            self.visit(node, &mut done)?;
        }
        let counted = done.into_iter().filter_map(|(node, state)| match node {
            Node::Statistic(id) if state == Some(true) => Some(id.to_owned()),
            _ => None,
        });
        self.counted = counted.collect();
        Ok(())
    }

    /// `None` in `done` marks a record on the current path, so it is a cycle
    /// to meet it again. Returns whether all its events are recorded.
    fn visit<'a>(
        &'a self,
        node: Node<'a>,
        done: &mut BTreeMap<Node<'a>, Option<bool>>,
    ) -> Result<bool> {
        if let Some(state) = done.get(&node) {
            return state.context("event statistics refer to each other in a cycle");
        }
        done.insert(node, None);
        let (source, targets): (&Source, Vec<&str>) = match node {
            Node::Statistic(id) => {
                let entry = self.statistics.get(id);
                let entry = entry.with_context(|| format!("unknown event statistic {id}"))?;
                (&entry.source, Vec::new())
            }
            Node::Transformation(id) => {
                let entry = self.transformations.get(id);
                let entry = entry.with_context(|| format!("unknown event transformation {id}"))?;
                let targets = entry.constraints.values();
                let targets = targets.filter_map(|c| c.equals_statistic.as_deref());
                (&entry.source, targets.collect())
            }
        };
        let mut recorded = match source {
            Source::Event(event) => RECORDED.contains(event),
            Source::Transformation(id) => self.visit(Node::Transformation(id), done)?,
        };
        for target in targets {
            recorded &= self.visit(Node::Statistic(target), done)?;
        }
        done.insert(node, Some(recorded));
        Ok(recorded)
    }

    /// The ids of all statistics, in order.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.statistics.keys().map(String::as_str)
    }

    /// False if the statistic needs an event that CRT does not record.
    pub fn counted(&self, id: &str) -> bool {
        self.counted.contains(id)
    }

    /// The value for these counters. None for an unknown id, a statistic that
    /// is not counted and a `unique_value` without exactly one kind of row.
    pub fn value(&self, id: &str, of: &Statistics, data: &Catalog) -> Option<StatisticValue> {
        if !self.counted(id) {
            return None;
        }
        self.evaluate(id, of, data)
    }

    fn evaluate(&self, id: &str, of: &Statistics, data: &Catalog) -> Option<StatisticValue> {
        let entry = self.statistics.get(id)?;
        let table = self.table(&entry.source, of, data);
        let numbers = |field: &str| {
            let field = field.to_owned();
            table
                .iter()
                .filter_map(move |(row, &n)| Some((row.get(&field)?.number()?, n)))
        };
        let clamp = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        let number = match &entry.kind {
            Kind::Count => clamp(table.values().fold(0, |sum, &n| sum.saturating_add(n))),
            Kind::Total(field) => numbers(field).fold(0, |sum: i64, (value, n)| {
                sum.saturating_add(value.saturating_mul(clamp(n)))
            }),
            // BN starts both at zero.
            Kind::Minimum(field) => numbers(field).fold(0, |low, (value, _)| low.min(value)),
            Kind::Maximum(field) => numbers(field).fold(0, |high, (value, _)| high.max(value)),
            Kind::UniqueValue(field) => {
                let mut rows = table.keys();
                let (Some(row), None) = (rows.next(), rows.next()) else {
                    return None;
                };
                return row.get(field).cloned();
            }
        };
        Some(StatisticValue::Number(number))
    }

    fn table(&self, source: &Source, of: &Statistics, data: &Catalog) -> Table {
        match source {
            Source::Event("game_start") => {
                let avatar = ("avatar_id".to_owned(), StatisticValue::Number(AVATAR));
                Table::from([(Fields::from([avatar]), 1)])
            }
            Source::Event(kind) => {
                let mut table = Table::new();
                for (event, count) in of.rows() {
                    let (name, fields) = event.event();
                    if name == *kind {
                        add(&mut table, fields, count);
                    }
                }
                table
            }
            Source::Transformation(id) => match self.transformations.get(id) {
                Some(entry) => self.transform(entry, of, data),
                None => Table::new(),
            },
        }
    }

    /// New fields first, then the constraints, then the dropped fields.
    fn transform(&self, entry: &Transformation, of: &Statistics, data: &Catalog) -> Table {
        let targets: BTreeMap<&str, Option<StatisticValue>> = entry
            .constraints
            .values()
            .filter_map(|c| c.equals_statistic.as_deref())
            .map(|id| (id, self.evaluate(id, of, data)))
            .collect();
        let permits = |row: &Fields| {
            entry.constraints.iter().all(|(field, c)| {
                row.get(field).is_some_and(|value| {
                    c.equals.as_ref().map_or(true, |wanted| wanted == value)
                        && c.equals_text
                            .as_ref()
                            .map_or(true, |wanted| *wanted == value.text())
                        && c.equals_statistic
                            .as_deref()
                            .map_or(true, |id| targets[id].as_ref() == Some(value))
                })
            })
        };
        let mut result = Table::new();
        for (row, count) in self.table(&entry.source, of, data) {
            let mut rows = vec![row];
            for (name, (function, input)) in &entry.new_fields {
                rows = rows
                    .into_iter()
                    .flat_map(|row| {
                        let values = row
                            .get(input)
                            .map_or_else(Vec::new, |value| function.apply(value, data));
                        values.into_iter().map(move |value| {
                            let mut next = row.clone();
                            next.insert(name.clone(), value);
                            next
                        })
                    })
                    .collect();
            }
            for mut row in rows.into_iter().filter(|row| permits(row)) {
                for field in &entry.drop_fields {
                    row.remove(field);
                }
                add(&mut result, row, count);
            }
        }
        result
    }
}

fn add(table: &mut Table, row: Fields, count: u64) {
    let sum = table.entry(row).or_insert(0);
    *sum = sum.saturating_add(count);
}

#[cfg(test)]
mod tests;
