//! Tools that run: the power they use, their automatic switch-off, the weather
//! that puts a flame out and the light they give, as item::process_tool,
//! item::process_extinguish and item::getlight_emit of BN.
//!
//! A running tool has `NativeItemState::running`, and a tool that takes a
//! detachable cell holds that cell while it runs. Time passes for the items on
//! this floor, in vehicles and on the survivor. Items on a parked floor stand
//! still until the survivor returns; BN goes on with them in every loaded
//! submap, on all levels.
//! What can run is decided by one table, [`refusal`].

mod drain;
mod effects;
mod emitters;
mod gas;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{ammunition::Installed, Item, World};
use crate::{
    random::Random,
    world::{features::subsystem::Subsystem, gates, FADED_LIMIT},
    ArmorDamage, Catalog, ItemDefinition, Point, UseRule, MOVES_PER_TURN,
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
/// line is named; deleting the line lets the tool run.
const FLAGS: &[(&str, ToolEffect)] = &[
    ("WATER_DISABLE", ToolEffect::Saw), // combat-tools
    ("USE_UPS", ToolEffect::Ups),       // items-ups
    ("REBREATHER", ToolEffect::Diving), // sm-diving
    ("LITCIG", ToolEffect::Other),      // b-active-tools
];

/// The only actions that a running type may have. All of them do nothing on a
/// tick of a tool that CRT can switch on.
const ACTIONS: &[&str] = &[
    "transform",
    "set_transform",
    "set_transformed",
    "firestarter",
    "fireweapon_on",
    "EINKTABLETPC",
    "deploy_furn",
    "MOLOTOV_LIT",
    "FOODPERSON",
    "BULLET_VIBE_ON",
    "NOTE_BIONICS",
    // The regulator of a diving tank only supplies breath (`use_oxygen`).
    "DIVE_TANK",
];

/// The reasons for actions that a tick would run. Any action that is not in
/// [`ACTIONS`] is refused, with or without a line here. The owner who adds such
/// an effect deletes the line and adds the action to [`ACTIONS`].
const EFFECT_ACTIONS: &[(&str, ToolEffect)] = &[
    ("explosion", ToolEffect::Explosion), // combat-blast-breach
    ("MP3_ON", ToolEffect::Music),        // sm-recreation
];

/// Why the effects of a type keep it from running, if they do.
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
    let named = EFFECT_ACTIONS.iter().find(|(a, _)| *a == unknown.action);
    Some(named.map_or(ToolEffect::Other, |&(_, effect)| effect))
}

/// Why a tool type cannot be left running: its effects, or a draw without any
/// place for charges. Switching on and restoring a save share this test.
pub(in crate::world) fn cannot_run(
    def: &ItemDefinition,
    cells: &BTreeSet<String>,
) -> Option<ToolEffect> {
    let draws = def.power_draw > 0 || def.turns_per_charge > 0;
    // The radio tools are left running by their own uses.
    let effects = (!super::radio::radio_runs(def)).then(|| refusal(def));
    let unpowered = def.tool_capacity == 0 && cells.is_empty();
    effects
        .flatten()
        .or_else(|| (draws && unpowered).then_some(ToolEffect::Fuel))
}

/// Whether a `ToolEffect::Other` refusal comes solely from `ACTIVE` relic
/// `passive_effects` (no disallowed flag, unknown `use_action`, `emits`,
/// `drop_action`, or unsupported `special_vision`).
pub(in crate::world) fn is_supported_active_relic(def: &ItemDefinition) -> bool {
    def.active_relic
        && def.unknown_effect == Some(ToolEffect::Other)
        && !FLAGS.iter().any(|(flag, _)| def.flags.contains(*flag))
        && def
            .uses
            .values()
            .all(|a| ACTIONS.contains(&a.action.as_str()))
}

impl World<'_> {
    /// [`cannot_run`], with the effects that this game has rules for.
    pub(in crate::world) fn refused_run(&self, def: &ItemDefinition) -> Option<ToolEffect> {
        let music =
            self.in_wave(gates::SM_RECREATION) && crate::world::recreation::plays_music(def);
        // An exo-suit fills its own charges from a UPS (`recharge_from_ups`).
        let exosuit = self.in_wave(gates::ITEMS_POWER_ARMOR) && is_exosuit(def);
        let mask = self.in_wave(gates::SM_REBREATHER) && is_rebreather(def);
        let active_relic =
            self.in_wave(gates::ITEMS_ACTIVE_RELIC_TOOLS) && is_supported_active_relic(def);
        cannot_run(def, self.cells_of(def)).filter(|&why| {
            !music
                && !(exosuit && why == ToolEffect::Ups)
                && !(mask && why == ToolEffect::Diving)
                && !(active_relic && why == ToolEffect::Other)
        })
    }
}

/// Whether a running tool of this type recycles the breath of a diver.
pub(in crate::world) fn is_rebreather(def: &ItemDefinition) -> bool {
    def.flags.contains("REBREATHER")
}

fn is_exosuit(def: &ItemDefinition) -> bool {
    def.id.starts_with("exosuit_")
}

/// Whether a BN item of this type keeps running as a suit or a part of one,
/// which the rules of power armor feed.
pub(in crate::world) fn suit_runs(def: &ItemDefinition) -> bool {
    let part = def
        .flags
        .iter()
        .any(|f| f.starts_with("POWERARMOR_") && f != "POWERARMOR_COMPATIBLE");
    is_exosuit(def) || part && def.tool_capacity == 0
}

/// Whether some switch of the catalog leaves the type `id` running.
pub(in crate::world) fn left_running(data: &Catalog, id: &str) -> bool {
    data.item_definition(id)
        .is_some_and(|def| def.can_be_left_running)
}

pub(in crate::world) fn is_tool(def: &ItemDefinition) -> bool {
    matches!(def.kind.as_str(), "TOOL" | "TOOL_ARMOR")
}

pub(in crate::world) fn is_regulator(def: &ItemDefinition) -> bool {
    def.use_actions.contains("DIVE_TANK")
}

