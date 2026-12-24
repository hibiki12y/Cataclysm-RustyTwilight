//! Blood drawn from a body on the survivor's square (BN `iuse::blood_draw`).

use anyhow::{Context, Result};

use crate::random::Random;
use crate::world::World;
use crate::{FieldKind, Part};

/// What a body gave.
pub(in crate::world) struct BodyBlood {
    /// The item of the species' blood entry.
    pub(in crate::world) item: String,
    /// BN gets acid instead of blood from acid blood.
    pub(in crate::world) acid: bool,
    /// This was the last of it.
    pub(in crate::world) drained: bool,
}

impl World<'_> {
    /// The first body here with blood left, by its slot.
    pub(in crate::world) fn bleedable_body(&self) -> Option<usize> {
        let data = self.map.catalog();
        self.corpses()
            .filter(|body| body.position == self.player)
            .find(|body| {
                let species = data.monster_definition(&body.monster);
                species.is_some_and(|def| data.has_part(def, Part::Blood))
                    && !self.condition_of(body).bled
            })
            .map(|body| body.slot)
    }

    /// Draw from the body in `slot`. As in BN one draw in ten is the last.
    pub(in crate::world) fn draw_body_blood(&mut self, slot: usize) -> Result<BodyBlood> {
        let data = self.map.catalog();
        let body = self.corpses().find(|c| c.slot == slot).context("no body")?;
        let def = data
            .monster_definition(&body.monster)
            .context("unknown species")?;
        let item = data
            .body_yields(def)
            .into_iter()
            .flatten()
            .find(|entry| entry.part == Part::Blood)
            .context("the body has no blood")?
            .drop
            .clone();
        let acid = def.blood() == Some(FieldKind::Acid);
        let seed = self.lifecycle.as_ref().context("no bodies")?.seed;
        let mut rolls = Random(seed ^ self.elapsed_moves ^ slot as u64 ^ 0x626c_6f6f_6400);
        let drained = rolls.below(10) == 0;
        if drained {
            let body = self.body_mut(slot)?.as_mut().context("no body")?;
            body.carved.bleed();
        }
        Ok(BodyBlood {
            item,
            acid,
            drained,
        })
    }
}
