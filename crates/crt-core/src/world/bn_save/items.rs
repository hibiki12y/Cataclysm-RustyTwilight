//! Read one saved BN item, with everything inside it, into a [`StartingItem`].
//!
//! BN keeps all the state of an item in one record. Each module below owns
//! the fields of one subject and writes them into the same `StartingItem`, so
//! a rule that reads one more field changes a single module:
//!
//! - `wear`: damage, the fit and size of a garment and the arm of a shield.
//! - `timers`: active items, countdowns, gas masks and the relic clock.
//! - `food`: rot, poisoned water and unsafe food.
//! - `vessels`: contained liquids, opened packages and nested solid items.
//! - `corpses`: whose body a corpse is, and what was done to it.
//! - `vars`: `item_vars`, and what no other module reads.
//!
//! The walk itself and the loaded parts of guns are in this file.
mod components;
mod corpses;
mod food;
mod timers;
mod vars;
mod vessels;
mod wear;
pub(super) use corpses::any_corpse;
pub(super) use vars::MAX_STATE_BYTES;
pub(super) use wear::read_shield_side;

use super::{cages::Carried, StartingItem};
use crate::{
    world::{carriers::CAPTURE, gates, items::DUSTY, Item, Wave},
    Catalog, ItemDefinition,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use vars::Vars;

/// The flag of an item that somebody holds in the hands.
pub(in crate::world) const IN_HAND: &str = "auto_wield";

/// Where an imported item sits so a carrier inside it keeps its exact path.
#[derive(Clone, Copy, Debug)]
pub(super) enum CarrierScope {
    Profile,
    Ground { zone: usize, stack: usize },
}

/// Shared by all items that one importer reads, so that the limits on their
/// number and state and the list of warnings cover the whole save.
pub(super) struct Inventory<'a> {
    pub(super) turn: u32,
    pub(super) native_world: bool,
    /// Whether `gates::ANIMAL_CARRIER_IMPORT` allows non-quest animal carriers.
    pub(super) carriers_enabled: bool,
    /// Whether `gates::NPC_STARTING_GEAR` keeps resident weapons/ammo/tools in
    /// `NpcGear.carried` instead of abstract `stock`.
    pub(super) keep_resident_gear: bool,
    /// Whether `gates::B_VEHICLE_CONTENTS` imports non-fuel vehicle part contents.
    pub(super) vehicle_contents_enabled: bool,
    /// Whether `gates::V_FLIGHT` imports solid-fuel bunker contents as fuel.
    pub(super) flight_enabled: bool,
    /// Whether `gates::B_ACTIVE_TOOLS` imports running tools and non-food timers.
    pub(super) active_tools_enabled: bool,
    /// Whether `gates::ITEMS_RUNNING_EFFECTS` lets an armed canister go on.
    pub(super) emitters_enabled: bool,
    /// Worn suits that ran in BN keep running.
    pub(super) suits_enabled: bool,
    /// Worn rebreathers that ran in BN keep running.
    pub(super) rebreathers_run: bool,
    /// Whether `gates::ITEMS_CLOTHING_MODS` keeps the mods sewn into a garment.
    pub(super) tailoring_enabled: bool,
    /// Whether `gates::ANIMAL_FISHING` goes on with the set fish traps.
    pub(super) traps_enabled: bool,
    /// Whether `gates::ITEMS_FERMENTERS_MILL` goes on with running
    /// millstones and smoking racks.
    pub(super) runs_enabled: bool,
    /// Whether `gates::BAG_GROUPS` keeps what was put down with a bag.
    pub(super) bags_enabled: bool,
    /// BN leaves the birthday out of an item that is as old as the cataclysm.
    pub(super) cataclysm: i64,
    pub(super) data: &'a Catalog,
    pub(super) warnings: &'a mut BTreeSet<String>,
    /// Item records that the caller still accepts.
    pub(super) items: super::nearby::Budget,
    /// Records read, also those of rejected neighbors.
    pub(super) read: super::nearby::Budget,
    /// Room left for records of item variables. Unlike too many items, more
    /// text than this does not stop the import.
    pub(super) state_bytes: usize,
    /// Room left for the ingredients of unfinished items.
    pub(super) parts: super::nearby::Budget,
    /// The name of the survivor, whose mark on fetched items CRT writes as
    /// its own. None leaves every mark as BN saved it.
    pub(super) owner: Option<&'a str>,
    /// Whether this import targets `npc-combat-shooting` (reads BN `recoil`).
    pub(super) shooting: bool,
    /// Whether `gates::ITEMS_IMPORT_STATE` allows reading `I20` item extras.
    pub(super) import_state: bool,
    /// Whether `gates::ITEMS_OWNERSHIP` keeps the factions of saved items.
    pub(super) ownership: bool,
    /// Active location/path while walking profile or ground items.
    pub(super) carrier_scope: Option<CarrierScope>,
    pub(super) carrier_path: Vec<usize>,
    /// General carriers collected while reading this scope.
    pub(super) carried: Vec<Carried>,
}

