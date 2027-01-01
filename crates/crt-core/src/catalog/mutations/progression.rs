//! Additional BN rules have their own fingerprint so an older campaign can
//! keep the same set of eligible oral mutations and random stream.
use super::{Catalog, Mutation};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub enum Injection {
    Mutagen { category: String, tier: u8 },
    Purifier,
}

impl Injection {
    pub(in crate::catalog) fn read(action: &Value) -> Result<Option<Self>> {
        if action == "PURIFY_IV" {
            return Ok(Some(Self::Purifier));
        }
        if action["type"] != "mutagen_iv" {
            return Ok(None);
        }
        let tier = action
            .get("tier")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or(1);
        let category = action["mutation_category"].as_str().unwrap_or("ANY");
        ensure!(
            tier > 0 && !category.is_empty(),
            "invalid IV category or tier"
        );
        Ok(Some(Self::Mutagen {
            category: category.into(),
            tier,
        }))
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct MutationCategory {
    pub id: String,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub name_context: Option<String>,
    pub threshold_muts: Vec<String>,
    pub iv_min_mutations: u8,
    pub iv_additional_mutations: u8,
    pub iv_additional_mutations_chance: u16,
    pub iv_hunger: i32,
    pub iv_thirst: i32,
    pub iv_pain: i32,
    pub iv_fatigue: i32,
    pub iv_sound: bool,
    pub iv_noise: u8,
    pub iv_morale: i16,
}
impl Default for MutationCategory {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            name_context: None,
            threshold_muts: vec![],
            iv_min_mutations: 1,
            iv_additional_mutations: 2,
            iv_additional_mutations_chance: 3,
            iv_hunger: 10,
            iv_thirst: 10,
            iv_pain: 2,
            iv_fatigue: 5,
            iv_sound: false,
            iv_noise: 0,
            iv_morale: 0,
        }
    }
}
impl MutationCategory {
    pub(in crate::catalog) fn read(text: &str) -> Result<Self> {
        let row: Value = serde_json::from_str(text)?;
        let mut def: Self = serde_json::from_value(row.clone())?;
        let name = &row["name"];
        def.name = [name, &name["str"], &name["str_sp"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or(&def.id)
            .to_owned();
        def.name_context = name["ctxt"].as_str().map(str::to_owned);
        if row.get("threshold_muts").is_none() {
            if let Some(id) = row["threshold_mut"].as_str().filter(|s| !s.is_empty()) {
                def.threshold_muts.push(id.into());
            }
        }
        ensure!(
            !def.id.is_empty()
                && def.threshold_muts.len() <= usize::from(u8::MAX)
                && def.threshold_muts.iter().all(|id| !id.is_empty())
                && def.iv_additional_mutations_chance > 0
                && def
                    .iv_min_mutations
                    .checked_add(def.iv_additional_mutations)
                    .is_some(),
            "invalid mutation category {}",
            def.id
        );
        Ok(def)
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize)]
pub struct StatModifier {
    pub add: i32,
    pub multiply: f32,
}
impl StatModifier {
    pub(crate) fn apply(self, base: u8, limit: u8) -> u8 {
        ((f32::from(base) + self.add as f32) * (1. + self.multiply)).clamp(1., f32::from(limit))
            as u8
    }
}

/// Inline permanent enchantments share BN's additive and percentage stages.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MutationModifiers {
    #[serde(skip_deserializing)]
    pub strength: StatModifier,
    #[serde(skip_deserializing)]
    pub dexterity: StatModifier,
    #[serde(skip_deserializing)]
    pub intelligence: StatModifier,
    #[serde(skip_deserializing)]
    pub perception: StatModifier,
    pub hearing_modifier: f32,
    pub cut_dmg_bonus: u16,
    pub butchering_quality: i16,
    pub hp_modifier: f32,
    pub hp_modifier_secondary: f32,
    pub hp_adjustment: i16,
    pub healing_awake: f32,
    pub healing_resting: f32,
}
impl Default for MutationModifiers {
    fn default() -> Self {
        Self {
            strength: Default::default(),
            dexterity: Default::default(),
            intelligence: Default::default(),
            perception: Default::default(),
            hearing_modifier: 1.,
            cut_dmg_bonus: 0,
            butchering_quality: 0,
            hp_modifier: 0.,
            hp_modifier_secondary: 0.,
            hp_adjustment: 0,
            healing_awake: 0.,
            healing_resting: 0.,
        }
    }
}
impl Mutation {
    pub(super) fn read_extras(&mut self, row: &Value) -> Result<()> {
        let mut e = MutationModifiers::deserialize(row)?;
        let flags = super::super::string_set(&row["flags"]).unwrap_or_default();
        let name = &row["name"];
        let label = [name, &name["str"], &name["str_sp"]]
            .into_iter()
            .find_map(Value::as_str);
        self.name = label.unwrap_or(&self.id).to_owned();
        self.name_context = name["ctxt"].as_str().map(str::to_owned);
        let desc = &row["description"];
        self.description = [desc, &desc["str"], &desc["str_sp"]]
            .into_iter()
            .find_map(Value::as_str)
            .unwrap_or("")
            .to_owned();
        self.description_context = desc["ctxt"].as_str().map(str::to_owned);
        self.player_display = row["player_display"].as_bool().unwrap_or(true);
        self.mixed_effect = row["mixed_effect"].as_bool().unwrap_or(false);
        self.reading_speed = row["reading_speed_multiplier"].as_f64().map(|n| n as f32);
        ensure!(
            self.reading_speed
                .map_or(true, |n| n.is_finite() && n >= 0.),
            "invalid reading speed"
        );
        self.natural = super::NaturalAttack::deserialize(row)?;
        self.rand_bash_min = row["rand_bash_bonus"]["min"]
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .unwrap_or_default();
        if let Some(range) = self.natural.rand_cut_bonus {
            ensure!(range.min <= range.max, "invalid natural cut damage");
        }
        self.natural.unarmed_bonus = flags.contains("UNARMED_BONUS");
        self.natural.needs_activation = flags.contains("NEED_ACTIVE_TO_MELEE");
        self.non_thresh = flags.contains("NON_THRESH");
        self.no_radiation = flags.contains("NO_RADIATION");
        self.threshold_tier = row
            .get("threshold_tier")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or(u8::from(!self.threshreq.is_empty()));
        for enchantment in row["mut_enchantments"].as_array().into_iter().flatten() {
            if enchantment.get("condition").is_some() {
                continue;
            }
            for value in enchantment["values"].as_array().into_iter().flatten() {
                let stat = match value["value"].as_str() {
                    Some("STRENGTH_PERMANENT") => &mut e.strength,
                    Some("DEXTERITY_PERMANENT") => &mut e.dexterity,
                    Some("INTELLIGENCE_PERMANENT") => &mut e.intelligence,
                    Some("PERCEPTION_PERMANENT") => &mut e.perception,
                    _ => continue,
                };
                if let Some(v) = value.get("add") {
                    stat.add = stat.add.saturating_add(serde_json::from_value(v.clone())?);
                }
                if let Some(v) = value.get("multiply") {
                    stat.multiply += serde_json::from_value::<f32>(v.clone())?;
                }
                ensure!(stat.multiply.is_finite(), "invalid mutation enchantment");
            }
        }
        ensure!(
            e.hearing_modifier >= 0.
                && [
                    e.hearing_modifier,
                    e.hp_modifier,
                    e.hp_modifier_secondary,
                    e.healing_awake,
                    e.healing_resting
                ]
                .iter()
                .all(|x| x.is_finite()),
            "invalid mutation effects"
        );
        self.modifiers = e;
        Ok(())
    }
    pub fn progression_supported(&self) -> bool {
        self.supported() || self.modifiers != MutationModifiers::default() || self.id == "NOPAIN"
    }
}
impl Catalog {
    pub(crate) fn healing_rate(&self) -> f32 {
        self.healing_rate
    }
    pub fn mutation_categories(&self) -> impl ExactSizeIterator<Item = &MutationCategory> {
        self.mutation_categories.values()
    }
    pub fn mutation_category(&self, id: &str) -> Option<&MutationCategory> {
        self.mutation_categories.get(id)
    }
    pub(crate) fn progression_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        h.record(&self.mutation_hash()?)?;
        h.record(&self.mutation_categories)?;
        h.record(&self.healing_rate)?;
        for m in self.mutations() {
            h.record(&(&m.id, m.non_thresh, m.threshold_tier, m.modifiers))?;
        }
        for d in self.item_definitions().filter(|d| d.injection.is_some()) {
            h.record(&(&d.id, &d.injection))?;
        }
        Ok(h.finish())
    }
}
