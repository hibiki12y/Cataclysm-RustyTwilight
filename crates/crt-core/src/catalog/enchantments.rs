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
    /// BN `ench_effects` (`effect` -> max `intensity`) granted while this passive applies.
    #[serde(skip)]
    pub(crate) effects: BTreeMap<String, i32>,
    /// `MANA_CAP` and `MANA_REGEN` kept out of `values` so released-wave relic hashes stay intact.
    #[serde(skip)]
    pub(crate) mana: Values,
    /// `BONUS_DODGE` and `CLIMATE_CONTROL*` kept out of `values` so released-wave relic hashes stay intact.
    #[serde(skip)]
    pub(crate) bonus: Values,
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
    id == "BONUS_DODGE" || id == "CLIMATE_CONTROL" || id.starts_with("CLIMATE_CONTROL_")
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
                same.unsupported.extend(next.unsupported);
                same.infrared |= next.infrared;
                same.drone_cam |= next.drone_cam;
                same.mutations.extend(next.mutations);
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
}
