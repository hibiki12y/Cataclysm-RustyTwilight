//! BN's attack_statblock stores accuracy, range and typed damage.
//! Swing cost, flags and durability belong to the physical weapon.
use crate::{
    fingerprint::Fingerprint, Catalog, DamageType, DamageUnit, DurabilityStats, Item,
    ItemDefinition, WeaponStats,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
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
        if let Some(to_hit) = row.get("to_hit") {
            self.to_hit = serde_json::from_value(to_hit.clone())?;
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
        let damage = row.get("damage").context("missing melee damage")?;
        let units = damage.get("values").unwrap_or(damage);
        let rows = units
            .as_array()
            .map_or_else(|| std::slice::from_ref(units), Vec::as_slice);
        ensure!(!rows.is_empty(), "empty melee damage");
        for entry in rows {
            let unit: DamageUnit = serde_json::from_value(entry.clone())?;
            if let Some(value) = entry.get("armor_multiplier") {
                let x = value.as_f64().context("invalid armor multiplier")?;
                ensure!((0.0..=10.0).contains(&x), "invalid melee armor multiplier");
                self.armor_percent
                    .insert(unit.kind, (100. * x).round() as u16);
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
impl ItemDefinition {
    /// A local attacks array replaces the inherited map. Repeated ids
    /// within that array edit one entry. Omitting attacks inherits it.
    pub(in crate::catalog) fn edit_attacks(&mut self, row: &Value) -> Result<()> {
        let Some(list) = row.get("attacks") else {
            return Ok(());
        };
        self.melee_attacks.clear();
        for row in list.as_array().context("expected weapon attacks array")? {
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.chars().any(char::is_control))
                .context("invalid weapon attack id")?;
            let attack = self
                .melee_attacks
                .entry(id.to_owned())
                .or_insert_with(|| MeleeAttack {
                    id: id.to_owned(),
                    to_hit: 0,
                    min_range: 0,
                    max_range: None,
                    damage: vec![],
                    armor_percent: BTreeMap::new(),
                });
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
    pub(crate) fn weapon_attacks_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for d in self
            .item_ids()
            .filter_map(|id| self.item_definition(id))
            .filter(|d| d.profiled_weapon.is_some())
        {
            hash.record(&(&d.id, &d.melee_attacks, d.profiled_weapon, &d.flags))?;
        }
        Ok(hash.finish())
    }
}
