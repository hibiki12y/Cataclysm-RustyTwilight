//! What BN's `activity_type` records say about a timed job: how it is
//! interrupted and, with `complex_moves`, what makes it faster or slower.
//! The loader follows `activity_type::load`. Members that no rule of CRT
//! reads are left out: `max_assistants` among them.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde_json::Value;

use super::optional::{Layers, Selection};

pub(super) const RECORDS: Selection = Selection {
    kinds: &["activity_type"],
    project: |record| record.pick(|_| true).map(Some),
    whole: |value| value,
};

/// One of BN's activity types.
#[derive(Debug, Default)]
pub(crate) struct ActivityRule {
    /// The engine takes [`Interruption`](crate::work::Interruption) from the
    /// job. A test holds each row of the tables against these two flags.
    #[cfg_attr(not(test), allow(dead_code))]
    pub suspendable: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub no_resume: bool,
    /// The job does its own work each turn, so BN's progress formula is
    /// not used, whatever `complex_moves` says.
    pub special: bool,
    /// None for an activity that takes 100 moves each second.
    pub pace: Option<PaceRule>,
}

/// `complex_moves`. A list that the data gives as a flag only, as for
/// crafting, is empty: the activity names its own needs.
#[derive(Debug, Default)]
pub(crate) struct PaceRule {
    /// BN `complex_moves.max_assistants` (0..=32). Zero means helpers do not
    /// speed up this activity.
    pub max_assistants: u32,
    /// The load of a workbench slows the work, see `World::best_bench`.
    pub bench: bool,
    pub speed: bool,
    pub light: bool,
    pub morale: bool,
    pub stats: Vec<Need<Stat>>,
    pub skills: Vec<Need<String>>,
    pub qualities: Vec<Need<String>>,
}

#[derive(Debug)]
pub(crate) struct Need<T> {
    pub of: T,
    pub factor: f32,
    pub threshold: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stat {
    Strength,
    Dexterity,
    Intelligence,
    Perception,
}

#[derive(Debug, Default)]
pub(crate) struct Activities(BTreeMap<String, ActivityRule>);

impl Activities {
    pub(super) fn get(&self, id: &str) -> Option<&ActivityRule> {
        self.0.get(id)
    }

    pub(super) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, base) = data.rows_and_base_len(&RECORDS)?;
        let mut all = BTreeMap::new();
        let mut known = BTreeSet::new();
        for (index, row) in rows.iter().enumerate() {
            let id = row["id"].as_str().context("activity type without id")?;
            // BN keeps the first of two records with one id.
            if !known.insert(id.to_owned()) {
                ensure!(index >= base, "duplicate activity type {id}");
                continue;
            }
            let rule = read(row).with_context(|| format!("activity type {id}"))?;
            all.insert(id.to_owned(), rule);
        }
        Ok(Self(all))
    }
}

fn read(row: &Value) -> Result<ActivityRule> {
    let flag = |of: &Value, key: &str, default| of[key].as_bool().unwrap_or(default);
    let pace = match row.get("complex_moves") {
        None => None,
        Some(moves) => Some(PaceRule {
            max_assistants: moves["max_assistants"].as_u64().unwrap_or(0).min(32) as u32,
            bench: flag(moves, "bench", false),
            speed: flag(moves, "speed", false),
            light: flag(moves, "light", false),
            morale: flag(moves, "morale", false),
            stats: needs(&moves["stats"], 1., 8, stat)?,
            skills: needs(&moves["skills"], 1., 0, |id| Some(id.to_owned()))?,
            qualities: needs(&moves["qualities"], 10., 0, |id| Some(id.to_owned()))?
                .into_iter()
                // BN keeps this factor in an `int`.
                .map(|need| Need {
                    factor: need.factor.trunc(),
                    ..need
                })
                .collect(),
        }),
    };
    Ok(ActivityRule {
        suspendable: flag(row, "suspendable", true),
        no_resume: flag(row, "no_resume", false),
        special: flag(row, "special", false),
        pace,
    })
}

fn stat(name: &str) -> Option<Stat> {
    Some(match name {
        "STR" => Stat::Strength,
        "DEX" => Stat::Dexterity,
        "INT" => Stat::Intelligence,
        "PER" => Stat::Perception,
        _ => return None,
    })
}

/// Lists of `[name, factor, threshold]`, the last two optional. An entry
/// whose name `name` does not know is left out, as BN does with a stat.
fn needs<T>(
    list: &Value,
    factor: f64,
    threshold: i64,
    name: impl Fn(&str) -> Option<T>,
) -> Result<Vec<Need<T>>> {
    let Some(list) = list.as_array() else {
        return Ok(Vec::new());
    };
    list.iter()
        .filter_map(|entry| {
            let Some(id) = entry[0].as_str() else {
                return Some(Err(anyhow::anyhow!("need without a name")));
            };
            Some(Ok(Need {
                of: name(id)?,
                factor: entry[1].as_f64().unwrap_or(factor) as f32,
                threshold: entry[2].as_i64().unwrap_or(threshold) as i32,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// Why: BN reports an unknown stat, skips that entry and keeps the rest
    /// (`activity_type::load`). One such record of a mod must not take the
    /// pace from all jobs. How: a record with one good and one unknown stat.
    #[test]
    fn an_unknown_stat_is_skipped() {
        let row = json!({"id": "ACT_X", "complex_moves":
            {"speed": true, "stats": [["LUCK", 3], ["STR", 2]]}});
        let rule = super::read(&row).unwrap();
        let stats = rule.pace.unwrap().stats;
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].of, super::Stat::Strength);
    }
}
