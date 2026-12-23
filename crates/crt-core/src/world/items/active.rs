//! Tools that run: the power they use, their automatic switch-off, the weather
//! that puts a flame out and the light they give, as item::process_tool,
//! item::process_extinguish and item::getlight_emit of BN.
//!
//! A running tool has `NativeItemState::running`, and a tool that takes a
//! detachable cell holds that cell while it runs. Time passes for the items on
//! this floor, in vehicles and on the survivor, as for loaded submaps in BN.
//! What can run is decided by one table, [`refusal`].

mod drain;
mod effects;
mod emitters;

use std::collections::BTreeMap;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{ammunition::Installed, Item, World};
use crate::{
    random::Random,
    world::{features::subsystem::Subsystem, gates, FADED_LIMIT},
    ItemDefinition, Point, UseRule, MOVES_PER_TURN,
};
pub(in crate::world) use drain::{brightness, Drain};

const SECOND: u64 = MOVES_PER_TURN as u64;
const QUENCH: u64 = 0x7175_656e_6368_5f72;
const REMAINDER: u64 = 0x7265_6d61_696e_6465;

/// What a tool does while it runs that CRT cannot do yet. A package that
/// adds the effect deletes its line from the tables below.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum ToolEffect {
    Explosion,
    Fire,
    Saw,
    Music,
    Ups,
    NightSight,
    Diving,
    Heat,
    Timer,
    Fuel,
    Other,
}

/// Flags of a type that stand for an effect without a rule. The owner of each
/// line is named.
const FLAGS: &[(&str, ToolEffect)] = &[
    ("GRENADE_INC_ACT", ToolEffect::Fire), // combat-incendiaries
    ("MOLOTOV_LIT", ToolEffect::Fire),     // combat-incendiaries
    ("WATER_DISABLE", ToolEffect::Saw),    // combat-tools
    ("MP3_ON", ToolEffect::Music),         // sm-recreation
    ("USE_UPS", ToolEffect::Ups),          // items-ups
    ("GNV_EFFECT", ToolEffect::NightSight), // sm-senses
    ("GNVE_EFFECT", ToolEffect::NightSight), // sm-senses
    ("REBREATHER", ToolEffect::Diving),    // sm-diving
    ("FOODPERSON", ToolEffect::Other),     // nobody
    ("DIMENSIONAL_ANCHOR", ToolEffect::Other), // nobody
    ("LITCIG", ToolEffect::Other),         // b-active-tools
];

/// The only actions that a running type may have. All of them do nothing on a
/// tick of a tool that CRT can switch on.
const ACTIONS: &[&str] = &[
    "transform",
    "set_transform",
    "set_transformed",
    "firestarter",
    "EINKTABLETPC",
    "deploy_furn",
];

/// Why a type cannot run, if it cannot.
pub(in crate::world) fn refusal(def: &ItemDefinition) -> Option<ToolEffect> {
    if let Some(&(_, effect)) = FLAGS.iter().find(|(flag, _)| def.flags.contains(*flag)) {
        return Some(effect);
    }
    if let Some(effect) = def.unknown_effect {
        return Some(effect);
    }
    let unknown = def
        .uses
        .values()
        .find(|a| !ACTIONS.contains(&a.action.as_str()))?;
    Some(match unknown.action.as_str() {
        "explosion" => ToolEffect::Explosion,
        "MP3_ON" => ToolEffect::Music,
        _ => ToolEffect::Other,
    })
}

pub(in crate::world) fn is_tool(def: &ItemDefinition) -> bool {
    matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
}

/// Whether the type has a rule for its time, so it shines only while it runs.
pub(in crate::world) fn timed(def: &ItemDefinition) -> bool {
    def.power_draw > 0 || def.turns_per_charge > 0 || def.revert_to.is_some()
}

/// Whether running takes power from a detachable cell.
pub(in crate::world) fn takes_cell(def: &ItemDefinition) -> bool {
    def.tool_capacity == 0 && !def.tool_cells.is_empty()
}

fn light(def: &ItemDefinition) -> u16 {
    let flags = def.flags.iter();
    flags
        .filter_map(|f| f.strip_prefix("LIGHT_")?.parse().ok())
        .max()
        .unwrap_or(0)
}

