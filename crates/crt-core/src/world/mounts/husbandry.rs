//! Milk and wool come from a particular living animal. Work pins that
//! actor in place without manufacturing a rope or consuming a real one.
mod activity;
use super::{Monster, World, MOVES_PER_TURN};
use crate::{Calendar, Direction, Item, Point, Season};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const DAY: u64 = 86_400;
const SECOND: u64 = MOVES_PER_TURN as u64;
const MINUTE: u32 = 60 * MOVES_PER_TURN;
const WOOL: u16 = 22;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Udder {
    pub(in crate::world) charges: u16,
    /// BN stores seconds since turn zero, not elapsed CRT moves.
    pub(in crate::world) last: i64,
}

fn fed_yield(base: u16) -> u16 {
    (u32::from(base) * 13).div_ceil(10).min(u32::from(u16::MAX)) as u16
}

impl Udder {
    pub(in crate::world) fn valid(self, capacity: u16, now: u64) -> bool {
        self.charges <= fed_yield(capacity) && self.last >= -1 && self.last <= now as i64
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimalProduct {
    Milk,
    Wool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Work {
    pub(in crate::world) imported: bool,
    pub(in crate::world) product: AnimalProduct,
    pub(in crate::world) at: Point,
    pub(in crate::world) slot: usize,
    pub(in crate::world) total: u32,
    pub(in crate::world) remaining: u32,
    pub(in crate::world) temporary_tie: bool,
    pub(in crate::world) tool: Option<u64>,
    pub(in crate::world) vessel: Option<u64>,
}

impl Work {
    pub(super) fn partner(self, w: &World<'_>) -> Result<usize> {
        ensure!(
            w.hp > 0
                && !w.is_riding()
                && w.player
                    .x
                    .abs_diff(self.at.x)
                    .max(w.player.y.abs_diff(self.at.y))
                    == 1,
            "animal is no longer adjacent"
        );
        w.zombies
            .iter()
            .position(|m| m.spawn_index == self.slot && m.position == self.at && m.leash_pet())
            .context("missing livestock partner")
    }
}

/// One physical vessel and the number of additional portions that fit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct MilkVessel {
    pub id: u64,
    pub room: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Livestock {
    pub milk: Option<String>,
    pub charges: u16,
    pub milk_moves: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub can_drink: bool,
    pub vessels: Vec<MilkVessel>,
    pub shearable: bool,
    pub winter: bool,
    pub sheared_seconds: u64,
    pub shears: Option<u64>,
    pub shear_moves: Option<u32>,
    pub tool_cost: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct AnimalWork {
    pub product: AnimalProduct,
    pub at: Point,
    pub remaining_moves: u32,
    pub total_moves: u32,
    pub temporary_tie: bool,
    pub tool: Option<u64>,
    pub vessel: Option<u64>,
    pub moves_per_turn: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct AnimalWorkReport {
    pub product: AnimalProduct,
    pub elapsed_moves: u64,
    pub remaining_moves: u32,
    pub finished: bool,
    pub interrupted: bool,
    pub produced: u16,
    pub tool_charges: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milk_use: Option<MilkUse>,
    pub vessel: Option<u64>,
}

/// One destination per ACT_MILK completion. A partial transfer leaves
/// the rest on the animal. A bottle keeps its original physical id.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MilkUse {
    Drink,
    Ground { at: Point, charges: u16 },
}

impl Monster<'_> {
    fn sheared_until(&self) -> u64 {
        self.timers.sheared_until.unwrap_or_else(|| {
            // The imported cooldown stood still inside a carrier.
            match u64::from(self.native.as_ref().and_then(|n| n.sheared).unwrap_or(0)) * SECOND {
                0 => 0,
                end => end + self.timers.held,
            }
        })
    }

    /// Evaluate an overdue refill at its first eligible second. This also
    /// handles a long absence from a parked floor without ticking every cow.
    fn udder(&self, calendar: Calendar, elapsed: u64) -> Option<(&str, Udder)> {
        let (id, base) = self.definition?.milk_source()?;
        let mut state = self
            .timers
            .udder
            .or_else(|| self.native.as_ref()?.dairy)
            .unwrap_or(Udder {
                charges: base,
                last: calendar.seconds(0) as i64,
            });
        let now = calendar.seconds(elapsed);
        let first = (state.last + DAY as i64 + 1).max(calendar.seconds(0) as i64) as u64;
        if state.charges != base && now >= first {
            let fed = self.well_fed_until() > (first - calendar.seconds(0)) * SECOND;
            let second = first + DAY + 1;
            state = if fed && now < second {
                Udder {
                    charges: fed_yield(base),
                    last: first as i64,
                }
            } else {
                Udder {
                    charges: base,
                    last: if fed { second } else { first } as i64,
                }
            };
        }
        Some((id, state))
    }
}

impl World<'_> {
    pub(in crate::world) fn companion_calendar(&self) -> Calendar {
        self.senses
            .as_ref()
            .map(|s| s.calendar)
            .or_else(|| self.environment.as_ref().map(|s| s.calendar))
            .unwrap_or_default()
    }

    fn shears(&self, id: u64) -> Option<(u16, u32)> {
        let it = self.instance(id).filter(|it| it.position.is_none())?;
        let def = self.item_definition(it.kind)?;
        let cost = if def.tool_capacity > 0 {
            def.charges_per_use
        } else {
            0
        };
        (def.shear_quality > 0 && self.tool_charges(id).unwrap_or(0) >= cost)
            .then_some((def.shear_quality, cost))
    }

    fn milk_vessels(&self, kind: Item) -> Vec<MilkVessel> {
        let load = self.load();
        self.instances()
            .filter(|it| it.position.map_or(true, |p| self.can_access_items(p)))
            .filter_map(|it| {
                let room = self.tank_vessel_room(it, kind, load);
                (room > 0).then_some(MilkVessel { id: it.id, room })
            })
            .collect()
    }

    pub fn visible_livestock(&self, m: &Monster<'_>) -> Option<Livestock> {
        if !self.native_companions_enabled() || !m.leash_pet() || !self.can_see(m.position) {
            return None;
        }
        let dir = Direction::ALL
            .into_iter()
            .find(|d| self.player.neighbor(*d) == Some(m.position))?;
        self.livestock(dir)
    }

    pub fn livestock(&self, dir: Direction) -> Option<Livestock> {
        let actor = &self.zombies[self.adjacent_companion(dir)?];
        if !self.native_companions_enabled() || !actor.leash_pet() {
            return None;
        }
        let calendar = self.companion_calendar();
        let milk = actor.udder(calendar, self.elapsed_moves);
        let shearable = actor.has_monster_flag("SHEARABLE");
        if milk.is_none() && !shearable {
            return None;
        }
        let charges = milk.map_or(0, |(_, u)| u.charges);
        let winter = calendar.at(self.elapsed_moves).season == Season::Winter;
        let sheared_seconds = actor
            .sheared_until()
            .saturating_sub(self.elapsed_moves)
            .div_ceil(SECOND);
        let tool = self
            .instances()
            .filter_map(|it| {
                let (quality, cost) = self.shears(it.id)?;
                Some((it.id, quality, cost))
            })
            .max_by_key(|&(id, q, _)| (q, std::cmp::Reverse(id)));
        let allowed = shearable
            && !winter
            && sheared_seconds == 0
            && self
                .training()
                .map_or(true, |s| s.effective_morale() >= -50)
            && self.can_drop_at(self.player)
            && self.map.catalog().item_kind("wool_staple").is_some();
        Some(Livestock {
            milk: milk.map(|(id, _)| id.to_owned()),
            charges,
            milk_moves: milk_moves(charges),
            can_drink: self.native_companion_actions_enabled()
                && charges > 0
                && milk
                    .and_then(|(id, _)| self.map.catalog().item_kind(id))
                    .and_then(|kind| self.fresh_drink(kind))
                    .is_some(),
            vessels: milk
                .and_then(|(id, _)| self.map.catalog().item_kind(id))
                .filter(|_| charges > 0)
                .map_or_else(Vec::new, |kind| self.milk_vessels(kind)),
            shearable,
            winter,
            sheared_seconds,
            shears: tool.map(|t| t.0),
            shear_moves: tool.filter(|_| allowed).map(|t| shear_moves(t.1)),
            tool_cost: tool.map_or(0, |t| t.2),
        })
    }

    /// A live BN job can select a milk vessel and spend work, but must
    /// never switch to another animal or a second pair of identical shears.
    pub(in crate::world) fn restore_animal_work(
        &mut self,
        initial: &Self,
        saved: Option<Work>,
    ) -> Result<()> {
        if let Some(job) = saved.filter(|j| j.imported) {
            let original = initial
                .animal_work
                .context("unexpected imported animal work")?;
            ensure!(
                self.active_zone() == initial.active_zone()
                    && job.remaining <= original.remaining
                    && job
                        == Work {
                            remaining: job.remaining,
                            vessel: job.vessel,
                            ..original
                        },
                "changed imported animal work"
            );
        }
        self.animal_work = saved;
        self.validate_livestock()
    }

    pub(in crate::world) fn validate_livestock(&self) -> Result<()> {
        let calendar = self.companion_calendar();
        let now = calendar.seconds(self.elapsed_moves);
        let enabled = self.native_companions_enabled();
        let parked = self.zones.parked.values().flat_map(|z| &z.monsters);
        for (active, m) in self
            .zombies
            .iter()
            .map(|m| (true, m))
            .chain(parked.map(|m| (false, m)))
            .chain(self.contained_creatures().map(|m| (false, m)))
        {
            if let Some(udder) = m.timers.udder {
                ensure!(
                    enabled
                        && m.definition.and_then(|d| d.milk_source()).is_some_and(
                            |(_, base)| udder.valid(base, now)
                                && m.native
                                    .as_ref()
                                    .and_then(|n| n.dairy)
                                    .map_or(true, |old| udder.last >= old.last)
                        ),
                    "invalid saved udder"
                );
            }
            if let Some(until) = m.timers.sheared_until {
                let season = u64::from(calendar.season_days()) * DAY * SECOND;
                ensure!(
                    enabled
                        && m.has_monster_flag("SHEARABLE")
                        && until >= season
                        && until - season <= self.elapsed_moves,
                    "invalid saved wool cooldown"
                );
            }
            ensure!(
                m.timers.work_tie
                    == (active
                        && self
                            .animal_work
                            .is_some_and(|task| task.temporary_tie && task.slot == m.spawn_index)),
                "invalid temporary animal tie"
            );
        }
        if let Some(task) = self.animal_work {
            ensure!(
                enabled && self.pet_stash_activity().is_none() && task.remaining <= task.total,
                "invalid animal work progress"
            );
            let m = &self.zombies[task.partner(self)?];
            ensure!(
                m.leash_state().tied && (!task.temporary_tie || !m.permanently_tied()),
                "invalid work tether"
            );
            match task.product {
                AnimalProduct::Milk => {
                    let (id, current) = m
                        .udder(calendar, self.elapsed_moves)
                        .context("missing dairy source")?;
                    let kind = self
                        .map
                        .catalog()
                        .item_kind(id)
                        .context("invalid milk type")?;
                    let (_, base) = m
                        .definition
                        .and_then(|d| d.milk_source())
                        .context("no udder")?;
                    ensure!(
                        current.charges > 0
                            && task.total % MINUTE == 0
                            && task.total <= milk_moves(fed_yield(base))
                            && task.tool.is_none()
                            && task.vessel.map_or(true, |id| self
                                .milk_vessels(kind)
                                .iter()
                                .any(|v| v.id == id)),
                        "invalid milking task"
                    );
                }
                AnimalProduct::Wool => {
                    let (q, _) = task
                        .tool
                        .and_then(|id| self.shears(id))
                        .context("missing shears")?;
                    ensure!(
                        m.has_monster_flag("SHEARABLE")
                            && m.sheared_until() <= self.elapsed_moves
                            && task.vessel.is_none()
                            && task.total == shear_moves(q),
                        "invalid shearing task"
                    );
                }
            }
        }
        Ok(())
    }
}

fn milk_moves(n: u16) -> u32 {
    u32::from(n / 2) * MINUTE
}

fn shear_moves(quality: u16) -> u32 {
    (30 / u32::from(quality)) * MINUTE
}
