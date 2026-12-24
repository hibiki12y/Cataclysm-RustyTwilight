//! Games, musical instruments, portable music players and meditation.
//!
//! Matches BN `iuse::play_game`, `iuse::portable_game`, `iuse::mp3_on`,
//! `iuse::meditate`, `iuse::play_music`, `musical_instrument_actor::use`,
//! `activity_handlers::generic_game_do_turn` and `game_do_turn`.
//!
//! Saved state lives in `features.recreation` (omitted when empty, gated on
//! `gates::SM_RECREATION`). Typed instrument parameters come directly from
//! `catalog::items::actions::practice::Instrument`.
use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{features::subsystem::Subsystem, gates, Outcome, World, MOVES_PER_TURN};
use crate::{
    character::{MoraleGain, MoraleSubject},
    Point, UseRule,
};

/// Moves in one minute.
const MINUTE_MOVES: u32 = 60 * MOVES_PER_TURN;
/// BN `iuse::play_game`: 30 minutes, +2 morale_game per minute up to 20.
const PLAY_GAME_MINUTES: u32 = 30;
const PLAY_GAME_MOVES: u32 = PLAY_GAME_MINUTES * MINUTE_MOVES;
/// BN `iuse::portable_game`: 15 minutes, 1 charge/min, morale_game up to 20.
const PORTABLE_GAME_MINUTES: u32 = 15;
const PORTABLE_GAME_MOVES: u32 = PORTABLE_GAME_MINUTES * MINUTE_MOVES;
/// BN `iuse::meditate`: 20 minutes for `SPIRITUAL`.
const MEDITATE_MINUTES: u32 = 20;
const MEDITATE_MOVES: u32 = MEDITATE_MINUTES * MINUTE_MOVES;
/// BN `MORALE_GAME` cap, duration and decay.
const GAME_MORALE_MAX: i32 = 20;
const GAME_MORALE_LASTS: i32 = 3 * 3600;
const GAME_MORALE_FADES: i32 = 30 * 60;
/// BN `MORALE_MUSIC` duration and decay.
const MUSIC_MORALE_LASTS: i32 = 5 * 60;
const MUSIC_MORALE_FADES: i32 = 2 * 60;
/// BN `MP3_ON` volume and morale cap.
pub(super) const MP3_VOLUME: u8 = 40;
pub(super) const MP3_MORALE_CAP: i32 = 20;
/// BN vehicle stereo morale cap.
pub(super) const STEREO_MORALE_CAP: i32 = 30;
/// Sight range for stopping an activity when danger appears.
const DANGER_RANGE: u16 = 8;

/// Kind of ongoing recreation activity.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecreationKind {
    PlayGame,
    PortableGame,
    Meditate,
}

impl RecreationKind {
    const fn total_moves(self) -> u32 {
        match self {
            Self::PlayGame => PLAY_GAME_MOVES,
            Self::PortableGame => PORTABLE_GAME_MOVES,
            Self::Meditate => MEDITATE_MOVES,
        }
    }
}

/// An ongoing game or meditation session.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Activity {
    pub(super) kind: RecreationKind,
    /// Item id being used (`None` for furniture fake-tool `PLAY_GAME`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) item: Option<u64>,
    pub(super) remaining_moves: u32,
    pub(super) spent_moves: u32,
}

/// Saved recreation state: ongoing activity plus switched-on instruments and
/// music players. Empty state is omitted from snapshots.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Recreation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) activity: Option<Activity>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) instruments: BTreeSet<u64>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) players: BTreeSet<u64>,
}

impl Recreation {
    fn is_empty(&self) -> bool {
        self.activity.is_none() && self.instruments.is_empty() && self.players.is_empty()
    }
}

impl Subsystem for Recreation {
    fn wave() -> u16 {
        gates::SM_RECREATION
    }

