//! The special attacks of a species as BN declares them. An attack without a
//! [`SpecialAttack`](super::SpecialAttack) has its rule in the table of
//! `world/tactics/named.rs`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct AttackDeclaration {
    /// Unique in the species. An object without an id has its type for one,
    /// so most spells are `spell`. Saves name the attack by it.
    pub(crate) id: String,
    /// The type of an attack that BN builds from data, such as `spell` or
    /// `deployer`. None for a function in C++.
    pub(crate) actor: Option<String>,
    /// Seconds until the next use.
    pub(crate) cooldown: u32,
    /// The JSON object after `monster_attack` and the changes of the monster.
    pub(crate) settings: Value,
}

impl AttackDeclaration {
    /// The settings as the type of one attack. BN rows have more fields than
    /// one rule reads, so that type must allow unknown ones.
    #[cfg_attr(not(test), allow(dead_code))] // Until an attack reads its settings.
    pub(crate) fn read<'t, T: Deserialize<'t>>(&'t self) -> Result<T> {
        T::deserialize(&self.settings).with_context(|| format!("settings of attack {}", self.id))
    }
}

#[cfg(test)]
impl crate::Catalog {
    /// Give a species an attack without a data file.
    pub(crate) fn declare_attack(&mut self, monster: &str, attack: AttackDeclaration) {
        let species = self.monsters.definitions.get_mut(monster).expect("species");
        let declared = &mut species.tactics.declared;
        declared.insert(attack.id.clone(), attack);
    }
}
