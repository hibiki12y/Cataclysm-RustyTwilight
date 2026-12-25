//! Comestible values that no rule of a released campaign reads: fun,
//! addiction, vitamins, materials and allergy flags. They are queries only and
//! enter no fingerprint. They are resolved like `Item_factory::finalize`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::{FoodStats, Slot};
use crate::{
    catalog::{
        items::{assigned, Members, Row},
        Catalog, ItemDefinition,
    },
    Item,
};

/// The finalized values of one item type with a comestible slot. It is not
/// `Serialize`, so a fingerprint cannot take in the whole of it by accident.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FoodDetails {
    /// BN `comestible_type`: FOOD, DRINK, MED or empty.
    pub category: String,
    /// Also for MED, NO_INGEST and INEDIBLE items.
    pub serving: FoodStats,
    /// With the `taste_mod` of the type's flags.
    pub fun: i32,
    pub addiction: Option<String>,
    pub addiction_potential: i32,
    pub monotony_penalty: i32,
    pub tool: Option<String>,
    pub materials: BTreeSet<String>,
    /// Every material of the type can be eaten (Character::can_eat).
    pub edible: bool,
    /// Without zeros.
    pub vitamins: BTreeMap<String, i32>,
    /// `ALLERGEN_*`, `CARNIVORE_OK` and `URSINE_HONEY`. BN keeps these flags
    /// apart from the allergen vitamins, and the two can disagree.
    pub allergens: BTreeSet<String>,
    /// A material of the item cannot be eaten as it is.
    pub inedible: bool,
}

/// What the passive enchantments of a mutation or an implant say about meals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub(crate) struct DietTraits {
    pub eat_rotten: bool,
    pub rotten_tastes_good: bool,
    pub only_rotten: bool,
    /// The sums of `add` and `mul` of FOOD_FUN.
    pub fun_add: f64,
    pub fun_mul: f64,
}

impl DietTraits {
    /// Like `food_immunity`, only enchantments without a condition count.
    pub(crate) fn read(enchantments: &Value) -> Self {
        let flag = |name| super::food_immunity(enchantments, name);
        let mut diet = Self {
            eat_rotten: flag("EAT_ROTTEN"),
            rotten_tastes_good: flag("EAT_ROTTEN_MORALE"),
            only_rotten: flag("ONLY_EAT_ROTTEN"),
            ..Self::default()
        };
        let entries = enchantments.as_array().into_iter().flatten();
        let always =
            entries.filter(|e| e.get("condition").is_none() && e.get("conditions").is_none());
        let values = always.flat_map(|e| e["values"].as_array().into_iter().flatten());
        for value in values.filter(|v| v["value"] == "FOOD_FUN") {
            diet.fun_add += value["add"].as_f64().unwrap_or(0.0);
            diet.fun_mul += value["mul"].as_f64().unwrap_or(0.0);
        }
        diet
    }

    pub(crate) fn join(self, other: Self) -> Self {
        Self {
            eat_rotten: self.eat_rotten || other.eat_rotten,
            rotten_tastes_good: self.rotten_tastes_good || other.rotten_tastes_good,
            only_rotten: self.only_rotten || other.only_rotten,
            fun_add: self.fun_add + other.fun_add,
            fun_mul: self.fun_mul + other.fun_mul,
        }
    }
}

impl Catalog {
    pub fn food_details(&self, item: Item) -> Option<&FoodDetails> {
        self.items.food_details.get(&item)
    }
}

impl Slot {
    /// The members that only `FoodDetails` shows. A wrong value is ignored,
    /// so that these queries cannot stop a catalog that loaded before.
    pub(super) fn apply_details(&mut self, record: &Members) {
        self.present = true;
        let number = |key: &str, base: i32| {
            let value = assigned(record, key, i64::from(base), Value::as_i64);
            value.ok().flatten().and_then(|n| i32::try_from(n).ok())
        };
        let name = |value: &Value| {
            let id = value.as_str().filter(|id| !matches!(*id, "" | "null"));
            id.map(str::to_owned)
        };
        if let Some(value) = record.get("tool") {
            self.tool = name(value);
        }
        if let Some(value) = record.get("addiction_type") {
            self.addiction = name(value).filter(|id| id != "none");
        }
        if let Some(n) = number("addiction_potential", self.addiction_potential) {
            self.addiction_potential = n;
        }
        // Junk food and stimulants never get old, unless the record says so.
        let junk = |key| {
            record.get(key).is_some_and(|v| {
                v == "junk" || v.as_array().is_some_and(|a| a.iter().any(|m| m == "junk"))
            })
        };
        let stim = record.get("stim").and_then(Value::as_i64);
        if junk("primary_material") || junk("material") || stim.is_some_and(|n| n != 0) {
            self.monotony = Some(0);
        }
        if let Some(n) = number("monotony_penalty", self.monotony.unwrap_or(2)) {
            self.monotony = Some(n);
        }
        self.apply_vitamins(record);
    }