/// Whether the type has a rule for its time, so it shines only while it runs.
pub(in crate::world) fn timed(def: &ItemDefinition) -> bool {
    def.power_draw > 0 || def.turns_per_charge > 0 || def.revert_to.is_some()
}

/// The flag of the main piece that a restricted part must have.
fn dependency(def: &ItemDefinition) -> Option<&str> {
    def.uses.values().find_map(|a| match &a.rule {
        UseRule::SetTransformed(rule) if rule.restricted => Some(rule.dependencies.as_str()),
        _ => None,
    })
}

pub(in crate::world) fn light(def: &ItemDefinition) -> u16 {
    let flags = def.flags.iter();
    flags
        .filter_map(|f| f.strip_prefix("LIGHT_")?.parse().ok())
        .max()
        .unwrap_or(0)
}

/// Precompute all non-timed tool kinds that emit constant passive light.
pub(in crate::world) fn fixed_tool_lights(catalog: &Catalog) -> BTreeMap<Item, u16> {
    catalog
        .item_entries()
        .filter_map(|(kind, def)| {
            let power = light(def);
            (is_tool(def) && !timed(def) && power > 0).then_some((kind, power))
        })
        .collect()
}

/// Why a tool went out by itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ToolStop {
    Empty,
    Water,
    Rain,
    Wind,
    Auto,
}

