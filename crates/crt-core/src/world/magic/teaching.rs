//! A class or lesson grants a lower bound on spell XP. Never erase
//! progress from an earlier cast, another instructor, or a spellbook.
use super::{progression::threshold, spell_level, Magic};
use crate::Catalog;
use anyhow::{Context, Result};
use std::collections::BTreeMap;

pub(in crate::world) fn experience_for_level(level: u8) -> u32 {
    threshold(level)
}

impl Magic {
    pub(in crate::world) fn apply_taught_spells(
        &mut self,
        data: &Catalog,
        minimum: &BTreeMap<String, u32>,
    ) -> Result<()> {
        let progress = self
            .progression
            .as_mut()
            .context("spell progression disabled")?;
        for (id, &floor) in minimum {
            let spell = data.spell(id).context("missing taught spell")?;
            let xp = progress.xp.entry(id.clone()).or_default();
            *xp = (*xp).max(floor);
            self.known.insert(id.clone(), spell_level(spell, *xp));
        }
        Ok(())
    }
}
