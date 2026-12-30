//! What a blast reads of an item on the ground and of a body: durability,
//! shattering and what can set it off. None of it is part of an older hash.

use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::effects::Fields;
use crate::ExplosionStats;
use crate::{catalog::protection::chip_resistance, fingerprint::Fingerprint, Catalog, Item};

/// One explosion of an item or of an effect of a round.
#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct Burst {
    pub(crate) stats: ExplosionStats,
    pub(crate) fiery: bool,
}

/// BN `item::will_explode_in_fire` and `item::detonate` for one kind.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Cookoff {
    pub(crate) explode_in_fire: bool,
    /// Ammunition whose rounds go off.
    pub(crate) rounds: bool,
    /// The `explosion` member of the item itself.
    pub(crate) slot: Option<Burst>,
    /// Every explosion of the effects of a special round.
    pub(crate) bursts: Vec<Burst>,
    /// What BN `apply_ammo_effects` does apart from the explosions.
    #[serde(skip)]
    pub(crate) special: Special,
}

/// The effects of a special round that are no explosion: the fields that it
/// lays where it goes off, a flash and an electronic pulse.
#[derive(Clone, Debug, Default)]
pub(crate) struct Special {
    pub(crate) fields: Fields,
    pub(crate) flash: bool,
    pub(crate) emp: bool,
}

impl Cookoff {
    pub(crate) fn triggers(&self) -> bool {
        self.explode_in_fire || self.rounds
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct BlastTraits {
    /// The lowest `chip_resist` of the materials.
    pub(crate) chip: u32,
    pub(crate) shatters: bool,
    /// False for a type without a damage range, which a blast never breaks.
    pub(crate) breakable: bool,
    pub(crate) cookoff: Cookoff,
    /// The filling in percent from which a thrown vessel bursts. No part of
    /// the hash of a blast.
    #[serde(skip)]
    pub(crate) bursts_at: Option<u8>,
}

/// The BN item property `burst_when_filled`. Its values are strings.
pub(crate) fn bursts_at(slot: &Value) -> Option<u8> {
    slot["properties"].as_array()?.iter().find_map(|row| {
        let value = (row[0] == "burst_when_filled").then_some(&row[1])?;
        value.as_str()?.parse().ok()
    })
}

impl Catalog {
    pub(crate) fn blast_traits(&self, item: Item) -> Option<&BlastTraits> {
        self.items.blast.get(&item)
    }

    /// Whether a fired round sets the ground on fire.
    pub(crate) fn fiery_round(&self, item: Item) -> bool {
        self.items.ranged.fiery_rounds.contains(&item)
    }

    /// BN `item::chip_resistance` of a corpse: the materials of its monster.
    pub(crate) fn body_chip(&self, monster: &str) -> u32 {
        let materials: Vec<_> = self
            .monster_definition(monster)
            .into_iter()
            .flat_map(|m| &m.life.materials)
            .filter_map(|id| self.items.materials.get(id).copied())
            .collect();
        chip_resistance(&materials, false)
    }

    /// The fields that rounds and guns lay, for the rules of a new site.
    pub(crate) fn ammo_effect_hash(&self, rules: u64) -> Result<u64> {
        let ranged = &self.items.ranged;
        let mut rows = BTreeMap::new();
        let guns = ranged.guns.iter().map(|(i, g)| (i, &g.fields));
        let powered = ranged.powered.iter().map(|(i, g)| (i, &g.1.fields));
        let rounds = ranged.ammo.iter().map(|(i, a)| (i, &a.fields));
        for (&item, fields) in guns.chain(powered).chain(rounds) {
            if !fields.is_empty() {
                rows.insert(self.item_id(item), fields);
            }
        }
        let mut hash = Fingerprint::new();
        hash.record(&("ammo_effects", rules, rows))?;
        Ok(hash.finish())
    }

    /// Entries of ammo effects that CRT reads and does not play, as
    /// (effect id, entry).
    pub fn unplayed_ammo_effects(&self) -> &[(String, &'static str)] {
        &self.items.ranged.unplayed
    }

    /// Rounds with a `shape`, such as the cone of a dragon's breath shell.
    /// CRT fires them as ordinary projectiles.
    pub fn shaped_ammo(&self) -> Vec<&str> {
        let ids = self.items.ranged.shaped.iter();
        ids.map(|&item| self.item_id(item)).collect()
    }

    /// Extend the site rules by what a blast reads of items and bodies.
    pub(crate) fn blast_hash(&self, rules: u64, wave: Option<crate::Wave>) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&("blast", rules))?;
        let known = |name: &str| !crate::catalog::additions::is_newer(name, wave);
        for (name, &item) in self.items.kinds.iter().filter(|(name, _)| known(name)) {
            let Some(traits) = self.items.blast.get(&item) else {
                continue;
            };
            let def = self.item_definition(name);
            let sizes = def.map(|d| (d.stack_size, d.volume_ml, d.max_damage));
            hash.record(&(name, traits, sizes))?;
        }
        for m in self.monster_definitions() {
            hash.record(&(&m.id, self.body_chip(&m.id)))?;
        }
        Ok(hash.finish())
    }
}
