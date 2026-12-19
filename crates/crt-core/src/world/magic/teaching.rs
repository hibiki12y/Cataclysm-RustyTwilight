//! A class or lesson grants a lower bound on spell XP. Never erase
//! progress from an earlier cast, another instructor, or a spellbook.
use super::{progression::threshold, spell_level, Magic};
use crate::Catalog;
use anyhow::{Context, Result};
use std::collections::BTreeMap;

pub(in crate::world) fn experience_for_level(level: u8) -> u32 {
    threshold(level)
}

/// Both private tuition and individual practice use BN's float arithmetic
/// before rounding a fractional XP reward.
pub(in crate::world) fn experience_modifier(intelligence: u8, difficulty: u8, skill: u8) -> f32 {
    let int = (f32::from(intelligence) - 8.0) / 8.0;
    (int + f32::from(difficulty) / 20.0 + f32::from(skill) / 10.0) / 5.0 + 1.0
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
