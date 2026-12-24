//! The state of the body that play continues after a BN import: the charge
//! timers of the devices, the shield of `bio_ads` and the mutations that are
//! switched on. Everything stays empty for a game before these rules.

use super::{valid_id, BnSave, Catalog, Implant, World};
use crate::world::{bionics::Bionics, gates, rules::Wave};
use crate::BodyPower;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportedBody {
    /// Device id to the seconds that it runs before it takes power.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    timers: BTreeMap<String, u32>,
    /// The joules in the shield of `bio_ads` and the turns that a hit slows
    /// its charging.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shield: Option<(u64, u8)>,
    /// Switched on trait to the turns that it runs before it pays again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    powers: BTreeMap<String, u32>,
}

impl ImportedBody {
    pub(super) fn is_empty(&self) -> bool {
        self.timers.is_empty() && self.shield.is_none() && self.powers.is_empty()
    }

    pub(super) fn read_module(
        &mut self,
        data: &Catalog,
        wave: Wave,
        module: &Implant,
        active: bool,
    ) -> Result<()> {
        let Some(b) = data.bionic(&module.id) else {
            return Ok(());
        };
        if module.id == "bio_ads" {
            let stored = u64::from(crate::catalog::joules(&module.energy_stored)?).min(150_000);
            // BN keeps the timer at 2 and raises it after a hit.
            let slowed = module.charge.saturating_sub(2).clamp(0, 3) as u8;
            if stored > 0 || slowed > 0 {
                self.shield = Some((stored, slowed));
            }
            return Ok(());
        }
        // Generators and the switches of the survival rules keep their first
        // free second in their own record.
        if !data.implant_rules()
            || b.generator()
            || b.upkeep_j == 0
            || data.added_bionic(b, Some(wave)).is_some()
            || !b.flags.contains("BIONIC_TOGGLED")
        {
            return Ok(());
        }
        let left = u32::try_from(module.charge.max(0))?.min(b.time);
        if b.time > 1 || (active && left > 0) {
            self.timers
                .insert(module.id.clone(), if active { left } else { 0 });
        }
        Ok(())
    }

    /// Keep a mutation that is switched on. Name one that cannot go on.
    pub(super) fn read_mutation(
        &mut self,
        data: &Catalog,
        id: &str,
        state: &Value,
        warnings: &mut BTreeSet<String>,
    ) -> Result<()> {
        if state["powered"] != true {
            return Ok(());
        }
        let def = data.mutation(id);
        let resumes = def.is_some_and(|m| m.power.as_ref().is_some_and(|p| p.toggle()))
            || BodyPower::ALL.iter().any(|p| p.id() == id);
        if !resumes {
            let name = def.map_or(id, |m| m.name.as_str());
            warnings.insert(format!(
                "The active mutation {name} cannot be continued and was switched off."
            ));
            return Ok(());
        }
        let charge = state["charge"].as_i64().unwrap_or(0).max(0);
        self.powers.insert(id.into(), u32::try_from(charge)?);
        Ok(())
    }

    pub(super) fn validate(&self, save: &BnSave) -> Result<()> {
        ensure!(
            self.is_empty() || save.in_wave(gates::SM_IMPORT_BODY),
            "BN body state from a newer rule"
        );
        ensure!(
            self.timers.len() <= 4096
                && self.powers.len() <= 4096
                && self
                    .timers
                    .keys()
                    .chain(self.powers.keys())
                    .all(|id| valid_id(id))
                && self
                    .shield
                    .map_or(true, |(stored, slowed)| stored <= 150_000 && slowed <= 3),
            "invalid imported BN body state"
        );
        Ok(())
    }

    pub(super) fn apply(&self, world: &mut World<'_>) -> Result<()> {
        world.import_implant_timers(&self.timers)?;
        if let Some((stored, slowed)) = self.shield {
            world.import_shield(stored, slowed)?;
        }
        world.import_powers(&self.powers)
    }
}

/// The body slots that modules take. BN has no limit unless an option is on,
/// and CRT always has one. A module that only these rules keep must not make
/// an import fail that worked before.
#[derive(Default)]
pub(super) struct Slots(BTreeMap<String, u32>);

impl Slots {
    pub(super) fn add(&mut self, data: &Catalog, id: &str) {
        let Some(b) = data.bionic(id) else { return };
        for (part, n) in &b.occupied_bodyparts {
            *self.0.entry(part.clone()).or_default() += u32::from(*n);
        }
    }

    /// Take the slots of the module if all of them are free.
    pub(super) fn take(&mut self, data: &Catalog, id: &str) -> bool {
        let fits = data.bionic(id).is_some_and(|b| {
            b.occupied_bodyparts.iter().all(|(part, n)| {
                let used = self.0.get(part).copied().unwrap_or(0);
                used + u32::from(*n) <= u32::from(data.bionic_slots(part))
            })
        });
        if fits {
            self.add(data, id);
        }
        fits
    }
}

/// The warning for a kept kind of module that finds no free slot.
pub(super) fn crowded(id: &str) -> String {
    format!("The bionic module {id} does not fit into the body slots and was omitted.")
}

/// The warning for a module that the import leaves out.
pub(super) fn omitted(id: &str) -> String {
    format!("The bionic module {id} is not supported and was omitted.")
}

/// Whether the rules of `wave` keep a device that earlier imports left out.
pub(super) fn keeps(id: &str, wave: Wave) -> bool {
    wave.reaches(gates::SM_IMPORT_BODY) && Bionics::importable(id, wave)
}

/// Whether the rules of `wave` keep such a device switched on.
pub(super) fn keeps_on(id: &str, wave: Wave) -> bool {
    wave.reaches(gates::SM_IMPORT_BODY) && Bionics::importable_switch(id, wave)
}
