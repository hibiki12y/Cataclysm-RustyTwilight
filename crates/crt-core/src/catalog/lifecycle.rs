//! Growth and mass-based harvest entries from BN's monster and harvest tables.

mod breeding;
mod corpses;
mod death;
pub(crate) use breeding::Breeding;
pub(super) use corpses::yields;
pub(crate) use corpses::HARDENED;
pub use corpses::{Part, Yield};
pub(crate) use death::{CorpseRules, DeathBurst, DeathSpawn, FieldRelease};

use super::{Catalog, MonsterDefinition};
use crate::{fingerprint::Fingerprint, random::Random};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LifeCycle {
    /// Resolve inheritance with the rest of the monster. Older campaigns
    /// have their own corpse rules and must keep their original checksum.
    #[serde(skip)]
    pub(crate) death_functions: std::collections::BTreeSet<String>,
    /// What BN calls at a death. Only the yield rules read and hash it.
    #[serde(skip)]
    pub(crate) callbacks: corpses::Callbacks,
    /// Kept out of the original growth fingerprint for older campaigns.
    #[serde(skip)]
    pub materials: std::collections::BTreeSet<String>,
    pub weight_mg: u64,
    pub harvest: Option<String>,
    pub upgrade: Option<Upgrade>,
    /// Bound by the breeding state of a game, outside the older fingerprints.
    #[serde(skip)]
    pub(crate) breeding: Breeding,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Upgrade {
    pub days: u32,
    pub half_life: bool,
    pub target: String,
    pub group: bool,
}
impl Default for LifeCycle {
    fn default() -> Self {
        Self {
            death_functions: std::collections::BTreeSet::from(["NORMAL".into()]),
            callbacks: corpses::Callbacks::default(),
            // mtype starts at 81,499 g, including for relative adjustments.
            weight_mg: 81_499_000,
            // The optional flags reader clears the mtype constructor's
            // flesh default on base records with no explicit material.
            materials: std::collections::BTreeSet::new(),
            harvest: None,
            upgrade: None,
            breeding: Breeding::default(),
        }
    }
}
impl LifeCycle {
    pub(super) fn apply(&mut self, row: &Value) -> Result<()> {
        if let Some(n) =
            super::items::assigned(row, "weight", self.weight_mg as i64, super::weapon::mass_mg)?
        {
            self.weight_mg = u64::try_from(n).context("invalid monster weight")?;
        }
        super::items::tags(row, "material", &mut self.materials)?;
        super::items::tags(row, "death_function", &mut self.death_functions)?;
        self.breeding.apply(row)?;
        self.callbacks.apply(row);
        if let Some(id) = row["harvest"].as_str() {
            self.harvest = Some(id.into());
        }
        if let Some(u) = row.get("upgrades") {
            self.upgrade = None;
            if u.is_object() {
                let days = u["age_grow"]
                    .as_u64()
                    .or_else(|| u["half_life"].as_u64())
                    .unwrap_or(0);
                if let Some(id) = u["into"].as_str().or_else(|| u["into_group"].as_str()) {
                    if days > 0 {
                        self.upgrade = Some(Upgrade {
                            days: u32::try_from(days)?,
                            half_life: u.get("age_grow").is_none(),
                            target: id.into(),
                            group: u.get("into").is_none(),
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct HarvestEntry {
    pub drop: String,
    pub ratio_millionths: u32,
}
pub(super) fn harvest(row: &Value) -> Result<Vec<HarvestEntry>> {
    let mut out = vec![];
    for r in row["entries"]
        .as_array()
        .context("missing harvest entries")?
    {
        let Some(ratio) = r["mass_ratio"].as_f64() else {
            continue;
        };
        if !matches!(
            r["type"].as_str(),
            Some("flesh" | "bone" | "skin" | "offal")
        ) {
            continue;
        }
        ensure!((0.0..=1.0).contains(&ratio), "invalid harvest mass ratio");
        out.push(HarvestEntry {
            drop: r["drop"].as_str().context("invalid harvest drop")?.into(),
            ratio_millionths: (ratio * 1_000_000.).round() as u32,
        });
    }
    Ok(out)
}

impl Catalog {
    pub fn harvest(&self, id: &str) -> Option<&[HarvestEntry]> {
        self.harvests.get(id).map(Vec::as_slice)
    }

    /// BN gives organic corpses a 24-hour shelf life regardless of mass.
    /// Check the final inherited material flags, including mod overrides.
    pub fn corpse_shelf_seconds(&self, def: &MonsterDefinition) -> u64 {
        if def
            .life
            .materials
            .is_disjoint(&self.items.rotting_materials)
        {
            0
        } else {
            86_400
        }
    }

    pub(crate) fn corpse_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for def in self.monster_definitions() {
            hash.record(&(&def.id, self.corpse_shelf_seconds(def)))?;
        }
        for entry in self.harvests.values().flatten() {
            let lifetime = self
                .item_kind(&entry.drop)
                .and_then(|k| self.food_stats(k))
                .map_or(0, |stats| stats.spoils_seconds);
            let def = self.item_definition(&entry.drop);
            hash.record(&(
                &entry.drop,
                lifetime,
                self.spawn_enabled(crate::SpawnKind::Item, &entry.drop),
                def.is_some_and(|d| d.flags.contains("NO_DROP")),
            ))?;
        }
        Ok(hash.finish())
    }

    pub(crate) fn life_hash(&self, seed: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&(seed, &self.harvests))?;
        self.groups.growth_hash(&mut hash)?;
        for entry in self.harvests.values().flatten() {
            hash.record(
                &self
                    .item_definition(&entry.drop)
                    .map(|d| (d.weight_mg, d.liquid, d.default_charges, d.count_by_charges)),
            )?;
        }
        for d in self.monster_definitions() {
            hash.record(&(&d.id, &d.life, &d.flags, d.stats()))?;
        }
        Ok(hash.finish())
    }

    pub(crate) fn growth(
        &self,
        id: &str,
        seed: u64,
        zone: &str,
        slot: usize,
    ) -> Option<(u64, &MonsterDefinition)> {
        let growth = self.monster_definition(id)?.life.upgrade.as_ref()?;
        let mut hash = Fingerprint::new();
        hash.record(&(id, seed, zone, slot)).ok()?;
        let mut rng = Random(hash.finish());
        let mut days = u64::from(growth.days);
        if growth.half_life {
            let mut periods = 0;
            while periods < 31 && rng.below(2) != 0 {
                periods += 1;
            }
            days = periods * days + 1 + rng.below(days);
        }
        let target = if growth.group {
            self.groups
                .pick(&growth.target, &mut rng, &mut 4096)
                .ok()??
        } else {
            &growth.target
        };
        if !self.spawn_enabled(crate::SpawnKind::Monster, target) {
            return None;
        }
        let def = self.monster_definition(target)?;
        (target != id && def.hp > 0 && def.attack_cost > 0).then_some((days, def))
    }
}