/// Why a tool went out by itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ToolStop {
    Empty,
    Water,
    Rain,
    Wind,
}

/// A carried tool that went out on `turn`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoppedTool {
    pub turn: u64,
    pub item: String,
    pub cause: ToolStop,
}

/// The news of the tools. Their state is with each item.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Tools {
    stopped: Vec<StoppedTool>,
}

impl Subsystem for Tools {
    fn wave() -> u16 {
        gates::ITEMS_ACTIVE_TOOLS
    }

    fn pass(world: &mut World<'_>, start: u64) {
        world.advance_running_tools(start);
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(
            !self.stopped.is_empty() && self.stopped.len() <= FADED_LIMIT,
            "invalid tool news"
        );
        let turn = world.elapsed_moves / SECOND;
        ensure!(
            self.stopped.iter().all(|s| {
                let def = world.map.catalog().item_definition(&s.item);
                s.turn <= turn && def.is_some_and(is_tool)
            }),
            "unknown or future tool news"
        );
        ensure!(
            self.stopped
                .windows(2)
                .all(|w| (w[0].turn, &w[0].item) <= (w[1].turn, &w[1].item)),
            "unsorted tool news"
        );
        Ok(())
    }
}

/// Where a running tool is.
#[derive(Clone, Copy)]
enum Place {
    Carried,
    Ground(Point),
    Cargo(Point, bool),
}

