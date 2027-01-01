//! Armor, attacks, senses, diet and handicraft of a mutation. No existing fingerprint
//! covers them: a rule that starts to use a field adds it to its own.
//! A bad value does not stop an older campaign from loading. The new rule
//! calls [`Catalog::check_mutation_traits`] when it is enabled.
use super::super::{string_set, Catalog, DamageType};
use anyhow::{bail, ensure, Context, Result};
use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The twelve human body parts. Unlike the hit table in `BodyPart`,
/// hands, feet and mouth have their own values here.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BodySite {
    Torso,
    Head,
    Eyes,
    Mouth,
    ArmL,
    ArmR,
    HandL,
    HandR,
    LegL,
    LegR,
    FootL,
    FootR,
}

impl BodySite {
    pub const ALL: [Self; 12] = [
        Self::Torso,
        Self::Head,
        Self::Eyes,
        Self::Mouth,
        Self::ArmL,
        Self::ArmR,
        Self::HandL,
        Self::HandR,
        Self::LegL,
        Self::LegR,
        Self::FootL,
        Self::FootR,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Torso => "torso",
            Self::Head => "head",
            Self::Eyes => "eyes",
            Self::Mouth => "mouth",
            Self::ArmL => "arm_l",
            Self::ArmR => "arm_r",
            Self::HandL => "hand_l",
            Self::HandR => "hand_r",
            Self::LegL => "leg_l",
            Self::LegR => "leg_r",
            Self::FootL => "foot_l",
            Self::FootR => "foot_r",
        }
    }

    /// Older records write the ids in capitals.
    fn read(id: &str) -> Result<Self> {
        serde_json::from_value(id.to_ascii_lowercase().into())
            .with_context(|| format!("unknown body part {id}"))
    }
}

impl From<crate::BodyPart> for BodySite {
    fn from(part: crate::BodyPart) -> Self {
        use crate::BodyPart::*;
        match part {
            Torso => Self::Torso,
            Head => Self::Head,
            Eyes => Self::Eyes,
            ArmL => Self::ArmL,
            ArmR => Self::ArmR,
            LegL => Self::LegL,
            LegR => Self::LegR,
        }
    }
}

/// How much water on a body part is not felt, is felt without a morale
/// change, or is pleasant.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct WetProtection {
    pub ignored: i32,
    pub neutral: i32,
    pub good: i32,
}

/// One damage type of a natural attack. Amounts can be negative or fractional.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct AttackDamage {
    #[serde(rename = "damage_type")]
    pub kind: DamageType,
    #[serde(default)]
    pub amount: f32,
    #[serde(default, rename = "armor_penetration")]
    pub penetration: f32,
    #[serde(default = "one")]
    pub armor_multiplier: f32,
    #[serde(default = "one")]
    pub damage_multiplier: f32,
}

/// An extra strike beside a melee attack.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct MutationAttack {
    #[serde(rename = "attack_text_u")]
    pub player_text: String,
    #[serde(rename = "attack_text_npc")]
    pub npc_text: String,
    /// The attacker needs all of these mutations.
    #[serde(
        default,
        rename = "required_mutations",
        deserialize_with = "string_set"
    )]
    pub required: BTreeSet<String>,
    /// Any of these mutations prevents the attack.
    #[serde(default, rename = "blocker_mutations", deserialize_with = "string_set")]
    pub blockers: BTreeSet<String>,
    /// This body part must be uncovered.
    #[serde(default, rename = "body_part", deserialize_with = "optional_site")]
    pub site: Option<BodySite>,
    /// Dexterity plus unarmed skill is rolled against this number.
    pub chance: u32,
    #[serde(default, rename = "base_damage", deserialize_with = "damage")]
    pub base: Vec<AttackDamage>,
    /// Multiplied by strength and added to the base damage.
    #[serde(default, rename = "strength_damage", deserialize_with = "damage")]
    pub per_strength: Vec<AttackDamage>,
    /// The damage depends on the mutation and is not in the data.
    #[serde(default, rename = "hardcoded_effect")]
    pub hardcoded: bool,
}

