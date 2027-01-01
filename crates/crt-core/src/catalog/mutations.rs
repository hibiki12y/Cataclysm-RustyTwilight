//! Runtime subset of BN mutation branches. The character builder independently
//! checks starting points and professions, which are not used by mutagen.

mod abilities;
#[cfg(feature = "lua")]
mod perks;
pub use abilities::{MutationAction, MutationCost, MutationPower};
mod progression;
pub use progression::{Injection, MutationCategory, MutationModifiers, StatModifier};
mod traits;
pub use traits::{
    AttackDamage, BodySite, MutationAttack, MutationTraits, TraitValues, WetProtection,
};

use super::Catalog;
use anyhow::{ensure, Context, Result};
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

/// Fixed bonuses apply once per hand free of restrictive clothing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct NaturalAttack {
    pub bash_dmg_bonus: u16,
    pub cut_dmg_bonus: u16,
    pub pierce_dmg_bonus: u16,
    pub rand_cut_bonus: Option<CutRange>,
    #[serde(skip_deserializing)]
    pub unarmed_bonus: bool,
    #[serde(skip_deserializing)]
    pub needs_activation: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct CutRange {
    pub min: u16,
    pub max: u16,
}

/// BN mutation mana modifiers (`src/mutation_data.cpp:426-428`), always parsed
/// independently of `--features lua` and omitted from older mutation hashes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ManaPerks {
    pub modifier: i32,
    pub multiplier: Option<f32>,
    pub regen_multiplier: Option<f32>,
}

