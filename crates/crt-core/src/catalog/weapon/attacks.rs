//! BN's attack_statblock stores accuracy, range and typed damage.
//! Swing cost, flags and durability belong to the physical weapon.
use crate::{
    catalog::items::assigned, fingerprint::Fingerprint, Catalog, DamageType, DamageUnit,
    DurabilityStats, Item, ItemDefinition, WeaponStats,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MeleeAttack {
    pub id: String,
    pub to_hit: i32,
    pub min_range: u16,
    pub max_range: Option<u16>,
    pub damage: Vec<DamageUnit>,
    pub armor_percent: BTreeMap<DamageType, u16>,
}
impl MeleeAttack {
    fn blank(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            to_hit: 0,
            min_range: 0,
            max_range: None,
            damage: vec![],
            armor_percent: BTreeMap::new(),
        }
    }
    pub fn in_range(&self, distance: u16) -> bool {
        distance >= self.min_range && self.max_range.map_or(true, |max| distance <= max)
    }
    pub fn available(&self, reach: u8) -> bool {
        (1..=u16::from(reach)).any(|d| self.in_range(d))
    }
    pub fn unit(&self, kind: DamageType) -> Option<DamageUnit> {
        self.damage.iter().find(|u| u.kind == kind).copied()
    }
    /// The summary slot in the legacy equipment view only shows one edge.
    pub fn edge(&self) -> DamageType {
        if self.unit(DamageType::Stab).is_some() {
            DamageType::Stab
        } else {
            DamageType::Cut
        }
    }
    pub fn amount(&self, kind: DamageType, level: u8) -> u16 {
        self.unit(kind).map_or(0, |u| {
            (u32::from(u.amount) * u32::from(10 - level.min(4)) / 10) as u16
        })
    }
    pub(crate) fn bash(&self, def: &ItemDefinition, level: u8) -> u16 {
        let raw = self.amount(DamageType::Bash, level);
        if def.flags.contains("REDUCED_BASHING") {
            raw / 2
        } else {
            raw
        }
    }
    fn read(&mut self, row: &Value) -> Result<()> {
        for key in ["relative", "proportional"] {
            if let Some(edit) = row.get(key) {
                ensure!(edit.is_object(), "invalid {key} melee edit");
            }
        }
        if let Some(to_hit) = assigned(row, "to_hit", self.to_hit.into(), Value::as_i64)? {
            self.to_hit = i32::try_from(to_hit).context("invalid melee accuracy")?;
        }
        if let Some(min) = row.get("min_range") {
            self.min_range = serde_json::from_value(min.clone())?;
        }
        if let Some(max) = row.get("max_range") {
            self.max_range = Some(serde_json::from_value(max.clone())?);
        }
        ensure!(
            self.max_range
                .map_or(true, |max| max >= self.min_range && max > 0),
            "invalid weapon attack range"
        );
        if let Some(damage) = row.get("damage") {
            self.damage.clear();
            self.armor_percent.clear();
            self.read_damage(damage)?;
        }
        ensure!(!self.damage.is_empty(), "missing melee damage");
        if let Some(damage) = row["relative"].get("damage") {
            self.add_damage(damage)?;
        }
        if let Some(damage) = row["proportional"].get("damage") {
            self.scale_damage(damage)?;
        }
        Ok(())
    }

    /// BN `damage_instance::add`: amounts and penetration of one type add
    /// up and its armor multipliers multiply. A new type is appended.
    fn add_damage(&mut self, damage: &Value) -> Result<()> {
        for row in damage_rows(damage)? {
            let kind = DamageType::deserialize(&row["damage_type"])?;
            let index = self.damage.iter().position(|u| u.kind == kind);
            let index = index.unwrap_or_else(|| {
                self.damage.push(DamageUnit {
                    kind,
                    amount: 0,
                    penetration: 0,
                });
                self.damage.len() - 1
            });
            let unit = &mut self.damage[index];
            for (value, key) in [
                (&mut unit.amount, "amount"),
                (&mut unit.penetration, "armor_penetration"),
            ] {
                let change = match row.get(key) {
                    Some(n) => n.as_i64().with_context(|| format!("invalid {key}"))?,
                    None => 0,
                };
                *value = i64::from(*value)
                    .checked_add(change)
                    .and_then(|n| u16::try_from(n).ok())
                    .context("melee damage out of range")?;
            }
            if let Some(percent) = armor_percent(row)? {
                let old = self.armor_percent.entry(kind).or_insert(100);
                *old = u16::try_from(u32::from(*old) * u32::from(percent) / 100)
                    .context("invalid melee armor multiplier")?;
            }
        }
        Ok(())
    }

    /// BN adds the floored change to each named type. Keep the original
    /// penetration, armor multiplier and any unmentioned types.
    fn scale_damage(&mut self, damage: &Value) -> Result<()> {
        let rows = damage["values"]
            .as_array()
            .filter(|rows| !rows.is_empty())
            .context("expected proportional melee damage values")?;
        for edit in rows {
            let kind = DamageType::deserialize(&edit["damage_type"])?;
            let factor = edit["amount"]
                .as_f64()
                .filter(|&n| n >= 0.0)
                .context("invalid melee damage factor")?;
            // A factor of a type that the attack does not have adds nothing.
            let Some(unit) = self.damage.iter_mut().find(|u| u.kind == kind) else {
                continue;
            };
            let base = f64::from(unit.amount);
            let amount = base + (base * (factor - 1.0)).floor();
            ensure!(
                (0.0..=f64::from(u16::MAX)).contains(&amount),
                "melee damage out of range"
            );
            unit.amount = amount as u16;
        }
        Ok(())
    }

    fn read_damage(&mut self, damage: &Value) -> Result<()> {
        for entry in damage_rows(damage)? {
            let unit: DamageUnit = serde_json::from_value(entry.clone())?;
            if let Some(percent) = armor_percent(entry)? {
                self.armor_percent.insert(unit.kind, percent);
            }
            if let Some(existing) = self.damage.iter_mut().find(|u| u.kind == unit.kind) {
                *existing = unit;
            } else {
                self.damage.push(unit);
            }
        }
        Ok(())
    }
}