/// Plain numbers. A copy can also scale them (`proportional`) or add to
/// them (`relative`).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TraitValues {
    pub ugliness: i32,
    /// How easily others notice the mutation.
    pub visibility: i32,
    /// Change of the calorie limit: 1.0 doubles it and -0.5 halves it.
    pub kcal_scale: f32,
    /// Extra warmth while asleep, in legacy units of 2 mC.
    pub bodytemp_sleep: i32,
    /// Change of the recovery from fatigue while asleep.
    pub fatigue_regen_modifier: f32,
    pub temperature_speed_modifier: f32,
    pub weakness_to_water: i32,
    pub healthy_rate: f32,
    pub skill_rust_multiplier: f32,
    pub scent_modifier: f32,
    pub overmap_sight: f32,
    pub overmap_multiplier: f32,
    pub local_detail_sight: f32,
    pub crafting_speed_modifier: f32,
    /// Added to the healing speed of a broken limb without a splint.
    pub mending_modifier: f32,
    /// Sum of the `PAIN_GAIN` multipliers: 0.25 gives a quarter more pain.
    pub pain_gain: f32,
}

impl Default for TraitValues {
    fn default() -> Self {
        Self {
            ugliness: 0,
            visibility: 0,
            kcal_scale: 0.,
            bodytemp_sleep: 0,
            fatigue_regen_modifier: 0.,
            temperature_speed_modifier: 0.,
            weakness_to_water: 0,
            healthy_rate: 1.,
            skill_rust_multiplier: 1.,
            scent_modifier: 1.,
            overmap_sight: 0.,
            overmap_multiplier: 1.,
            local_detail_sight: 0.,
            crafting_speed_modifier: 1.,
            mending_modifier: 0.,
            pain_gain: 0.,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MutationTraits {
    pub values: TraitValues,
    /// Flat resistance. A damage type that is absent has none.
    pub armor: BTreeMap<BodySite, BTreeMap<DamageType, f32>>,
    pub attacks: Vec<MutationAttack>,
    pub encumbrance_always: BTreeMap<BodySite, i32>,
    /// Applies while the part is covered by something that does not fit.
    pub encumbrance_covered: BTreeMap<BodySite, i32>,
    pub wet_protection: BTreeMap<BodySite, WetProtection>,
    /// Lower and upper change of body temperature in legacy units of 2 mC.
    pub bodytemp_modifiers: [i32; 2],
    /// Strength at which the scent settles, 500 without one. The strongest wins.
    pub scent_intensity: Option<i32>,
    /// Added to that strength.
    pub scent_mask: Option<i32>,
    pub scent_type: Option<String>,
    /// Turns added to the time in which one unit of the vitamin is used.
    pub vitamin_rates: BTreeMap<String, i32>,
    /// Factor for each vitamin by food material. `all` means any food.
    pub vitamins_absorb_multi: BTreeMap<String, BTreeMap<String, f64>>,
    /// Allowed food materials. Empty means no limit.
    pub can_only_eat: BTreeSet<String>,
    pub can_only_heal_with: BTreeSet<String>,
    pub can_heal_with: BTreeSet<String>,
    /// Body parts where mutations forbid installing bionics (`no_cbm_on_bp`).
    pub no_cbm_on_bp: BTreeSet<String>,
    /// Kinds of `enchantment_vision` that work all the time, such as INFRARED.
    pub special_vision: BTreeSet<String>,
    /// Fake spells from mutation `enchantments` / `mut_enchantments` (`#354`).
    #[serde(skip)]
    pub(crate) hit_you: Vec<crate::catalog::enchantments::HitSpell>,
    #[serde(skip)]
    pub(crate) hit_me: Vec<crate::catalog::enchantments::HitSpell>,
    /// Fake tool items granted by mutation `enchantments` / `mut_enchantments`
    /// (`BN get_enchantment_fake_items`, e.g. `fake_arcana_curved_claws`, `fake_burrowing`).
    #[serde(skip)]
    pub(crate) fake_items: BTreeSet<String>,
    pub flags: BTreeSet<String>,
    /// Dice added to the success roll of recipes for this skill.
    pub craft_skill_bonus: BTreeMap<String, i16>,
}

fn one() -> f32 {
    1.
}

fn optional_site<'de, D: Deserializer<'de>>(de: D) -> Result<Option<BodySite>, D::Error> {
    let id = String::deserialize(de)?;
    BodySite::read(&id)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// One unit, a list of units, or an object with the list in `values`.
fn damage<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<AttackDamage>, D::Error> {
    let mut value = Value::deserialize(de)?;
    if let Some(list) = value.get_mut("values") {
        value = list.take();
    }
    if value.is_object() {
        value = json!([value]);
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

fn parse<T: DeserializeOwned>(value: &Value, key: &str) -> Result<T> {
    serde_json::from_value(value.clone()).with_context(|| format!("invalid {key}"))
}

fn list<'a>(row: &'a Value, key: &str) -> Result<&'a [Value]> {
    row.get(key).map_or(Ok(&[]), |v| {
        v.as_array()
            .map(Vec::as_slice)
            .with_context(|| format!("{key} must be a list"))
    })
}

fn site_values(row: &Value, key: &str, out: &mut BTreeMap<BodySite, i32>) -> Result<()> {
    for pair in list(row, key)? {
        let (site, value): (String, i32) = parse(pair, key)?;
        out.insert(BodySite::read(&site)?, value);
    }
    Ok(())
}

/// A specific type comes before its group and the group before `all`.
fn resistances(layer: &Value) -> Result<BTreeMap<DamageType, f32>> {
    use DamageType::*;
    let mut result = BTreeMap::new();
    for kind in DamageType::ALL {
        let (id, group) = match kind {
            True => continue,
            Psi => ("psi", "non_physical"),
            Bash | Cut | Stab | Bullet => (kind.id(), "physical"),
            _ => (kind.id(), "non_physical"),
        };
        if let Some(value) = [id, group, "all"]
            .into_iter()
            .find_map(|key| layer.get(key))
        {
            let amount: f32 = parse(value, "armor")?;
            ensure!(amount.is_finite(), "invalid armor");
            if amount != 0. {
                result.insert(kind, amount);
            }
        }
    }
    Ok(result)
}

/// Sight granted without a condition. Sight that needs, for example, an
/// active mutation is not a passive property and is left out.
fn passive_vision(enchantment: &Value) -> Result<BTreeSet<String>> {
    let conditions = ["has", "condition"]
        .into_iter()
        .filter_map(|key| enchantment.get(key))
        .chain(list(enchantment, "conditions")?);
    if conditions.into_iter().any(|c| c != "ALWAYS") {
        return Ok(BTreeSet::new());
    }
    enchantment
        .get("special_vision")
        .map_or(Ok(BTreeSet::new()), |v| parse_set(v, "special_vision"))
}

fn pain_gain(enchantment: &Value) -> f32 {
    let values = enchantment["values"].as_array().into_iter().flatten();
    values
        .filter(|v| v["value"] == "PAIN_GAIN")
        .filter_map(|v| v["multiply"].as_f64())
        .sum::<f64>() as f32
}

fn parse_set(value: &Value, key: &str) -> Result<BTreeSet<String>> {
    string_set(value).with_context(|| format!("invalid {key}"))
}

impl TraitValues {
    fn apply(&mut self, row: &Value) -> Result<()> {
        let mut values = serde_json::to_value(*self)?;
        for (key, value) in values.as_object_mut().expect("struct") {
            if let Some(new) = row.get(key) {
                *value = new.clone();
            } else if let Some(scale) = row["proportional"].get(key) {
                let scale = scale
                    .as_f64()
                    .filter(|n| *n > 0. && *n != 1.)
                    .with_context(|| format!("invalid proportional {key}"))?;
                let product = value.as_f64().unwrap_or_default() * scale;
                *value = if value.is_i64() {
                    json!(product as i64)
                } else {
                    json!(product)
                };
            } else if let Some(change) = row["relative"].get(key) {
                *value = if let Some(old) = value.as_i64() {
                    json!(old + i64::from(parse::<i32>(change, key)?))
                } else {
                    let change: f32 = parse(change, key)?;
                    json!(value.as_f64().unwrap_or_default() + f64::from(change))
                };
            }
        }
        *self = serde_json::from_value(values).context("invalid mutation value")?;
        ensure!(
            [
                self.kcal_scale,
                self.fatigue_regen_modifier,
                self.temperature_speed_modifier,
                self.healthy_rate,
                self.skill_rust_multiplier,
                self.scent_modifier,
                self.overmap_sight,
                self.overmap_multiplier,
                self.local_detail_sight,
                self.crafting_speed_modifier,
            ]
            .iter()
            .all(|n| n.is_finite())
                && self.crafting_speed_modifier >= 0.,
            "invalid mutation value"
        );
        Ok(())
    }
}

impl MutationAttack {
    fn check(&self) -> Result<()> {
        ensure!(
            !self.player_text.is_empty() && !self.npc_text.is_empty(),
            "attack without a message"
        );
        ensure!(self.chance > 0, "attack without a chance");
        let units = || self.base.iter().chain(&self.per_strength);
        ensure!(
            self.hardcoded == (units().count() == 0),
            "attack needs either damage or a hardcoded effect"
        );
        ensure!(
            units()
                .flat_map(|u| [
                    u.amount,
                    u.penetration,
                    u.armor_multiplier,
                    u.damage_multiplier
                ])
                .all(f32::is_finite),
            "invalid attack damage"
        );
        Ok(())
    }
}

/// A mutation while its ancestors and then its own record are applied.
/// Copies replace the named enchantments but keep the inline ones.
#[derive(Clone, Default)]
struct Draft {
    traits: MutationTraits,
    enchantments: BTreeSet<String>,
    inline_vision: BTreeSet<String>,
    inline_pain: f32,
    inline_hit_you: Vec<crate::catalog::enchantments::HitSpell>,
    inline_hit_me: Vec<crate::catalog::enchantments::HitSpell>,
    inline_fake_items: BTreeSet<String>,
}

impl Draft {
    /// Fields by body part, material or vitamin replace only the entries
    /// that a copy names, and attacks are added to the inherited ones.
    fn apply(mut self, row: &Value, known: &BTreeMap<String, Value>) -> Result<Self> {
        let t = &mut self.traits;
        t.values.apply(row)?;
        for layer in list(row, "armor")? {
            let parts = parse_set(&layer["parts"], "armor parts")?;
            let resistance = resistances(layer)?;
            for part in parts {
                if part == "ALL" {
                    t.armor
                        .extend(BodySite::ALL.map(|site| (site, resistance.clone())));
                } else {
                    t.armor.insert(BodySite::read(&part)?, resistance.clone());
                }
            }
        }
        let attacks = match row.get("attacks") {
            Some(single) if single.is_object() => std::slice::from_ref(single),
            _ => list(row, "attacks")?,
        };
        for attack in attacks {
            let attack: MutationAttack = parse(attack, "attacks")?;
            attack.check()?;
            t.attacks.push(attack);
        }
        site_values(row, "encumbrance_always", &mut t.encumbrance_always)?;
        site_values(row, "encumbrance_covered", &mut t.encumbrance_covered)?;
        for wet in list(row, "wet_protection")? {
            let site = BodySite::read(wet["part"].as_str().context("wet_protection part")?)?;
            t.wet_protection.insert(site, parse(wet, "wet_protection")?);
        }
        if let Some(range) = row.get("bodytemp_modifiers") {
            let [low, high] = parse(range, "bodytemp_modifiers")?;
            ensure!(low <= high, "bodytemp_modifiers in the wrong order");
            t.bodytemp_modifiers = [low, high];
        }
        for (slot, key) in [
            (&mut t.scent_intensity, "scent_intensity"),
            (&mut t.scent_mask, "scent_mask"),
        ] {
            if let Some(value) = row.get(key) {
                *slot = Some(parse(value, key)?);
            }
        }
        if let Some(kind) = row.get("scent_type") {
            t.scent_type = Some(parse(kind, "scent_type")?);
        }
        for pair in list(row, "vitamin_rates")? {
            let (vitamin, turns) = parse(pair, "vitamin_rates")?;
            t.vitamin_rates.insert(vitamin, turns);
        }
        for pair in list(row, "craft_skill_bonus")? {
            let (skill, dice) = parse(pair, "craft_skill_bonus")?;
            // BN keeps the inherited number of a skill that a copy repeats.
            t.craft_skill_bonus.entry(skill).or_insert(dice);
        }
        for pair in list(row, "vitamins_absorb_multi")? {
            let (material, factors): (_, Vec<(String, f64)>) =
                parse(pair, "vitamins_absorb_multi")?;
            t.vitamins_absorb_multi
                .insert(material, factors.into_iter().collect());
        }
        for (slot, key) in [
            (&mut t.can_only_eat, "can_only_eat"),
            (&mut t.can_only_heal_with, "can_only_heal_with"),
            (&mut t.can_heal_with, "can_heal_with"),
            (&mut t.no_cbm_on_bp, "no_cbm_on_bp"),
            (&mut self.enchantments, "enchantments"),
        ] {
            if let Some(value) = row.get(key) {
                *slot = parse_set(value, key)?;
            }
        }
        if let Some(flags) = row.get("flags") {
            t.flags = parse_set(flags, "flags")?;
        } else {
            if let Some(added) = row["extend"].get("flags") {
                t.flags.extend(parse_set(added, "flags")?);
            }
            if let Some(removed) = row["delete"].get("flags") {
                for flag in parse_set(removed, "flags")? {
                    t.flags.remove(&flag);
                }
            }
        }
        for enchantment in list(row, "mut_enchantments")? {
            let named = enchantment["id"].as_str().filter(|id| !id.is_empty());
            if let Some(source) = named.map_or(Some(enchantment), |id| known.get(id)) {
                self.inline_vision.extend(passive_vision(source)?);
                self.inline_pain += pain_gain(source);
                self.inline_hit_you
                    .extend(crate::catalog::enchantments::read_hit_spells(
                        &source["hit_you_effect"],
                    ));
                self.inline_hit_me
                    .extend(crate::catalog::enchantments::read_hit_spells(
                        &source["hit_me_effect"],
                    ));
                self.inline_fake_items.extend(
                    source["fake_items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned),
                );
            }
        }
        Ok(self)
    }

    fn finish(mut self, known: &BTreeMap<String, Value>) -> Result<MutationTraits> {
        self.traits.special_vision = self.inline_vision;
        self.traits.values.pain_gain = self.inline_pain;
        self.traits.hit_you = self.inline_hit_you;
        self.traits.hit_me = self.inline_hit_me;
        self.traits.fake_items = self.inline_fake_items;
        for source in self.enchantments.iter().filter_map(|id| known.get(id)) {
            self.traits.values.pain_gain += pain_gain(source);
            self.traits.special_vision.extend(passive_vision(source)?);
            self.traits
                .hit_you
                .extend(crate::catalog::enchantments::read_hit_spells(
                    &source["hit_you_effect"],
                ));
            self.traits
                .hit_me
                .extend(crate::catalog::enchantments::read_hit_spells(
                    &source["hit_me_effect"],
                ));
            self.traits.fake_items.extend(
                source["fake_items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned),
            );
        }
        Ok(self.traits)
    }
}

/// Apply every record after the ones it copies. A broken `copy-from` chain
/// ends here without a message: the ordinary mutation rules report it.
pub(super) fn resolve(
    rows: &BTreeMap<String, Value>,
    enchantments: &BTreeMap<String, Value>,
) -> BTreeMap<String, Result<MutationTraits>> {
    let mut ready: BTreeMap<&str, Result<Draft, String>> = BTreeMap::new();
    for id in rows.keys() {
        let mut chain = Vec::new();
        let mut next = Some(id.as_str());
        while let Some((id, row)) = next
            .filter(|id| !ready.contains_key(id) && chain.len() < rows.len())
            .and_then(|id| rows.get_key_value(id))
        {
            chain.push((id.as_str(), row));
            next = row["copy-from"].as_str();
        }
        let mut draft = next
            .and_then(|parent| ready.get(parent).cloned())
            .unwrap_or_else(|| Ok(Draft::default()));
        for (id, row) in chain.into_iter().rev() {
            draft = draft.and_then(|d| d.apply(row, enchantments).map_err(|e| format!("{e:#}")));
            ready.insert(id, draft.clone());
        }
    }
    ready
        .into_iter()
        .map(|(id, draft)| {
            let traits = draft
                .map_err(anyhow::Error::msg)
                .and_then(|d| d.finish(enchantments));
            (id.to_owned(), traits)
        })
        .collect()
}

impl Catalog {
    /// Refuse a rule based on [`MutationTraits`] when a record is malformed.
    /// Such a mutation otherwise has the default traits.
    pub fn check_mutation_traits(&self) -> Result<()> {
        for branch in self.mutations() {
            if let Some(error) = &branch.trait_error {
                bail!("mutation {}: {error}", branch.id);
            }
        }
        Ok(())
    }

    /// The data of natural armor, natural attacks and mutation burden. No
    /// other fingerprint covers these fields.
    pub(crate) fn natural_body_hash(&self) -> Result<u64> {
        let mut h = crate::fingerprint::Fingerprint::new();
        for m in self.mutations() {
            let t = &m.traits;
            if !t.armor.is_empty()
                || !t.attacks.is_empty()
                || !t.encumbrance_always.is_empty()
                || !t.encumbrance_covered.is_empty()
                || m.body_size.is_some()
            {
                h.record(&(
                    &m.id,
                    &t.armor,
                    &t.attacks,
                    &t.encumbrance_always,
                    &t.encumbrance_covered,
                    &m.body_size,
                ))?;
            }
        }
        for d in self.item_definitions() {
            let allows = d.flags.contains("ALLOWS_NATURAL_ATTACKS");
            let oversize = d.flags.contains("OVERSIZE");
            if allows || oversize {
                h.record(&(&d.id, allows, oversize))?;
            }
        }
        Ok(h.finish())
    }
}
