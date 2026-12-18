//! Runtime subset of BN mutation branches. The character builder independently
//! checks starting points and professions, which are not used by mutagen.

use super::Catalog;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum Mutagen {
    Oral(Option<String>),
    Purifier,
}
impl Mutagen {
    pub(super) fn read(action: &Value) -> Option<Self> {
        if action == "PURIFIER" {
            return Some(Self::Purifier);
        }
        if action["type"] == "mutagen" {
            return Some(Self::Oral(
                action["mutation_category"].as_str().map(str::to_owned),
            ));
        }
        None
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Mutation {
    pub id: String,
    #[serde(default)]
    pub category: BTreeSet<String>,
    #[serde(default)]
    pub types: BTreeSet<String>,
    #[serde(default)]
    pub prereqs: BTreeSet<String>,
    #[serde(default)]
    pub prereqs2: BTreeSet<String>,
    #[serde(default)]
    pub threshreq: BTreeSet<String>,
    #[serde(default)]
    pub cancels: BTreeSet<String>,
    #[serde(default)]
    pub changes_to: BTreeSet<String>,
    #[serde(default)]
    pub initial_ma_styles: Vec<String>,
    #[serde(default = "yes")]
    pub valid: bool,
    #[serde(default = "yes")]
    pub purifiable: bool,
    #[serde(default)]
    pub threshold: bool,
    #[serde(default)]
    pub profession: bool,
    #[serde(default)]
    pub debug: bool,
    #[serde(flatten)]
    pub effects: MutationEffects,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MutationEffects {
    pub movecost_modifier: f32,
    pub movecost_flatground_modifier: f32,
    pub movecost_obstacle_modifier: f32,
    pub movecost_swim_modifier: f32,
    pub weight_capacity_modifier: f64,
    pub speed_modifier: f32,
    pub attackcost_modifier: f32,
    pub noise_modifier: f32,
    pub metabolism_modifier: f32,
    pub thirst_modifier: f32,
    pub fatigue_modifier: f32,
    pub night_vision_range: f32,
    pub dodge_modifier: f32,
}
impl Default for MutationEffects {
    fn default() -> Self {
        Self {
            movecost_modifier: 1.,
            movecost_flatground_modifier: 1.,
            movecost_obstacle_modifier: 1.,
            movecost_swim_modifier: 1.,
            weight_capacity_modifier: 1.,
            speed_modifier: 1.,
            attackcost_modifier: 1.,
            noise_modifier: 1.,
            metabolism_modifier: 0.,
            thirst_modifier: 0.,
            fatigue_modifier: 0.,
            night_vision_range: 0.,
            dodge_modifier: 0.,
        }
    }
}
impl Mutation {
    pub fn supported(&self) -> bool {
        self.effects != MutationEffects::default()
            || matches!(self.id.as_str(), "GILLS" | "GILLS_CEPH")
    }
}
impl Catalog {
    pub fn mutation(&self, id: &str) -> Option<&Mutation> {
        self.mutations.get(id)
    }
    pub fn mutations(&self) -> impl ExactSizeIterator<Item = &Mutation> {
        self.mutations.values()
    }
    pub(crate) fn mutation_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.mutations)?;
        for d in self
            .item_ids()
            .filter_map(|s| self.item_definition(s))
            .filter(|d| d.mutagen.is_some())
        {
            h.record(&(&d.id, &d.mutagen))?;
        }
        Ok(h.finish())
    }
}

pub(super) fn resolve(rows: BTreeMap<String, Value>) -> Result<BTreeMap<String, Mutation>> {
    let mut result = BTreeMap::new();
    for (id, row) in super::optional::inherit(rows, super::optional::fill_missing)? {
        if row.get("abstract").is_some() {
            continue;
        }
        let branch: Mutation = serde_json::from_value(row)?;
        let e = branch.effects;
        ensure!(
            [
                e.movecost_modifier,
                e.movecost_flatground_modifier,
                e.movecost_obstacle_modifier,
                e.movecost_swim_modifier,
                e.weight_capacity_modifier as f32,
                e.speed_modifier,
                e.attackcost_modifier,
                e.noise_modifier
            ]
            .iter()
            .all(|n| n.is_finite() && *n >= 0.),
            "invalid mutation multiplier for {id}"
        );
        result.insert(id, branch);
    }
    Ok(result)
}