/// How a thing without a weapon profile wears when it hits something.
fn plain_wear(def: &ItemDefinition) -> DurabilityStats {
    let max_damage = if def.count_by_charges && !def.stackable {
        0
    } else {
        4
    };
    DurabilityStats {
        max_damage,
        chip_resistance: def.chip_resistance,
    }
}

/// The units of a damage object, a list of them or a single one.
fn damage_rows(damage: &Value) -> Result<&[Value]> {
    let units = damage.get("values").unwrap_or(damage);
    let rows = units
        .as_array()
        .map_or_else(|| std::slice::from_ref(units), Vec::as_slice);
    ensure!(!rows.is_empty(), "empty melee damage");
    Ok(rows)
}

fn armor_percent(row: &Value) -> Result<Option<u16>> {
    let Some(value) = row.get("armor_multiplier") else {
        return Ok(None);
    };
    let x = value.as_f64().context("invalid armor multiplier")?;
    ensure!((0.0..=10.0).contains(&x), "invalid melee armor multiplier");
    Ok(Some((100. * x).round() as u16))
}

impl ItemDefinition {
    /// BN edits the attacks of the parent by name and removes only the
    /// DEFAULT that it builds from `bashing` and `cutting`. An attack that
    /// the list does not name stays.
    pub(in crate::catalog) fn edit_attacks(&mut self, row: &Value) -> Result<()> {
        let Some(list) = row.get("attacks") else {
            return Ok(());
        };
        let list = list.as_array().context("expected weapon attacks array")?;
        self.melee_attacks.remove("DEFAULT");
        for row in list {
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.chars().any(char::is_control))
                .context("invalid weapon attack id")?;
            let attack = self
                .melee_attacks
                .entry(id.to_owned())
                .or_insert_with(|| MeleeAttack::blank(id));
            attack
                .read(row)
                .with_context(|| format!("melee attack {id}"))?;
        }
        Ok(())
    }
    pub(in crate::catalog) fn finish_attacks(&mut self) -> Result<()> {
        // Item_factory::finalize_pre always rebuilds DEFAULT from legacy
        // stats, after translating the weapon's STAB flag.
        let edge = self.edge_type();
        if let Some(default) = self.melee_attacks.get_mut("DEFAULT") {
            default.damage.clear();
            default.armor_percent.clear();
            default.min_range = 0;
            default.max_range = None;
            default.to_hit = self.to_hit;
            for (kind, n) in [(DamageType::Bash, self.bashing), (edge, self.cutting)] {
                if n > 0 {
                    default.damage.push(DamageUnit {
                        kind,
                        amount: u16::try_from(n)?,
                        penetration: 0,
                    });
                }
            }
        }
        Ok(())
    }
    pub fn preview_melee_attack(&self) -> Option<&MeleeAttack> {
        self.melee_attacks
            .values()
            .find(|a| a.in_range(1))
            .or_else(|| self.default_melee_attack())
    }
    pub fn default_melee_attack(&self) -> Option<&MeleeAttack> {
        self.melee_attacks.values().next()
    }
}
impl Catalog {
    pub fn profiled_weapon_stats(&self, item: Item) -> Option<WeaponStats> {
        let def = self.definition_for_item(item)?;
        def.profiled_weapon
            .map(|v| v.0)
            .or_else(|| self.combat_weapon_stats(item))
    }
    pub fn profiled_durability(&self, item: Item) -> Option<DurabilityStats> {
        let def = self.definition_for_item(item)?;
        def.profiled_weapon
            .map(|v| v.1)
            .or_else(|| self.combat_durability(item))
    }
    /// item::reinforceable for a melee weapon. Guns and armor have their own
    /// rules. Asks the catalog only, because a BN import equips weapons before
    /// the campaign enables their attack profiles.
    pub(crate) fn weapon_reinforceable(&self, item: Item) -> bool {
        self.definition_for_item(item).is_some_and(|def| {
            !matches!(def.kind.as_str(), "GUN" | "ARMOR" | "TOOL_ARMOR")
                && (self.profiled_durability(item).is_some() || def.fist_weapon.is_some())
                && def.reinforceable
                && !def.flags.contains("NO_REPAIR")
                && !def.flags.contains("PRIMITIVE_RANGED_WEAPON")
                && !def.liquid
                && (!def.count_by_charges || def.stackable)
        })
    }