    /// An own list sets its ids and keeps the inherited others. Only without
    /// an own list does `relative` add. BN reads neither `extend` nor
    /// `proportional`, nor the third number of a row.
    fn apply_vitamins(&mut self, record: &Members) {
        let pairs = |value: &Value| -> Vec<(String, i32)> {
            let rows = value.as_array().into_iter().flatten();
            rows.filter_map(|row| {
                let n = i32::try_from(row[1].as_i64()?).ok()?;
                Some((row[0].as_str()?.to_owned(), n))
            })
            .collect()
        };
        if let Some(own) = record.get("vitamins").filter(|v| v.is_array()) {
            self.vitamins.extend(pairs(own));
            return;
        }
        let Some(delta) = record.edit("relative", "vitamins") else {
            return;
        };
        if let Some(all) = delta.as_i64().and_then(|n| i32::try_from(n).ok()) {
            for n in self.vitamins.values_mut() {
                *n = n.saturating_add(all);
            }
            self.vitamin_bonus = Some(self.vitamin_bonus.unwrap_or(0).saturating_add(all));
        } else {
            let bonus = self.vitamin_bonus.unwrap_or(0);
            for (id, add) in pairs(delta) {
                let n = self.vitamins.entry(id).or_insert(bonus);
                *n = n.saturating_add(add);
            }
        }
    }
}

#[derive(Clone, Default)]
struct Material {
    edible: Option<bool>,
    vitamins: Option<BTreeMap<String, f64>>,
}

impl Material {
    fn inherit(mut self, parent: &Material) -> Self {
        self.edible = self.edible.or(parent.edible);
        if self.vitamins.is_none() {
            self.vitamins = parent.vitamins.clone();
        }
        self
    }
}

/// The records outside the items that the finalized values need.
#[derive(Default)]
pub(in crate::catalog) struct Nutrition {
    materials: BTreeMap<String, Material>,
    /// Children that were read before their parent.
    deferred: Vec<(String, String, Material)>,
    /// Every vitamin, and whether its `vit_type` is "vitamin".
    vitamins: BTreeMap<String, bool>,
    /// Each `vitamin` record.
    pub(in crate::catalog) kinds: BTreeMap<String, crate::catalog::vitamins::VitaminKind>,
    /// The `taste_mod` of each flag that has one.
    tastes: BTreeMap<String, i32>,
    /// The option NO_VITAMINS.
    pub(in crate::catalog) no_vitamins: bool,
}

impl Nutrition {
    /// A `material` record. `Materials` reports its errors.
    pub(in crate::catalog) fn material(&mut self, record: &Value) {
        let Some(id) = record["id"]
            .as_str()
            .or_else(|| record["abstract"].as_str())
        else {
            return;
        };
        let vitamins = record["vitamins"].as_array().map(|rows| {
            let mut map = BTreeMap::new();
            for row in rows {
                if let (Some(vitamin), Some(amount)) = (row[0].as_str(), row[1].as_f64()) {
                    map.entry(vitamin.to_owned()).or_insert(amount);
                }
            }
            map
        });
        let own = Material {
            edible: record["edible"].as_bool(),
            vitamins,
        };
        let Some(parent) = record["copy-from"].as_str() else {
            self.materials.insert(id.to_owned(), own);
            return;
        };
        match self.materials.get(parent) {
            Some(base) => {
                let value = own.inherit(base);
                self.materials.insert(id.to_owned(), value);
            }
            None => self.deferred.push((id.to_owned(), parent.to_owned(), own)),
        }
    }

    /// A `vitamin` or a `json_flag` record.
    pub(in crate::catalog) fn add(&mut self, record: &Value) {
        let Some(id) = record["id"].as_str() else {
            return;
        };
        if record["type"] == "vitamin" {
            let real = record["vit_type"] == "vitamin";
            self.vitamins.insert(id.to_owned(), real);
            let kind = crate::catalog::vitamins::VitaminKind::read(record);
            self.kinds.insert(id.to_owned(), kind);
        } else if let Some(n) = record["taste_mod"].as_i64() {
            let n = i32::try_from(n).unwrap_or(0);
            self.tastes.insert(id.to_owned(), n);
        }
    }

    pub(in crate::catalog) fn resolve(&mut self) {
        loop {
            let pending = std::mem::take(&mut self.deferred);
            let count = pending.len();
            for (id, parent, own) in pending {
                match self.materials.get(&parent) {
                    Some(base) => {
                        let value = own.inherit(base);
                        self.materials.insert(id, value);
                    }
                    None => self.deferred.push((id, parent, own)),
                }
            }
            if self.deferred.len() == count {
                break;
            }
        }
    }

