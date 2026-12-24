//! Whose dead body a corpse is, how long it has been dead and what was done
//! to it. The world takes such a body from the ground when the game starts,
//! see `lifecycle::imported`. Anywhere else it stays an object.
use super::{Inventory, Row};
use crate::character::{CorpseState, StartingItem};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;

impl Row<'_> {
    /// A count that BN leaves out when it is zero.
    fn tally(&self, name: &str) -> Result<u32> {
        let count = self.raw.get(name).map(i32::deserialize).transpose();
        let count = count.with_context(|| format!("invalid BN corpse: {name}"))?;
        Ok(count.unwrap_or(0).max(0) as u32)
    }
}

/// Whether a body is among these items or inside one of them.
pub(in crate::world::bn_save) fn any_corpse(items: &[StartingItem]) -> bool {
    items.iter().any(|item| {
        let state = item.native.as_ref();
        state.is_some_and(|s| s.corpse.is_some()) || any_corpse(&item.contents)
    })
}

impl Inventory<'_> {
    /// Whether the item is the body of a known species. The remains of a
    /// person have no species in BN and stay an ordinary item.
    pub(super) fn read_corpse(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<bool> {
        if !row.def.flags.contains("CORPSE") {
            return Ok(false);
        }
        let species = Option::<String>::deserialize(&row.raw["corpse"])
            .context("invalid BN corpse species")?
            .filter(|id| !matches!(id.as_str(), "" | "null" | "mon_null"));
        let Some(monster) = species else {
            return Ok(false);
        };
        if self.data.monster_definition(&monster).is_none() {
            self.warnings
                .insert("Corpses of unknown species stay without one.".into());
            return Ok(false);
        }
        let born = row
            .raw
            .get("bday")
            .map(i64::deserialize)
            .transpose()
            .context("invalid BN corpse birthday")?
            .unwrap_or(self.cataclysm);
        // BN dates a caught fish up to three hours ahead. It is fresh.
        let age = i64::from(self.turn)
            .checked_sub(born)
            .and_then(|age| u32::try_from(age.max(0)).ok())
            .context("invalid BN corpse birthday")?;
        let body = CorpseState {
            monster,
            age,
            rot: row.tally("rot")?,
            damage: row.tally("damaged")?,
            burnt: row.tally("burnt")?,
            marks: CorpseState::MARKS
                .iter()
                .filter(|mark| row.tagged(&[mark]))
                .map(|&mark| mark.to_owned())
                .collect(),
            water_left: row
                .vars
                .number::<i64>("remaining_water", "invalid BN corpse water")
                .ok()
                .flatten()
                .map(|n| n.clamp(0, i64::from(u16::MAX - 1)) as u16),
        };
        ensure!(body.valid(), "invalid BN corpse of {}", body.monster);
        gear.native.get_or_insert_with(Default::default).corpse = Some(body);
        Ok(true)
    }
}
