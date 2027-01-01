//! `relic_data.passive_effects` of BN items: relic::load in src/relic.cpp and
//! enchantment::load in src/enchantments/enchantment.cpp. Only the values that
//! a rule here can sum are kept as numbers. The rest is kept by name, so that
//! the item information can say what has no effect.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::{Catalog, DamageType, Item};

/// The conditions of BN's enchantment_conditions.json that have a rule.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) enum Condition {
    Active,
    Inactive,
    Held,
    Wield,
    Worn,
    Underground,
    Aboveground,
    /// Any other condition. The effect never applies.
    Never,
}

/// Added and multiplied values by id, as BN's `values_add` and `values_multiply`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Values(BTreeMap<String, (i32, f64)>);

impl Values {
    fn add(&mut self, id: &str, add: i32, multiply: f64) {
        let entry = self.0.entry(id.to_owned()).or_default();
        entry.0 = entry.0.saturating_add(add);
        entry.1 += multiply;
    }

    /// enchantment::force_add: additions and multipliers of one kind add up.
    pub(crate) fn merge(&mut self, other: &Self) {
        for (id, &(add, multiply)) in &other.0 {
            self.add(id, add, multiply);
        }
    }

    /// enchantment::has_value: this id itself, not only its family.
    pub(crate) fn has(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// enchantment::calc_bonus before its optional truncation. A damage kind
    /// also takes the value of its family, so ARMOR adds to ARMOR_CUT.
    pub(crate) fn bonus(&self, id: &str, base: f64) -> f64 {
        let (add, multiply) = self.pair(id);
        add as f64 + base * multiply
    }

    /// BN's get_value_add and get_value_multiply.
    pub(crate) fn pair(&self, id: &str) -> (i64, f64) {
        let parent = family(id).filter(|&parent| parent != id);
        [Some(id), parent]
            .into_iter()
            .flatten()
            .filter_map(|id| self.0.get(id))
            .fold((0_i64, 0.), |(a, m), &(add, multiply)| {
                (a + i64::from(add), m + multiply)
            })
    }
}

/// One `hit_you_effect` or `hit_me_effect` fake spell trigger (`BN fake_spell`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HitSpell {
    pub(crate) id: String,
    pub(crate) hit_self: bool,
    pub(crate) once_in: u32,
    pub(crate) min_level: u8,
    pub(crate) max_level: u8,
    pub(crate) message: String,
    pub(crate) npc_message: String,
}

/// One `intermittent_activation.effects` group (`BN enchantment::activate_passive`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IntermittentEffect {
    pub(crate) frequency_seconds: u32,
    pub(crate) spells: Vec<HitSpell>,
}

/// The effects of one relic that share their conditions.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Passive {
    pub(crate) conditions: BTreeSet<Condition>,
    pub(crate) values: Values,
    /// Whether the item type is switched on, for ACTIVE and INACTIVE.
    pub(crate) powered: bool,
    /// Value ids and effect kinds without a rule.
    #[serde(skip)]
    pub(crate) unsupported: BTreeSet<String>,
    /// BN special_vision INFRARED: warm creatures show in the dark.
    #[serde(skip)]
    pub(crate) infrared: bool,
    /// BN special_vision DRONE_CAM: what a friendly eyebot marked shows.
    #[serde(skip)]
    pub(crate) drone_cam: bool,
    /// BN `mutations` granted while this passive applies.
    #[serde(skip)]
    pub(crate) mutations: BTreeSet<String>,
    /// BN `hit_you_effect` fake spells triggered on landing a melee hit.
    #[serde(skip)]
    pub(crate) hit_you: Vec<HitSpell>,
    /// BN `hit_me_effect` fake spells triggered on taking a melee hit.
    #[serde(skip)]
    pub(crate) hit_me: Vec<HitSpell>,
    /// BN `intermittent_activation` fake spells triggered periodically while active.
    #[serde(skip)]
    pub(crate) intermittent: Vec<IntermittentEffect>,
    /// BN `emitter` field emission IDs puffed each second while active.
    #[serde(skip)]
    pub(crate) emitters: BTreeSet<String>,
    /// BN `immune_effects` status effect IDs blocked while this passive applies.
    #[serde(skip)]
    pub(crate) immune_effects: BTreeSet<String>,
    /// BN `flags` enchantment flag IDs (e.g. `FIRE_FIELD_IMMUNE`) active with this passive.
    #[serde(skip)]
    pub(crate) flags: BTreeSet<String>,
    /// BN `ench_effects` (`effect` -> max `intensity`) granted while this passive applies.
    #[serde(skip)]
    pub(crate) effects: BTreeMap<String, i32>,
    /// `MANA_CAP` and `MANA_REGEN` kept out of `values` so released-wave relic hashes stay intact.
    #[serde(skip)]
    pub(crate) mana: Values,
    /// `BONUS_DODGE`, `CLIMATE_CONTROL*`, and `MOVE_COST` kept out of `values` so released-wave relic hashes stay intact.
    #[serde(skip)]
    pub(crate) bonus: Values,
    /// `CLAIRVOYANCE` range kept out of `values` so released-wave relic hashes stay intact.
    #[serde(skip)]
    pub(crate) clairvoyance: i32,
}