/// Whether a running tool of this type can go out for this cause.
fn can_go_out(
    def: &ItemDefinition,
    cells: &BTreeSet<String>,
    cause: ToolStop,
    allow_active_relic: bool,
) -> bool {
    let water = def.flags.contains("WATER_EXTINGUISH");
    let wind = def.flags.contains("WIND_EXTINGUISH");
    let fire = super::flaming::has_fireweapon_on(def);
    let special = crate::world::recreation::plays_music(def)
        || is_rebreather(def)
        || (allow_active_relic && is_supported_active_relic(def));
    (cannot_run(def, cells).is_none() || special)
        && match cause {
            ToolStop::Empty => {
                def.power_draw > 0 || def.turns_per_charge > 0 || def.charges_per_use > 0
            }
            ToolStop::Water => water || wind || fire,
            ToolStop::Rain => water || wind,
            ToolStop::Wind => wind,
            ToolStop::Auto => super::flaming::fireweapon_auto_chance(def) > 0,
        }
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
        world.advance_item_timers(start);
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(
            !self.stopped.is_empty() && self.stopped.len() <= FADED_LIMIT,
            "invalid tool news"
        );
        let turn = world.elapsed_moves / SECOND;
        let data = world.map.catalog();
        ensure!(
            self.stopped.iter().all(|s| {
                let def = data.item_definition(&s.item);
                (1..=turn).contains(&s.turn)
                    && def.is_some_and(|d| {
                        is_tool(d)
                            && can_go_out(
                                d,
                                world.cells_of(d),
                                s.cause,
                                world.in_wave(gates::ITEMS_ACTIVE_RELIC_TOOLS),
                            )
                    })
                    && left_running(data, &s.item)
            }),
            "impossible tool news"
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

/// What the seconds of one pass do to one running tool.
struct Step {
    id: u64,
    used: u32,
    drain: Drain,
    /// The last second whose power step it takes.
    end: u64,
    stop: Option<(u64, ToolStop)>,
}

/// Where a running tool is.
#[derive(Clone, Copy)]
pub(super) enum Place {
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
        if used.is_none() {
            state.loaded_cell = false;
        }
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
    pub(in crate::world) fn running_tools(&self) -> Vec<u64> {
        let ids = self.items.native.ids_running();
        ids.filter(|&id| self.place(id).is_some())
            .filter(|&id| !self.tool_externally_powered(id))
            .collect()
    }

    pub(in crate::world) fn tool_kind(&self, id: u64) -> Option<Item> {
        let batch = self.items.batch(id).map(|(_, b)| b);
        Some(batch.or_else(|| self.items.cargo.get(&id).copied())?.kind)
    }

    /// The charge of a running tool, in its cell or in itself.
    pub fn running_charges(&self, id: u64) -> Option<u32> {
        if let Some(cell) = self.items.ammo.installed.get(&id) {
            return cell
                .batch
                .stored_charges
                .or_else(|| self.fuel_level(cell.id));
        }
        let def = self.item_definition(self.tool_kind(id)?)?;
        let stored = match self.items.batch(id) {
            Some((_, batch)) => batch.stored_charges,
            None => self.items.cargo.get(&id)?.stored_charges,
        };
        let capacity = self.tool_capacity(id);
        (capacity > 0)
            .then(|| stored.unwrap_or(def.tool_initial.min(capacity)))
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
            if cell.batch.stored_charges.is_some() {
                cell.batch.stored_charges = Some(level);
            } else {
                let cell = cell.id;
                self.set_fuel_level(cell, level);
            }
        } else if let Some(batch) = self.items.cargo.get_mut(&id) {
            batch.stored_charges = Some(level);
        } else if self.items.batch(id).is_some() && self.tool_charges(id).is_some() {
            self.items.isolate(id).stored_charges = Some(level);
        }
    }

    pub(in crate::world) fn drain_of(&self, id: u64) -> Option<Drain> {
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

    pub(super) fn active_item_present(&self, id: u64) -> bool {
        self.place(id).is_some()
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
        let blown =
            carried && wind && !sheltered && weather.as_ref().is_some_and(|w| w.wind_kmh > 8);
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
        // BN switches a regulator off when its tank is not worn.
        if is_regulator(def) {
            return !self.worn_armor_ids().any(|worn| worn == id);
        }
        dependency(def).is_some_and(|flag| {
            !matches!(self.place(id), Some(Place::Carried))
                || self.main_pieces(flag).next().is_none()
        })
    }

    /// A second passes at every multiple of 100 moves after `start`. Every
    /// tool pays for its seconds before any goes out, so a part of a set pays
    /// the same in one long pass as in many short ones.
    pub(in crate::world) fn advance_running_tools(&mut self, start: u64) {
        let (from, to) = (start / SECOND, self.elapsed_moves / SECOND);
        if to == from {
            return;
        }
        if !self.items.native.has_running() {
            if self.items.native.has_cuffed() {
                self.tick_combat_tools(from, to);
            }
            return;
        }
        let mut steps: Vec<_> = self
            .running_tools()
            .into_iter()
            .filter_map(|id| self.step(id, from, to))
            .collect();
        let limits: Vec<_> = steps
            .iter()
            .map(|s| self.part_limit(s.id, from, &steps))
            .collect();
        for (step, limit) in steps.iter_mut().zip(limits) {
            let Some(limit) = limit else {
                continue;
            };
            step.end = step.end.min(limit);
            step.stop = step.stop.filter(|&(second, _)| second <= limit);
        }
        for step in &steps {
            // BN puts a flame out before the power step of the same second.
            let quenched = step.stop.filter(|&(_, cause)| cause != ToolStop::Empty);
            let billed = quenched.map_or(step.end, |(s, _)| s - 1) - from;
            let (charges, rest) = step.drain.due(step.used, billed);
            self.drain_running(step.id, u32::try_from(charges).unwrap_or(u32::MAX));
            self.set_running(step.id, Some(rest));
            let last_active = quenched.map_or(step.end, |(s, _)| s - 1);
            if last_active > from {
                if let (Some(kind), Some(place)) = (self.tool_kind(step.id), self.place(step.id)) {
                    let at = match place {
                        Place::Carried => self.player,
                        Place::Ground(p) | Place::Cargo(p, _) => p,
                    };
                    self.fireweapon_tick_noise(step.id, kind, at, from, last_active);
                }
            }
        }
        let mut stops: Vec<_> = steps
            .iter()
            .filter_map(|s| s.stop.map(|(second, cause)| (second, s.id, cause)))
            .collect();
        stops.sort_unstable();
        for (second, id, cause) in stops {
            // A set main piece can have stopped this part already.
            if self.tool_running(id) {
                self.stop_tool(id, second, cause);
            }
        }
        for id in self.running_tools() {
            if self.orphaned(id) {
                self.part_off(id);
            }
        }
        self.tick_radio_cars();
        self.tick_powered_armor(from, to);
        self.tick_running_effects(from, to);
        self.tick_emitters(from, to);
        self.tick_combat_tools(from, to);
    }

    /// When the running tool `id` would go out on its own within `from..to`.
    fn step(&self, id: u64, from: u64, to: u64) -> Option<Step> {
        let used = self.running(id)?;
        let (drain, level) = (self.drain_of(id)?, self.running_charges(id)?);
        let empty = drain.lasts(used, level).map(|n| from.saturating_add(n));
        let end = empty.map_or(to, |n| n.min(to));
        let kind = self.tool_kind(id)?;
        let has_weather_flame = self.flame(id).is_some();
        let has_fireweapon = self
            .item_definition(kind)
            .is_some_and(super::flaming::has_fireweapon_on);
        let quench = if has_weather_flame || has_fireweapon {
            let carried = matches!(self.place(id)?, Place::Carried);
            (from + 1..=end).find_map(|s| {
                let weather = has_weather_flame.then(|| self.quenched(id, s)).flatten();
                let fire = has_fireweapon
                    .then(|| self.fireweapon_tick_stop(id, kind, carried, s))
                    .flatten();
                weather.or(fire).map(|cause| (s, cause))
            })
        } else {
            None
        };
        let out = empty.filter(|&n| n <= to).map(|n| (n, ToolStop::Empty));
        Some(Step {
            id,
            used,
            drain,
            end,
            stop: quench.or(out),
        })
    }

    /// The second on which the main pieces of a set switch the part `id` off.
    fn part_limit(&self, id: u64, from: u64, steps: &[Step]) -> Option<u64> {
        let def = self.item_definition(self.tool_kind(id)?)?;
        let worn = self.worn_armor_ids().any(|it| it == id);
        let empty_main = steps.iter().filter_map(|s| {
            let (second, cause) = s.stop?;
            let flag = self.set_flag(s.id)?;
            let carried = matches!(self.place(s.id), Some(Place::Carried));
            let takes = worn && carried && cause == ToolStop::Empty && def.flags.contains(flag);
            takes.then_some(second)
        });
        let alone = dependency(def).and_then(|flag| {
            if !matches!(self.place(id), Some(Place::Carried)) {
                return Some(from + 1);
            }
            let mains = self.main_pieces(flag).map(|main| {
                let step = steps.iter().find(|s| s.id == main);
                step.and_then(|s| s.stop).map(|(second, _)| second)
            });
            let last = mains.collect::<Option<Vec<_>>>()?;
            Some(last.into_iter().max().unwrap_or(from + 1))
        });
        empty_main.chain(alone).min()
    }

    /// The worn running main pieces that a part with `flag` as dependency
    /// follows.
    fn main_pieces<'b>(&'b self, flag: &'b str) -> impl Iterator<Item = u64> + 'b {
        self.worn_armor_ids().filter(move |&worn| {
            let def = self.tool_kind(worn).and_then(|k| self.item_definition(k));
            self.tool_running(worn) && def.is_some_and(|d| d.flags.contains(flag))
        })
    }

    /// The flag of the parts that the main piece `id` switches.
    fn set_flag(&self, id: u64) -> Option<&str> {
        let def = self.item_definition(self.tool_kind(id)?)?;
        def.uses.values().find_map(|a| match &a.rule {
            UseRule::SetTransform(rule) => Some(rule.flag.as_str()),
            _ => None,
        })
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
            let kind = self.tool_kind(id);
            let has_weather_flame = self.flame(id).is_some();
            let has_fireweapon = kind
                .and_then(|k| self.item_definition(k))
                .is_some_and(super::flaming::has_fireweapon_on);
            let quench = if has_weather_flame || has_fireweapon {
                let carried = matches!(self.place(id), Some(Place::Carried));
                (now + 1..=end).find(|&s| {
                    (has_weather_flame && self.quenched(id, s).is_some())
                        || (has_fireweapon
                            && kind.is_some_and(|k| {
                                self.fireweapon_tick_stop(id, k, carried, s).is_some()
                            }))
                })
            } else {
                None
            };
            let orphan = self.orphaned(id).then_some(now + 1);
            [empty, quench, orphan].into_iter().flatten().min()
        });
        next.min().map_or(moves, |second| {
            let due = (second * SECOND).saturating_sub(self.elapsed_moves);
            u64::from(moves).min(due.max(1)) as u32
        })
    }

    /// The only way a tool goes out by itself. It never fails.
    pub(in crate::world) fn stop_tool(&mut self, id: u64, second: u64, cause: ToolStop) {
        let Some(kind) = self.tool_kind(id) else {
            return;
        };
        let def = self.item_definition(kind).expect("running tool");
        let data = self.map.catalog();
        let flag = self.set_flag(id).map(str::to_owned);
        let mut next = def.revert_to.as_deref().and_then(|to| data.item_kind(to));
        if next.is_none() && cause != ToolStop::Empty {
            next = def.uses.values().find_map(|a| match &a.rule {
                UseRule::Transform(rule) if a.action == "transform" => data.item_kind(&rule.target),
                _ => None,
            });
        }
        // A car that runs dry is off; a remote control only goes dark.
        let radio = super::radio::radio_runs(def);
        if radio && next.is_none() && def.uses.values().any(|a| a.action == "RADIOCARON") {
            next = data.item_kind("radio_car");
        }
        let carried = matches!(self.place(id), Some(Place::Carried));
        let name = self.item_id(kind).to_owned();
        self.stop_tool_power(id, next);
        match next {
            Some(to) => self.retype(id, to),
            None if cause == ToolStop::Empty && !radio => self.destroy_tool(id),
            None => {}
        }
        if carried {
            self.report_stop(StoppedTool {
                turn: second,
                item: name,
                cause,
            });
        }
        // A carried main piece without power switches off every part of its
        // set. BN asks for the carrier.
        if let Some(flag) = flag.filter(|_| carried && cause == ToolStop::Empty) {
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
            d.uses
                .values()
                .find_map(|a| match &a.rule {
                    UseRule::SetTransformed(rule) => data.item_kind(&rule.change.target),
                    _ => None,
                })
                .or_else(|| {
                    let off = d.revert_to.as_deref().filter(|_| is_regulator(d));
                    off.and_then(|off| data.item_kind(off))
                })
        });
        self.stop_tool_power(id, to);
        if let Some(to) = to {
            self.retype(id, to);
        }
        self.invalidate_visibility();
    }

    /// Change the type of a tool wherever it is, as item::convert. The charge
    /// stays up to the capacity of the new type.
    pub(in crate::world) fn retype(&mut self, id: u64, to: Item) {
        let fitted = self.fitted_kind(to, self.toolmods(id));
        let capacity = fitted.map_or(0, |tool| tool.capacity);
        let level = self.running_charges(id).unwrap_or(0);
        let limit = self.damage_limit(to);
        // A full count cannot take one more. The tool keeps its type, off.
        let full = self.items.quantities.get(&to);
        if full.is_some_and(|q| q.total >= self.quantity_limit()) {
            return;
        }
        let cargo = self.items.cargo.contains_key(&id);
        let from = match self.items.cargo.get(&id) {
            Some(batch) => batch.kind,
            None => self.items.isolate(id).kind,
        };
        let batch = if cargo {
            let batch = self.items.cargo.get_mut(&id).expect("stowed tool");
            batch.kind = to;
            batch
        } else {
            self.items.retype(id, to)
        };
        batch.stored_charges = (capacity > 0).then_some(level.min(capacity));
        batch.damage = batch.damage.min(limit);
        let position = batch.position;
        let carried = !cargo && position.is_none();
        let old = self.items.quantities.get_mut(&from).expect("live item");
        old.total -= 1;
        old.carried -= u32::from(carried);
        let new = self.items.quantities.entry(to).or_default();
        new.total += 1;
        new.carried += u32::from(carried);
        if let Some(p) = position.filter(|_| !cargo) {
            self.items.remove_ground(p, from, 1);
            self.items.add_ground(p, to, 1);
        }
        if let Some(workshop) = &mut self.items.workshop {
            workshop.forget(id);
        }
        self.rename_reports(id, to);
        if !carried {
            return;
        }
        if self.weapon_instance() == Some(id) {
            if self.grip_stats(to).is_none() {
                self.items.equip_weapon(None);
                self.reset_aim();
                self.put_away_drink(id);
            }
            let selected = self.items.attack.as_deref();
            if selected.is_some_and(|key| !self.weapon_attacks().any(|a| a.id == key)) {
                self.items.attack = None;
            }
        }
        if self.worn_armor_ids().any(|it| it == id) {
            let mut next = self.clone();
            if next.dress_again().is_some() {
                *self = next;
            } else {
                self.items.worn.remove(id);
            }
        }
    }

    /// The reports of the action that runs name a worn or held item by its
    /// type. Only those of `id` change; the rest of the action stays.
    fn rename_reports(&mut self, id: u64, to: Item) {
        let armor = self.armor_profile(to).map(|p| p.max_damage);
        let name = self.item_id(to).to_owned();
        let report = self.combat_rules.as_mut().and_then(|s| s.report.as_mut());
        if let Some(report) = report {
            for attack in &mut report.attacks {
                if attack.block.as_ref().is_some_and(|b| b.id == id) {
                    attack.block = None;
                }
            }
            report
                .armor_damage
                .retain(|w| w.id != id || armor.is_some());
            if let Some(max) = armor {
                for wear in report.armor_damage.iter_mut().filter(|w| w.id == id) {
                    *wear = ArmorDamage {
                        id,
                        item: to,
                        item_id: name.clone(),
                        damage: wear.damage.min(max),
                        destroyed: false,
                    };
                }
            }
        }
        let mut rust = std::mem::take(&mut self.last_rust);
        rust.retain(|&it| it != id || self.valid_rust(it));
        self.last_rust = rust;
    }

    /// A tool without a type to revert to is gone, like a burned candle.
    pub(in crate::world) fn destroy_tool(&mut self, id: u64) {
        let Some(batch) = self.items.cargo.remove(&id) else {
            self.dismiss_item(id);
            return;
        };
        let q = self.items.quantities.get_mut(&batch.kind).expect("stowed");
        q.total -= 1;
        self.items.native.remove(id);
        self.change_hold(id, None);
    }

    /// Remember an installed cell when starting a tool or importing a running one.
    pub(super) fn mark_loaded_cell(&mut self, id: u64) {
        let mut state = self.item_state(id).expect("running tool").clone();
        state.loaded_cell = true;
        self.items.native.insert(id, state);
    }

    /// A compatible off form keeps the same cell that was loaded before use.
    /// A borrowed cell or one left by a disappearing tool goes outside.
    pub(super) fn stop_tool_power(&mut self, id: u64, target: Option<Item>) {
        let keep_in = target.filter(|_| self.item_state(id).is_some_and(|s| s.loaded_cell));
        self.set_running(id, None);
        self.release_tool_cell(id, keep_in);
    }

    /// Move the cell that `install_magazine` put into a tool to where the tool
    /// is. A tool without a cell stays as it is.
    pub(in crate::world) fn eject_tool_cell(&mut self, id: u64) {
        self.release_tool_cell(id, None);
    }

    /// Move the running cell exactly once, keeping its physical id and charge.
    fn release_tool_cell(&mut self, id: u64, keep_in: Option<Item>) {
        let Some(kind) = self.tool_kind(id) else {
            return;
        };
        if !self.item_definition(kind).is_some_and(is_tool) {
            return;
        }
        let Some(Installed { id: cell, batch }) = self.items.ammo.installed.remove(&id) else {
            return;
        };
        let socket = keep_in.and_then(|to| self.fitted_kind(to, self.toolmods(id)));
        if socket.is_some_and(|t| t.capacity == 0 && t.cells.contains(self.item_id(batch.kind))) {
            self.items.nested.insert(id, cell, batch);
            return;
        }
        let mut batch = batch;
        if self.items.cargo.contains_key(&id) {
            self.items.cargo.insert(cell, batch);
            self.change_hold(id, Some(cell));
            return;
        }
        batch.position = self.items.batch(id).and_then(|(_, b)| b.position);
        if batch.position.is_none() {
            let q = self.items.quantities.get_mut(&batch.kind).expect("cell");
            q.carried += 1;
        }
        self.items.insert_batch(cell, batch);
    }

    /// Whether running takes power from a detachable cell, with the mods of
    /// this copy.
    pub(in crate::world) fn holds_cell(&self, id: u64) -> bool {
        self.tool_capacity(id) == 0 && self.tool_cells(id).is_some_and(|c| !c.is_empty())
    }

    /// The cell that a running tool holds, if it may.
    pub(in crate::world) fn running_cell(&self, id: u64) -> Option<(u64, u32)> {
        let cell = self.items.ammo.installed.get(&id)?;
        let level = cell
            .batch
            .stored_charges
            .or_else(|| self.fuel_level(cell.id));
        self.tool_running(id)
            .then_some((cell.id, level.unwrap_or(0)))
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
            let mut loaded = false;
            if self.holds_cell(id) && draws && !self.items.ammo.installed.contains_key(&id) {
                let cell = holder.filter(|&cell| {
                    let outer = self.items.batch(cell).map(|(_, b)| b);
                    let batch = outer.or_else(|| self.items.nested.get(cell).copied());
                    cell != id && batch.is_some_and(|b| self.tool_takes(id, b.kind))
                })?;
                loaded = self.items.nested.parent(cell) == Some(id);
                self.install_cell(id, cell);
            }
            self.set_running(id, Some(used));
            if loaded {
                self.mark_loaded_cell(id);
            }
            return Some(());
        }
        // A part of a charge that was drawn is paid with that probability,
        // as BN draws it on every turn.
        if let Some((used, draw)) = was.filter(|&(_, draw)| draw > 0) {
            let seed = self.environment.as_ref().map_or(0, |e| e.seed);
            let second = self.elapsed_moves / SECOND;
            let roll = Random(seed ^ id.rotate_left(32) ^ REMAINDER ^ second).below(1_000_000);
            if roll < u64::from(used) && draw > 0 {
                self.drain_running(id, 1);
            }
        }
        self.stop_tool_power(id, Some(kind));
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
                self.tool_capacity(id),
            );
            if power == 0 {
                continue;
            }
            let root = if self.in_wave(gates::ITEMS_NESTED_STORAGE_USE) {
                self.items.nested.root(id)
            } else {
                id
            };
            match self.place(root) {
                Some(Place::Carried) => carried = carried.max(power),
                Some(Place::Ground(p)) => ground.push((p, power)),
                Some(Place::Cargo(p, false)) => ground.push((p, power)),
                _ => {}
            }
        }
        // A tool that never runs shines by its type, like a covered lamp.
        let cached = self.senses.as_ref().map(|s| &s.fixed_tool_lights);
        let any_fixed = match cached {
            Some(fixed) => fixed
                .keys()
                .any(|kind| self.items.quantities.get(kind).is_some_and(|q| q.total > 0)),
            None => true,
        };
        if any_fixed {
            let owned;
            let fixed = match cached {
                Some(fixed) => fixed,
                None => {
                    owned = self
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
                    &owned
                }
            };
            if !fixed.is_empty() {
                let held = fixed.iter().filter(|(&kind, _)| self.count(kind) > 0);
                carried = held.map(|(_, &p)| p).fold(carried, u16::max);
                ground.extend(self.items.ground_lights(fixed));
                ground.extend(self.items.cargo.iter().filter_map(|(&id, batch)| {
                    let &power = fixed.get(&batch.kind)?;
                    let (at, covered) = self.cargo_tile(id)?;
                    (!covered).then_some((at, power))
                }));
                let (nested_carried, nested_ground) = self.nested_lights(fixed);
                carried = carried.max(nested_carried);
                ground.extend(nested_ground);
            }
        }
        ground.sort_unstable_by_key(|&(p, power)| (p.x, p.y, power));
        (carried, ground)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

    use super::*;
    use crate::{Catalog, CombatReport, MapSpec, Survivor, Wave};
    use std::sync::OnceLock;

    fn data() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load(&root).unwrap()
        })
    }

    fn room() -> World<'static> {
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let here = Point { x: 1, y: 0 };
        let mut w = World::new(spec.build(data()).unwrap(), here).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data())).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w
    }

    /// A dark room with a wielded, burning torch.
    fn torch() -> (World<'static>, u64) {
        let mut w = room();
        let id = w
            .give_starting_item(data().item_kind("torch_lit").unwrap())
            .unwrap();
        w.items.equip_weapon(Some(id));
        w.set_running(id, Some(0));
        (w, id)
    }

    /// Breaking a lit flashlight must spill its loaded cell. Destroy the host
    /// through the wielded weapon path and check that only the loose cell remains.
    #[test]
    fn a_broken_lamp_releases_its_loaded_cell() {
        let mut w = room();
        let lamp = w
            .give_starting_item(data().item_kind("flashlight").unwrap())
            .unwrap();
        let cell = w
            .give_starting_item(data().item_kind("light_disposable_cell").unwrap())
            .unwrap();
        w.load_tool_cell(lamp, cell).unwrap();
        let slot = w
            .item_uses()
            .into_iter()
            .find(|it| it.item == lamp && it.denial.is_none())
            .unwrap()
            .slot;
        w.use_item(lamp, slot).unwrap();
        assert!(w.tool_running(lamp));
        w.items.equip_weapon(Some(lamp));
        w.shatter_weapon_item(lamp);
        assert!(w.instance(lamp).is_none());
        assert_eq!(w.instance(cell).unwrap().position, None);
        assert_eq!(w.battery(cell).unwrap().charges, 299);
        assert!(!w.items.ammo.installed.contains_key(&lamp));
        assert!(w.items.nested.get(cell).is_none());
    }

    /// A tool that goes out in the second of a fight leaves what the fight
    /// did: the damage totals and the report stay.
    #[test]
    fn a_tool_that_goes_out_keeps_the_news_of_the_action() {
        let (mut w, id) = torch();
        w.damage_taken = 7;
        w.damage_dealt = 5;
        w.combat_rules.as_mut().unwrap().report = Some(CombatReport::default());
        w.stop_tool(id, 1, ToolStop::Rain);
        assert!(!w.tool_running(id));
        assert_eq!((w.damage_taken(), w.damage_dealt()), (7, 5));
        assert!(w.combat_report().is_some());
    }

    /// A count that cannot take one more item of the new type leaves the tool
    /// off and as it is. The automatic stop never fails.
    #[test]
    fn a_stop_into_a_full_count_does_not_overflow() {
        let (mut w, id) = torch();
        let lit = w.tool_kind(id).unwrap();
        let def = w.item_definition(lit).unwrap();
        let out = data().item_kind(def.revert_to.as_deref().unwrap()).unwrap();
        let limit = w.quantity_limit();
        w.items.quantities.entry(out).or_default().total = limit;
        w.stop_tool(id, 1, ToolStop::Rain);
        assert!(!w.tool_running(id));
        assert_eq!(w.tool_kind(id), Some(lit));
    }

    /// A restored item may run only if a switch can leave its type running.
    /// The off form of a lamp cannot, and neither can a lamp that would need
    /// fuel which CRT cannot give. Welding gas is such fuel only from the
    /// wave of metal cutting on.
    #[test]
    fn only_a_type_that_a_switch_leaves_running_restores_as_running() {
        let (mut w, _) = torch();
        let check = |w: &World<'_>, id: &str| {
            let kind = data().item_kind(id).unwrap();
            w.check_running(kind, false, 0, Some(1)).is_ok()
        };
        assert!(check(&w, "flashlight_on"));
        assert!(!check(&w, "flashlight"));
        assert!(check(&w, "oxylamp_on"));
        w.wave = Wave::of_release("0.209.0");
        assert!(!check(&w, "oxylamp_on"));
    }

    /// Every row of the two tables is a flag or an action of BN. A row that
    /// matches nothing would not open its tool when its owner deletes it.
    #[test]
    fn every_refusal_row_matches_a_type() {
        let data = data();
        for (flag, _) in FLAGS {
            let used = data.item_definitions().any(|d| d.flags.contains(*flag));
            assert!(used, "no type has the flag {flag}");
        }
        for (action, _) in EFFECT_ACTIONS {
            let used = data
                .item_definitions()
                .any(|d| d.uses.values().any(|a| a.action == *action));
            assert!(used && !ACTIONS.contains(action), "no action {action}");
        }
    }

    /// Every tool of the BN files that a switch can leave running, sorted by
    /// why it is refused. A line lost from the tables, or a new type of BN,
    /// changes a set. A package that adds an effect moves its ids to `None`.
    #[test]
    fn the_refused_switches_of_bn_are_these() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let rules = data.item_definitions().flat_map(|def| def.uses.values());
        let targets = rules.filter_map(|a| {
            let rule = match &a.rule {
                UseRule::Transform(rule) => &**rule,
                UseRule::SetTransform(set) => &set.change,
                UseRule::SetTransformed(set) => &set.change,
                UseRule::Drug(_) | UseRule::Practice(_) | UseRule::Instrument(_) => return None,
                UseRule::Heal(_) | UseRule::Cauterize(_) => return None,
                UseRule::Unpack(_) | UseRule::AmmoBelt(_) | UseRule::RevealMap(_) => return None,
                UseRule::ChangeScent(_) => return None,
                UseRule::FireweaponOff(_) | UseRule::FireweaponOn(_) => return None,
                UseRule::Firestarter(_) => return None,
                UseRule::ManualNoise(_) | UseRule::PassiveNoise(_) => return None,
                UseRule::DeployFurn { .. }
                | UseRule::DeployTent(_)
                | UseRule::PlaceNpc(_)
                | UseRule::DelayedTransform(_)
                | UseRule::Bomb(_)
                | UseRule::PocketDimension(_)
                | UseRule::Multicooker { .. }
                | UseRule::ConfigurePaint { .. }
                | UseRule::CastSpell(_)
                | UseRule::Untyped
                | UseRule::Invalid(_) => return None,
            };
            let to = data.item_definition(&rule.target)?;
            (rule.active && is_tool(to)).then_some(to)
        });
        let found: Vec<_> = targets.map(|to| (to.id.as_str(), refusal(to))).collect();
        let of = |effect| -> BTreeSet<&str> {
            let same = found.iter().filter(|it| it.1 == effect);
            same.map(|it| it.0).collect()
        };
        let expected: &[(Option<ToolEffect>, &[&str])] = &[
            (
                None,
                &[
                    "afs_atomic_smartphone_flashlight",
                    "army_powered_earmuffs_on",
                    "battletorch_lit",
                    "candle_lit",
                    "cell_phone_flashlight",
                    "closed_loop_extractor_large_on",
                    "closed_loop_extractor_small_on",
                    "control_laptop_screen_lit",
                    "electric_blanket_on",
                    "electric_lantern_on",
                    "flashlight_on",
                    "gasoline_lantern_on",
                    "glowstick_lit",
                    "handflare_lit",
                    "heavy_flashlight_on",
                    "l-stick_on",
                    "laptop_screen_lit",
                    "lightstrip",
                    "miner_hat_on",
                    "molotov_lit",
                    "oil_lamp_on",
                    "oxylamp_on",
                    "plastic_jack_o_lantern_lit",
                    "powered_earmuffs_on",
                    "reading_light_on",
                    "ref_lighter_on",
                    "shock_epee_on",
                    "shock_foil_on",
                    "shock_rapier_on",
                    "shock_sabre_on",
                    "shock_staff_on",
                    "shocktonfa_on",
                    "smart_lamp_on",
                    "smart_phone_flashlight",
                    "sparkledogsuit_on",
                    "survivor_light_on",
                    "thermal_gloves_on",
                    "thermal_mask_on",
                    "thermal_outfit_on",
                    "thermal_socks_on",
                    "thermal_suit_on",
                    "tinderbox_on",
                    "torch_lit",
                    "vac_pump_on",
                    "wearable_atomic_light",
                    "wearable_light_on",
                    // sm-senses: the goggles that only change sight.
                    "goggles_ir_on",
                    "goggles_nv_enhanced_on",
                    "goggles_nv_on",
                    "mil_scouter_nv_on",
                    "scouter_nv_on",
                    // items-running-effects
                    "bionic_scanner_on",
                    "bullet_vibrator_on",
                    "dimensional_anchor_on",
                    "foodperson_mask_on",
                ],
            ),
            (
                Some(ToolEffect::Explosion),
                &[
                    "EMPbomb_act",
                    "aerial_bomb_armed",
                    "c4_breaching_armed",
                    "c4armed",
                    "can_bomb_act",
                    "dynamite_act",
                    "dynamite_bomb_act",
                    "fertilizer_bomb_act",
                    "flashbang_act",
                    "fragment_bomb_act",
                    "gasbomb_makeshift_act",
                    "grenade_act",
                    "grenade_emp_act",
                    "improvised_demolition_charge_act",
                    "improvised_grenade_act",
                    "improvised_pipebomb_act",
                    "makeshift_grenade_act",
                    "matchbomb_act",
                    "mininuke_act",
                    "nail_bomb_act",
                    "pipebomb_act",
                    "scrambler_act",
                    "tear_gas_payload_act",
                    "tool_anfo_charge_act",
                    "tool_black_powder_charge_act",
                    "tool_improvised_barrel_bomb_act",
                    "tool_rdx_charge_act",
                    "tool_rdx_sand_bomb_act",
                    "tool_rocket_candy_act",
                    "tool_small_improvised_fragmentation_device_act",
                    "unstable_grub_bomb_act",
                ],
            ),
            (
                Some(ToolEffect::Saw),
                &[
                    "carver_on",
                    "chainsaw_on",
                    "circsaw_on",
                    "combatsaw_on",
                    "cs_lajatang_on",
                    "e_combatsaw_on",
                    "ecs_lajatang_on",
                    "elec_chainsaw_on",
                    "masonrysaw_on",
                    "trimmer_on",
                ],
            ),
            (
                Some(ToolEffect::Music),
                &[
                    "afs_atomic_smartphone_music",
                    "control_laptop_music",
                    "laptop_music",
                    "mp3_on",
                    "smart_phone_music",
                ],
            ),
            (
                Some(ToolEffect::Ups),
                &[
                    "depowered_plating_on",
                    "exosuit_industrial_on",
                    "exosuit_military_on",
                    "exosuit_survivor_on",
                    "optical_cloak_on",
                    "power_armor_basic_on",
                    "power_armor_exo_1_on",
                    "power_armor_exo_2_on",
                    "power_armor_exo_3_on",
                    "power_armor_heavy_on",
                    "power_armor_helmet_basic_on",
                    "power_armor_helmet_heavy_on",
                    "power_armor_helmet_light_on",
                    "power_armor_light_on",
                    "power_armor_plating_1_on",
                    "power_armor_plating_2_on",
                    "power_armor_plating_3_on",
                    "wrist_comp_budget_flashlight",
                    "wrist_comp_budget_music",
                    "wrist_comp_control_flashlight",
                    "wrist_comp_control_music",
                ],
            ),
            (
                Some(ToolEffect::Diving),
                &["mask_h20survivor_on", "rebreather_on", "rebreather_xl_on"],
            ),
            (
                Some(ToolEffect::Heat),
                &["large_space_heater_on", "small_space_heater_on"],
            ),
            (
                Some(ToolEffect::Other),
                &[
                    "debug_active_relic_test_on",
                    "grenade_inc_act",
                    "phase_immersion_suit_on",
                    "rm13_armor_on",
                    "thermal_cooling_mask_on",
                    "thermal_cooling_on",
                    "thermal_cooling_suit_on",
                    "vac_oven_small_on",
                ],
            ),
        ];
        let mut wrong = String::new();
        for &(effect, ids) in expected {
            let ids: BTreeSet<_> = ids.iter().copied().collect();
            let changed: Vec<_> = of(effect).symmetric_difference(&ids).copied().collect();
            if !changed.is_empty() {
                wrong += &format!("{effect:?}: {changed:?}\n");
            }
        }
        assert!(wrong.is_empty(), "{wrong}");
        let listed: usize = expected.iter().map(|it| it.1.len()).sum();
        let distinct: BTreeSet<_> = found.iter().map(|it| it.0).collect();
        assert_eq!(listed, distinct.len());
    }

    /// What: `ItemDefinition::can_be_left_running` matches the legacy full-catalog
    /// `left_running` scan for every item definition.
    /// Why: precomputing the flag avoids O(|items|) scans per running tool tick.
    /// How: compare `left_running` against the original predicate on `checkout::data()`.
    #[test]
    fn can_be_left_running_matches_catalog_scan() {
        let data = crate::catalog::checkout::data();
        let legacy = |id: &str| {
            let regulator = id.ends_with("_on")
                && data
                    .item_kind(id)
                    .and_then(|kind| data.definition_for_item(kind))
                    .is_some_and(is_regulator);
            if regulator
                || data
                    .item_definition(id)
                    .is_some_and(super::super::radio::radio_runs)
            {
                return true;
            }
            data.item_definitions()
                .flat_map(|def| def.uses.values())
                .any(|a| {
                    let rule = match &a.rule {
                        UseRule::Transform(rule) => &**rule,
                        UseRule::SetTransform(set) => &set.change,
                        UseRule::SetTransformed(set) => &set.change,
                        UseRule::FireweaponOff(rule) => return rule.target_id == id,
                        UseRule::FireweaponOn(_)
                        | UseRule::Drug(_)
                        | UseRule::Practice(_)
                        | UseRule::Instrument(_)
                        | UseRule::Heal(_)
                        | UseRule::Cauterize(_)
                        | UseRule::Unpack(_)
                        | UseRule::AmmoBelt(_)
                        | UseRule::RevealMap(_)
                        | UseRule::ChangeScent(_)
                        | UseRule::ManualNoise(_)
                        | UseRule::PassiveNoise(_)
                        | UseRule::Firestarter(_)
                        | UseRule::DeployFurn { .. }
                        | UseRule::DeployTent(_)
                        | UseRule::PlaceNpc(_)
                        | UseRule::DelayedTransform(_)
                        | UseRule::Bomb(_)
                        | UseRule::PocketDimension(_)
                        | UseRule::Multicooker { .. }
                        | UseRule::ConfigurePaint { .. }
                        | UseRule::CastSpell(_)
                        | UseRule::Untyped
                        | UseRule::Invalid(_) => return false,
                    };
                    rule.active && rule.target == id
                })
        };
        let mut active_count = 0usize;
        for def in data.item_definitions() {
            let fast = left_running(data, &def.id);
            assert_eq!(fast, legacy(&def.id), "mismatch for {}", def.id);
            active_count += usize::from(fast);
        }
        assert!(active_count > 0);
        assert!(!left_running(data, "no_such_item"));
    }

    /// What: active relics and tool armors whose `ToolEffect::Other` comes
    /// solely from `ACTIVE` `passive_effects` become runnable behind
    /// `ITEMS_ACTIVE_RELIC_TOOLS`, while `cannot_run()`, pre-gate waves, and
    /// non-relic `Other` items (`vac_oven_small_on`, `grenade_inc_act`) stay
    /// refused.
    /// Why: `#515` (`P2`) — `hidden_effect()` blocked 36 active relics/tool
    /// armors including `rm13_armor`, `thermal_cooling`, and Arcana relics.
    /// How: inspect `cannot_run()`, `refused_run()`, and `can_go_out()` under
    /// `Wave::CURRENT` vs `Wave::of_release("0.255.0")` on `checkout::data()`.
    #[test]
    fn active_relics_unblock_only_in_wave_and_keep_other_refusals() {
        let data = crate::catalog::checkout::data();
        let make = |wave| {
            let floor = crate::Cell {
                terrain: data.terrain("t_floor").unwrap(),
                furniture: None,
            };
            let map = crate::Map::from_cells(data, 1, 1, vec![floor]);
            let mut w = World::new(map, crate::Point { x: 0, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w
        };
        let old = make(crate::Wave::of_release("0.255.0").unwrap());
        let cur = make(crate::Wave::CURRENT);
        for id in [
            "rm13_armor_on",
            "thermal_cooling_on",
            "phase_immersion_suit_on",
            "debug_active_relic_test_on",
        ] {
            let def = data.item_definition(id).unwrap();
            let cells = cur.cells_of(def);
            assert!(is_supported_active_relic(def), "{id}");
            assert_eq!(cannot_run(def, cells), Some(ToolEffect::Other), "{id}");
            assert_eq!(old.refused_run(def), Some(ToolEffect::Other), "{id}");
            assert_eq!(cur.refused_run(def), None, "{id}");
            assert!(!can_go_out(def, cells, ToolStop::Empty, false), "{id}");
            assert!(can_go_out(def, cells, ToolStop::Empty, true), "{id}");
        }
        for id in ["vac_oven_small_on", "grenade_inc_act"] {
            let def = data.item_definition(id).unwrap();
            assert!(!is_supported_active_relic(def), "{id}");
            assert_eq!(cur.refused_run(def), Some(ToolEffect::Other), "{id}");
        }
    }
}