impl World<'_> {
    pub(in crate::world) fn active_tools_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_ACTIVE_TOOLS)
    }

    /// Whether the tool `id` runs.
    pub fn tool_running(&self, id: u64) -> bool {
        self.running(id).is_some()
    }

    fn running(&self, id: u64) -> Option<u32> {
        self.items.native.get(id)?.running
    }

    pub(in crate::world) fn set_running(&mut self, id: u64, used: Option<u32>) {
        let mut state = self.item_state(id).cloned().unwrap_or_default();
        state.running = used;
        match state.nonempty() {
            Some(state) => self.items.native.insert(id, state),
            None => self.items.native.remove(id),
        }
    }

    /// The carried tools that went out, oldest first.
    pub fn stopped_tools(&self) -> &[StoppedTool] {
        self.features
            .tools
            .as_deref()
            .map_or(&[], |tools| &tools.stopped)
    }

    /// The running tools of this floor and of the vehicles, by id.
    fn running_tools(&self) -> Vec<u64> {
        let ids = self.items.native.ids_running();
        ids.filter(|&id| self.place(id).is_some()).collect()
    }

    fn tool_kind(&self, id: u64) -> Option<Item> {
        let batch = self.items.batch(id).map(|(_, b)| b);
        Some(batch.or_else(|| self.items.cargo.get(&id).copied())?.kind)
    }

    /// The charge of a running tool, in its cell or in itself.
    pub fn running_charges(&self, id: u64) -> Option<u32> {
        if let Some(cell) = self.items.ammo.installed.get(&id) {
            return cell.batch.stored_charges;
        }
        let def = self.item_definition(self.tool_kind(id)?)?;
        let stored = match self.items.batch(id) {
            Some((_, batch)) => batch.stored_charges,
            None => self.items.cargo.get(&id)?.stored_charges,
        };
        (def.tool_capacity > 0)
            .then(|| stored.unwrap_or(def.tool_initial.min(def.tool_capacity)))
            .or(Some(0))
    }

    /// Take charges from the cell of a running tool or from the tool itself.
    pub(in crate::world) fn drain_running(&mut self, id: u64, charges: u32) {
        if charges == 0 {
            return;
        }
        let level = self.running_charges(id).unwrap_or(0);
        let level = level.saturating_sub(charges);
        if let Some(cell) = self.items.ammo.installed.get_mut(&id) {
            cell.batch.stored_charges = Some(level);
        } else if let Some(batch) = self.items.cargo.get_mut(&id) {
            batch.stored_charges = Some(level);
        } else if self.items.batch(id).is_some() && self.tool_charges(id).is_some() {
            self.items.isolate(id).stored_charges = Some(level);
        }
    }

    fn drain_of(&self, id: u64) -> Option<Drain> {
        let def = self.item_definition(self.tool_kind(id)?)?;
        Some(Drain {
            turns_per_charge: def.turns_per_charge,
            power_draw: def.power_draw,
            per_use: def.charges_per_use,
        })
    }

    /// Seconds until the running tool `id` goes out by itself, without the
    /// weather. None if it does not run or never stops.
    pub fn tool_seconds(&self, id: u64) -> Option<u64> {
        let used = self.running(id)?;
        self.drain_of(id)?.lasts(used, self.running_charges(id)?)
    }

    fn place(&self, id: u64) -> Option<Place> {
        if let Some((_, batch)) = self.items.batch(id) {
            return Some(batch.position.map_or(Place::Carried, Place::Ground));
        }
        self.items.cargo.get(&id)?;
        let (at, covered) = self.cargo_tile(id)?;
        Some(Place::Cargo(at, covered))
    }

    fn flame(&self, id: u64) -> Option<(bool, bool)> {
        let def = self.item_definition(self.tool_kind(id)?)?;
        let water = def.flags.contains("WATER_EXTINGUISH");
        let wind = def.flags.contains("WIND_EXTINGUISH");
        (water || wind).then_some((water, wind))
    }

    /// Whether the weather or water puts the flame out on `second`.
    fn quenched(&self, id: u64, second: u64) -> Option<ToolStop> {
        let (_, wind) = self.flame(id)?;
        let place = self.place(id)?;
        let carried = matches!(place, Place::Carried);
        let at = match place {
            Place::Carried => self.player,
            Place::Ground(p) | Place::Cargo(p, _) => p,
        };
        let sheltered = self.elevation() < 0
            || self.map.at(at).is_some() && !self.map.outdoors(at)
            || self.inside_at(at);
        let has = |flag: &str| {
            let cell = self.map.at(at);
            cell.is_some_and(|c| c.terrain.flags.contains(flag))
        };
        let submerged = carried && self.boarded_vehicle().is_none() && has("DEEP_WATER");
        let pool = !carried && has("LIQUID") && self.vehicle_at(at).is_none();
        let weather = self.environment.as_ref().map(|e| {
            let data = self.map.catalog();
            data.weather_at(e.calendar, e.seed, second * SECOND)
        });
        let seed = self.environment.as_ref().map_or(0, |e| e.seed);
        let rain = weather.as_ref().is_some_and(|w| {
            let n = match w.precipitation {
                1 => 100,
                2 => 50,
                3 => 25,
                4 => 10,
                _ => return false,
            };
            Random(seed ^ id.rotate_left(32) ^ QUENCH ^ second).below(n) == 0
        });
        let shielded = self.weapon().is_some_and(|kind| {
            let def = self.item_definition(kind);
            def.is_some_and(|d| d.flags.contains("RAIN_PROTECT"))
        });
        if rain && carried && shielded {
            return None;
        }
        let blown = carried
            && wind
            && !sheltered
            && weather.as_ref().is_some_and(|w| w.wind_kmh > 8);
        if submerged || pool {
            Some(ToolStop::Water)
        } else if rain && !sheltered {
            Some(ToolStop::Rain)
        } else {
            blown.then_some(ToolStop::Wind)
        }
    }

    /// A part of a set that must have its running main piece.
    fn orphaned(&self, id: u64) -> bool {
        let Some(def) = self.tool_kind(id).and_then(|k| self.item_definition(k)) else {
            return false;
        };
        let dependency = def.uses.values().find_map(|a| match &a.rule {
            UseRule::SetTransformed(rule) if rule.restricted => Some(&rule.dependencies),
            _ => None,
        });
        dependency.is_some_and(|flag| {
            !matches!(self.place(id), Some(Place::Carried))
                || !self.worn_armor_ids().any(|worn| {
                    self.tool_running(worn)
                        && self
                            .tool_kind(worn)
                            .and_then(|k| self.item_definition(k))
                            .is_some_and(|d| d.flags.contains(flag))
                })
        })
    }

    /// A second passes at every multiple of 100 moves after `start`.
    pub(in crate::world) fn advance_running_tools(&mut self, start: u64) {
        let (from, to) = (start / SECOND, self.elapsed_moves / SECOND);
        if to == from {
            return;
        }
        for id in self.running_tools() {
            // A set main piece can have stopped this part already.
            let Some(used) = self.running(id) else {
                continue;
            };
            let (Some(drain), Some(level)) = (self.drain_of(id), self.running_charges(id)) else {
                continue;
            };
            let empty = drain.lasts(used, level).map(|n| from.saturating_add(n));
            let end = empty.map_or(to, |n| n.min(to));
            let quench = self
                .flame(id)
                .and_then(|_| (from + 1..=end).find_map(|s| Some((s, self.quenched(id, s)?))));
            // BN puts a flame out before the power step of the same second.
            let billed = quench.map_or(end, |(s, _)| s - 1) - from;
            let (charges, rest) = drain.due(used, billed);
            self.drain_running(id, u32::try_from(charges).unwrap_or(u32::MAX));
            self.set_running(id, Some(rest));
            if let Some((second, cause)) = quench {
                self.stop_tool(id, second, cause);
            } else if empty.is_some_and(|n| n <= to) {
                self.stop_tool(id, end, ToolStop::Empty);
            }
        }
        for id in self.running_tools() {
            if self.orphaned(id) {
                self.part_off(id);
            }
        }
    }

    /// Cut a long wait at the next second on which a tool goes out.
    pub(in crate::world) fn until_tool_tick(&self, moves: u32) -> u32 {
        if !self.active_tools_enabled() {
            return moves;
        }
        let now = self.elapsed_moves / SECOND;
        let horizon = (self.elapsed_moves + u64::from(moves)) / SECOND;
        let next = self.running_tools().into_iter().filter_map(|id| {
            let empty = self.tool_seconds(id).map(|n| now.saturating_add(n));
            let end = empty.map_or(horizon, |n| n.min(horizon));
            let quench = self
                .flame(id)
                .and_then(|_| (now + 1..=end).find(|&s| self.quenched(id, s).is_some()));
            let orphan = self.orphaned(id).then_some(now + 1);
            [empty, quench, orphan].into_iter().flatten().min()
        });
        next.min().map_or(moves, |second| {
            let due = (second * SECOND).saturating_sub(self.elapsed_moves);
            u64::from(moves).min(due.max(1)) as u32
        })
    }

    /// The only way a tool goes out by itself. It never fails.
    fn stop_tool(&mut self, id: u64, second: u64, cause: ToolStop) {
        let Some(kind) = self.tool_kind(id) else {
            return;
        };
        let def = self.item_definition(kind).expect("running tool");
        let data = self.map.catalog();
        let flag = def.uses.values().find_map(|a| match &a.rule {
            UseRule::SetTransform(rule) => Some(rule.flag.clone()),
            _ => None,
        });
        let mut next = def.revert_to.as_deref().and_then(|to| data.item_kind(to));
        if next.is_none() && cause != ToolStop::Empty {
            next = def.uses.values().find_map(|a| match &a.rule {
                UseRule::Transform(rule) if a.action == "transform" => data.item_kind(&rule.target),
                _ => None,
            });
        }
        let carried = matches!(self.place(id), Some(Place::Carried));
        let name = self.item_id(kind).to_owned();
        self.set_running(id, None);
        self.eject_tool_cell(id);
        match next {
            Some(to) => self.retype(id, to),
            None if cause == ToolStop::Empty => self.destroy_tool(id),
            None => {}
        }
        if carried {
            self.report_stop(StoppedTool {
                turn: second,
                item: name,
                cause,
            });
        }
        // A main piece without power switches off every part of its set.
        if let Some(flag) = flag.filter(|_| cause == ToolStop::Empty) {
            let parts: Vec<_> = self.worn_armor_ids().collect();
            for part in parts {
                let def = self.tool_kind(part).and_then(|k| self.item_definition(k));
                if self.tool_running(part) && def.is_some_and(|d| d.flags.contains(&flag)) {
                    self.part_off(part);
                }
            }
        }
        self.invalidate_visibility();
    }

    fn report_stop(&mut self, news: StoppedTool) {
        let tools = self.features.tools.get_or_insert_with(Default::default);
        tools.stopped.push(news);
        // One long step and many short ones must leave the same record.
        tools
            .stopped
            .sort_by(|a, b| (a.turn, &a.item, a.cause).cmp(&(b.turn, &b.item, b.cause)));
        let old = tools.stopped.len().saturating_sub(FADED_LIMIT);
        tools.stopped.drain(..old);
    }

    /// Switch a part of a set to its other form, without cost.
    fn part_off(&mut self, id: u64) {
        let data = self.map.catalog();
        let def = self.tool_kind(id).and_then(|k| self.item_definition(k));
        let to = def.and_then(|d| {
            d.uses.values().find_map(|a| match &a.rule {
                UseRule::SetTransformed(rule) => data.item_kind(&rule.change.target),
                _ => None,
            })
        });
        self.set_running(id, None);
        self.eject_tool_cell(id);
        if let Some(to) = to {
            self.retype(id, to);
        }
        self.invalidate_visibility();
    }

    /// Change the type of a tool wherever it is, as item::convert. The charge
    /// stays up to the capacity of the new type.
    fn retype(&mut self, id: u64, to: Item) {
        let capacity = self.item_definition(to).map_or(0, |d| d.tool_capacity);
        let level = self.running_charges(id).unwrap_or(0);
        let limit = self.damage_limit(to);
        let cargo = self.items.cargo.contains_key(&id);
        let batch = if cargo {
            self.items.cargo.get_mut(&id).expect("stowed tool")
        } else {
            self.items.isolate(id)
        };
        let from = std::mem::replace(&mut batch.kind, to);
        batch.stored_charges = (capacity > 0).then_some(level.min(capacity));
        batch.damage = batch.damage.min(limit);
        let position = batch.position;
        let carried = !cargo && position.is_none();
        let old = self.items.quantities.get_mut(&from).expect("live item");
        old.total -= 1;
        old.carried -= u16::from(carried);
        let new = self.items.quantities.entry(to).or_default();
        new.total += 1;
        new.carried += u16::from(carried);
        if let Some(p) = position.filter(|_| !cargo) {
            self.items.remove_ground(p, from, 1);
            self.items.add_ground(p, to, 1);
        }
        if let Some(workshop) = &mut self.items.workshop {
            workshop.forget(id);
        }
        if !carried {
            return;
        }
        if self.weapon_instance() == Some(id) {
            if self.weapon_stats(to).is_none() {
                self.items.equip_weapon(None);
                self.reset_aim();
            }
            let selected = self.items.attack.as_deref();
            if selected.is_some_and(|key| !self.weapon_attacks().any(|a| a.id == key)) {
                self.items.attack = None;
            }
            self.clear_action_feedback();
        }
        if self.worn_armor_ids().any(|it| it == id) {
            let mut next = self.clone();
            if next.dress_again().is_some() {
                *self = next;
            } else {
                self.items.worn.remove(id);
            }
            self.clear_action_feedback();
        }
    }

    /// A tool without a type to revert to is gone, like a burned candle.
    fn destroy_tool(&mut self, id: u64) {
        let Some(batch) = self.items.cargo.remove(&id) else {
            self.dismiss_item(id);
            return;
        };
        let q = self.items.quantities.get_mut(&batch.kind).expect("stowed");
        q.total -= 1;
        self.items.native.remove(id);
        self.change_hold(id, None);
    }

    /// Move the cell that `install_magazine` put into a tool to where the tool
    /// is. A tool without a cell stays as it is.
    pub(in crate::world) fn eject_tool_cell(&mut self, id: u64) {
        let Some(kind) = self.tool_kind(id) else {
            return;
        };
        if !self.item_definition(kind).is_some_and(is_tool) {
            return;
        }
        let Some(Installed { id: cell, batch }) = self.items.ammo.installed.remove(&id) else {
            return;
        };
        let mut batch = batch;
        if self.items.cargo.contains_key(&id) {
            self.items.cargo.insert(cell, batch);
            self.change_hold(id, Some(cell));
            return;
        }
        batch.position = self.items.batch(id).and_then(|(_, b)| b.position);
        match batch.position {
            Some(p) => self.items.add_ground(p, batch.kind, 1),
            None => {
                let q = self.items.quantities.get_mut(&batch.kind).expect("cell");
                q.carried += 1;
            }
        }
        self.items.batches.insert(cell, batch);
    }

    /// The cell that a running tool holds, if it may.
    pub(in crate::world) fn running_cell(&self, id: u64) -> Option<(u64, u32)> {
        let cell = self.items.ammo.installed.get(&id)?;
        self.tool_running(id)
            .then_some((cell.id, cell.batch.stored_charges.unwrap_or(0)))
    }

    /// Start or stop a tool that a use has just changed. `holder` is the item
    /// that paid for the change. None if a running tool finds no cell.
    pub(in crate::world) fn switch_tool(
        &mut self,
        id: u64,
        active: bool,
        holder: Option<u64>,
        was: Option<(u32, u32)>,
    ) -> Option<()> {
        let kind = self.items.batch(id)?.1.kind;
        let def = self.item_definition(kind)?;
        let tool = is_tool(def);
        if active && tool {
            let used = was.map_or(0, |(used, _)| used);
            let draws = def.power_draw > 0 || def.turns_per_charge > 0 || def.charges_per_use > 0;
            if takes_cell(def) && draws && !self.items.ammo.installed.contains_key(&id) {
                let cell = holder.filter(|&cell| {
                    let batch = self.items.batch(cell);
                    cell != id
                        && batch.is_some_and(|(_, b)| {
                            def.tool_cells.contains(self.item_id(b.kind))
                        })
                })?;
                self.install_magazine(id, cell);
            }
            self.set_running(id, Some(used));
            return Some(());
        }
        // A part of a charge that was drawn is paid with that probability,
        // as BN draws it on every turn.
        if let Some((used, draw)) = was.filter(|&(_, draw)| draw > 0) {
            let seed = self.environment.as_ref().map_or(0, |e| e.seed);
            let second = self.elapsed_moves / SECOND;
            let roll = Random(seed ^ id.rotate_left(32) ^ REMAINDER ^ second)
                .below(1_000_000);
            if roll < u64::from(used) && draw > 0 {
                self.drain_running(id, 1);
            }
        }
        self.set_running(id, None);
        if tool {
            self.eject_tool_cell(id);
        }
        Some(())
    }

    /// Light of the carried running tools and of the lamps that have no power
    /// rule, and light of those on the ground and in vehicles.
    pub(in crate::world) fn tool_lights(&self) -> (u16, Vec<(Point, u16)>) {
        let mut carried = 0;
        let mut ground = Vec::new();
        if !self.active_tools_enabled() {
            return (carried, ground);
        }
        for id in self.running_tools() {
            let Some(def) = self.tool_kind(id).and_then(|k| self.item_definition(k)) else {
                continue;
            };
            let dims = def.flags.contains("CHARGEDIM") && !def.flags.contains("USE_UPS");
            let power = brightness(
                light(def),
                dims,
                self.running_charges(id).unwrap_or(0),
                def.tool_capacity,
            );
            if power == 0 {
                continue;
            }
            match self.place(id) {
                Some(Place::Carried) => carried = carried.max(power),
                Some(Place::Ground(p)) => ground.push((p, power)),
                Some(Place::Cargo(p, false)) => ground.push((p, power)),
                _ => {}
            }
        }
        // A tool that never runs shines by its type, like a covered lamp.
        let fixed: BTreeMap<Item, u16> = self
            .items
            .quantities
            .iter()
            .filter(|(_, q)| q.total > 0)
            .filter_map(|(&kind, _)| {
                let def = self.item_definition(kind)?;
                let power = light(def);
                (is_tool(def) && !timed(def) && power > 0).then_some((kind, power))
            })
            .collect();
        if !fixed.is_empty() {
            let held = fixed.iter().filter(|(&kind, _)| self.count(kind) > 0);
            carried = held.map(|(_, &p)| p).fold(carried, u16::max);
            ground.extend(self.items.ground_lights(&fixed));
        }
        ground.sort_unstable_by_key(|&(p, power)| (p.x, p.y, power));
        (carried, ground)
    }
}