impl Inventory<'_> {
    /// Run `f` without tracking a carrier path (used for monster equipment).
    pub(super) fn without_carrier_path<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let scope = self.carrier_scope.take();
        let path = std::mem::take(&mut self.carrier_path);
        let result = f(self);
        self.carrier_scope = scope;
        self.carrier_path = path;
        result
    }

    pub(super) fn in_profile_slot<T>(
        &mut self,
        slot: usize,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let prev_scope = self.carrier_scope.replace(CarrierScope::Profile);
        let prev_path = std::mem::replace(&mut self.carrier_path, vec![slot]);
        let result = f(self);
        self.carrier_scope = prev_scope;
        self.carrier_path = prev_path;
        result
    }

    pub(super) fn in_ground_slot<T>(
        &mut self,
        zone: usize,
        stack: usize,
        slot: usize,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let prev_scope = self
            .carrier_scope
            .replace(CarrierScope::Ground { zone, stack });
        let prev_path = std::mem::replace(&mut self.carrier_path, vec![slot]);
        let result = f(self);
        self.carrier_scope = prev_scope;
        self.carrier_path = prev_path;
        result
    }

    pub(super) fn in_carrier_child<T>(
        &mut self,
        index: usize,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        if self.carrier_scope.is_none() {
            return f(self);
        }
        self.carrier_path.push(index);
        let result = f(self);
        self.carrier_path.pop();
        result
    }
}

/// One saved item together with the definitions every step asks for.
struct Row<'r> {
    raw: &'r Value,
    id: &'r str,
    def: &'r ItemDefinition,
    kind: Item,
    vars: Vars<'r>,
    tags: Vec<String>,
    contents: &'r [Value],
    active: bool,
    depth: u8,
    /// An empty robot item that lies loose in a native world. BN's
    /// monster::to_item wrote its damage, its label and its loyalty.
    robot: bool,
}

pub(super) fn children(item: &Value) -> Result<&[Value]> {
    match item.get("contents") {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .or_else(|| v["items"].as_array())
            .map(Vec::as_slice)
            .context("unsupported BN contents"),
    }
}

/// BN reads `charges` into an `int` and raises a negative value to zero.
pub(super) fn count(item: &Value) -> Result<Option<u32>> {
    item.get("charges")
        .map(|v| {
            i32::deserialize(v)
                .map(|n| u32::try_from(n).unwrap_or(0))
                .context("invalid BN item charges")
        })
        .transpose()
}

/// BN's `item::INFINITE_CHARGES`. CRT has no endless stack.
const ENDLESS: u32 = i32::MAX as u32;
pub(super) const ENDLESS_WARNING: &str = "An endless BN stack was imported as a finite one.";
const FOLDED_WARNING: &str = "A folded vehicle stays an item and cannot be unfolded.";

fn mission_tag(value: Option<&Value>) -> Result<Option<i32>> {
    match value.map(i32::deserialize).transpose()?.unwrap_or(-1) {
        -1 => Ok(None),
        n if n > 0 => Ok(Some(n)),
        _ => anyhow::bail!("invalid BN mission tag"),
    }
}

