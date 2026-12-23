//! What a blast reads of an item on the ground and of a body: durability,
//! shattering and what can set it off. None of it is part of an older hash.

use anyhow::Result;
use serde::Serialize;

use crate::{catalog::protection::chip_resistance, fingerprint::Fingerprint, Catalog, Item};
use crate::ExplosionStats;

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

    /// Extend the site rules by what a blast reads of items and bodies.
    pub(crate) fn blast_hash(&self, rules: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&("blast", rules))?;
        for (name, &item) in &self.items.kinds {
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