    fn pass(world: &mut World<'_>, start: u64) {
        if !world.in_wave(gates::SM_RECREATION) || world.features.recreation.is_none() {
            return;
        }
        let end = world.elapsed_moves;
        let elapsed = end.saturating_sub(start);
        if elapsed == 0 {
            return;
        }
        let whole_second = u64::from(MOVES_PER_TURN);
        let minute = u64::from(MINUTE_MOVES);
        let crossed_minutes = (end / minute).saturating_sub(start / minute);
        let crossed_second = (start / whole_second) < (end / whole_second);

        if crossed_minutes == 0 {
            if crossed_second {
                world.tick_music_sources(false);
            }
            if world.hp != 0 {
                world.tick_recreation_tail(elapsed.min(u64::from(u32::MAX)) as u32);
            }
            world.clear_recreation_if_empty();
            return;
        }
        let mut cursor = start;
        for step in 0..crossed_minutes {
            let boundary = ((start / minute) + step + 1) * minute;
            let slice = boundary.saturating_sub(cursor).min(u64::from(u32::MAX)) as u32;
            cursor = boundary;
            world.tick_music_sources(true);
            if world.hp == 0 {
                world.clear_recreation_if_empty();
                return;
            }
            world.tick_recreation_minute(slice);
        }
        let tail = end.saturating_sub(cursor).min(u64::from(u32::MAX)) as u32;
        if tail > 0 && world.hp != 0 {
            world.tick_recreation_tail(tail);
        }
        world.clear_recreation_if_empty();
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.is_empty(), "empty recreation state");
        if let Some(act) = &self.activity {
            let total = act.kind.total_moves();
            ensure!(
                act.remaining_moves > 0
                    && act.remaining_moves.checked_add(act.spent_moves) == Some(total),
                "invalid recreation remaining moves"
            );
            if matches!(
                act.kind,
                RecreationKind::PortableGame | RecreationKind::Meditate
            ) {
                ensure!(act.item.is_some(), "recreation activity requires an item");
            }
            if let Some(id) = act.item {
                ensure!(
                    world.instance(id).is_some_and(|i| i.position.is_none()),
                    "recreation item must be carried"
                );
            }
        }
        for &id in self.instruments.iter().chain(&self.players) {
            ensure!(
                world.instance(id).is_some_and(|i| i.position.is_none()),
                "music item must be carried"
            );
        }
        Ok(())
    }
}

/// Public snapshot of an ongoing recreation session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecreationState {
    pub kind: RecreationKind,
    pub item: Option<u64>,
    pub remaining_moves: u32,
    pub spent_moves: u32,
}

/// Outcome of starting, toggling or advancing a recreation action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecreationReport {
    Started {
        kind: RecreationKind,
        moves: u32,
    },
    Advanced {
        kind: RecreationKind,
        minutes: u32,
        morale_gain: i32,
        finished: bool,
    },
    Stopped {
        reason: RecreationStop,
    },
    NoEffect,
    Toggled {
        active: bool,
        volume: u8,
        morale_cap: i32,
    },
}

/// Why a recreation activity ended early.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecreationStop {
    Cancelled,
    Danger,
    OutOfBattery,
    Mounted,
    Underwater,
    Illiterate,
    TooWeak,
}

