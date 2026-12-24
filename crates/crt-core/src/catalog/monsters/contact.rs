//! What the ordinary blow of a species adds (`attack_effs`) and what an
//! uncanny dodge costs it. Catalogs from before these rules load as before,
//! so a value that cannot be read keeps its default.

use crate::{catalog::tactics::ContactEffect, fingerprint::Fingerprint, Catalog};
use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

/// The values of a species that no older fingerprint has.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct BlowTraits {
    pub(crate) effects: Vec<ContactEffect>,
    pub(crate) uncanny_cost: u16,
}

impl Default for BlowTraits {
    fn default() -> Self {
        Self {
            effects: Vec::new(),
            uncanny_cost: 100,
        }
    }
}

impl BlowTraits {
    /// One row of a species over what it inherited.
    pub(crate) fn apply(&mut self, row: &Value) {
        if let Some(cost) = row["uncanny_dodge_cost"].as_i64() {
            self.uncanny_cost = cost.clamp(0, i64::from(u16::MAX)) as u16;
        }
        if row.get("attack_effs").is_some() {
            self.effects = ContactEffect::list(&row["attack_effs"]);
            return;
        }
        self.effects
            .extend(ContactEffect::list(&row["extend"]["attack_effs"]));
        for gone in ContactEffect::list(&row["delete"]["attack_effs"]) {
            self.effects.retain(|e| *e != gone);
        }
    }
}

impl Catalog {
    /// The fingerprint of the blow values of every species. The values of the
    /// contact attacks are in the declared attacks, which have their own.
    pub(crate) fn contact_hash(&self) -> Result<u64> {
        let mut hash = Fingerprint::new();
        for def in self.monster_definitions() {
            hash.record(&(&def.id, &def.blows))?;
        }
        Ok(hash.finish())
    }
}
