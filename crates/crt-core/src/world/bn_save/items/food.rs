//! Rot, poisoned water, and the food and medicine CRT cannot represent yet.
use super::{Inventory, Row, StartingItem};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;

impl StartingItem {
    pub(in crate::world) fn valid_water_poison(&self, strength: u8) -> bool {
        (1..=crate::world::items::max_water_poison(&self.id)).contains(&strength)
            && self.count == 1
            && self.container.is_some()
            && self
                .charges
                .is_some_and(|n| n > 0 && n <= u32::from(u16::MAX))
            && self.rot_seconds.is_none()
            && self.contents.is_empty()
            && self.ammo.is_none()
            && self.magazine.is_none()
            && self.gun_mods.is_empty()
    }

    pub(in crate::world::bn_save) fn contains_poisoned_water(&self) -> bool {
        self.water_poison.is_some() || self.contents.iter().any(Self::contains_poisoned_water)
    }
}

impl Inventory<'_> {
    pub(super) fn read_food(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let def = row.def;
        let food = self.data.food_stats(row.kind);
        let inedible = row.tagged(&["NO_INGEST", "INEDIBLE"]);
        ensure!(
            (def.medicine.is_none()
                && !def.use_actions.contains("ANTIFUNGAL")
                && !def.use_actions.contains("FUNGICIDE"))
                || !inedible,
            "unsafe BN medicine cannot be imported: {}",
            row.id
        );
        let poison = row
            .raw
            .get("poison")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(0);
        let hazard = row.tagged(&[
            "DIRTY",
            "FILTHY",
            "HIDDEN_POISON",
            "HIDDEN_HALLU",
            "RADIOACTIVE",
        ]);
        let water_limit = crate::world::items::max_water_poison(row.id);
        if water_limit > 0 {
            let loose_charges =
                def.liquid && def.count_by_charges && row.contents.is_empty() && row.depth > 0;
            ensure!(
                !hazard
                    && !inedible
                    && (0..=i32::from(water_limit)).contains(&poison)
                    && (poison == 0 || loose_charges),
                "invalid BN water contamination: {}",
                row.id
            );
            gear.water_poison = (poison > 0).then_some(poison as u8);
        } else {
            let edible = def.kind == "COMESTIBLE" || food.is_some();
            ensure!(
                (!edible && row.contents.is_empty()) || (poison == 0 && !hazard),
                "unsafe BN food or medicine cannot be imported: {}",
                row.id
            );
        }
        if hazard || row.tagged(&["FROZEN", "COLD", "HOT", "WET"]) {
            self.warnings.insert(
                "Temperature, moisture and non-food contamination tags are not simulated.".into(),
            );
        }
        if let Some(rot) = row.raw.get("rot") {
            let n = i32::deserialize(rot).context("invalid BN accumulated rot")?;
            ensure!(n >= 0, "negative BN accumulated rot");
            if n > 0 && food.is_some_and(|f| f.spoils_seconds > 0) {
                gear.rot_seconds = Some(n as u32);
            }
        }
        Ok(())
    }
}
