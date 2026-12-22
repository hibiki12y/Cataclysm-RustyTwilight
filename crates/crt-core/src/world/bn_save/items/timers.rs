//! Items that were running when BN saved, and the clocks they carry.
use super::{Inventory, Row, Vars};
use crate::{character::StartingItem, GasMask};
use anyhow::{ensure, Result};
use serde::Deserialize;

impl Inventory<'_> {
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
            !def.flags.contains("BOMB")
                && data.explosion_stats(row.kind).is_none()
                && data.pulse_tool(row.kind).is_none(),
            "a live BN explosive cannot be imported safely: {}",
            row.id
        );
        if row.active && def.use_actions.contains("CABLE_ATTACH") {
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
