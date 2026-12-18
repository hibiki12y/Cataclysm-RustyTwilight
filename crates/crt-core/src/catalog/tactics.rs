//! The supported subset of BN special attacks. Unknown actions remain
//! available to a later implementation without disabling the base monster.

use super::{Catalog, MonsterDefinition};
use crate::fingerprint::Fingerprint;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpecialAttack {
    Grab,
    Bite,
    Scratch,
    Shriek,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct AttackTiming {
    pub cooldown: u32,
    pub cost: u16,
}

fn attack(row: &Value) -> Option<SpecialAttack> {
    let id = if row.is_array() {
        row[0].as_str()
    } else if row.is_string() {
        row.as_str()
    } else {
        row["id"].as_str().or_else(|| row["type"].as_str())
    }?;
    use SpecialAttack::*;
    match id {
        "GRAB" => Some(Grab),
        "bite" | "BITE" => Some(Bite),
        "scratch" => Some(Scratch),
        "SHRIEK" => Some(Shriek),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct Tactics {
    pub attacks: BTreeMap<SpecialAttack, AttackTiming>,
    pub bash_skill: Option<u16>,
    pub grab_strength: Option<u16>,
}

impl Tactics {
    pub(super) fn apply(&mut self, row: &Value) -> Result<()> {
        if let Some(n) = row["bash_skill"].as_i64() {
            self.bash_skill = if n < 0 {
                None
            } else {
                Some(u16::try_from(n).context("invalid bash skill")?)
            };
        }
        if let Some(n) = row["grab_strength"].as_i64() {
            self.grab_strength = u16::try_from(n).ok();
        }
        if let Some(rows) = row["delete"]["special_attacks"].as_array() {
            for kind in rows.iter().filter_map(attack) {
                self.attacks.remove(&kind);
            }
        }
        let vals = row["special_attacks"].as_array();
        if vals.is_some() {
            self.attacks.clear();
        }
        for value in vals.into_iter().flatten().chain(
            row["extend"]["special_attacks"]
                .as_array()
                .into_iter()
                .flatten(),
        ) {
            let Some(kind) = attack(value) else {
                continue;
            };
            let (period, cost) = match kind {
                SpecialAttack::Grab => (7, 100),
                SpecialAttack::Bite => (5, 100),
                SpecialAttack::Scratch => (20, 150),
                SpecialAttack::Shriek => (10, 240),
            };
            let duration = if value.is_array() {
                value[1].as_u64()
            } else {
                value["cooldown"].as_u64()
            };
            let cooldown = u32::try_from(duration.unwrap_or(period))?.max(1);
            let cost = u16::try_from(value["move_cost"].as_u64().unwrap_or(cost))?;
            ensure!(cost > 0, "invalid special move cost");
            self.attacks.insert(kind, AttackTiming { cooldown, cost });
        }
        Ok(())
    }
}

impl MonsterDefinition {
    /// BN initializes omitted grab strength to one, including inherited
    /// special attacks. An explicit zero still allows an easy escape.
    pub fn grab_strength(&self) -> u16 {
        self.tactics.grab_strength.unwrap_or(1)
    }

    pub fn bashing_strength(&self) -> u16 {
        if let Some(n) = self.tactics.bash_skill {
            return n;
        }
        let base = u32::from(self.melee_dice) * u32::from(self.melee_dice_sides);
        let n = if self.flags.contains("BORES") {
            base * 15
        } else if self.flags.contains("DESTROYS") {
            base * 5 / 2
        } else if self.flags.contains("BASHES") {
            base
        } else {
            0
        };
        n.min(u32::from(u16::MAX)) as u16
    }
}
impl Catalog {
    pub(crate) fn tactics_hash(&self) -> Result<u64> {
        let mut rules = Fingerprint::new();
        for d in self.monster_definitions() {
            rules.record(&(
                &d.id,
                &d.tactics,
                d.bashing_strength(),
                d.grab_strength(),
                &d.flags,
                &d.species,
                &d.default_faction,
            ))?;
        }
        Ok(rules.finish())
    }
}
