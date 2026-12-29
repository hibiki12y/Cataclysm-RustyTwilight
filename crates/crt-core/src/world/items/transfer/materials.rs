//! A dismantled sheet leaves separate physical ids for the charges of
//! one rag stack. Keep those ids in old saves and in the survivor's bag.
use super::{super::found::is_charge_stackable, World};
use crate::{Action, Outcome};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    /// The prefix of this ground stack that fits as one pickup. Return
    /// zero for singletons and when the first item needs its own question.
    pub fn pickup_material_count(&self, ids: &[u64]) -> usize {
        let Some(first) = ids.first().and_then(|&id| self.instance(id)) else {
            return 0;
        };
        if ids.len() < 2
            || !is_charge_stackable(self.map.catalog(), first.kind)
            || self.pack_charges(first.id) != Some(1)
            || !matches!(self.pickup_preview(first.id), Outcome::PickedUp(_))
        {
            return 0;
        }
        let mut load = self.load();
        let count = ids
            .iter()
            .take_while(|&&id| {
                let Some(item) = self.instance(id) else {
                    return false;
                };
                if item.position != first.position
                    || self.foreign_item(id).is_some()
                    || !self.same_item_stack(first.id, id)
                    || self.holds_solids(id)
                    || self.contents(id).is_some()
                {
                    return false;
                }
                let (weight, volume) = self.dimensions(item);
                if self.limited_inventory()
                    && !load.can_store(weight, volume, self.dangerous_pickups)
                {
                    return false;
                }
                load.weight_mg = load.weight_mg.saturating_add(weight);
                load.volume_ml = load.volume_ml.saturating_add(volume);
                true
            })
            .count();
        if count > 1 {
            count
        } else {
            0
        }
    }

    /// BN pays 100 moves for the selected charges together. Run the normal
    /// pickup first, so a hit or a change of map still stops at that id.
    pub fn pickup_materials(&mut self, ids: &[u64]) -> Result<usize> {
        ensure!(
            ids.len() >= 2
                && ids.windows(2).all(|pair| pair[0] < pair[1])
                && self.pickup_material_count(ids) == ids.len(),
            "invalid material stack"
        );
        let start = self.elapsed_moves();
        let here = self.player;
        let zone = self.active_zone().to_owned();
        let first = ids[0];
        let at = self.instance(first).context("missing material")?.position;
        ensure!(
            matches!(self.apply(Action::Pickup(first)), Outcome::PickedUp(_)),
            "material pickup failed"
        );
        let mut taken = 1;
        for &id in &ids[1..] {
            if self.player != here
                || self.active_zone() != zone
                || self.passed_out()
                || self.pickup_interrupted(start)
                || !self.instance(id).is_some_and(|it| it.position == at)
                || !self.same_item_stack(first, id)
                || self.foreign_item(id).is_some()
                || !matches!(self.pickup_preview(id), Outcome::PickedUp(_))
            {
                break;
            }
            let item = self.instance(id).expect("validated pickup");
            self.collect(item);
            self.finish_stow(item);
            taken += 1;
        }
        self.note_own_pickups(ids[1..taken].iter().copied());
        self.last_pickups.first_mut().context("missing pickup")?.1 = taken as u32;
        Ok(taken)
    }
}
