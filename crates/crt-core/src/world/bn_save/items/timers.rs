//! Items that were running when BN saved, and the clocks they carry.
use super::{Inventory, Row, Vars};
use crate::{
    character::{NativeItemState, StartingItem},
    world::items::active,
    GasMask,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;

/// BN marks every item of a spell with this tag, whatever holds the item.
fn conjured(raw: &Value) -> bool {
    let tags = raw["item_tags"].as_array();
    tags.is_some_and(|tags| tags.iter().any(|tag| tag == "ETHEREAL_ITEM"))
}

/// Take every conjured item out of `raw` at any depth, and tell whether there
/// was one. `children` reports contents of another shape later.
fn remove_conjured(raw: &mut Value) -> bool {
    // The ingredients of unfinished work are items too.
    let mut removed = false;
    if super::components::holds_work(raw) {
        if let Some(Value::Array(parts)) = raw.get_mut("components") {
            removed = remove_from(parts);
        }
    }
    let contents = match raw.get_mut("contents") {
        Some(Value::Array(items)) => Some(items),
        Some(Value::Object(pockets)) => pockets.get_mut("items").and_then(Value::as_array_mut),
        _ => None,
    };
    match contents {
        Some(items) => remove_from(items) | removed,
        None => removed,
    }
}

fn remove_from(items: &mut Vec<Value>) -> bool {
    let before = items.len();
    items.retain(|item| !conjured(item));
    let mut removed = items.len() < before;
    for item in items {
        removed |= remove_conjured(item);
    }
    removed
}

impl Inventory<'_> {
    /// Read an item for a vehicle or a resident. CRT lets no conjured item in
    /// there, where nothing would count its turns. An import leaves it out as
    /// well, also when it is inside another item, such as a blade in a sheath.
    pub(in crate::world::bn_save) fn lasting_item(
        &mut self,
        raw: &Value,
        flag: Option<&str>,
    ) -> Result<Option<StartingItem>> {
        let mut raw = raw.clone();
        let whole = !conjured(&raw);
        if !whole || remove_conjured(&mut raw) {
            self.warnings
                .insert("Conjured items in vehicles and with residents were omitted.".into());
        }
        whole.then(|| self.item(&raw, flag, 0)).transpose()
    }

    /// CRT keeps the battery of a mech like cargo. A mech with a rider needs
    /// it, so the import keeps the battery instead of its count.
    pub(in crate::world::bn_save) fn keep_mech_battery(&mut self, cell: &mut StartingItem) {
        let Some(state) = cell.native.as_mut() else {
            return;
        };
        if state.conjured.take().is_some() {
            self.warnings
                .insert("The conjured battery of a mech stays for good.".into());
        }
        cell.native = cell.native.take().and_then(NativeItemState::nonempty);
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
        if row.active && (data.lit_explosive(row.kind).is_some() || data.lit_payload(row.kind)) {
            // The record holds the time now. A count left on the item would
            // never burn down.
            let state = gear.native.get_or_insert_with(Default::default);
            if data.thrown_tool(row.kind) == Some(crate::catalog::ThrownTool::FirecrackerPack) {
                let born = row
                    .raw
                    .get("bday")
                    .map(i64::deserialize)
                    .transpose()
                    .context("invalid BN firecracker birthday")?
                    .unwrap_or(self.cataclysm);
                let age = i64::from(self.turn).saturating_sub(born).clamp(0, 2) as u16;
                let charges = super::count(row.raw)?
                    .unwrap_or(0)
                    .min(u32::from(crate::catalog::ThrownTool::BANGS))
                    as u8;
                state.fuse = Some(if charges == 0 { 1 } else { 3 - age });
                state.rounds = Some(charges);
            } else {
                state.fuse = Some(row.fuse(def.turns_per_charge)?);
            }
            gear.charges = None;
            self.warnings.insert(
                "Lit explosives keep their remaining fuse. It waits while the explosive \
                 is in a vehicle, with someone else or on another floor."
                    .into(),
            );
        } else if row.active
            && self.emitters_enabled
            && counter > 0
            && def.countdown_interval > 0
            && !def.emits.is_empty()
        {
            // BN counts the time that is left, CRT the time that has passed.
            let left = (counter as u32).min(def.countdown_interval);
            gear.native.get_or_insert_with(Default::default).running =
                Some(def.countdown_interval - left);
        } else if row.active
            && (def.flags.contains("BOMB")
                || def.canister
                || data.timed_blast(row.kind).is_some()
                || def.use_actions.contains("MOLOTOV_LIT"))
        {
            self.warnings.insert(format!(
                "The {} will not go off, because this game has no rule for its \
                 gas or flash. Its remaining fuse was dropped.",
                row.def.name
            ));
        } else if row.active && def.use_actions.contains("CABLE_ATTACH") {
            self.warnings
                .insert("Loose active cables keep their charge but start disconnected.".into());
        } else if data.food_stats(row.kind).is_none() && (gear.gas_mask.is_none() || counter != 0) {
            if !self.active_tools_enabled {
                self.warnings
                    .insert("Active tools and non-food item timers are not resumed.".into());
            } else {
                let def = row.def;
                let can_run = active::is_tool(def)
                    && (active::cannot_run(def, &def.tool_cells).is_none()
                        || self.suits_enabled && active::suit_runs(def)
                        || self.rebreathers_run && active::is_rebreather(def))
                    && active::left_running(data, row.id);
                if counter > 0 {
                    let state = gear.native.get_or_insert_with(Default::default);
                    state.counter = Some(counter as u32);
                    if !can_run {
                        self.warnings.insert(format!(
                            "The {} keeps its remaining timer, but this game has no rule for its active effect.",
                            def.name
                        ));
                    }
                }
                if row.active && can_run {
                    let state = gear.native.get_or_insert_with(Default::default);
                    let used = if def.turns_per_charge > 0 {
                        let ticks = row
                            .raw
                            .get("turns_active")
                            .map(i64::deserialize)
                            .transpose()
                            .context("invalid BN active tool ticks")?
                            .unwrap_or(0);
                        ticks.clamp(0, i64::from(def.turns_per_charge)) as u32
                    } else {
                        0
                    };
                    state.running = Some(used);
                    if def.tool_capacity > 0 && gear.charges.is_none() {
                        gear.charges = Some(0);
                    }
                } else if row.active && counter <= 0 {
                    self.warnings.insert(format!(
                        "The {} has no active rule in this game; its state was preserved.",
                        def.name
                    ));
                }
            }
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
