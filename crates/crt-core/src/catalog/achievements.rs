//! BN's `achievement` records (`data/json/achievements.json`).
//!
//! No world is needed to load or inspect them. Evaluation against a survivor's
//! `Statistics` and elapsed time lives in `world::statistics`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;

use super::optional::{self, Layers};

pub(crate) static RECORDS: optional::Selection = optional::all(&["achievement"]);

/// Comparison operator used in BN achievement requirements and time limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    /// BN `">="`.
    Ge,
    /// BN `"<="`.
    Le,
    /// BN `"anything"` (triggers evaluation whenever the statistic changes).
    Anything,
}

impl Comparison {
    fn parse(raw: &str, allow_anything: bool) -> Result<Self> {
        match raw {
            ">=" => Ok(Self::Ge),
            "<=" => Ok(Self::Le),
            "anything" if allow_anything => Ok(Self::Anything),
            other => bail!("invalid achievement comparison {other}"),
        }
    }

    pub fn matches(self, actual: i64, target: i64) -> bool {
        match self {
            Self::Ge => actual >= target,
            Self::Le => actual <= target,
            Self::Anything => true,
        }
    }
}

/// Time constraint relative to `game_start` (BN `time_constraint`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TimeConstraint {
    pub since: String,
    pub op: Comparison,
    pub target_seconds: u64,
}

/// Statistic requirement (BN `requirements[]`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StatRequirement {
    pub event_statistic: String,
    pub op: Comparison,
    pub target: Option<i64>,
}

/// Monster kill requirement (BN `kill_requirements[]`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KillRequirement {
    pub species: Option<String>,
    pub op: Comparison,
    pub count: i64,
}

/// Skill level requirement (BN `skill_requirements[]`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkillRequirement {
    pub skill: String,
    pub op: Comparison,
    pub level: i64,
}

/// One BN achievement definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Achievement {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// Prerequisite achievement ids that must be completed before displaying
    /// this achievement. If it contains `self.id`, it stays hidden until met.
    pub hidden_by: Vec<String>,
    pub time_constraint: Option<TimeConstraint>,
    pub requirements: Vec<StatRequirement>,
    pub kill_requirements: Vec<KillRequirement>,
    pub skill_requirements: Vec<SkillRequirement>,
}

/// All loaded `achievement` records in deterministic JSON/load order.
#[derive(Clone, Debug, Default)]
pub struct AchievementsCatalog {
    entries: BTreeMap<String, Achievement>,
    order: Vec<String>,
}

impl AchievementsCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base) = data.rows_and_base_len(&RECORDS)?;
        Self::from_rows(&rows, base)
    }

    fn from_rows(rows: &[Value], base: usize) -> Result<Self> {
        let mut catalog = Self::default();
        let mut seen = BTreeSet::new();
        for (at, row) in rows.iter().enumerate() {
            let id = optional::id(row)?.to_owned();
            ensure!(
                seen.insert(id.clone()) || at >= base,
                "duplicate achievement {id}"
            );
            let entry =
                parse_achievement(row, id.clone()).with_context(|| format!("achievement {id}"))?;
            if !catalog.entries.contains_key(&id) {
                catalog.order.push(id.clone());
            }
            catalog.entries.insert(id, entry);
        }
        Ok(catalog)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Achievement> {
        self.entries.get(id)
    }

    /// All achievements in deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = &Achievement> {
        self.order.iter().filter_map(|id| self.entries.get(id))
    }
}

fn parse_achievement(row: &Value, id: String) -> Result<Achievement> {
    let name = parse_text(row.get("name").context("missing name")?)?;
    let description = match row.get("description") {
        Some(v) => Some(parse_text(v)?),
        None => None,
    };
    let hidden_by = match row.get("hidden_by") {
        Some(v) => serde_json::from_value(v.clone()).context("invalid hidden_by")?,
        None => Vec::new(),
    };
    let time_constraint = match row.get("time_constraint") {
        Some(v) => Some(parse_time_constraint(v)?),
        None => None,
    };
    let requirements = match row.get("requirements") {
        Some(Value::Array(items)) => items
            .iter()
            .map(parse_stat_requirement)
            .collect::<Result<Vec<_>>>()?,
        Some(_) => bail!("invalid requirements"),
        None => Vec::new(),
    };
    let kill_requirements = match row.get("kill_requirements") {
        Some(Value::Array(items)) => items
            .iter()
            .map(parse_kill_requirement)
            .collect::<Result<Vec<_>>>()?,
        Some(_) => bail!("invalid kill_requirements"),
        None => Vec::new(),
    };
    let skill_requirements = match row.get("skill_requirements") {
        Some(Value::Array(items)) => items
            .iter()
            .map(parse_skill_requirement)
            .collect::<Result<Vec<_>>>()?,
        Some(_) => bail!("invalid skill_requirements"),
        None => Vec::new(),
    };
    Ok(Achievement {
        id,
        name,
        description,
        hidden_by,
        time_constraint,
        requirements,
        kill_requirements,
        skill_requirements,
    })
}