/// The suffixes of the damage values in enchantment_values.json.
pub(crate) fn damage_suffix(kind: DamageType) -> &'static str {
    match kind {
        DamageType::Bash => "BASH",
        DamageType::Cut => "CUT",
        DamageType::Stab => "STAB",
        DamageType::Bullet => "BULLET",
        DamageType::Acid => "ACID",
        DamageType::Heat => "HEAT",
        DamageType::Cold => "COLD",
        DamageType::Electric => "ELECTRIC",
        DamageType::Biological => "BIOLOGICAL",
        DamageType::Dark => "DARK",
        DamageType::Light => "LIGHT",
        DamageType::Psi => "PSI",
        DamageType::True => "TRUE",
    }
}

const FAMILIES: [&str; 5] = [
    "ARMOR",
    "ITEM_ARMOR",
    "MELEE_DAMAGE",
    "MELEE_ARMOR_PENETRATION",
    "ITEM_ARMOR_PENETRATION",
];

/// The family of a damage value, also when `id` is the family itself.
fn family(id: &str) -> Option<&'static str> {
    FAMILIES.into_iter().find(|&family| {
        id.strip_prefix(family).is_some_and(|rest| {
            rest.is_empty()
                || DamageType::ALL
                    .iter()
                    .any(|&kind| rest.strip_prefix('_') == Some(damage_suffix(kind)))
        })
    })
}

fn is_mana_value(id: &str) -> bool {
    matches!(id, "MANA_CAP" | "MANA_REGEN")
}

fn is_bonus_value(id: &str) -> bool {
    matches!(id, "BONUS_DODGE" | "MOVE_COST")
        || id == "CLIMATE_CONTROL"
        || id.starts_with("CLIMATE_CONTROL_")
}

fn supported(id: &str) -> bool {
    matches!(
        id,
        "STRENGTH" | "DEXTERITY" | "PERCEPTION" | "INTELLIGENCE" | "SPEED"
    ) || family(id).is_some()
}

/// The old names of data/json/obsoletion/migrate_enchantments.json.
fn migrated(id: &str) -> String {
    ["_ELEC", "_BIO"]
        .into_iter()
        .zip(["_ELECTRIC", "_BIOLOGICAL"])
        .find_map(|(old, new)| Some(format!("{}{new}", id.strip_suffix(old)?)))
        .filter(|new| family(new).is_some())
        .unwrap_or_else(|| id.to_owned())
}

/// The other effects of enchantment::load. None of them is a sum.
const OTHER: [&str; 9] = [
    "fake_items",
    "immune_effects",
    "immune_fields",
    "special_vision",
    "hit_you_effect",
    "hit_me_effect",
    "intermittent_activation",
    "emitter",
    "flags",
];

