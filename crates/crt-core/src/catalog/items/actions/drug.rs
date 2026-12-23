//! Parameters of `consume_drug_iuse` (iuse_actor.cpp). Parsing only.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;

use super::{field, required, text, turns};

/// BN `effect_data`: one effect that an action gives.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EffectDose {
    pub id: String,
    /// BN turns, which are seconds.
    pub seconds: i64,
    pub permanent: bool,
    /// None is the whole body (`NUM_BP`), also for a token that BN does not know.
    pub part: Option<String>,
}

const PARTS: [&str; 12] = [
    "torso", "head", "eyes", "mouth", "arm_l", "arm_r", "hand_l", "hand_r", "leg_l", "leg_r",
    "foot_l", "foot_r",
];

impl EffectDose {
    pub(crate) fn read(value: &Value) -> Result<Self> {
        let part = field::<String>(value, "bp")?.unwrap_or_default();
        Ok(Self {
            id: required(value, "id")?,
            seconds: value.get("duration").map_or(Ok(0), turns)?,
            permanent: field(value, "permanent")?.unwrap_or(false),
            // BN accepts the legacy ids in upper or lower case, not mixed.
            part: PARTS
                .into_iter()
                .find(|&p| part == p || part == p.to_ascii_uppercase())
                .map(str::to_owned),
        })
    }
}

/// The numbers are BN's own. A later rule decides what they mean.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DrugUse {
    /// `%s` stands for the item.
    #[serde(skip)]
    pub message: Option<String>,
    pub charges_needed: BTreeMap<String, i32>,
    /// -1 asks for the tool without a charge count.
    pub tools_needed: BTreeMap<String, i32>,
    pub effects: Vec<EffectDose>,
    pub stats: BTreeMap<String, i32>,
    pub fields: BTreeMap<String, i32>,
    pub moves: i32,
    pub fake_item: Option<String>,
    pub lit_item: Option<String>,
    pub used_up_item: Option<String>,
    pub smoking_minutes: i32,
    pub tolerance_factor: f32,
    pub lightweight_factor: f32,
    pub tolerance_applies: bool,
    pub too_much_minutes: f32,
    /// Pairs of effect and addiction.
    pub too_much: Vec<(String, String)>,
    /// The range of each vitamin.
    pub vitamins: BTreeMap<String, (i32, i32)>,
    // BN draws random numbers for these two thoughts. A rule that keeps the
    // draws must remove the `skip` before it opens.
    #[serde(skip)]
    pub weed_thoughts: bool,
    #[serde(skip)]
    pub snippets: Option<String>,
    pub snippet_chance: i32,
}

// The floats come from JSON and are never NaN.
impl Eq for DrugUse {}

impl DrugUse {
    pub(super) fn read(value: &Value) -> Result<Self> {
        let id = |key| -> Result<Option<String>> {
            Ok(field::<String>(value, key)?.filter(|id| !id.is_empty() && id != "null"))
        };
        let list = |key| -> Result<Vec<Value>> { Ok(field(value, key)?.unwrap_or_default()) };
        let mut too_much = Vec::new();
        for row in list("addiction_type_too_much")? {
            let row: Vec<String> = serde_json::from_value(row)?;
            if let [effect, addiction, ..] = &row[..] {
                too_much.push((effect.clone(), addiction.clone()));
            }
        }
        let mut vitamins = BTreeMap::new();
        for row in list("vitamins")? {
            let number = |i: usize| {
                let n = row[i].as_i64().and_then(|n| i32::try_from(n).ok());
                n.context("invalid vitamins")
            };
            let id = row[0].as_str().context("invalid vitamins")?;
            let low = number(1)?;
            let high = if row.get(2).is_some() {
                number(2)?
            } else {
                low
            };
            // The first row of a vitamin wins.
            vitamins.entry(id.to_owned()).or_insert((low, high));
        }
        Ok(Self {
            message: text(value, "activation_message"),
            charges_needed: field(value, "charges_needed")?.unwrap_or_default(),
            tools_needed: field(value, "tools_needed")?.unwrap_or_default(),
            effects: list("effects")?
                .iter()
                .map(EffectDose::read)
                .collect::<Result<_>>()?,
            stats: field(value, "stat_adjustments")?.unwrap_or_default(),
            fields: field(value, "fields_produced")?.unwrap_or_default(),
            moves: field(value, "moves")?.unwrap_or(100),
            fake_item: id("fake_item")?,
            lit_item: id("lit_item")?,
            used_up_item: id("used_up_item")?,
            smoking_minutes: field(value, "smoking_duration")?.unwrap_or(0),
            tolerance_factor: field(value, "tolerance_mod")?.unwrap_or(1.2),
            lightweight_factor: field(value, "lightweight_mod")?.unwrap_or(0.8),
            tolerance_applies: field(value, "tolerance_lightweight_effected")?.unwrap_or(true),
            too_much_minutes: field(value, "too_much_threshold")?.unwrap_or(10.),
            too_much,
            vitamins,
            weed_thoughts: field(value, "do_weed_msg")?.unwrap_or(false),
            snippets: id("snippet_category")?,
            snippet_chance: field(value, "snippet_chance")?.unwrap_or(5),
        })
    }
}