    pub(in crate::catalog) fn details(
        &self,
        slot: &Slot,
        def: &ItemDefinition,
    ) -> Option<FoodDetails> {
        if !slot.present {
            return None;
        }
        let mut materials = def.materials.clone();
        let made_of = |names: &[&str]| names.iter().any(|&n| def.materials.contains(n));
        let mut allergens: BTreeSet<String> = def
            .flags
            .iter()
            .filter(|f| f.starts_with("ALLERGEN_") || *f == "CARNIVORE_OK" || *f == "URSINE_HONEY")
            .cloned()
            .collect();
        const MEAT: &[&str] = &["hflesh", "iflesh", "flesh"];
        for (from, flag) in [
            (MEAT, "ALLERGEN_MEAT"),
            (&["wheat"], "ALLERGEN_WHEAT"),
            (&["fruit"], "ALLERGEN_FRUIT"),
            (
                &["veggy", "bean", "tomato", "garlic", "mushroom"],
                "ALLERGEN_VEGGY",
            ),
            (&["nut"], "ALLERGEN_NUT"),
            (&["milk"], "ALLERGEN_MILK"),
            (&["egg"], "ALLERGEN_EGG"),
            (&["junk"], "ALLERGEN_JUNK"),
            (&["wool"], "ALLERGEN_WOOL"),
            (MEAT, "CARNIVORE_OK"),
            (&["milk", "egg"], "CARNIVORE_OK"),
            (&["honey"], "URSINE_HONEY"),
        ] {
            if made_of(from) {
                allergens.insert(flag.to_owned());
            }
        }
        if materials.remove("hflesh") {
            materials.insert("flesh".to_owned());
        }
        let mut vitamins = slot.vitamins.clone();
        if let Some(bonus) = slot.vitamin_bonus {
            for id in self.vitamins.keys() {
                vitamins.entry(id.clone()).or_insert(bonus);
            }
        }
        if self.no_vitamins {
            vitamins.retain(|id, _| self.vitamins.get(id) != Some(&true));
        } else if vitamins.is_empty() && slot.healthy >= 0 {
            materials.retain(|id| {
                let material = self.materials.get(id);
                material.is_some_and(|m| m.edible == Some(true))
            });
            let healthy = f64::from(slot.healthy.max(1)) * 10.;
            let parts = materials.len() as f64;
            for id in self.vitamins.keys() {
                // BN rounds up each material, not the sum.
                let total: f64 = materials
                    .iter()
                    .filter_map(|m| self.materials[m].vitamins.as_ref()?.get(id))
                    .map(|amount| (amount * healthy / parts).ceil())
                    .sum();
                vitamins.insert(id.clone(), total as i32);
            }
        }
        vitamins.retain(|_, n| *n != 0);
        // BN tests the finalized materials of the type.
        let inedible = materials.iter().any(|id| {
            let material = self.materials.get(id);
            material.is_some_and(|m| m.edible != Some(true))
        });
        let taste: i32 = def
            .flags
            .iter()
            .filter_map(|f| self.tastes.get(f).copied())
            .fold(0, i32::saturating_add);
        let edible = def.materials.iter().all(|id| {
            let material = self.materials.get(id);
            material.is_some_and(|m| m.edible == Some(true))
        });
        Some(FoodDetails {
            category: slot.category.clone(),
            serving: slot.stats(def),
            fun: slot.fun.saturating_add(taste),
            addiction: slot.addiction.clone(),
            addiction_potential: slot.addiction_potential,
            monotony_penalty: slot.monotony.unwrap_or(2),
            tool: slot.tool.clone(),
            materials,
            edible,
            vitamins,
            allergens,
            inedible,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What: summing large `taste_mod` flags saturates instead of overflowing.
    /// Why: BN mods or crafted flags can combine multiple large taste mods.
    /// How: add two `i32::MAX` taste flags and check `details.fun`.
    #[test]
    fn taste_mod_sum_saturates() {
        let mut sources = Nutrition::default();
        sources.add(&json!({"type": "json_flag", "id": "TASTE_A", "taste_mod": i32::MAX}));
        sources.add(&json!({"type": "json_flag", "id": "TASTE_B", "taste_mod": i32::MAX}));
        let mut def = ItemDefinition::default();
        def.flags.insert("TASTE_A".into());
        def.flags.insert("TASTE_B".into());
        let slot = Slot {
            present: true,
            ..Slot::default()
        };
        let details = sources.details(&slot, &def).unwrap();
        assert_eq!(details.fun, i32::MAX);
    }
}
