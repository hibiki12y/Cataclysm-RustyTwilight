use super::Requirements;
use crate::{
    catalog::{duration, optional},
    Catalog, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Levels = BTreeMap<String, u8>;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Recipe {
    pub id: String,
    pub result: String,
    pub category: String,
    pub subcategory: String,
    pub time_moves: u32,
    pub batch_time_factors: Option<[u16; 2]>,
    pub charges: Option<u32>,
    pub result_mult: u32,
    pub contained: bool,
    pub container: Option<String>,
    pub byproducts: BTreeMap<String, u32>,
    pub flags: BTreeSet<String>,
    /// Flags that the result does not take over from its ingredients. Left
    /// out of the rule hashes, which released jobs keep.
    #[serde(skip_serializing)]
    pub delete_flags: BTreeSet<String>,
    pub skill_used: Option<String>,
    pub difficulty: u8,
    pub required_skills: Levels,
    pub autolearn: Option<Levels>,
    pub book_learn: BTreeMap<String, i16>,
    pub never_learn: bool,
    pub requirements: Requirements,
    /// Levels that taking the product apart asks for to teach the recipe.
    /// Not serialized: saves hold fingerprints of the serialized recipe.
    #[serde(skip)]
    pub decomp_learn: Levels,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Raw {
    result: String,
    category: String,
    subcategory: String,
    time: Option<Value>,
    batch_time_factors: Option<[u16; 2]>,
    charges: Option<u32>,
    result_mult: Option<u32>,
    contained: bool,
    container: Option<String>,
    byproducts: Vec<Vec<Value>>,
    flags: BTreeSet<String>,
    delete_flags: BTreeSet<String>,
    skill_used: Option<String>,
    difficulty: u8,
    skills_required: Vec<Value>,
    autolearn: Option<Value>,
    book_learn: Vec<Vec<Value>>,
    never_learn: bool,
    decomp_learn: Option<Value>,
}

fn ident(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|id| !id.is_empty())
        .context("expected an id")
}

pub(super) fn id(row: &Value) -> Result<String> {
    if let Some(name) = row.get("abstract") {
        ensure!(row.get("id_suffix").is_none(), "suffix on abstract recipe");
        return Ok(ident(name)?.to_owned());
    }
    let result = ident(&row["result"])?;
    match row.get("id_suffix") {
        Some(value) => Ok(format!("{result}_{}", ident(value)?)),
        None => Ok(result.to_owned()),
    }
}

pub(super) fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    // recipe::load always replaces inline groups, even if the child has
    // none. Named external requirements in using are inherited as usual.
    let mut parent = parent.clone();
    for field in ["tools", "qualities", "components", "id_suffix"] {
        parent.as_object_mut().expect("recipe").remove(field);
    }
    // BN copies the resolved map, so an integer keeps the skill of the parent.
    if let (Some(skill), Some(level)) = (
        parent["skill_used"].as_str().map(str::to_owned),
        parent["decomp_learn"].as_u64(),
    ) {
        parent["decomp_learn"] = serde_json::json!([[skill, level]]);
    }
    optional::fill_missing(&parent, child)
}

fn levels(values: Vec<Value>) -> Result<Levels> {
    let pairs: Vec<(String, u8)> = if values.first().is_some_and(Value::is_string) {
        vec![serde_json::from_value(Value::Array(values))?]
    } else {
        serde_json::from_value(Value::Array(values))?
    };
    ensure!(
        pairs.iter().all(|(k, v)| !k.is_empty() && *v <= 10),
        "invalid required skill"
    );
    Ok(pairs.into_iter().collect())
}

pub(super) fn moves(value: &Value) -> Result<u32> {
    if let Some(moves) = value.as_u64() {
        return u32::try_from(moves).context("time out of range");
    }
    duration(value)
        .and_then(|s| u32::try_from(s).ok())
        .and_then(|s| s.checked_mul(MOVES_PER_TURN))
        .context("invalid recipe duration")
}