/// BN migrates old ids of an item when it loads it. Only split armor is
/// taken over: other migrations also change contents, charges or flags.
pub(super) fn current_id<'r>(data: &'r Catalog, id: &'r str) -> &'r str {
    if data.item_kind(id).is_some() {
        return id;
    }
    data.recipe_catalog()
        .ok()
        .and_then(|recipes| recipes.replacement(id))
        .filter(|new| {
            data.item_kind(new)
                .is_some_and(|kind| data.split_armor(kind).is_some())
        })
        .unwrap_or(id)
}

impl<'r> Row<'r> {
    fn read(raw: &'r Value, data: &'r Catalog, native_world: bool, depth: u8) -> Result<Self> {
        let vars = Vars::read(raw);
        let id = raw["typeid"].as_str().context("missing BN item typeid")?;
        let id = current_id(data, id);
        let def = data
            .item_definition(id)
            .with_context(|| format!("unknown BN item {id}"))?;
        let kind = data.item_kind(id).context("missing BN item")?;
        let contents = children(raw)?;
        let tags = raw
            .get("item_tags")
            .map(Vec::<String>::deserialize)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            tags.len() <= 256
                && tags
                    .iter()
                    .all(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)),
            "invalid BN item tags"
        );
        Ok(Self {
            raw,
            id,
            def,
            kind,
            vars,
            tags,
            contents,
            active: raw
                .get("active")
                .map(bool::deserialize)
                .transpose()?
                .unwrap_or(false),
            depth,
            robot: native_world
                && depth == 0
                && contents.is_empty()
                && data
                    .monster_definitions()
                    .any(|d| d.revert_to_itype.as_deref() == Some(id)),
        })
    }

    fn tagged(&self, names: &[&str]) -> bool {
        self.tags.iter().any(|tag| names.contains(&tag.as_str()))
    }
}

