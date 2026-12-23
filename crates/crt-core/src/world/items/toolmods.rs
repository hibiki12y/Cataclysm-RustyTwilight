//! Fitting a toolmod into a tool and taking it out again, as
//! `iuse::toolmod_attach`, `toolmod_add_finish` and `iuse::remove_all_mods`,
//! and what a fitted mod changes for every rule that powers a tool.
//!
//! A fitted mod is part of the `NativeItemState` of its tool and has no id of
//! its own, so it follows the tool everywhere.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};

use super::{Item, World};
use crate::{
    catalog::FittedTool,
    character::{FittedToolMod, StartingItem},
    crafting::RecipeCatalog,
    gates, ItemDefinition, Point, Side,
};

const SCREW: &str = "SCREW";
/// `itype::damage_max` in the units of the files, its largest value.
const MOST_DAMAGE: u32 = 4000;
/// BN's `ACT_TOOLMOD_ADD` costs 99 moves at the normal speed.
const FIT_MOVES: u32 = 99;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolModJob {
    Fit { part: u64 },
    Remove,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolModDenial {
    /// A cell is inside the tool.
    HoldsCell,
    Running,
    /// The built-in charge cannot be taken out.
    Charged {
        rechargeable: bool,
    },
    Conjured,
    NoScrewdriver,
    /// The screwdriver has less than one use of this many charges.
    WeakScrewdriver(u32),
    /// Neither the pockets nor the square of the survivor take the mod.
    NoRoom,
}

/// One pair that the survivor can work on, or could after curing the reason.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToolModOffer {
    pub tool: u64,
    pub kind: Item,
    pub job: ToolModJob,
    /// The mod that goes in or comes out.
    pub part: Item,
    /// Built-in charge of the tool that is discarded first.
    pub lost_charge: u32,
    /// BN moves, before the speed of the survivor.
    pub moves: u32,
    pub denial: Option<ToolModDenial>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToolModReport {
    pub tool: Item,
    pub part: Item,
    pub job: ToolModJob,
    pub lost_charge: u32,
    /// The removed mod did not fit into the pockets.
    pub dropped: bool,
}

impl<'a> World<'a> {
    pub fn toolmods_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_TOOLMODS)
    }

    /// The mods inside an item.
    pub fn toolmods(&self, id: u64) -> &[FittedToolMod] {
        self.item_state(id)
            .map_or(&[], |state| state.toolmods.as_slice())
    }

    /// Whether a UPS can power a tool. `items-ups` turns this into its gate:
    /// until then a UPS mod must not take the magazines of a tool away.
    fn tool_ups_enabled(&self) -> bool {
        false
    }

    /// The magazines and the reservoir of a tool type with these mods. An
    /// earlier campaign has the plain values of the type.
    pub(in crate::world) fn fitted_kind(
        &self,
        kind: Item,
        parts: &[FittedToolMod],
    ) -> Option<FittedTool<'a>> {
        let data = self.map.catalog();
        let def = data.definition_for_item(kind)?;
        // No adaptor fits a tool that burns gas, so its tanks stay the same.
        let gas = def.tool_cells.is_empty() && !self.cells_of(def).is_empty();
        if gas || !self.toolmods_enabled() {
            return Some(FittedTool {
                cells: self.cells_of(def),
                capacity: def.tool_capacity,
                gas,
            });
        }
        let parts: Vec<&ItemDefinition> = parts
            .iter()
            .filter_map(|part| data.item_definition(&part.id))
            .collect();
        Some(def.fitted_tool(&parts, self.tool_ups_enabled()))
    }

    fn fitted(&self, id: u64) -> Option<FittedTool<'a>> {
        self.fitted_kind(self.kind_anywhere(id)?, self.toolmods(id))
    }

    /// The built-in charge that the tool can hold.
    pub fn tool_capacity(&self, id: u64) -> u32 {
        self.fitted(id).map_or(0, |tool| tool.capacity)
    }

    /// The detachable magazines that power the tool, tanks of gas included.
    pub fn tool_cells(&self, id: u64) -> Option<&'a BTreeSet<String>> {
        Some(self.fitted(id)?.cells)
    }

    /// The same without the tanks of gas.
    pub(in crate::world) fn battery_cells(&self, id: u64) -> Option<&'a BTreeSet<String>> {
        let tool = self.fitted(id).filter(|tool| !tool.gas)?;
        Some(tool.cells)
    }

    /// Whether the magazine `cell` powers the tool `id`.
    pub(in crate::world) fn tool_takes(&self, id: u64, cell: Item) -> bool {
        self.tool_cells(id)
            .is_some_and(|cells| cells.contains(self.item_id(cell)))
    }

    fn screw_quality(&self, recipes: &RecipeCatalog, kind: Item) -> bool {
        recipes
            .quality(self.item_id(kind), SCREW)
            .is_some_and(|level| level >= 1)
    }

    /// The reason why no carried item can turn the screws.
    fn screwdriver(&self, recipes: &RecipeCatalog) -> Option<ToolModDenial> {
        let mut needs = None;
        for it in self.instances().filter(|it| it.position.is_none()) {
            if !self.screw_quality(recipes, it.kind) {
                continue;
            }
            let uses = self
                .item_definition(it.kind)
                .map_or(0, |def| def.charges_per_use);
            let cell = || {
                self.instances().any(|cell| {
                    cell.position.is_none()
                        && self.tool_takes(it.id, cell.kind)
                        && self.battery(cell.id).is_some_and(|b| b.charges >= uses)
                })
            };
            if uses == 0 || self.tool_charges(it.id).is_some_and(|n| n >= uses) || cell() {
                return None;
            }
            needs = Some(uses);
        }
        Some(needs.map_or(ToolModDenial::NoScrewdriver, ToolModDenial::WeakScrewdriver))
    }

    /// `item_reload_cost` of the discarded charge, halved as in `unload_item`.
    fn unload_moves(&self, charges: u32) -> u32 {
        if charges == 0 {
            return 0;
        }
        let battery = self.map.catalog().item_definition("battery");
        let charges = u16::try_from(charges).unwrap_or(u16::MAX);
        let volume = battery.map_or(0, |def| def.volume_for(charges));
        let hands = self
            .hand_encumbrance(Side::Left)
            .min(self.hand_encumbrance(Side::Right));
        ((volume / 20).min(200) as u32 + hands).min(400) / 2 + 50
    }

    /// Why the charge inside cannot be discarded.
    fn sealed_charge(&self, id: u64) -> Option<ToolModDenial> {
        let kind = self.kind_anywhere(id)?;
        let def = self.item_definition(kind)?;
        if self.tool_charges(id).unwrap_or(0) == 0 {
            return None;
        }
        let flag = |name: &str| {
            def.flags.contains(name)
                || self.toolmods(id).iter().any(|part| {
                    let part = self.map.catalog().item_definition(&part.id);
                    ItemDefinition::mod_flag_inherits(name)
                        && part.is_some_and(|part| part.flags.contains(name))
                })
        };
        flag("NO_UNLOAD").then(|| ToolModDenial::Charged {
            rechargeable: flag("RECHARGE") || flag("USE_UPS"),
        })
    }

    fn toolmod_busy(&self, id: u64) -> Option<ToolModDenial> {
        if self.conjured_seconds(id).is_some() {
            Some(ToolModDenial::Conjured)
        } else if self.tool_running(id) {
            Some(ToolModDenial::Running)
        } else if self.items.ammo.installed.contains_key(&id)
            || self.nested(id).any(|child| {
                self.item_definition(child.kind)
                    .is_some_and(|d| d.battery.is_some())
            })
        {
            Some(ToolModDenial::HoldsCell)
        } else {
            None
        }
    }

    /// The pair without a look at the survivor's time. None if BN would not
    /// list the tool.
    fn fit_offer(&self, tool: u64, part: u64) -> Option<ToolModOffer> {
        let data = self.map.catalog();
        let item = self.instance(tool)?;
        let fitting = self.instance(part)?;
        if tool == part
            || fitting.position.is_some()
            || fitting.equipped
            || item.position.is_some_and(|p| !self.can_access_items(p))
            || !self.toolmods(tool).is_empty()
        {
            return None;
        }
        let def = data.definition_for_item(item.kind)?;
        let slot = data.definition_for_item(fitting.kind)?;
        if !slot.tool_mod.as_ref().is_some_and(|m| m.usable()) || !def.takes_tool_mod(slot) {
            return None;
        }
        let denial = self
            .conjured_seconds(part)
            .map(|_| ToolModDenial::Conjured)
            .or_else(|| self.toolmod_busy(tool))
            .or_else(|| self.sealed_charge(tool));
        let lost_charge = if denial.is_none() {
            self.tool_charges(tool).unwrap_or(0)
        } else {
            0
        };
        Some(ToolModOffer {
            tool,
            kind: item.kind,
            job: ToolModJob::Fit { part },
            part: fitting.kind,
            lost_charge,
            moves: FIT_MOVES + self.unload_moves(lost_charge),
            denial,
        })
    }

    fn remove_offer(&self, recipes: &RecipeCatalog, tool: u64) -> Option<ToolModOffer> {
        let item = self.instance(tool)?;
        if item.position.is_some_and(|p| !self.can_access_items(p)) {
            return None;
        }
        let entry = self.toolmods(tool).iter().find(|part| !part.fixed)?;
        let part = self.map.catalog().item_kind(&entry.id)?;
        let denial = self
            .toolmod_busy(tool)
            .or_else(|| self.screwdriver(recipes))
            .or_else(|| self.sealed_charge(tool))
            .or_else(|| self.removal_square(part).err());
        let lost_charge = if denial.is_none() {
            self.tool_charges(tool).unwrap_or(0)
        } else {
            0
        };
        Some(ToolModOffer {
            tool,
            kind: item.kind,
            job: ToolModJob::Remove,
            part,
            lost_charge,
            moves: self.unload_moves(lost_charge),
            denial,
        })
    }

    /// Where a removed mod goes: None for the pockets.
    fn removal_square(&self, part: Item) -> Result<Option<Point>, ToolModDenial> {
        if self.can_store(part, 1, false) {
            Ok(None)
        } else if self.can_drop_at(self.player) {
            Ok(Some(self.player))
        } else {
            Err(ToolModDenial::NoRoom)
        }
    }

    fn can_work_on_toolmods(&self) -> bool {
        self.toolmods_enabled()
            && self.hp > 0
            && !self.boarded_vehicle().is_some_and(|v| v.speed != 0)
    }

    /// Every removal and every pair to fit, removals first, by the ids of the
    /// tool and the mod.
    pub fn toolmod_offers(&self, recipes: &RecipeCatalog) -> Vec<ToolModOffer> {
        if !self.can_work_on_toolmods() {
            return Vec::new();
        }
        let all: Vec<_> = self.instances().collect();
        let mut offers: Vec<_> = all
            .iter()
            .filter_map(|it| self.remove_offer(recipes, it.id))
            .collect();
        let parts: Vec<_> = all
            .iter()
            .filter(|it| {
                self.item_definition(it.kind)
                    .is_some_and(|d| d.tool_mod.as_ref().is_some_and(|m| m.usable()))
            })
            .map(|it| it.id)
            .collect();
        for it in &all {
            offers.extend(parts.iter().filter_map(|&part| self.fit_offer(it.id, part)));
        }
        offers
    }

    /// Fit a mod or take one out. A refusal changes nothing.
    pub fn work_on_toolmod(
        &mut self,
        recipes: &RecipeCatalog,
        tool: u64,
        job: ToolModJob,
    ) -> Result<ToolModReport> {
        ensure!(self.can_work_on_toolmods(), "tools cannot be modified now");
        let offer = match job {
            ToolModJob::Fit { part } => self.fit_offer(tool, part),
            ToolModJob::Remove => self.remove_offer(recipes, tool),
        };
        let offer = offer.context("no such modification")?;
        if let Some(denial) = offer.denial {
            bail!("the tool cannot be modified now: {denial:?}");
        }
        let elapsed = self.elapsed_cost(offer.moves);
        let mut next = self.clone();
        let dropped = match job {
            ToolModJob::Fit { part } => {
                next.fit_toolmod(tool, part, offer.lost_charge)?;
                false
            }
            ToolModJob::Remove => next.remove_toolmod(tool, offer.lost_charge)?,
        };
        next.invalidate_visibility();
        if elapsed > 0 {
            next.work(elapsed)?;
        } else {
            next.reset_aim();
            next.clear_action_feedback();
            next.observe();
        }
        *self = next;
        Ok(ToolModReport {
            tool: offer.kind,
            part: offer.part,
            job,
            lost_charge: offer.lost_charge,
            dropped,
        })
    }

    fn fit_toolmod(&mut self, tool: u64, part: u64, lost: u32) -> Result<()> {
        let kind = self.instance(part).context("no such mod")?.kind;
        let id = self.item_id(kind).to_owned();
        // Read the mod before it is consumed.
        let state = self.item_state(part).cloned().unwrap_or_default();
        let damage = self.items.batch(part).map_or(0, |(_, b)| b.damage);
        self.items.isolate(part);
        self.items.consume_one(part);
        let mod_part = FittedToolMod {
            id,
            fixed: true,
            damage,
            vars: state.vars,
        };
        self.items.isolate(tool);
        self.update_item_state(tool, |state| state.toolmods.push(mod_part))?;
        let capacity = self.tool_capacity(tool);
        let batch = self.items.isolate(tool);
        if capacity == 0 {
            batch.stored_charges = None;
        } else if lost > 0 {
            batch.stored_charges = Some(0);
        }
        Ok(())
    }

    fn remove_toolmod(&mut self, tool: u64, lost: u32) -> Result<bool> {
        self.items.isolate(tool);
        let index = self.toolmods(tool).iter().position(|part| !part.fixed);
        let entry = self.toolmods(tool)[index.context("no removable mod")?].clone();
        let kind = self
            .map
            .catalog()
            .item_kind(&entry.id)
            .context("unknown toolmod")?;
        let square = match self.removal_square(kind) {
            Ok(square) => square,
            Err(denial) => bail!("no place for the mod: {denial:?}"),
        };
        self.update_item_state(tool, |state| {
            state.toolmods.remove(index.expect("found above"));
        })?;
        let capacity = self.tool_capacity(tool);
        let batch = self.items.isolate(tool);
        if capacity == 0 {
            batch.stored_charges = None;
        } else if lost > 0 || batch.stored_charges.is_none() {
            batch.stored_charges = Some(0);
        }
        self.release_part(kind, &entry, square)?;
        Ok(square.is_some())
    }

    /// Make the loose item of a fitted mod again.
    fn release_part(
        &mut self,
        kind: Item,
        entry: &FittedToolMod,
        square: Option<Point>,
    ) -> Result<()> {
        let id = self.insert_items(kind, 1, square)?;
        if entry.damage > 0 {
            self.items.isolate(id).damage = entry.damage.min(self.damage_limit(kind));
        }
        if !entry.vars.is_empty() {
            let vars = entry.vars.clone();
            self.update_item_state(id, |state| state.vars = vars)?;
        }
        Ok(())
    }

    /// The mods of a tool that is about to end come out onto `square`.
    /// Dismantling gives back only those that are not fixed; a repair that
    /// destroys the tool drops all of them.
    pub(in crate::world) fn release_toolmods(
        &mut self,
        tool: u64,
        fixed_too: bool,
        square: Point,
    ) -> Result<()> {
        let parts: Vec<_> = self
            .toolmods(tool)
            .iter()
            .filter(|part| fixed_too || !part.fixed)
            .cloned()
            .collect();
        for entry in parts {
            let kind = self
                .map
                .catalog()
                .item_kind(&entry.id)
                .context("unknown toolmod")?;
            self.release_part(kind, &entry, Some(square))?;
        }
        Ok(())
    }

    /// The removable mods of a tool that is cut up go to the survivor, or onto
    /// `square` if he cannot carry them. The fixed ones stay inside and are
    /// lost with it.
    pub(in crate::world) fn unload_toolmods(&mut self, tool: u64, square: Point) -> Result<()> {
        let parts = self.toolmods(tool).iter().filter(|part| !part.fixed);
        let parts: Vec<_> = parts.cloned().collect();
        if parts.is_empty() {
            return Ok(());
        }
        self.update_item_state(tool, |state| state.toolmods.retain(|part| part.fixed))?;
        for entry in parts {
            let data = self.map.catalog();
            let kind = data.item_kind(&entry.id).context("unknown toolmod")?;
            let volume = self.item_definition(kind).map_or(0, |d| d.volume_for(1));
            let place = self.return_location(volume).unwrap_or(Some(square));
            self.release_part(kind, &entry, place)?;
        }
        Ok(())
    }

    /// A profession can start with a mod inside a tool, as `contents-item`.
    /// BN puts it there without the tag, so it can be taken out. False for
    /// everything else.
    pub(in crate::world) fn fit_starting_toolmod(
        &mut self,
        tool: u64,
        kind: Item,
        child: &StartingItem,
    ) -> Result<bool> {
        let plain = child.count == 1 && child.native.is_none() && child.contents.is_empty();
        let data = self.map.catalog();
        let is_mod = data
            .item_definition(&child.id)
            .is_some_and(|def| def.tool_mod.is_some());
        let is_tool = self
            .item_definition(kind)
            .is_some_and(|def| matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR"));
        if !(self.toolmods_enabled() && plain && is_mod && is_tool) {
            return Ok(false);
        }
        let part = FittedToolMod {
            id: child.id.clone(),
            ..Default::default()
        };
        self.update_item_state(tool, |state| state.toolmods.push(part))?;
        Ok(true)
    }

    /// The mods in the state of an item that a save brings. Only the shape is
    /// checked: BN can hold a mod that does not fit, or two.
    pub(in crate::world) fn check_toolmods(
        &self,
        kind: Item,
        parts: &[FittedToolMod],
        single: bool,
    ) -> Result<()> {
        if parts.is_empty() {
            return Ok(());
        }
        ensure!(
            self.toolmods_enabled() && single,
            "unexpected tool modification"
        );
        ensure!(
            self.item_definition(kind)
                .is_some_and(|d| matches!(d.kind.as_str(), "TOOL" | "TOOL_ARMOR")),
            "a tool modification needs a tool"
        );
        for part in parts {
            let found = self.map.catalog().item_kind(&part.id);
            let found = found.filter(|&kind| {
                self.item_definition(kind)
                    .is_some_and(|d| d.tool_mod.is_some())
            });
            found.with_context(|| format!("unknown tool modification {}", part.id))?;
            ensure!(
                part.damage <= MOST_DAMAGE,
                "invalid damage of a tool modification"
            );
        }
        Ok(())
    }

    /// The weight of the mods inside, and their volume in a flexible tool.
    pub(in crate::world) fn add_toolmods(&self, id: u64, kind: Item, size: &mut (u64, u64)) {
        let flexible = self
            .item_definition(kind)
            .and_then(|def| def.container)
            .is_some_and(|slot| !slot.rigid);
        for part in self.toolmods(id) {
            let Some(def) = self.map.catalog().item_definition(&part.id) else {
                continue;
            };
            size.0 = size.0.saturating_add(def.weight_for(1));
            if flexible {
                size.1 = size.1.saturating_add(def.volume_for(1));
            }
        }
    }
}