pub(super) fn read_hit_spells(value: &Value) -> Vec<HitSpell> {
    let mut out = Vec::new();
    for row in value.as_array().into_iter().flatten() {
        let Some(id) = row["id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        let once_in = row["once_in"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n >= 1)
            .unwrap_or(1);
        let min_level = row["min_level"]
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(0);
        let max_level = row["max_level"]
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .unwrap_or(min_level)
            .max(min_level);
        out.push(HitSpell {
            id: id.to_owned(),
            hit_self: row["hit_self"].as_bool().unwrap_or(false),
            once_in,
            min_level,
            max_level,
            message: row["message"].as_str().unwrap_or("").to_owned(),
            npc_message: row["npc_message"].as_str().unwrap_or("").to_owned(),
        });
    }
    out
}

pub(super) fn read_intermittent(value: &Value) -> Vec<IntermittentEffect> {
    let mut out = Vec::new();
    for row in value["effects"].as_array().into_iter().flatten() {
        let freq = match row["frequency"].as_str() {
            Some(text) => super::achievements::parse_duration_seconds(text).ok(),
            None => row["frequency"].as_u64(),
        };
        let Some(frequency_seconds) = freq.and_then(|n| u32::try_from(n).ok()).filter(|&n| n >= 1)
        else {
            continue;
        };
        let raw_spells = match &row["spell_effects"] {
            Value::Array(_) => row["spell_effects"].clone(),
            Value::Object(_) => Value::Array(vec![row["spell_effects"].clone()]),
            _ => continue,
        };
        let spells = read_hit_spells(&raw_spells);
        if !spells.is_empty() {
            out.push(IntermittentEffect {
                frequency_seconds,
                spells,
            });
        }
    }
    out
}

fn one(effect: &Value) -> Passive {
    let mut passive = Passive::default();
    let names = effect["conditions"]
        .as_array()
        .into_iter()
        .flatten()
        .chain([&effect["has"], &effect["condition"]])
        .filter_map(Value::as_str);
    for name in names {
        passive.conditions.insert(match name {
            "ALWAYS" => continue,
            "ACTIVE" => Condition::Active,
            "INACTIVE" => Condition::Inactive,
            "HELD" => Condition::Held,
            "WIELD" => Condition::Wield,
            "WORN" => Condition::Worn,
            "UNDERGROUND" => Condition::Underground,
            "ABOVEGROUND" => Condition::Aboveground,
            _ => {
                passive.unsupported.insert(name.to_owned());
                Condition::Never
            }
        });
    }
    // BN uses `emplace`: the first entry of a value counts in one effect.
    let (mut added, mut multiplied) = (BTreeSet::new(), BTreeSet::new());
    for row in effect["values"].as_array().into_iter().flatten() {
        let Some(id) = row["value"].as_str().map(migrated) else {
            continue;
        };
        // An object scales with a character value, for which there is no rule.
        let scaled = ["add", "multiply", "max"]
            .iter()
            .any(|&key| row[key].is_object());
        if is_mana_value(&id) && !scaled {
            // Keep released-wave `BN relic passives` hashes and unsupported lists unchanged.
            passive.unsupported.insert(id.clone());
            if let Some(n) = row["add"].as_f64() {
                if added.insert(id.clone()) {
                    passive.mana.add(&id, n as i32, 0.);
                }
            }
            if let Some(n) = row["multiply"].as_f64() {
                if multiplied.insert(id.clone()) {
                    passive.mana.add(&id, 0, n);
                }
            }
            continue;
        }
        if is_bonus_value(&id) && !scaled {
            // Keep released-wave `BN relic passives` hashes and unsupported lists unchanged.
            passive.unsupported.insert(id.clone());
            if let Some(n) = row["add"].as_f64() {
                if added.insert(id.clone()) {
                    passive.bonus.add(&id, n as i32, 0.);
                }
            }
            if let Some(n) = row["multiply"].as_f64() {
                if multiplied.insert(id.clone()) {
                    passive.bonus.add(&id, 0, n);
                }
            }
            continue;
        }
        if id == "CLAIRVOYANCE" && !scaled {
            // Keep released-wave `BN relic passives` hashes and unsupported lists unchanged.
            passive.unsupported.insert(id);
            let range = row["max"]
                .as_f64()
                .or_else(|| row["add"].as_f64())
                .unwrap_or(0.) as i32;
            if range > 0 {
                passive.clairvoyance = passive.clairvoyance.max(range);
            }
            continue;
        }
        if !supported(&id) || scaled {
            passive.unsupported.insert(id);
            continue;
        }
        // These values cannot use `max` in BN, so it is not read.
        if let Some(n) = row["add"].as_f64() {
            if added.insert(id.clone()) {
                passive.values.add(&id, n as i32, 0.);
            }
        }
        if let Some(n) = row["multiply"].as_f64() {
            if multiplied.insert(id.clone()) {
                passive.values.add(&id, 0, n);
            }
        }
    }
    passive.infrared = effect["special_vision"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|v| v == "INFRARED");
    passive.drone_cam = effect["special_vision"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|v| v == "DRONE_CAM");
    for id in effect["mutations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !id.is_empty() {
            passive.mutations.insert(id.to_owned());
        }
    }
    for row in effect["ench_effects"].as_array().into_iter().flatten() {
        let Some(id) = row["effect"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        let intensity = row["intensity"].as_i64().unwrap_or(1) as i32;
        passive
            .effects
            .entry(id.to_owned())
            .and_modify(|v| *v = (*v).max(intensity))
            .or_insert(intensity);
    }
    passive.hit_you = read_hit_spells(&effect["hit_you_effect"]);
    passive.hit_me = read_hit_spells(&effect["hit_me_effect"]);
    passive.intermittent = read_intermittent(&effect["intermittent_activation"]);
    if let Some(id) = effect["emitter"].as_str().filter(|id| !id.is_empty()) {
        passive.emitters.insert(id.to_owned());
    }
    for id in effect["immune_effects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !id.is_empty() {
            passive.immune_effects.insert(id.to_owned());
        }
    }
    for flag in effect["flags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !flag.is_empty() {
            passive.flags.insert(flag.to_owned());
        }
    }
    for key in OTHER {
        let present = match &effect[key] {
            Value::Null => false,
            Value::Array(rows) => !rows.is_empty(),
            _ => true,
        };
        if present {
            passive.unsupported.insert(key.to_owned());
        }
    }
    passive
}