impl Inventory<'_> {
    pub(super) fn item(
        &mut self,
        raw: &Value,
        flag: Option<&str>,
        depth: u8,
    ) -> Result<StartingItem> {
        self.charge_item()?;
        ensure!(depth < 24, "BN item nesting too deep");
        let row = Row::read(raw, self.data, self.native_world, depth)?;
        let has_contained = row.vars.get("contained_json").is_some();
        let has_name = row.vars.get("contained_name").is_some();
        if has_contained || has_name {
            ensure!(
                self.native_world && self.carriers_enabled && self.carrier_scope.is_some(),
                "occupied BN carriers require a top-level player slot and world import"
            );
            let raw_json = row
                .vars
                .get("contained_json")
                .context("missing BN contained_json")?
                .as_str()
                .context("invalid BN contained_json")?;
            ensure!(
                row.def.use_actions.contains(CAPTURE) && row.contents.is_empty(),
                "unsupported BN animal carrier"
            );
            let capacity = row
                .def
                .creature_capacity
                .context("BN carrier has no creature capacity")?;
            super::cages::check_carrier_vars(&row.raw["item_vars"])?;
            let animal = super::nearby::ContainedAnimal::read(raw_json, self, capacity)?;
            let place = match self.carrier_scope.expect("checked scope") {
                CarrierScope::Profile => super::CarrierPlace::Profile(self.carrier_path.clone()),
                CarrierScope::Ground { zone, stack } => super::CarrierPlace::Ground {
                    zone,
                    stack,
                    path: self.carrier_path.clone(),
                },
            };
            self.carried.push(Carried { place, animal });
        }
        let mut gear = StartingItem {
            id: row.id.to_owned(),
            count: 1,
            // BN raises a negative batch to zero. The work reads it.
            charges: if row.unfinished() { None } else { count(raw)? },
            mission_uid: mission_tag(raw.get("mission_id"))?,
            flags: flag.into_iter().map(str::to_owned).collect(),
            native: self.unread_state(&row),
            ..Default::default()
        };
        if self.read_corpse(&row, &mut gear)? {
            self.read_package(&row, &mut gear)?;
            return Ok(gear);
        }
        self.read_burnt(&row, &mut gear)?;
        if self.import_state {
            super::item_state::read_item_extras(row.raw, row.id, &mut gear)?;
        }
        self.read_wear(&row, &mut gear)?;
        if row.unfinished() {
            // The counter is progress and the tags come from an ingredient:
            // no timer and no food rule applies.
            self.read_craft(&row, &mut gear);
            self.read_package(&row, &mut gear)?;
            return Ok(gear);
        }
        self.read_faults(&row, &mut gear)?;
        self.read_timers(&row, &mut gear)?;
        self.read_robot(&row, &mut gear)?;
        self.read_food(&row, &mut gear)?;
        if row.def.battery.is_some() {
            self.read_battery(&row, &mut gear)?;
            return Ok(gear);
        }
        if self.data.gun_stats(row.kind).is_some()
            || self.data.magazine_stats(row.kind).is_some()
            || self.ups_row(row.kind)
        {
            self.read_firearm(&row, &mut gear)?;
            return Ok(gear);
        }
        if let Some(liquid) = self.read_liquid(&row, &mut gear, flag)? {
            return Ok(liquid);
        }
        self.read_package(&row, &mut gear)?;
        // BN keeps the parts in the item. CRT builds no vehicle from them.
        if row.raw["typeid"] == "generic_folded_vehicle" {
            self.warnings.insert(FOLDED_WARNING.into());
        }
        if row.def.count_by_charges {
            // BN gives a counted item without charges its default.
            gear.charges = gear.charges.filter(|&n| n > 0);
            let n = gear.charges.unwrap_or(u32::from(row.def.default_charges));
            ensure!(n > 0, "invalid BN stack");
            if n == ENDLESS {
                self.warnings.insert(ENDLESS_WARNING.into());
            }
        } else if row.def.tool_capacity > 0 {
            // BN omits a zero charge count. The catalog initial_charges
            // apply to a newly spawned tool, not to a depleted saved one.
            let fuel = gear.charges.unwrap_or(0);
            let capacity = self.fitted_capacity(&row, &gear);
            if capacity == 0 {
                // Only Lua or an edited save keeps a charge beside an adaptor.
                if fuel > 0 {
                    self.warnings.insert(format!(
                        "The {} takes cells now. Its built-in charge was omitted.",
                        row.id
                    ));
                }
                gear.charges = None;
            } else {
                ensure!(fuel <= capacity, "tool over capacity");
                gear.charges = Some(fuel);
            }
        }
        Ok(gear)
    }

    /// Count one item record against both budgets.
    pub(super) fn charge_item(&mut self) -> Result<()> {
        self.items.take(1)?;
        self.read.take(1)?;
        Ok(())
    }

    /// The charges of a nested stack. A missing or zero value of a counted
    /// type becomes the default, at most what the holder takes.
    pub(super) fn child_charges(&self, child: &Value, room: u32) -> Result<u32> {
        let named = count(child)?.filter(|&n| n > 0);
        let def = child["typeid"]
            .as_str()
            .and_then(|id| self.data.item_definition(id))
            .filter(|def| def.count_by_charges);
        Ok(named.unwrap_or_else(|| def.map_or(0, |d| u32::from(d.default_charges).min(room))))
    }

    /// A cell holds its charge as a nested stack of `battery` ammunition.
    fn read_battery(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let cell = row.def.battery.context("missing battery definition")?;
        if let [child] = row.contents {
            ensure!(
                child["typeid"] == "battery",
                "unsupported nested battery ammo"
            );
            gear.charges = Some(self.child_charges(child, cell.capacity)?);
        } else {
            ensure!(row.contents.is_empty(), "multiple nested battery stacks");
        }
        let charges = gear.charges.unwrap_or(0);
        ensure!(charges <= cell.capacity, "battery over capacity");
        gear.relic_turn = self.relic_clock(row)?;
        gear.charges = Some(charges);
        Ok(())
    }

    /// Resolve conversions before validating the magazine. Native BN
    /// contents may put the magazine before or after a fitted part.
    fn read_gun_mods(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<Vec<Item>> {
        let mut mods = Vec::new();
        for child in row.contents {
            let Some(kind) = child["typeid"]
                .as_str()
                .and_then(|id| self.data.item_kind(id))
            else {
                continue;
            };
            if self.integral_part(row, kind) {
                ensure!(
                    children(child)?.is_empty() && count(child)?.unwrap_or_default() == 0,
                    "unsupported loaded integral gunmod"
                );
                continue;
            }
            if self.data.ups_part(row.kind, kind) && self.ups_row(row.kind) {
                let part = self.item(child, None, row.depth + 1)?;
                mods.push(kind);
                gear.gun_mods.push(part);
                continue;
            }
            if self.data.gun_stats(row.kind).is_some() && self.aux_part(kind) {
                gear.gun_mods
                    .push(self.auxiliary_part(child, row.depth + 1)?);
                mods.push(kind);
                continue;
            }
            if self.data.gun_stats(row.kind).is_some()
                && self.data.gun_mod_stats(kind).is_some_and(|m| {
                    m.supported
                        || m.difficult
                        || m.adds_firing_modes()
                        || m.waterproof
                        || m.wear.is_some()
                        || self.sling_part(kind)
                })
            {
                let part = self.item(child, None, row.depth + 1)?;
                ensure!(
                    part.contents.is_empty() && part.charges.unwrap_or_default() == 0,
                    "unsupported BN gunmod contents"
                );
                mods.push(kind);
                gear.gun_mods.push(part);
            }
        }
        Ok(mods)
    }

    /// An underbarrel gun with its own rounds.
    fn aux_part(&self, kind: Item) -> bool {
        Wave::CURRENT.reaches(gates::ITEMS_GUN_AUXILIARY_AUX)
            && self
                .data
                .gun_mod_stats(kind)
                .is_some_and(|m| m.auxiliary.is_some())
    }

    /// An `IS_ARMOR` gunmod such as a shoulder strap or pistol lanyard.
    fn sling_part(&self, kind: Item) -> bool {
        Wave::CURRENT.reaches(gates::ITEMS_GUN_SLINGS)
            && self.data.gun_mod_stats(kind).is_some_and(|m| m.armor)
    }

    /// The part with the rounds in its barrel. BN keeps them as an ammo item
    /// in the contents of the mod.
    fn auxiliary_part(&mut self, child: &Value, depth: u8) -> Result<StartingItem> {
        let mut bare = child.clone();
        if let Some(record) = bare.as_object_mut() {
            for key in ["contents", "curammo", "charges", "mode"] {
                record.remove(key);
            }
        }
        let mut part = self.item(&bare, None, depth)?;
        let loaded = children(child)?;
        ensure!(loaded.len() <= 1, "ambiguous BN ammunition");
        if let Some(round) = loaded.first() {
            let id = round["typeid"].as_str().context("missing BN gun content")?;
            ensure!(
                self.data
                    .item_kind(id)
                    .is_some_and(|k| self.data.ammo_stats(k).is_some()),
                "unsupported BN gunmod contents"
            );
            let rounds = count(round)?.filter(|&n| n > 0).unwrap_or(1);
            part.ammo = Some(id.to_owned());
            part.charges = Some(rounds);
        }
        Ok(part)
    }

    fn ups_row(&self, kind: Item) -> bool {
        Wave::CURRENT.reaches(gates::ITEMS_GUN_AUXILIARY_UPS) && self.data.ups_gun(kind).is_some()
    }

    fn integral_part(&self, row: &Row<'_>, kind: Item) -> bool {
        self.data.integral_mods(row.kind).any(|part| part == kind)
    }

    /// A gun with its fitted parts, or a detached magazine. Integral guns use
    /// curammo and charges. Detachable magazines are physical items and can
    /// themselves contain a round stack.
    fn read_firearm(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let data = self.data;
        let mods = self.read_gun_mods(row, gear)?;
        let rules = crate::catalog::GunModRules::Wear;
        let aux = mods.iter().any(|&kind| self.aux_part(kind));
        let slings = mods.iter().any(|&kind| self.sling_part(kind));
        let configured = if self.ups_row(row.kind) {
            data.assembled_mounted(row.kind, &mods, rules, slings)
        } else if aux || slings {
            data.gun_with_parts_aux(row.kind, &mods, rules, &[], aux, slings)
        } else {
            data.assembled_gun(row.kind, &mods, rules)
        };
        ensure!(
            mods.is_empty() || configured.is_ok(),
            "incompatible BN gun modifications"
        );
        let gun = configured.as_deref().ok();
        if let Some(gun) = gun {
            self.read_gun_settings(row, gun, &mods, gear)?;
        }
        let mut loaded = None;
        if let Some(ammo) = row.raw.get("curammo").and_then(Value::as_str) {
            if ammo != "null" && gear.charges.unwrap_or_default() > 0 {
                loaded = Some((ammo.to_owned(), gear.charges));
            }
        }
        for child in row.contents {
            let id = child["typeid"].as_str().context("missing BN gun content")?;
            let kind = data.item_kind(id).context("unknown BN gun content")?;
            if mods.contains(&kind) || self.integral_part(row, kind) {
                continue;
            }
            if data.ammo_stats(kind).is_some() {
                ensure!(
                    children(child)?.is_empty() && loaded.is_none() && gear.magazine.is_none(),
                    "ambiguous BN ammunition"
                );
                // A missing count takes its default once the capacity is known.
                loaded = Some((id.to_owned(), count(child)?.filter(|&n| n > 0)));
            } else if data.magazine_stats(kind).is_some() {
                ensure!(
                    gun.is_some_and(|g| g.accepts_magazine(id))
                        && gear.magazine.is_none()
                        && loaded.is_none(),
                    "incompatible BN magazine"
                );
                let magazine = self.item(child, None, row.depth + 1)?;
                ensure!(
                    magazine.contents.is_empty(),
                    "unsupported BN magazine contents"
                );
                let kept = magazine.damage.filter(|_| wear::exact());
                if (magazine.damage.is_some() && kept.is_none())
                    || magazine.alterations.is_some_and(|a| a.reinforced)
                {
                    self.warnings
                        .insert("Installed magazine wear was omitted.".into());
                }
                let mut state = magazine.native;
                if let Some(damage) = kept {
                    state.get_or_insert_with(Default::default).carried_damage = damage;
                }
                if let Some(state) = state {
                    gear.native.get_or_insert_with(Default::default).magazine =
                        Some(Box::new(state));
                }
                gear.magazine = Some(magazine.id);
                gear.ammo = magazine.ammo;
                gear.charges = magazine.charges;
            } else {
                let child_index = gear.contents.len();
                let item = self.in_carrier_child(child_index, |inv| {
                    inv.item(child, Some("no_auto_equip"), row.depth + 1)
                })?;
                let inside = data
                    .item_definition(&item.id)
                    .is_some_and(|def| crate::world::items::stays_inside(row.def, def, &item));
                if !inside {
                    self.warnings
                        .insert(format!("{}: nested solid items separated", row.id));
                }
                gear.contents.push(item);
            }
        }
        if let Some((ammo, amount)) = loaded {
            let round = data
                .item_kind(&ammo)
                .and_then(|kind| data.ammo_for_holder(kind, gun))
                .context("unknown BN ammunition")?;
            let capacity = if let Some(holder) = data.magazine_stats(row.kind) {
                ensure!(holder.accepts_ammo(round), "incompatible BN ammunition");
                holder.capacity
            } else {
                let gun = gun.context("missing BN gun")?;
                ensure!(
                    gun.integral() && gun.accepts_ammo(round),
                    "missing BN magazine or incompatible round"
                );
                gun.clip_size
            };
            // A load that came from the default fits the holder.
            let amount = amount.unwrap_or_else(|| {
                data.item_definition(&ammo)
                    .map_or(0, |d| u32::from(d.default_charges).min(u32::from(capacity)))
            });
            ensure!(
                (1..=u32::from(capacity)).contains(&amount),
                "invalid BN round count"
            );
            gear.ammo = Some(ammo);
            gear.charges = Some(amount);
        } else if gear.magazine.is_none() {
            ensure!(gear.charges.unwrap_or(0) == 0, "missing BN ammunition type");
            gear.charges = None;
        }
        Ok(())
    }

    /// The faults of a gun or gunmod that `GunCondition` does not hold, on
    /// that item itself.
    fn read_faults(&mut self, row: &Row<'_>, gear: &mut StartingItem) -> Result<()> {
        let firearm = matches!(row.def.kind.as_str(), "GUN" | "GUNMOD");
        if !wear::upkeep() || !(firearm || self.dusty_row(row)) {
            return Ok(());
        }
        let mut faults = self.row_faults(row)?;
        if !firearm {
            faults.retain(|id| id == DUSTY);
        }
        let recipes = self.data.recipe_catalog()?;
        let found = faults.len();
        faults.retain(|id| recipes.fault(id).is_some());
        if faults.len() < found {
            self.warnings
                .insert("Unknown gun faults were omitted.".into());
        }
        if self.data.gun_stats(row.kind).is_some() {
            let dirt: u16 = row.vars.number("dirt", "invalid BN gun dirt")?.unwrap_or(0);
            if dirt > 0 && !faults.contains("fault_gun_blackpowder") {
                faults.remove("fault_gun_dirt");
            }
            for field in [
                "fault_gun_blackpowder",
                "fault_gun_unlubricated",
                "fault_gun_chamber_spent",
            ] {
                faults.remove(field);
            }
        }
        if !faults.is_empty() {
            gear.native.get_or_insert_with(Default::default).faults = faults;
        }
        Ok(())
    }

    /// Whether this gun or gun mod has BN's fault "Dusty". A mod can be of
    /// another kind than GUNMOD. The row is read leniently, so no save that
    /// loaded before is refused.
    fn dusty_row(&self, row: &Row<'_>) -> bool {
        Wave::CURRENT.reaches(gates::ITEMS_GUN_UPKEEP_CLOG)
            && (matches!(row.def.kind.as_str(), "GUN" | "GUNMOD")
                || self.data.gun_mod_stats(row.kind).is_some())
            && row.raw["faults"]
                .as_array()
                .is_some_and(|all| all.iter().any(|id| id == DUSTY))
    }

    /// The faults of the item, and of its factory parts, which have no
    /// identity of their own in CRT. BN gives a gun the faults of its parts.
    fn row_faults(&self, row: &Row<'_>) -> Result<BTreeSet<String>> {
        let read = |value: Option<&Value>| match value {
            Some(raw) => BTreeSet::<String>::deserialize(raw),
            None => Ok(BTreeSet::new()),
        };
        let mut faults = read(row.raw.get("faults"))?;
        if wear::upkeep() {
            for child in row.contents {
                let id = child["typeid"].as_str();
                let kind = id.and_then(|id| self.data.item_kind(id));
                if kind.is_some_and(|k| self.integral_part(row, k)) {
                    faults.extend(read(child.get("faults"))?);
                }
            }
        }
        Ok(faults)
    }

    /// The selected firing mode, and what past shots left in the barrel.
    fn read_gun_settings(
        &mut self,
        row: &Row<'_>,
        gun: &crate::GunStats,
        mods: &[Item],
        gear: &mut StartingItem,
    ) -> Result<()> {
        if let Some(mode) = row.raw.get("mode").or_else(|| row.vars.get("item::mode")) {
            let id = mode.as_str().context("invalid BN firing mode")?;
            if id != "DEFAULT" {
                // BN names the mode of an underbarrel gun after its mod.
                let barrel = mods.iter().find(|&&kind| {
                    let part = self.data.item_id(kind).to_ascii_uppercase();
                    self.aux_part(kind)
                        && id
                            .strip_prefix(part.as_str())
                            .is_some_and(|rest| rest.starts_with('_'))
                });
                if let Some(&kind) = barrel {
                    let part = self.data.item_id(kind);
                    gear.fire_mode =
                        Some(format!("{}{part}", super::super::items::AUX_MODE_PREFIX));
                } else if gun.modes.contains_key(id) {
                    gear.fire_mode = Some(id.to_owned());
                } else {
                    self.warnings
                        .insert("Unavailable BN firing mode was reset.".into());
                }
            }
        }
        let faults = self.row_faults(row)?;
        let state = crate::GunCondition {
            dirt: row.vars.number("dirt", "invalid BN gun dirt")?.unwrap_or(0),
            blackpowder: faults.contains("fault_gun_blackpowder"),
            unlubricated: faults.contains("fault_gun_unlubricated"),
            spent: faults.contains("fault_gun_chamber_spent"),
        };
        // CRT keeps no wear for a UPS gun.
        if state != crate::GunCondition::default() && !self.ups_row(row.kind) {
            state.validate(gun.reliability, wear::upkeep())?;
            gear.gun_condition = Some(state);
        }
        Ok(())
    }
}