impl Recipe {
    pub(super) fn read(id: String, row: Value, requirements: Requirements) -> Result<Self> {
        let r: Raw = serde_json::from_value(row)?;
        ensure!(
            r.difficulty <= 10 && (r.difficulty == 0 || r.skill_used.is_some()),
            "invalid recipe difficulty"
        );
        let required_skills = levels(r.skills_required)?;
        let autolearn = match r.autolearn {
            Some(Value::Bool(false)) | None => None,
            value => {
                let mut needed = match value {
                    Some(Value::Bool(true)) => Levels::new(),
                    Some(Value::Array(a)) => levels(a)?,
                    _ => anyhow::bail!("invalid autolearn value"),
                };
                if needed.is_empty() {
                    needed = required_skills.clone();
                    if let Some(skill) = &r.skill_used {
                        needed.insert(skill.clone(), r.difficulty);
                    }
                }
                Some(needed)
            }
        };
        let mut book_learn = BTreeMap::new();
        for pair in r.book_learn {
            let name = ident(pair.first().context("missing book id")?)?;
            let level: i16 = pair
                .get(1)
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or(-1);
            ensure!(
                level <= 10 && (level <= 0 || r.skill_used.is_some()),
                "invalid book level"
            );
            book_learn.entry(name.to_owned()).or_insert(level);
        }
        let decomp_learn = match r.decomp_learn {
            None => Levels::new(),
            Some(Value::Array(pairs)) => levels(pairs)?,
            Some(level) => {
                let skill = r
                    .skill_used
                    .clone()
                    .context("decomp_learn without skill_used")?;
                levels(vec![Value::String(skill), level])?
            }
        };
        let mut byproducts = BTreeMap::<String, u32>::new();
        for pair in r.byproducts {
            let name = ident(pair.first().context("missing byproduct id")?)?;
            let count = pair
                .get(1)
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()?
                .unwrap_or(1);
            ensure!(count > 0, "empty byproduct");
            let n = byproducts.entry(name.to_owned()).or_default();
            *n = n.checked_add(count).context("byproduct overflow")?;
        }
        let result_mult = r.result_mult.unwrap_or(1);
        ensure!(
            result_mult > 0 && r.charges != Some(0) && (r.charges.is_none() || result_mult == 1),
            "invalid recipe output"
        );
        if let Some([percent, size]) = r.batch_time_factors {
            ensure!(percent <= 100 && size > 0, "invalid batch scaling");
        }
        Ok(Self {
            id,
            result: r.result,
            category: r.category,
            subcategory: r.subcategory,
            time_moves: r.time.as_ref().map(moves).transpose()?.unwrap_or_default(),
            batch_time_factors: r.batch_time_factors,
            charges: r.charges,
            result_mult,
            contained: r.contained || r.container.is_some(),
            container: r.container,
            byproducts,
            flags: r.flags,
            delete_flags: r.delete_flags,
            skill_used: r.skill_used,
            difficulty: r.difficulty,
            required_skills,
            autolearn,
            book_learn,
            never_learn: r.never_learn,
            requirements,
            decomp_learn,
        })
    }

    pub fn can_learn(&self, skills: &Levels) -> bool {
        let meets = |id: &str, n: u8| skills.get(id).copied().unwrap_or_default() >= n;
        !self.never_learn
            && !self.flags.contains("SECRET")
            && self
                .skill_used
                .as_ref()
                .map_or(true, |id| meets(id, self.difficulty))
            && self.required_skills.iter().all(|(id, &n)| meets(id, n))
    }

    /// Whether the current levels have taught the recipe on their own.
    pub fn grown_into(&self, level: impl Fn(&str) -> u8) -> bool {
        !self.never_learn
            && self
                .autolearn
                .as_ref()
                .is_some_and(|needed| needed.iter().all(|(id, &n)| level(id) >= n))
    }

    /// Raw fabrication moves at normal speed without assistants. The BN
    /// accumulator rounds to float after each double-precision addition.
    pub fn batch_time(&self, batch: u16) -> Result<u32> {
        ensure!(batch > 0, "empty crafting batch");
        let single = self.time_moves as f32;
        let Some([percent, size]) = self.batch_time_factors.filter(|v| v[0] > 0) else {
            return (single as u32)
                .checked_mul(u32::from(batch))
                .context("craft time overflow");
        };
        let mut total = 0f32;
        let scale = f64::from(size) / 6.;
        let discount = f64::from(percent) / 100.;
        for i in 0..batch {
            let logistic = 2. / (1. + (-f64::from(i) / scale).exp()) - 1.;
            total = (f64::from(total) + f64::from(single) * (1. - discount * logistic)) as f32;
        }
        ensure!(
            f64::from(total) <= f64::from(u32::MAX),
            "craft time overflow"
        );
        Ok(total.max(single) as u32)
    }

    /// BN's recipe::makes_amount displays one for a discrete item with no
    /// initial charges, even when a recipe produces several copies.
    pub fn makes_amount(&self, data: &Catalog) -> Result<u32> {
        let def = data
            .item_definition(&self.result)
            .with_context(|| format!("unknown output {}", self.result))?;
        let charges = self
            .charges
            .unwrap_or_else(|| u32::from(def.default_charges).max(def.tool_initial));
        if charges == 0 {
            return Ok(1);
        }
        charges
            .checked_mul(self.result_mult)
            .context("output overflow")
    }

    pub fn disassembly_batch_size(&self, def: &crate::ItemDefinition) -> u32 {
        if def.count_by_charges {
            self.charges.unwrap_or(u32::from(def.default_charges))
        } else {
            1
        }
    }

    /// Number of charges for stackable products, physical copies otherwise.
    pub fn output(&self, data: &Catalog, batch: u16) -> Result<u32> {
        ensure!(batch > 0, "empty crafting batch");
        let def = data
            .item_definition(&self.result)
            .with_context(|| format!("unknown output {}", self.result))?;
        ensure!(
            self.charges.is_none() || def.count_by_charges,
            "charges on discrete product"
        );
        self.charges
            .unwrap_or(u32::from(def.default_charges.max(1)))
            .checked_mul(self.result_mult)
            .and_then(|n| n.checked_mul(u32::from(batch)))
            .context("output overflow")
    }
}
