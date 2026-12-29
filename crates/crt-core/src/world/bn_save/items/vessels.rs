//! What an item contains: one liquid in a vessel, or solid items that stay
//! inside it. A warning names the items that CRT must place beside it.
use super::{children, CarrierScope, Inventory, Row, StartingItem, IN_HAND};
use crate::character::FittedToolMod;
use crate::world::items::{fits_liquid, standing_vessel};
use anyhow::{ensure, Context, Result};
use serde_json::Value;

impl Inventory<'_> {
    /// A drink replaces its vessel in the list and names it as `container`.
    /// The state in `native` stays that of the vessel, the outer object.
    pub(super) fn read_liquid(
        &mut self,
        row: &Row<'_>,
        vessel: &mut StartingItem,
        flag: Option<&str>,
    ) -> Result<Option<StartingItem>> {
        let [child] = row.contents else {
            return Ok(None);
        };
        let def = row.def;
        let id = child["typeid"]
            .as_str()
            .context("missing contained item typeid")?;
        let id = super::current_id(self.data, id);
        let content = self
            .data
            .item_definition(id)
            .with_context(|| format!("unknown BN item {id}"))?;
        let Some(slot) = def
            .container
            .filter(|_| content.liquid && content.count_by_charges)
        else {
            return Ok(None);
        };
        if standing_vessel(def) {
            ensure!(
                self.native_world
                    && crate::Wave::CURRENT.reaches(crate::gates::B_OPEN_VESSELS)
                    && row.depth == 0
                    && (matches!(self.carrier_scope, Some(CarrierScope::Ground { .. }))
                        || flag == Some(IN_HAND))
                    && children(child)?.is_empty()
                    && super::count(child)?
                        .map_or(true, |n| (1..=u32::from(u16::MAX)).contains(&n)),
                "invalid liquid stack"
            );
        }
        let mut item = self.without_carrier_path(|inv| inv.item(child, flag, row.depth + 1))?;
        // A portable vessel holds at most 65,535 charges in CRT.
        let named = item.charges.unwrap_or_else(|| {
            let room = u128::from(slot.capacity_ml) * u128::from(content.stack_size)
                / (content.volume_ml as u128).max(1);
            u32::from(content.default_charges).min(u32::try_from(room).unwrap_or(u32::MAX))
        });
        let n = u16::try_from(named).unwrap_or_else(|_| {
            self.warnings
                .insert("Liquid beyond 65535 charges in one vessel was omitted.".into());
            u16::MAX
        });
        item.charges = Some(u32::from(n));
        ensure!(fits_liquid(def, content, n), "invalid liquid stack");
        // The vessel has no row of its own, so its damage rides in its state.
        let vessel_damage = if super::wear::exact() {
            vessel.damage.take()
        } else {
            None
        };
        if vessel.damage.is_some() {
            self.warnings
                .insert("Liquid container wear was omitted.".into());
        }
        if !slot.seals && def.unseals_into.is_none() {
            if def.opened_package {
                item.flags.insert("bn_opened".into());
            }
        } else if !slot.seals {
            item.flags.insert("bn_sealed".into());
            let opened = def
                .unseals_into
                .as_deref()
                .and_then(|id| self.data.item_definition(id))
                .context("unknown BN opened vessel")?;
            ensure!(
                opened
                    .container
                    .is_some_and(|s| s.watertight && content.volume_for(n) <= s.capacity_ml)
                    && opened.unseals_into.is_none(),
                "invalid opened BN vessel"
            );
        }
        item.container = Some(row.id.into());
        // The reinforcement, like `native`, stays that of the vessel.
        item.alterations = vessel.alterations.take().filter(|a| a.reinforced);
        item.native = vessel.native.take();
        if let Some(damage) = vessel_damage {
            item.native
                .get_or_insert_with(Default::default)
                .carried_damage = damage;
        }
        Ok(Some(item))
    }

    /// Empty sealed packages migrate in BN on load. Solid contents stay
    /// inside, so a filled package stays sealed.
    pub(super) fn read_package(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        if let Some(opened) = &row.def.unseals_into {
            ensure!(
                self.data.item_kind(opened).is_some(),
                "unknown BN opened vessel"
            );
            // item::deserialize: only an empty package turns into its
            // opened form. A filled one stays sealed.
            if row.contents.is_empty() {
                gear.id.clone_from(opened);
            }
        }
        for child in row.contents {
            if self.read_toolmod(row, child, gear)? {
                continue;
            }
            let child_index = gear.contents.len();
            let mut item = self.in_carrier_child(child_index, |inv| {
                inv.item(child, Some("no_auto_equip"), row.depth + 1)
            })?;
            let stored = self.stored_file(row, child);
            let inside = self
                .data
                .item_definition(&item.id)
                .is_some_and(|def| crate::world::items::stays_inside(row.def, def, &item));
            if !stored && !inside {
                self.warnings
                    .insert(format!("{}: nested solid items separated", row.id));
            } else if stored && item.native.take().is_some() {
                self.warnings
                    .insert("Variables saved on a digital file were omitted.".into());
            }
            gear.contents.push(item);
        }
        Ok(())
    }

    /// A toolmod inside a tool stays fitted. One that is conjured, ethereal or
    /// holds something is read like any other item.
    fn read_toolmod(
        &mut self,
        tool: &Row<'_>,
        child: &Value,
        gear: &mut StartingItem,
    ) -> Result<bool> {
        let data = self.data;
        let id = child["typeid"].as_str().unwrap_or_default();
        let fitted = matches!(tool.def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
            && data
                .item_definition(id)
                .is_some_and(|def| def.tool_mod.is_some())
            && children(child)?.is_empty();
        if !fitted {
            return Ok(false);
        }
        let row = Row::read(child, data, self.native_world, tool.depth + 1)?;
        if row.conjured().is_some() || row.tagged(&["ETHEREAL_ITEM"]) {
            return Ok(false);
        }
        let fixed = row.tagged(&["IRREMOVABLE"]);
        let part = self.without_carrier_path(|inv| inv.item(child, None, tool.depth + 1))?;
        gear.native
            .get_or_insert_with(Default::default)
            .toolmods
            .push(FittedToolMod {
                id: part.id,
                fixed,
                damage: part.damage.unwrap_or(0),
                vars: part.native.map(|state| state.vars).unwrap_or_default(),
            });
        Ok(true)
    }

    /// The built-in charge that the tool holds with the mods that were read.
    pub(super) fn fitted_capacity(&self, tool: &Row<'_>, gear: &StartingItem) -> u32 {
        let parts = gear.native.as_ref().map_or(&[][..], |s| &s.toolmods);
        let parts: Vec<_> = parts
            .iter()
            .filter_map(|part| self.data.item_definition(&part.id))
            .collect();
        tool.def.fitted_tool(&parts, false).capacity
    }

    /// A mission file stays on its medium and has no physical number.
    fn stored_file(&self, medium: &Row<'_>, file: &Value) -> bool {
        medium.def.flags.contains("DIGITAL_STORAGE")
            && (file["mission_id"].as_i64().is_some_and(|n| n > 0)
                || self.native_world && file["typeid"] == crate::community::ANALYSIS_FILE)
            && file["typeid"]
                .as_str()
                .and_then(|id| self.data.item_definition(id))
                .is_some_and(|d| d.flags.contains("DIGITAL"))
    }
}