/// relic::load for the effects of one item, its parents' effects first. A
/// named enchantment replaces the whole entry, and relic::add_passive_effect
/// merges entries that have the same conditions.
fn read(effects: &[Value], named: &BTreeMap<String, Value>) -> Vec<Passive> {
    let mut list: Vec<Passive> = Vec::new();
    for effect in effects {
        let ench_id = effect
            .as_str()
            .or_else(|| effect["id"].as_str())
            .filter(|id| !id.is_empty());
        let next = match ench_id {
            Some(id) => named.get(id).map_or_else(
                || Passive {
                    conditions: BTreeSet::from([Condition::Never]),
                    unsupported: BTreeSet::from([id.to_owned()]),
                    ..Default::default()
                },
                one,
            ),
            None => one(effect),
        };
        match list.iter_mut().find(|p| p.conditions == next.conditions) {
            Some(same) => {
                same.values.merge(&next.values);
                same.mana.merge(&next.mana);
                same.bonus.merge(&next.bonus);
                same.clairvoyance = same.clairvoyance.max(next.clairvoyance);
                same.unsupported.extend(next.unsupported);
                same.infrared |= next.infrared;
                same.drone_cam |= next.drone_cam;
                same.mutations.extend(next.mutations);
                same.hit_you.extend(next.hit_you);
                same.hit_me.extend(next.hit_me);
                same.intermittent.extend(next.intermittent);
                same.emitters.extend(next.emitters);
                same.immune_effects.extend(next.immune_effects);
                same.flags.extend(next.flags);
                for (id, intensity) in next.effects {
                    same.effects
                        .entry(id)
                        .and_modify(|v| *v = (*v).max(intensity))
                        .or_insert(intensity);
                }
            }
            None => list.push(next),
        }
    }
    list
}

pub(super) fn resolve(
    raw: &BTreeMap<Item, (Vec<Value>, bool)>,
    named: &BTreeMap<String, Value>,
) -> BTreeMap<Item, Vec<Passive>> {
    raw.iter()
        .map(|(&item, (effects, powered))| {
            let mut list = read(effects, named);
            list.iter_mut().for_each(|p| p.powered = *powered);
            (item, list)
        })
        .collect()
}

pub(super) fn resolve_bionics(
    raw: &BTreeMap<String, Vec<Value>>,
    named: &BTreeMap<String, Value>,
) -> BTreeMap<String, Vec<Passive>> {
    raw.iter()
        .map(|(id, effects)| (id.clone(), read(effects, named)))
        .filter(|(_, list)| !list.is_empty())
        .collect()
}

pub(super) fn resolve_effects(
    effect_types: &BTreeMap<String, super::effect_types::EffectType>,
    named: &BTreeMap<String, Value>,
) -> BTreeMap<String, Vec<Passive>> {
    effect_types
        .iter()
        .filter(|(_, kind)| !kind.base_enchantments_raw.is_empty())
        .map(|(id, kind)| (id.clone(), read(&kind.base_enchantments_raw, named)))
        .filter(|(_, list)| !list.is_empty())
        .collect()
}