impl World<'_> {
    fn clear_recreation_if_empty(&mut self) {
        if self
            .features
            .recreation
            .as_deref()
            .is_some_and(Recreation::is_empty)
        {
            self.features.recreation = None;
        }
    }

    /// True if the survivor has the recreation rules of `gates::SM_RECREATION`.
    pub fn recreation_enabled(&self) -> bool {
        self.in_wave(gates::SM_RECREATION)
    }

    /// The ongoing game or meditation activity, if any.
    pub fn active_recreation(&self) -> Option<RecreationState> {
        let act = self.features.recreation.as_ref()?.activity.as_ref()?;
        Some(RecreationState {
            kind: act.kind,
            item: act.item,
            remaining_moves: act.remaining_moves,
            spent_moves: act.spent_moves,
        })
    }

    /// Active musical instrument item ids.
    pub fn active_instruments(&self) -> Vec<u64> {
        self.features
            .recreation
            .as_ref()
            .map_or_else(Vec::new, |r| r.instruments.iter().copied().collect())
    }

    /// Active `MP3_ON` music player item ids.
    pub fn active_music_players(&self) -> Vec<u64> {
        self.features
            .recreation
            .as_ref()
            .map_or_else(Vec::new, |r| r.players.iter().copied().collect())
    }

    /// Cancel the ongoing recreation activity, if any.
    pub fn stop_recreation(&mut self) -> bool {
        let Some(rec) = self.features.recreation.as_mut() else {
            return false;
        };
        let had = rec.activity.take().is_some();
        self.clear_recreation_if_empty();
        had
    }

    /// Shared BN `iuse::play_music` morale hook used by `MP3_ON`, instruments
    /// and vehicle stereos (`Speaker::Stereo`).
    pub(in crate::world) fn hear_music(&mut self, volume: u8, max_morale: i32) {
        if !self.in_wave(gates::SM_RECREATION)
            || self.is_deaf()
            || self.needs.as_ref().is_some_and(|n| n.sleeping)
        {
            return;
        }
        if volume > 0 {
            self.noise(self.player, volume, self.elapsed_moves);
        }
        if self.elapsed_moves == 0 {
            return;
        }
        let bonus = if max_morale >= 0 { 1 } else { -1 };
        let _ = self.add_morale(&MoraleGain {
            kind: "morale_music",
            subject: MoraleSubject::None,
            bonus,
            max: max_morale,
            lasts: MUSIC_MORALE_LASTS,
            fades: MUSIC_MORALE_FADES,
            capped: true,
        });
    }

    fn has_item_action(&self, item_id: u64, action: &str) -> bool {
        let Some(inst) = self.instance(item_id) else {
            return false;
        };
        self.uses_of(inst.kind)
            .into_iter()
            .flatten()
            .any(|(_, a)| a.action == action)
    }

    fn instrument_rule(&self, item_id: u64) -> Option<crate::catalog::Instrument> {
        let inst = self.instance(item_id)?;
        self.uses_of(inst.kind)
            .into_iter()
            .flatten()
            .find_map(|(_, a)| match &a.rule {
                UseRule::Instrument(rule) => Some((**rule).clone()),
                _ => None,
            })
    }

    /// Start BN `iuse::play_game` on a carried item (`Some(id)`) or on a
    /// furniture fake tool at or beside the survivor (`None`).
    pub fn start_play_game(&mut self, item: Option<u64>) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        match item {
            Some(id) => {
                ensure!(
                    self.instance(id).is_some_and(|i| i.position.is_none()),
                    "game item must be carried"
                );
                ensure!(
                    self.has_item_action(id, "PLAY_GAME"),
                    "item has no PLAY_GAME action"
                );
            }
            None => {
                ensure!(
                    self.has_furniture_play_game(),
                    "no PLAY_GAME furniture within reach"
                );
            }
        }
        self.features
            .recreation
            .get_or_insert_with(Default::default)
            .activity = Some(Activity {
            kind: RecreationKind::PlayGame,
            item,
            remaining_moves: PLAY_GAME_MOVES,
            spent_moves: 0,
        });
        Ok(RecreationReport::Started {
            kind: RecreationKind::PlayGame,
            moves: PLAY_GAME_MOVES,
        })
    }

    /// True if any square at or adjacent to the survivor offers a fake
    /// `PLAY_GAME` furniture tool (`use_furn_fake_item`).
    pub fn has_furniture_play_game(&self) -> bool {
        let p = self.player;
        for dy in -1_i32..=1 {
            for dx in -1_i32..=1 {
                let Some(x) = u16::try_from(i32::from(p.x) + dx).ok() else {
                    continue;
                };
                let Some(y) = u16::try_from(i32::from(p.y) + dy).ok() else {
                    continue;
                };
                let at = Point { x, y };
                if self.map.at(at).is_some()
                    && !self.furniture_tools_for(at, "PLAY_GAME").is_empty()
                {
                    return true;
                }
            }
        }
        false
    }

    /// Start BN `iuse::portable_game` on a carried handheld device.
    pub fn start_portable_game(&mut self, item: u64) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        ensure!(
            self.instance(item).is_some_and(|i| i.position.is_none()),
            "portable game must be carried"
        );
        ensure!(
            self.has_item_action(item, "PORTABLE_GAME"),
            "item has no PORTABLE_GAME action"
        );
        if self.ridden_animal().is_some() {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::Mounted,
            });
        }
        if self.has_mutation("ILLITERATE") {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::Illiterate,
            });
        }
        let charges = self.battery(item).map_or(0, |b| b.charges);
        if charges < PORTABLE_GAME_MINUTES {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::OutOfBattery,
            });
        }
        self.features
            .recreation
            .get_or_insert_with(Default::default)
            .activity = Some(Activity {
            kind: RecreationKind::PortableGame,
            item: Some(item),
            remaining_moves: PORTABLE_GAME_MOVES,
            spent_moves: 0,
        });
        Ok(RecreationReport::Started {
            kind: RecreationKind::PortableGame,
            moves: PORTABLE_GAME_MOVES,
        })
    }

    /// Start BN `iuse::meditate`. Only `SPIRITUAL` survivors meditate for
    /// 20 minutes; others receive `RecreationReport::NoEffect`.
    pub fn start_meditate(&mut self, item: u64) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        ensure!(
            self.instance(item).is_some_and(|i| i.position.is_none()),
            "meditation item must be carried"
        );
        ensure!(
            self.has_item_action(item, "MEDITATE"),
            "item has no MEDITATE action"
        );
        if self.ridden_animal().is_some() {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::Mounted,
            });
        }
        if !self.has_mutation("SPIRITUAL") {
            return Ok(RecreationReport::NoEffect);
        }
        self.features
            .recreation
            .get_or_insert_with(Default::default)
            .activity = Some(Activity {
            kind: RecreationKind::Meditate,
            item: Some(item),
            remaining_moves: MEDITATE_MOVES,
            spent_moves: 0,
        });
        Ok(RecreationReport::Started {
            kind: RecreationKind::Meditate,
            moves: MEDITATE_MOVES,
        })
    }

    /// Toggle playing a `musical_instrument` item using the typed
    /// `catalog::items::actions::practice::Instrument` parameters.
    pub fn toggle_instrument(&mut self, item: u64) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        ensure!(
            self.instance(item).is_some_and(|i| i.position.is_none()),
            "instrument must be carried"
        );
        let rule = self
            .instrument_rule(item)
            .context("item is not a musical instrument")?;
        if self
            .features
            .recreation
            .as_ref()
            .is_some_and(|r| r.instruments.contains(&item))
        {
            if let Some(r) = self.features.recreation.as_mut() {
                r.instruments.remove(&item);
            }
            self.clear_recreation_if_empty();
            return Ok(RecreationReport::Toggled {
                active: false,
                volume: 0,
                morale_cap: 0,
            });
        }
        if self.ridden_animal().is_some() {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::Mounted,
            });
        }
        let speed = i32::from(self.base_speed.unwrap_or(100));
        if speed <= 25 + rule.speed_penalty {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::TooWeak,
            });
        }
        let per = i32::from(self.perception());
        let morale_cap = rule.fun + rule.fun_bonus * per;
        let volume = rule.volume.clamp(0, 255) as u8;
        self.features
            .recreation
            .get_or_insert_with(Default::default)
            .instruments
            .insert(item);
        self.hear_music(volume, morale_cap);
        Ok(RecreationReport::Toggled {
            active: true,
            volume,
            morale_cap,
        })
    }

    /// Toggle an `MP3_ON` music player on or off.
    pub fn toggle_music_player(&mut self, item: u64) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        ensure!(
            self.instance(item).is_some_and(|i| i.position.is_none()),
            "music player must be carried"
        );
        ensure!(
            self.has_item_action(item, "MP3_ON"),
            "item has no MP3_ON action"
        );
        if self
            .features
            .recreation
            .as_ref()
            .is_some_and(|r| r.players.contains(&item))
        {
            if let Some(r) = self.features.recreation.as_mut() {
                r.players.remove(&item);
            }
            self.clear_recreation_if_empty();
            return Ok(RecreationReport::Toggled {
                active: false,
                volume: 0,
                morale_cap: 0,
            });
        }
        if self.battery(item).is_some_and(|b| b.charges == 0) {
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::OutOfBattery,
            });
        }
        self.features
            .recreation
            .get_or_insert_with(Default::default)
            .players
            .insert(item);
        self.hear_music(MP3_VOLUME, MP3_MORALE_CAP);
        Ok(RecreationReport::Toggled {
            active: true,
            volume: MP3_VOLUME,
            morale_cap: MP3_MORALE_CAP,
        })
    }

    /// Advance the ongoing recreation activity by up to `moves`, consuming
    /// battery charges for `PORTABLE_GAME`, granting morale, and stopping on
    /// danger or empty battery.
    pub fn recreation_step(&mut self, moves: u32) -> Result<RecreationReport> {
        ensure!(
            self.in_wave(gates::SM_RECREATION),
            "recreation requires current rules"
        );
        let Some(start_act) = self
            .features
            .recreation
            .as_ref()
            .and_then(|r| r.activity.clone())
        else {
            bail!("no active recreation");
        };
        if self.enemy_within(DANGER_RANGE) {
            self.stop_recreation();
            return Ok(RecreationReport::Stopped {
                reason: RecreationStop::Danger,
            });
        }
        let mut remaining_budget = moves.min(start_act.remaining_moves);
        let mut minutes_done = 0_u32;
        let mut morale_gain = 0_i32;

        while remaining_budget > 0 {
            let Some(act) = self
                .features
                .recreation
                .as_ref()
                .and_then(|r| r.activity.clone())
            else {
                let reason = if self.enemy_within(DANGER_RANGE) {
                    RecreationStop::Danger
                } else {
                    RecreationStop::OutOfBattery
                };
                return Ok(RecreationReport::Stopped { reason });
            };
            if self.enemy_within(DANGER_RANGE) {
                self.stop_recreation();
                return Ok(RecreationReport::Stopped {
                    reason: RecreationStop::Danger,
                });
            }
            let minute = u64::from(MINUTE_MOVES);
            let to_boundary = (minute - (self.elapsed_moves % minute)) as u32;
            let slice = remaining_budget.min(act.remaining_moves).min(to_boundary);
            let before_min = self.elapsed_moves / minute;
            let load = self.load();
            self.advance_clock(Outcome::Waited, slice, slice, load);
            remaining_budget = remaining_budget.saturating_sub(slice);
            let crossed = (self.elapsed_moves / minute).saturating_sub(before_min) as u32;
            if crossed > 0 {
                let still_active = self.active_recreation().is_some();
                let just_finished = act.remaining_moves <= slice;
                if !still_active && !just_finished {
                    let reason = if self.enemy_within(DANGER_RANGE) {
                        RecreationStop::Danger
                    } else {
                        RecreationStop::OutOfBattery
                    };
                    return Ok(RecreationReport::Stopped { reason });
                }
                minutes_done += crossed;
                if matches!(
                    act.kind,
                    RecreationKind::PlayGame | RecreationKind::PortableGame
                ) {
                    morale_gain += 2 * i32::from(crossed as u16);
                }
            }
            if act.remaining_moves <= slice {
                break;
            }
        }
        let finished = self.active_recreation().is_none();
        Ok(RecreationReport::Advanced {
            kind: start_act.kind,
            minutes: minutes_done,
            morale_gain,
            finished,
        })
    }

    fn spend_battery_charge(&mut self, item: u64, count: u32) -> bool {
        let Some(current) = self.battery(item).map(|b| b.charges) else {
            return false;
        };
        if current < count {
            return false;
        }
        self.change_battery(item, count, false).is_ok()
    }

    fn tick_music_sources(&mut self, crossed_minute: bool) {
        let instruments = self.active_instruments();
        for id in instruments {
            if !self.instance(id).is_some_and(|i| i.position.is_none()) {
                if let Some(r) = self.features.recreation.as_mut() {
                    r.instruments.remove(&id);
                }
                continue;
            }
            let Some(rule) = self.instrument_rule(id) else {
                if let Some(r) = self.features.recreation.as_mut() {
                    r.instruments.remove(&id);
                }
                continue;
            };
            let per = i32::from(self.perception());
            let morale_cap = rule.fun + rule.fun_bonus * per;
            let volume = rule.volume.clamp(0, 255) as u8;
            self.hear_music(volume, morale_cap);
        }
        let players = self.active_music_players();
        for id in players {
            if !self.instance(id).is_some_and(|i| i.position.is_none()) {
                if let Some(r) = self.features.recreation.as_mut() {
                    r.players.remove(&id);
                }
                continue;
            }
            if crossed_minute && self.battery(id).is_some() && !self.spend_battery_charge(id, 1) {
                if let Some(r) = self.features.recreation.as_mut() {
                    r.players.remove(&id);
                }
                continue;
            }
            self.hear_music(MP3_VOLUME, MP3_MORALE_CAP);
        }
    }

    fn tick_recreation_tail(&mut self, slice: u32) {
        let Some(act) = self
            .features
            .recreation
            .as_ref()
            .and_then(|r| r.activity.clone())
        else {
            return;
        };
        if self.enemy_within(DANGER_RANGE) {
            self.stop_recreation();
            return;
        }
        let step = slice.min(act.remaining_moves);
        let remaining = act.remaining_moves - step;
        if remaining == 0 {
            self.stop_recreation();
        } else if let Some(rec) = self.features.recreation.as_mut() {
            rec.activity = Some(Activity {
                kind: act.kind,
                item: act.item,
                remaining_moves: remaining,
                spent_moves: act.spent_moves + step,
            });
        }
    }

    fn tick_recreation_minute(&mut self, slice: u32) {
        let Some(act) = self
            .features
            .recreation
            .as_ref()
            .and_then(|r| r.activity.clone())
        else {
            return;
        };
        if self.enemy_within(DANGER_RANGE) {
            self.stop_recreation();
            return;
        }
        let step = slice.min(act.remaining_moves);
        if act.kind == RecreationKind::PortableGame {
            if let Some(id) = act.item {
                if !self.spend_battery_charge(id, 1) {
                    self.stop_recreation();
                    return;
                }
            }
        }
        if matches!(
            act.kind,
            RecreationKind::PlayGame | RecreationKind::PortableGame
        ) {
            let _ = self.add_morale(&MoraleGain {
                kind: "morale_game",
                subject: MoraleSubject::None,
                bonus: 2,
                max: GAME_MORALE_MAX,
                lasts: GAME_MORALE_LASTS,
                fades: GAME_MORALE_FADES,
                capped: true,
            });
        }
        let remaining = act.remaining_moves - step;
        if remaining == 0 {
            self.stop_recreation();
        } else if let Some(rec) = self.features.recreation.as_mut() {
            rec.activity = Some(Activity {
                kind: act.kind,
                item: act.item,
                remaining_moves: remaining,
                spent_moves: act.spent_moves + step,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Action, Calendar, Cell, Map, Wave};

    fn room() -> World<'static> {
        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 5, 5, vec![floor; 25]);
        let mut w = World::new(map, Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.seed_combat(42);
        w.set_survivor(crate::Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_training(&crate::character::CharacterProfile::valley(
            crate::Survivor::new(data),
            0,
        ))
        .unwrap();
        w.enable_mutations(&[]).unwrap();
        w
    }

    fn find(action: &str) -> crate::Item {
        let data = data();
        data.item_ids()
            .find_map(|id| {
                let def = data.item_definition(id)?;
                def.uses
                    .values()
                    .any(|u| u.action == action)
                    .then(|| data.item_kind(id))
                    .flatten()
            })
            .unwrap()
    }

    fn game_morale(w: &World<'_>) -> i32 {
        w.training.as_ref().map_or(0, |t| {
            t.morale_sources()
                .into_iter()
                .filter(|s| s.kind == "morale_game")
                .map(|s| s.points)
                .sum()
        })
    }

    fn music_morale(w: &World<'_>) -> i32 {
        w.training.as_ref().map_or(0, |t| {
            t.morale_sources()
                .into_iter()
                .filter(|s| s.kind == "morale_music")
                .map(|s| s.points)
                .sum()
        })
    }

    /// Chunked `advance_clock` must match repeated 1-minute steps identically,
    /// and a dropped `MP3_ON` player must stop playing on the next tick.
    #[test]
    fn chunked_advance_matches_one_minute_steps_and_dropped_player_stops() {
        let mut chunked = room();
        let mut stepped = room();
        let kind = find("PLAY_GAME");
        let a = chunked.give_starting_item(kind).unwrap();
        let b = stepped.give_starting_item(kind).unwrap();
        chunked.start_play_game(Some(a)).unwrap();
        stepped.start_play_game(Some(b)).unwrap();

        let load = chunked.load();
        chunked.advance_clock(Outcome::Waited, 5 * MINUTE_MOVES, 5 * MINUTE_MOVES, load);
        for _ in 0..5 {
            let load = stepped.load();
            stepped.advance_clock(Outcome::Waited, MINUTE_MOVES, MINUTE_MOVES, load);
        }
        assert_eq!(chunked.active_recreation(), stepped.active_recreation());
        assert_eq!(game_morale(&chunked), game_morale(&stepped));
        assert_eq!(game_morale(&chunked), 10);

        // Toggle an MP3 player on, verify elapsed_moves stays at 0 on toggle,
        // drop it, and verify tick_music_sources removes it.
        let mut w = room();
        let mp3 = w.give_starting_item(find("MP3_ON")).unwrap();
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(
            w.toggle_music_player(mp3).unwrap(),
            RecreationReport::Toggled {
                active: true,
                volume: MP3_VOLUME,
                morale_cap: MP3_MORALE_CAP,
            }
        );
        assert_eq!(w.elapsed_moves(), 0);
        assert_eq!(w.active_music_players(), vec![mp3]);
        let at = w.player();
        w.apply(Action::Drop {
            id: mp3,
            count: 1,
            position: at,
        });
        let load = w.load();
        w.advance_clock(Outcome::Waited, MINUTE_MOVES, MINUTE_MOVES, load);
        assert!(w.active_music_players().is_empty());
    }

    /// Vehicle stereos call the shared `hear_music(0, STEREO_MORALE_CAP)` and
    /// cap `morale_music` at 30.
    #[test]
    fn stereo_hear_music_caps_morale_at_30() {
        let mut w = room();
        let load = w.load();
        w.advance_clock(Outcome::Waited, MOVES_PER_TURN, MOVES_PER_TURN, load);
        for _ in 0..40 {
            w.hear_music(0, STEREO_MORALE_CAP);
        }
        assert_eq!(music_morale(&w), STEREO_MORALE_CAP);
    }

    /// `PORTABLE_GAME` refuses illiterate survivors and low-battery devices.
    #[test]
    fn portable_game_refuses_illiterate_and_low_battery() {
        let mut low = room();
        let kind = find("PORTABLE_GAME");
        let id = low.give_starting_item(kind).unwrap();
        assert_eq!(
            low.start_portable_game(id).unwrap(),
            RecreationReport::Stopped {
                reason: RecreationStop::OutOfBattery,
            }
        );

        let data = data();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut ill = World::new(
            Map::from_cells(data, 5, 5, vec![floor; 25]),
            Point { x: 2, y: 2 },
        )
        .unwrap();
        ill.enable_wave(Wave::CURRENT).unwrap();
        ill.set_survivor(crate::Survivor::new(data)).unwrap();
        ill.enable_injuries().unwrap();
        ill.enable_needs().unwrap();
        ill.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        ill.enable_mutations(&["ILLITERATE"]).unwrap();
        let id = ill.give_starting_item(kind).unwrap();
        assert_eq!(
            ill.start_portable_game(id).unwrap(),
            RecreationReport::Stopped {
                reason: RecreationStop::Illiterate,
            }
        );
    }
}