    /// Stats of a part that the survivor can hold after a weapon broke apart,
    /// although it has no weapon profile. BN wields any such item.
    pub(crate) fn held_part(&self, item: Item) -> Option<(WeaponStats, DurabilityStats)> {
        self.held_parts()
            .contains(&item)
            .then(|| self.plain_grip(item))?
    }

    /// Stats of a thing without a weapon profile in the hand.
    pub(crate) fn plain_grip(&self, item: Item) -> Option<(WeaponStats, DurabilityStats)> {
        if self.profiled_weapon_stats(item).is_some() {
            return None;
        }
        let def = self.definition_for_item(item)?;
        Some((WeaponStats::melee(def, false).ok()?, plain_wear(def)))
    }

    /// The same for any solid item, also one that no weapon list can hold.
    pub(crate) fn any_grip(&self, item: Item) -> Option<(WeaponStats, DurabilityStats)> {
        let def = self.definition_for_item(item).filter(|def| !def.liquid)?;
        Some((WeaponStats::held(def), plain_wear(def)))
    }

    /// The components that can be the largest of a fragile weapon's inputs.
    fn held_parts(&self) -> &std::collections::BTreeSet<Item> {
        self.held_parts.get_or_init(|| {
            let mut found = std::collections::BTreeSet::new();
            let Ok(recipes) = self.recipe_catalog() else {
                return found;
            };
            let volume = |id: &str, count: i32| {
                self.item_definition(id).map_or(0, |d| {
                    d.volume_for(u16::try_from(count).unwrap_or(u16::MAX))
                })
            };
            for recipe in recipes.reversible.iter().filter_map(|id| recipes.get(id)) {
                if !self
                    .item_definition(&recipe.result)
                    .is_some_and(|d| d.flags.contains("FRAGILE_MELEE"))
                {
                    continue;
                }
                let groups: Vec<Vec<(&str, u64)>> = recipe
                    .requirements
                    .components
                    .iter()
                    .map(|options| {
                        options
                            .iter()
                            .map(|o| (o.id.as_str(), volume(&o.id, o.count)))
                            .collect()
                    })
                    .collect();
                for (i, group) in groups.iter().enumerate() {
                    for &(id, size) in group {
                        if groups[..i].iter().flatten().all(|&(_, v)| size > v)
                            && groups[i + 1..].iter().flatten().all(|&(_, v)| size >= v)
                        {
                            found.extend(self.item_kind(id));
                        }
                    }
                }
            }
            found
        })
    }

    pub(crate) fn weapon_attacks_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for d in self
            .item_definitions()
            .filter(|d| d.profiled_weapon.is_some())
        {
            hash.record(&(&d.id, &d.melee_attacks, d.profiled_weapon, &d.flags))?;
        }
        Ok(hash.finish())
    }
}