impl Catalog {
    pub(crate) fn relic_passives(&self, item: Item) -> &[Passive] {
        self.relics.get(&item).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn has_relics(&self) -> bool {
        !self.relics.is_empty()
    }

    pub(crate) fn bionic_passives(&self, id: &str) -> &[Passive] {
        self.bionic_enchantments.get(id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn has_bionic_enchantments(&self) -> bool {
        !self.bionic_enchantments.is_empty()
    }

    pub(crate) fn effect_passives(&self, id: &str) -> &[Passive] {
        self.effect_enchantments.get(id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn has_effect_enchantments(&self) -> bool {
        !self.effect_enchantments.is_empty()
    }

    pub(crate) fn is_hit_effect_spell(&self, id: &str, level: u8) -> bool {
        let matches_entry = |p: &Passive| {
            p.hit_you
                .iter()
                .chain(p.hit_me.iter())
                .chain(p.intermittent.iter().flat_map(|g| g.spells.iter()))
                .any(|h| h.id == id && (h.min_level..=h.max_level).contains(&level))
        };
        self.relics
            .values()
            .chain(self.bionic_enchantments.values())
            .chain(self.effect_enchantments.values())
            .flatten()
            .any(matches_entry)
            || self.mutations().any(|m| {
                m.traits
                    .hit_you
                    .iter()
                    .chain(m.traits.hit_me.iter())
                    .any(|h| h.id == id && (h.min_level..=h.max_level).contains(&level))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(passive: &Passive, id: &str, base: f64) -> f64 {
        passive.values.bonus(id, base)
    }

    /// Checks: entries with the same conditions merge, a named enchantment
    /// replaces its entry, and unknown parts are kept by name. Why: the sums
    /// and the item information both come from this reading. How: parse.
    #[test]
    fn effects_merge_by_conditions_and_keep_what_they_cannot_sum() {
        let named = BTreeMap::from([("CAM".to_owned(), json!({"special_vision": ["DRONE_CAM"]}))]);
        let list = read(
            &[
                json!({"conditions": ["WORN"], "values": [
                    {"value": "STRENGTH", "add": 2}, {"value": "STRENGTH", "add": 7},
                    {"value": "NOISE", "add": -30}]}),
                json!({"condition": "WORN", "values": [
                    {"value": "STRENGTH", "add": 1, "multiply": 0.5}]}),
                json!({"id": "CAM", "values": [{"value": "SPEED", "add": 99}]}),
                json!({"has": "NIGHT", "values": [{"value": "SPEED", "add": 5}]}),
            ],
            &named,
        );
        assert_eq!(list.len(), 3);
        assert_eq!(values(&list[0], "STRENGTH", 8.), 2. + 1. + 4.);
        assert_eq!(list[0].unsupported, BTreeSet::from(["NOISE".to_owned()]));
        assert!(list[1].values.is_empty());
        assert!(list[1].unsupported.contains("special_vision"));
        assert_eq!(list[2].conditions, BTreeSet::from([Condition::Never]));
    }

    /// Checks: a damage kind takes its family's value and old names are read.
    /// Why: BN's value tree and migrations. How: ARMOR plus ARMOR_ELEC.
    #[test]
    fn a_damage_kind_adds_the_value_of_its_family() {
        let list = read(
            &[json!({"values": [{"value": "ARMOR", "add": -1},
                {"value": "ARMOR_ELEC", "add": -2, "multiply": -0.5},
                {"value": "ITEM_ARMOR_PENETRATION_CUT", "add": 3}]})],
            &BTreeMap::new(),
        );
        assert_eq!(values(&list[0], "ARMOR_ELECTRIC", 10.), -8.);
        assert_eq!(values(&list[0], "ARMOR_CUT", 10.), -1.);
        assert_eq!(values(&list[0], "ITEM_ARMOR_CUT", 10.), 0.);
        assert_eq!(values(&list[0], "ITEM_ARMOR_PENETRATION_CUT", 1.), 3.);
    }

    /// Checks: `hit_you_effect` and `hit_me_effect` parse defaults, clamp
    /// `max_level >= min_level`, merge under matching conditions, and stay
    /// out of `values`. Why: `#322`. How: parse two inline passive effects.
    #[test]
    fn hit_effects_parse_defaults_and_merge_without_altering_values() {
        let list = read(
            &[
                json!({"conditions":["WIELD"],"hit_you_effect":[
                    {"id":"poison","once_in":10,"message":"stung"},
                    {"id":"drain","hit_self":true,"min_level":3,"max_level":1}]}),
                json!({"condition":"WIELD","hit_me_effect":[
                    {"id":"light_healing","hit_self":true}]}),
            ],
            &BTreeMap::new(),
        );
        assert_eq!(list.len(), 1);
        assert!(list[0].values.is_empty());
        assert_eq!(list[0].hit_you.len(), 2);
        assert_eq!(list[0].hit_you[0].id, "poison");
        assert_eq!(list[0].hit_you[0].once_in, 10);
        assert!(!list[0].hit_you[0].hit_self);
        assert_eq!(list[0].hit_you[1].min_level, 3);
        assert_eq!(list[0].hit_you[1].max_level, 3);
        assert_eq!(list[0].hit_me.len(), 1);
        assert_eq!(list[0].hit_me[0].once_in, 1);
        assert!(list[0].hit_me[0].hit_self);
    }
}
