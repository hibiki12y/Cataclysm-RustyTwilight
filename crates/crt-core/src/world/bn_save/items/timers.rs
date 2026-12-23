//! Items that were running when BN saved, and the clocks they carry.
use super::{Inventory, Row, Vars};
use crate::{character::StartingItem, GasMask};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

impl Inventory<'_> {
    /// CRT lets no conjured item into a vehicle or a resident's hands, where
    /// nothing would count its turns. An import leaves it out as well.
    pub(in crate::world::bn_save) fn omits_conjured(&mut self, raw: &Value) -> bool {
        let tags = raw["item_tags"].as_array();
        let conjured = tags.is_some_and(|tags| tags.iter().any(|tag| tag == "ETHEREAL_ITEM"));
        if conjured {
            self.warnings
                .insert("Conjured items in vehicles and with residents were omitted.".into());
        }
        conjured
    }

    pub(super) fn read_timers(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let (data, def) = (self.data, row.def);
        let counter = row
            .raw
            .get("item_counter")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(0);
        if let Some(filter) = data.gas_mask_filter(row.kind) {
            let powered = def.charges_per_use > 0 || gear.charges.is_some_and(|n| n > 0);
            gear.gas_mask = row.gas_mask(filter, powered)?;
        }
        if !row.active && counter == 0 {
            return Ok(());
        }
        ensure!(
            row.active
                || !def.flags.contains("BOMB")
                    && data.explosion_stats(row.kind).is_none()
                    && data.pulse_tool(row.kind).is_none(),
            "a BN explosive has a timer but is not lit: {}",
            row.id
        );
        if row.active && data.lit_explosive(row.kind).is_some() {
            // The record holds the time now. A count left on the item would
            // never burn down.
            let fuse = row.fuse(def.turns_per_charge)?;
            gear.native.get_or_insert_with(Default::default).fuse = Some(fuse);
            gear.charges = None;
            self.warnings.insert(
                "Lit explosives keep their remaining fuse. It waits while the explosive \
                 is in a vehicle, with someone else or on another floor."
                    .into(),
            );
        } else if row.active && (def.flags.contains("BOMB") || data.timed_blast(row.kind).is_some())
        {
            self.warnings.insert(format!(
                "A lit {} will not go off, because this game has no rule for its \
                 gas, fire or flash. Its remaining fuse was dropped.",
                row.id
            ));
        } else if row.active && def.use_actions.contains("CABLE_ATTACH") {
            self.warnings
                .insert("Loose active cables keep their charge but start disconnected.".into());
        } else if data.food_stats(row.kind).is_none() && (gear.gas_mask.is_none() || counter != 0) {
            self.warnings
                .insert("Active tools and non-food item timers are not resumed.".into());
        }
        Ok(())
    }

    /// BN stores item variables as strings, including boolean flags. A cell
    /// that has never been carried catches up from world turn zero instead.
    pub(super) fn relic_clock(&self, row: &Row<'_>) -> Result<Option<u64>> {
        if !self.native_world || row.def.self_charge.is_none() {
            return Ok(None);
        }
        if !row.raw["item_vars"].is_null() {
            Vars::well_formed(row.raw, "invalid BN battery variables")?;
        }
        let last = row
            .vars
            .number::<u32>("last_relic_process", "invalid BN battery clock")?
            .unwrap_or(0);
        ensure!(last <= self.turn, "future BN battery clock");
        let carried = match row.vars.get("relic_was_in_inventory") {
            None => false,
            Some(v) if v == true || v == "1" || v == "true" || v == 1 => true,
            Some(v) if v == false || v == "0" || v == "false" || v == 0 => false,
            _ => anyhow::bail!("invalid BN battery inventory flag"),
        };
        Ok((last != 0 || carried).then_some(u64::from(last)))
    }
}

impl Row<'_> {
    /// Turns until a conjured item disappears. item::process_internal counts
    /// them down for each item with this tag, and removes one without a count.
    pub(super) fn conjured(&self) -> Option<u32> {
        let left = || match self.vars.get("ethereal")? {
            Value::String(text) => text.parse::<f64>().ok(),
            number => number.as_f64(),
        };
        self.tagged(&["ETHEREAL_ITEM"])
            .then(|| left().unwrap_or(0.) as u32)
    }

    /// Turns until a lit explosive goes off. item::process_tool counts every
    /// turn, takes one charge as soon as the count passes turns_per_charge,
    /// and explosion_iuse explodes in the turn that finds no charge.
    fn fuse(&self, turns_per_charge: u32) -> Result<u16> {
        let ticks = match self.raw.get("turns_active") {
            Some(n) => i64::deserialize(n).context("invalid BN fuse")?,
            None => 0,
        };
        let charges = i64::from(super::count(self.raw)?.unwrap_or(0));
        let burning = charges.saturating_mul(i64::from(turns_per_charge));
        let left = burning.saturating_add(1).saturating_sub(ticks);
        Ok(left.clamp(1, i64::from(u16::MAX)) as u16)
    }

    fn gas_mask(&self, filter: u16, powered: bool) -> Result<Option<GasMask>> {
        Vars::well_formed(self.raw, "invalid BN mask variables")?;
        let read = |name| self.vars.number::<u16>(name, "invalid BN mask variable");
        let absorbed = read("gas_absorbed")?.unwrap_or(0);
        let expected = if self.active { filter } else { 0 };
        ensure!(
            read("overwrite_env_resist")?.unwrap_or(expected) == expected
                && absorbed < 100
                && (!self.active || powered),
            "invalid BN gas mask state"
        );
        Ok((self.active || absorbed > 0).then_some(GasMask {
            active: self.active,
            absorbed: absorbed as u8,
        }))
    }
}