fn parse_text(value: &Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Object(map) => match map.get("str") {
            Some(Value::String(s)) => Ok(s.clone()),
            _ => bail!("invalid translation object"),
        },
        _ => bail!("expected string or translation object"),
    }
}

fn parse_time_constraint(value: &Value) -> Result<TimeConstraint> {
    let since = value
        .get("since")
        .and_then(Value::as_str)
        .context("missing time_constraint.since")?
        .to_owned();
    ensure!(
        since == "game_start",
        "unsupported time_constraint.since {since}"
    );
    let op = Comparison::parse(
        value
            .get("is")
            .and_then(Value::as_str)
            .context("missing time_constraint.is")?,
        false,
    )?;
    let target = value
        .get("target")
        .and_then(Value::as_str)
        .context("missing time_constraint.target")?;
    let target_seconds = parse_duration_seconds(target)?;
    Ok(TimeConstraint {
        since,
        op,
        target_seconds,
    })
}

fn parse_stat_requirement(value: &Value) -> Result<StatRequirement> {
    let event_statistic = value
        .get("event_statistic")
        .and_then(Value::as_str)
        .context("missing event_statistic")?
        .to_owned();
    let op = Comparison::parse(
        value
            .get("is")
            .and_then(Value::as_str)
            .context("missing requirement.is")?,
        true,
    )?;
    let target = match value.get("target") {
        Some(v) => Some(v.as_i64().context("invalid requirement.target")?),
        None => None,
    };
    ensure!(
        op == Comparison::Anything || target.is_some(),
        "requirement {event_statistic} needs a target"
    );
    Ok(StatRequirement {
        event_statistic,
        op,
        target,
    })
}

fn parse_kill_requirement(value: &Value) -> Result<KillRequirement> {
    let species = match value.get("species") {
        Some(v) => Some(
            v.as_str()
                .context("invalid kill_requirement.species")?
                .to_owned(),
        ),
        None => None,
    };
    let op = Comparison::parse(
        value
            .get("is")
            .and_then(Value::as_str)
            .context("missing kill_requirement.is")?,
        false,
    )?;
    let count = value
        .get("count")
        .and_then(Value::as_i64)
        .context("missing kill_requirement.count")?;
    Ok(KillRequirement { species, op, count })
}

fn parse_skill_requirement(value: &Value) -> Result<SkillRequirement> {
    let skill = value
        .get("skill")
        .and_then(Value::as_str)
        .context("missing skill_requirement.skill")?
        .to_owned();
    let op = Comparison::parse(
        value
            .get("is")
            .and_then(Value::as_str)
            .context("missing skill_requirement.is")?,
        false,
    )?;
    let level = value
        .get("level")
        .and_then(Value::as_i64)
        .context("missing skill_requirement.level")?;
    Ok(SkillRequirement { skill, op, level })
}

/// Parse a BN duration string like `"1 minute"`, `"7 days"`, or `"365 days"`.
pub fn parse_duration_seconds(text: &str) -> Result<u64> {
    let mut parts = text.split_whitespace();
    let n: u64 = parts
        .next()
        .context("empty duration")?
        .parse()
        .with_context(|| format!("invalid duration number in {text}"))?;
    let unit = parts.next().context("missing duration unit")?;
    ensure!(parts.next().is_none(), "unexpected trailing unit in {text}");
    let mult = match unit {
        "second" | "seconds" | "s" | "turn" | "turns" => 1u64,
        "minute" | "minutes" | "m" => 60,
        "hour" | "hours" | "h" => 3_600,
        "day" | "days" | "d" => 86_400,
        other => bail!("unsupported duration unit {other}"),
    };
    n.checked_mul(mult).context("duration overflow")
}