impl ManaPerks {
    fn read(row: &Value) -> Result<Self> {
        let modifier = row["mana_modifier"]
            .as_f64()
            .filter(|n| n.is_finite())
            .map_or(0, |n| n as i32);
        let mult = |key: &str| -> Result<Option<f32>> {
            let Some(raw) = row.get(key) else {
                return Ok(None);
            };
            let n = raw
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.)
                .context("invalid mutation mana multiplier")?;
            Ok(Some(n as f32))
        };
        Ok(Self {
            modifier,
            multiplier: mult("mana_multiplier")?,
            regen_multiplier: mult("mana_regen_multiplier")?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Mutation {
    #[serde(skip)]
    pub(crate) natural: NaturalAttack,
    // The sheet uses the minimum roll. Keep display-only data out of the
    // martial conditions fingerprint, including its non-default trait filter.
    #[serde(skip)]
    pub(crate) rand_bash_min: i32,
    // Only the revised dialogue rules fingerprint these two modifiers.
    #[serde(skip)]
    pub(crate) social: [i16; 2],
    // Mission claims fingerprint lies separately from the older supply dialogue.
    #[serde(skip)]
    pub(crate) lie: i16,
    /// `FLASH_PROTECTION`. Only the rules of bombs fingerprint it.
    #[serde(skip)]
    pub(crate) flash: Vec<super::FlashRow>,
    pub id: String,
    // Labels change no rule, so they stay out of every fingerprint.
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    #[serde(skip)]
    pub description: String,
    #[serde(skip)]
    pub description_context: Option<String>,
    /// False for a mark that only steers conversations and missions.
    #[serde(skip)]
    pub player_display: bool,
    // Older mutation fingerprints predate clothing sizing. The workshop
    // hashes the resolved body sizes only when this rule is enabled.
    #[serde(default, skip_serializing)]
    pub(crate) body_size: Option<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub category: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub types: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub prereqs: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub prereqs2: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub threshreq: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
    pub cancels: BTreeSet<String>,
    #[serde(default, deserialize_with = "super::string_set")]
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
    #[serde(default, skip_serializing)]
    pub points: i16,
    /// A mixed effect overrides the point rating in BN's mutation message.
    #[serde(skip)]
    pub mixed_effect: bool,
    #[serde(flatten)]
    pub effects: MutationEffects,
    #[serde(skip)]
    pub modifiers: MutationModifiers,
    #[serde(skip)]
    pub(crate) reading_speed: Option<f32>,
    #[serde(skip)]
    pub(crate) mana: ManaPerks,
    #[cfg(feature = "lua")]
    #[serde(skip)]
    pub(crate) perks: perks::Perks,
    #[cfg(feature = "lua")]
    #[serde(skip)]
    pub(crate) rpg_label: Option<(String, String)>,
    #[cfg(feature = "lua")]
    #[serde(skip)]
    pub(crate) selection: perks::Selected,
    #[serde(skip)]
    pub power: Option<MutationPower>,
    #[serde(skip)]
    pub(crate) limits: MutationLimits,
    /// BN `bleed_resist`: residents with it never start to bleed.
    #[serde(skip)]
    pub(crate) bleed_resist: bool,
    #[serde(skip)]
    pub non_thresh: bool,
    #[serde(skip)]
    pub(crate) no_radiation: bool,
    #[serde(skip)]
    pub(crate) food_poison_immune: bool,
    #[serde(skip)]
    pub(crate) food_parasite_immune: bool,
    #[serde(skip)]
    pub(crate) diet: super::DietTraits,
    #[serde(skip)]
    pub threshold_tier: u8,
    #[serde(skip)]
    pub traits: MutationTraits,
    /// Why `traits` could not be read. Older rules do not need them.
    #[serde(skip)]
    trait_error: Option<String>,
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
    /// Keep the two id spaces distinct even if a mod reuses the same name.
    pub(crate) fn mission_lie_modifiers(&self) -> BTreeMap<String, i16> {
        self.mutations()
            .filter(|m| m.lie != 0)
            .map(|m| (format!("mutation:{}", m.id), m.lie))
            .chain(
                self.bionics()
                    .filter(|b| b.lie != 0 && !b.flags.contains("BIONIC_TOGGLED"))
                    .map(|b| (format!("bionic:{}", b.id), b.lie)),
            )
            .collect()
    }
    pub(crate) fn mutation_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.mutations)?;
        for d in self.item_definitions().filter(|d| d.mutagen.is_some()) {
            h.record(&(&d.id, &d.mutagen))?;
        }
        Ok(h.finish())
    }
}

/// A mod can self-copy a branch, adding and removing dependencies. Apply
/// changes exactly once, before a descendant inherits the resolved sets.
fn inherit(parent: &Value, child: &mut Value) -> Result<()> {
    let mut clean = parent.clone();
    let object = clean.as_object_mut().context("invalid mutation parent")?;
    object.remove("extend");
    object.remove("delete");
    super::optional::fill_missing(&clean, child)?;
    for field in [
        "category",
        "types",
        "prereqs",
        "prereqs2",
        "threshreq",
        "cancels",
        "changes_to",
        "flags",
        "prevents",
        "allowed_items",
        "restricts_gear",
    ] {
        let add = child["extend"].get(field);
        let remove = child["delete"].get(field);
        if add.is_none() && remove.is_none() {
            continue;
        }
        let mut values = child
            .get(field)
            .map(super::string_set)
            .transpose()?
            .unwrap_or_default();
        if let Some(extra) = add {
            values.extend(super::string_set(extra)?);
        }
        if let Some(deleted) = remove {
            let exclude = super::string_set(deleted)?;
            values.retain(|v| !exclude.contains(v));
        }
        child[field] = serde_json::to_value(values)?;
    }
    Ok(())
}

pub(super) fn resolve(
    rows: BTreeMap<String, Value>,
    enchantments: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Mutation>> {
    let mut result = BTreeMap::new();
    let mut traits = traits::resolve(&rows, enchantments);
    for (id, row) in super::optional::inherit(rows, inherit)? {
        if row.get("abstract").is_some() {
            continue;
        }
        let mut branch = Mutation::deserialize(&row)?;
        branch.read_extras(&row)?;
        match traits.remove(&id).context("missing mutation traits")? {
            Ok(read) => branch.traits = read,
            Err(e) => branch.trait_error = Some(format!("{e:#}")),
        }
        for (i, key) in ["persuade", "intimidate"].into_iter().enumerate() {
            if let Some(v) = row["social_modifiers"].get(key) {
                branch.social[i] = i16::deserialize(v)?;
            }
        }
        if let Some(value) = row["social_modifiers"].get("lie") {
            branch.lie = i16::deserialize(value)?;
        }
        let food_enchantments = &row["mut_enchantments"];
        branch.flash = super::flash_rows(food_enchantments);
        branch.food_poison_immune =
            super::food::food_immunity(food_enchantments, "FOOD_POISON_IMMUNE");
        branch.food_parasite_immune =
            super::food::food_immunity(food_enchantments, "FOOD_PARASITE_IMMUNE");
        branch.diet = super::DietTraits::read(food_enchantments);
        branch.bleed_resist = row["bleed_resist"].as_u64().unwrap_or(0) > 0;
        branch.mana = ManaPerks::read(&row)?;
        #[cfg(feature = "lua")]
        {
            branch.perks = perks::Perks::read(&row)?;
            if id.starts_with("RPG_TRAIT_") {
                branch.selection = perks::Selected::read(&row)?;
                branch.rpg_label = row["name"]
                    .as_str()
                    .zip(row["description"].as_str())
                    .map(|(name, desc)| (name.to_owned(), desc.to_owned()));
            }
        }
        branch.power = MutationPower::read(&row, enchantments)?;
        branch.limits = serde_json::from_value(row)?;
        branch.limits.restricts_gear = branch
            .limits
            .restricts_gear
            .into_iter()
            .map(|part| part.to_ascii_lowercase())
            .collect();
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

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct MutationLimits {
    #[serde(deserialize_with = "super::string_set")]
    pub prevents: BTreeSet<String>,
    #[serde(deserialize_with = "super::string_set")]
    pub restricts_gear: BTreeSet<String>,
    #[serde(deserialize_with = "super::string_set")]
    pub allowed_items: BTreeSet<String>,
    pub allowed_items_only: bool,
    pub allow_soft_gear: bool,
}

impl Catalog {
    pub(crate) fn purification_hash(&self) -> Result<u64> {
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&self.mutation_power_hash()?)?;
        for branch in self.mutations() {
            hash.record(&(&branch.id, &branch.limits))?;
        }
        for def in self.item_definitions() {
            if def.smart_shot.is_some() || def.id == "syringe" {
                hash.record(&(def, def.smart_shot))?;
            }
        }
        Ok(hash.finish())
    }
}

#[cfg(test)]
mod claim_tests {
    use super::*;
    use serde_json::json;

    fn floor() -> Value {
        json!({"type":"terrain","id":"floor","name":"floor","symbol":".","move_cost":2})
    }

    /// Reuse an id in both tables to check that their independent bonuses
    /// survive inheritance without changing a pre-claim save's fingerprints.
    #[test]
    fn mission_lie_rules_are_isolated_from_older_catalogs() {
        let load = |trait_bonus: i16, implant_bonus: i16| {
            Catalog::from_json(&json!([
                floor(),
                {"type":"mutation","abstract":"parent","social_modifiers":{"lie":trait_bonus, "persuade":7}},
                {"type":"mutation","id":"shared","copy-from":"parent"},
                {"type":"bionic","id":"shared","bio_enchantments":[
                    {"values":[{"value":"LIE","add":implant_bonus},{"value":"INTIMIDATE","add":3}]},
                    {"values":[{"value":"LIE","add":5}]},
                    {"conditions":["ACTIVE"],"values":[{"value":"LIE","add":90}]}
                ]},
                {"type":"bionic","id":"switched","flags":["BIONIC_TOGGLED"],
                 "bio_enchantments":[{"values":[{"value":"LIE","add":99}]}]}
            ]).to_string()).unwrap()
        };
        let data = load(-20, 15);
        assert_eq!(
            data.mission_lie_modifiers(),
            BTreeMap::from([
                ("mutation:shared".to_string(), -20),
                ("bionic:shared".to_string(), 20)
            ])
        );
        assert_eq!(data.mutation("shared").unwrap().social, [7, 0]);
        assert_eq!(data.bionic("shared").unwrap().social, [0, 3]);
        let neutral = load(0, -5);
        assert!(neutral.mission_lie_modifiers().is_empty());
        assert_eq!(
            data.mutation_hash().unwrap(),
            neutral.mutation_hash().unwrap()
        );
        assert_eq!(data.bionic_hash().unwrap(), neutral.bionic_hash().unwrap());
    }

    /// Reject strings, fractional bonuses and values that would wrap an
    /// individual modifier or the sum of two enchantments before a trial.
    #[test]
    fn invalid_mission_lie_modifiers_are_rejected() {
        let load = |entry| Catalog::from_json(&json!([floor(), entry]).to_string());
        assert!(
            load(json!({"type":"mutation","id":"valid","social_modifiers":{"lie":40}})).is_ok()
        );
        assert!(
            load(json!({"type":"bionic","id":"valid","bio_enchantments":[
                {"values":[{"value":"LIE","add":32767},{"value":"LIE","add":0}]}
            ]}))
            .is_ok()
        );
        for bonus in [json!("40"), json!(1.5), json!(32768), json!(-32769)] {
            let branch = json!({"type":"mutation","id":"bad","social_modifiers":{"lie":bonus}});
            let implant = json!({"type":"bionic","id":"bad","bio_enchantments":[
                {"values":[{"value":"LIE","add":bonus}]}
            ]});
            for row in [branch, implant] {
                assert!(load(row.clone()).is_err(), "{row}");
            }
        }
        let overflow = json!({"type":"bionic","id":"bad","bio_enchantments":[
            {"values":[{"value":"LIE","add":32767},{"value":"LIE","add":1}]}
        ]});
        assert!(load(overflow).is_err());
    }
}
