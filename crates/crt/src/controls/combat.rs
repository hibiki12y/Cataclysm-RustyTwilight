//! The selected page belongs to the session. It must also be valid when a
//! checkpoint is loaded with another terminal size or language.

use anyhow::{bail, Result};
use crt_core::{ArmorDamage, AttackReport, DamageReport};

use super::Session;

/// Leave room for the actor, roll, headings and both key rows at 56 × 21.
const PAGE_ROWS: usize = 12;

pub(crate) enum CombatPage<'a> {
    Attack(&'a AttackReport, &'a [DamageReport]),
    Armor(&'a [ArmorDamage]),
}

impl Session<'_> {
    /// Repeat the attack heading when a mod supplies more than one page of
    /// damage. A dodge or miss has no damage rows but still gets its own page.
    fn combat_entries(&self) -> impl Iterator<Item = CombatPage<'_>> {
        self.mission
            .world
            .combat_report()
            .into_iter()
            .flat_map(|log| {
                let attacks = log.attacks.iter().flat_map(|attack| {
                    let rows = &attack.damage;
                    (0..rows.len().div_ceil(PAGE_ROWS).max(1)).map(move |page| {
                        let first = page * PAGE_ROWS;
                        let end = (first + PAGE_ROWS).min(rows.len());
                        CombatPage::Attack(attack, &rows[first..end])
                    })
                });
                attacks.chain(log.armor_damage.chunks(PAGE_ROWS).map(CombatPage::Armor))
            })
    }

    pub(crate) fn combat_pages(&self) -> usize {
        self.combat_entries().count().max(1)
    }

    pub(crate) fn combat_entry(&self) -> Option<CombatPage<'_>> {
        self.combat_entries().nth(self.combat_page)
    }

    pub(super) fn combat_key(&mut self, key: char) -> Result<()> {
        match key {
            '?' => self.cancel(),
            '[' => {
                self.combat_page = self
                    .combat_page
                    .checked_sub(1)
                    .unwrap_or_else(|| self.combat_pages() - 1)
            }
            ']' => self.combat_page = (self.combat_page + 1) % self.combat_pages(),
            _ => bail!("use [ or ] for combat results, or ? to close them"),
        }
        Ok(())
    }
}
