//! Rot, the poison and taint flags of food and drink, and the medicine CRT
//! cannot represent yet.
use super::{Inventory, Row, StartingItem};
use crate::world::{items::serving_poison, Marks};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;

const HALLU_WARNING: &str =
    "Hallucinogenic food keeps its mark, but CRT has no hallucinations yet.";

impl StartingItem {
    /// `taint` allows any poison on any liquid, as `b-tainted-food` does.
    pub(in crate::world) fn valid_water_poison(&self, strength: u8, taint: bool) -> bool {
        let water = (1..=crate::world::items::max_water_poison(&self.id)).contains(&strength)
            && self.rot_seconds.is_none();
        (water || taint && strength > 0)
            && self.count == 1
            && self.container.is_some()
            && self
                .charges
                .is_some_and(|n| n > 0 && n <= u32::from(u16::MAX))
            && self.contents.is_empty()
            && self.ammo.is_none()
            && self.magazine.is_none()
            && self.gun_mods.is_empty()
    }

    pub(in crate::world::bn_save) fn contains_poisoned_water(&self) -> bool {
        self.water_poison.is_some()
            || self.native.as_ref().is_some_and(|s| s.poison > 0)
            || self.contents.iter().any(Self::contains_poisoned_water)
    }

    /// The poison and flags that the liquid of this row has. The row of a
    /// loose liquid keeps them like a solid item.
    pub(in crate::world) fn liquid_taint(&self) -> (u8, Marks) {
        match self.native.as_ref().filter(|_| self.container.is_none()) {
            Some(s) => (serving_poison(s.poison), s.marks),
            None => (self.water_poison.unwrap_or_default(), self.water_marks),
        }
    }
}

impl Inventory<'_> {
    /// One component of an unfinished construction. BN takes water for one
    /// straight from a source, so it can be loose and poisoned. Return the
    /// strength beside the item, which keeps none.
    pub(in crate::world::bn_save) fn component(
        &mut self,
        raw: &serde_json::Value,
    ) -> Result<(StartingItem, Option<u8>)> {
        let loose = raw["typeid"].as_str().and_then(|id| {
            let def = self.data.item_definition(id)?;
            (def.liquid && def.count_by_charges && raw.get("contents").is_none())
                .then(|| crate::world::items::max_water_poison(id))
        });
        // Water from a source is never stronger than its limit.
        if let Some(limit) = loose {
            let n = raw.get("poison").and_then(serde_json::Value::as_u64);
            ensure!(
                n.map_or(true, |n| n <= limit.into()),
                "invalid BN water contamination"
            );
        }
        let poison = loose.and_then(|limit| {
            let n = u8::try_from(raw.get("poison")?.as_u64()?).ok()?;
            (1..=limit).contains(&n).then_some(n)
        });
        let Some(poison) = poison else {
            return Ok((self.item(raw, None, 0)?, None));
        };
        let mut clean = raw.clone();
        clean
            .as_object_mut()
            .context("invalid BN item")?
            .remove("poison");
        Ok((self.item(&clean, None, 0)?, Some(poison)))
    }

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
        let marks = Marks::of_tags(&row.tags);
        let water_limit = crate::world::items::max_water_poison(row.id);
        ensure!(
            water_limit == 0 || !inedible,
            "invalid BN water contamination: {}",
            row.id
        );
        // Bandages and the like are not eaten and cannot hold the flags.
        // A seed passes them on to its harvest.
        let edible = food.is_some() || def.seed.is_some();
        ensure!(
            water_limit == 0 || poison >= 0,
            "invalid BN water poison: {}",
            row.id
        );
        // BN reads `poison` of every item. Only food and drink act on it.
        if edible || water_limit > 0 {
            let poured =
                def.liquid && def.count_by_charges && row.contents.is_empty() && row.depth > 0;
            if poured {
                let strength = serving_poison(poison);
                gear.water_poison = (strength > 0).then_some(strength);
                gear.water_marks = marks;
            } else if poison != 0 || !marks.is_none() {
                let state = gear.native.get_or_insert_with(Default::default);
                state.poison = poison;
                state.marks = marks;
            }
            if marks.hidden_hallu {
                self.warnings.insert(HALLU_WARNING.into());
            }
        }
        // BN tags loose ground liquids DIRTY when spawned outside the bubble
        // (src/map/mapbuffer.cpp:2404-2405), including inedible MED liquids.
        let dirty_loose_liquid = def.liquid
            && row.contents.is_empty()
            && marks
                == (Marks {
                    dirty: true,
                    ..Marks::default()
                });
        // Gear cannot hold the flags, and must not arrive clean.
        ensure!(
            edible || water_limit > 0 || marks.is_none() || dirty_loose_liquid,
            "contaminated items are not supported: {}",
            row.id
        );
        if (!edible && water_limit == 0 && dirty_loose_liquid)
            || row.tagged(&["FROZEN", "COLD", "HOT", "WET"])
        {
            self.warnings.insert(
                "Temperature, moisture and non-food contamination tags are not simulated.".into(),
            );
        }
        if let Some(rot) = row.raw.get("rot") {
            let n = i32::deserialize(rot).context("invalid BN accumulated rot")?;
            // BN varies initial rot by up to 20% of the shelf life in either direction.
            if n != 0 && food.is_some_and(|f| f.spoils_seconds > 0) {
                gear.rot_seconds = Some(n);
            }
        }
        Ok(())
    }
}
