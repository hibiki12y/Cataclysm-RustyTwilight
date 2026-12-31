//! Events that wait for their moment, as BN's timed_event_manager keeps them.
//!
//! An action only puts an event on the list. The clock then plays every second
//! that passes, so one long wait and many short ones have the same result.
//! Each event brings its own random number, and what a second does depends on
//! that number and the second alone. A save therefore needs nothing but the
//! list, and an event is neither lost nor played twice.
//!
//! To add a kind, give it a [`TimedEventKind`], what it needs in
//! [`World::schedule_event`], its work in `turn_event` or `end_event`, and the
//! moments that a long wait may not skip in `until_timed_event`.

pub(super) mod robots;
pub(super) mod temple;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{World, MOVES_PER_TURN};
use crate::{random::Random, Cell, Point};

/// The rule wave that brought timed events.
const WAVE: u16 = 2;

const SECOND: u64 = MOVES_PER_TURN as u64;

/// Far more than play can start, but a bound for a damaged save.
const MAX_EVENTS: usize = 256;

/// No event of BN waits longer than half an hour. A day leaves room.
const MAX_SECONDS: u32 = 86_400;

const SEED: u64 = 0x7469_6d65_645f_6576;

/// What happens. BN writes how long it takes where it starts the event.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimedEventKind {
    /// The police look for the survivor. Until the time is over, an eyebot can
    /// find them under the open sky. BN takes 30 minutes and adds none while
    /// one is queued.
    Wanted,
    /// A police robot comes to the place that was reported. BN takes 15 to 30
    /// seconds.
    RobotAttack,
    /// A third of the root walls on the map withers. BN takes 10 minutes.
    RootsDie,
    /// The sky goes dark and lights up again. BN takes 5 minutes.
    Dim,
    /// The sky is as bright as day. BN takes 3 minutes.
    ArtifactLight,
    /// Converts `t_grate` squares on the active map to `t_stairs_down` (BN 10s).
    TempleOpen,
    /// Expands temple water across `t_rock_floor` / `t_water_sh` (BN 2–3s loop).
    TempleFlood,
    /// Spawns a temple monster near the survivor (BN 3s).
    TempleSpawn,
    /// Spawns dark wyrms near every `t_orifice` below ground (BN 30–60s).
    SpawnWyrms,
    /// The horrors come out of the fault of a mine (BN 10s or 30s).
    Amigara,
}

/// One event that has not ended yet. Times are seconds of play.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimedEvent {
    pub kind: TimedEventKind,
    pub since: u64,
    /// The second in which it takes effect or is over.
    pub until: u64,
    /// Where the survivor was when it began.
    pub zone: String,
    pub square: Point,
    roll: u64,
}

/// What an event let the survivor notice.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimedEventNotice {
    /// An eyebot came down in view.
    Eyebot,
    /// A triffid heart died in view and its roots began to crumble (`#485`).
    RootsCrumble,
}

/// The last notice and its second of play. A front end tells whether it
/// belongs to the last action.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimedEventReport {
    pub notice: TimedEventNotice,
    pub second: u64,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TimedEvents {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    queue: Vec<TimedEvent>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    report: Option<TimedEventReport>,
    /// The moves at which an alarm last went off, for the news of that
    /// action only.
    #[serde(skip)]
    alarm: Option<u64>,
}

impl TimedEvents {
    /// Such a list stays out of the snapshot, as in every earlier release.
    pub(super) fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.report.is_none()
    }

    fn find(&self, kind: TimedEventKind) -> Option<&TimedEvent> {
        self.queue.iter().find(|event| event.kind == kind)
    }
}

impl TimedEvent {
    /// The random numbers of one second.
    fn stream(&self, second: u64) -> Random {
        Random(self.roll ^ second)
    }

    /// How much of the light is left. BN's formula is for its first length of
    /// 50 turns: dark after half the time and light again at the end.
    fn dimmed(&self, moves: u64) -> f32 {
        let half = (self.until - self.since) as f32 * SECOND as f32 / 2.;
        let left = (self.until * SECOND).saturating_sub(moves) as f32;
        ((left - half).abs() / half).min(1.)
    }
}

impl World<'_> {
    /// Let an event of `kind` begin at the survivor's square and end or take
    /// effect after `seconds`. A world that could not play it refuses it now,
    /// so that nothing goes missing later.
    pub fn schedule_event(&mut self, kind: TimedEventKind, seconds: u32) -> Result<()> {
        use TimedEventKind::{
            ArtifactLight, Dim, RobotAttack, RootsDie, SpawnWyrms, TempleFlood, TempleOpen,
            TempleSpawn, Wanted,
        };
        ensure!(self.in_wave(WAVE), "timed events need the rules of a wave");
        ensure!(self.hp > 0, "the survivor is dead");
        ensure!(
            (1..=MAX_SECONDS).contains(&seconds),
            "invalid time for an event"
        );
        ensure!(
            self.timed_events.queue.len() < MAX_EVENTS,
            "too many timed events"
        );
        match kind {
            Wanted | RobotAttack => ensure!(
                self.lifecycle.is_some(),
                "robots need a population that is saved"
            ),
            RootsDie => ensure!(
                self.settlement_enabled(),
                "withered roots need a site that is saved"
            ),
            TempleOpen | TempleFlood => ensure!(
                self.in_wave(super::gates::W_TEMPLE) && self.settlement_enabled(),
                "temple terrain events need wave {} and a site",
                super::gates::W_TEMPLE
            ),
            TempleSpawn | SpawnWyrms => ensure!(
                self.in_wave(super::gates::W_TEMPLE) && self.lifecycle.is_some(),
                "temple spawns need wave {} and a population",
                super::gates::W_TEMPLE
            ),
            Dim | ArtifactLight => {}
            TimedEventKind::Amigara => ensure!(
                self.in_wave(super::gates::W_CONSOLE_ACTIONS) && self.lifecycle.is_some(),
                "horrors need their rules and a population"
            ),
        }
        let since = self.elapsed_moves / SECOND;
        // Two events of the same moment must not share their fate.
        let turn = self.elapsed_moves ^ (self.timed_events.queue.len() as u64) << 48;
        let event = TimedEvent {
            kind,
            since,
            until: since + u64::from(seconds),
            zone: self.active_zone().to_owned(),
            square: self.player,
            roll: Random(self.combat.0 ^ SEED ^ turn).next(),
        };
        self.timed_events.queue.push(event);
        self.observe();
        Ok(())
    }

    /// The last event reports another square than the survivor's, such as the
    /// place of an alarm. `square` must be on the active map.
    pub(in crate::world) fn place_last_event(&mut self, square: Point) {
        if let Some(event) = self.timed_events.queue.last_mut() {
            event.square = square;
        }
    }

    /// An alarm goes off now.
    pub(in crate::world) fn note_alarm(&mut self) {
        self.timed_events.alarm = Some(self.elapsed_moves);
    }

    /// Whether an alarm went off in the action that began at `start` moves.
    pub fn alarm_sounded_since(&self, start: u64) -> bool {
        self.timed_events.alarm.is_some_and(|at| at >= start)
    }

    /// Every event that has not ended yet, oldest first.
    pub fn timed_events(&self) -> &[TimedEvent] {
        &self.timed_events.queue
    }

    /// BN asks this before it adds an event that may exist only once.
    pub fn event_queued(&self, kind: TimedEventKind) -> bool {
        self.timed_events.find(kind).is_some()
    }

    /// The last event that the survivor noticed.
    pub fn timed_event_report(&self) -> Option<TimedEventReport> {
        self.timed_events.report
    }

    /// Change the light of the sky, clouds included. The caller knows that the
    /// survivor is not below ground.
    pub(super) fn event_light(&self, light: f32) -> f32 {
        let events = &self.timed_events;
        if events.find(TimedEventKind::ArtifactLight).is_some() {
            // BN's default daylight, even while the sky is dimmed.
            return light.max(100.);
        }
        events
            .find(TimedEventKind::Dim)
            .map_or(light, |event| light * event.dimmed(self.elapsed_moves))
    }

    /// Stop a wait in the second in which an event changes the world.
    pub(super) fn until_timed_event(&self, moves: u32) -> u32 {
        let now = self.elapsed_moves;
        let end = (now + u64::from(moves)).div_ceil(SECOND);
        let seconds = now / SECOND + 1..end;
        self.timed_events
            .queue
            .iter()
            .filter_map(|event| match event.kind {
                TimedEventKind::Dim => Some(seconds.start),
                TimedEventKind::Wanted => seconds
                    .clone()
                    .take_while(|&second| second <= event.until)
                    .find(|&second| second == event.until || self.eyebot_searches(event, second)),
                TimedEventKind::RobotAttack
                | TimedEventKind::RootsDie
                | TimedEventKind::ArtifactLight
                | TimedEventKind::TempleOpen
                | TimedEventKind::TempleFlood
                | TimedEventKind::TempleSpawn
                | TimedEventKind::SpawnWyrms
                | TimedEventKind::Amigara => Some(event.until),
            })
            .filter(|second| seconds.contains(second))
            .min()
            .map_or(moves, |second| (second * SECOND - now) as u32)
    }

    /// Play every whole second after `start`.
    pub(super) fn advance_timed_events(&mut self, start: u64) {
        for second in start / SECOND + 1..=self.elapsed_moves / SECOND {
            if self.timed_events.queue.is_empty() || self.hp == 0 {
                return;
            }
            // An event stays on the list while it works, because the list
            // also decides about the light.
            let mut i = 0;
            while let Some(event) = self.timed_events.queue.get(i).cloned() {
                let over = self.turn_event(&event, second) || event.until <= second;
                if over {
                    self.end_event(&event);
                    self.timed_events.queue.remove(i);
                } else {
                    i += 1;
                }
            }
        }
    }

    /// Settle and remove timed events whose deadline has passed after a debug
    /// clock jump so the next checkpoint stays reloadable (`#446`).
    pub(super) fn settle_timed_events(&mut self) {
        if self.hp == 0 || self.timed_events.queue.is_empty() {
            return;
        }
        let now = self.elapsed_moves / SECOND;
        let mut i = 0;
        while let Some(event) = self.timed_events.queue.get(i).cloned() {
            if event.until <= now {
                self.timed_events.queue.remove(i);
                self.end_event(&event);
            } else {
                i += 1;
            }
        }
    }

    /// The work of every second, the last one included. BN calls it per_turn.
    /// Return true if the event is over before its time.
    fn turn_event(&mut self, event: &TimedEvent, second: u64) -> bool {
        // One eyebot is enough.
        event.kind == TimedEventKind::Wanted
            && self.eyebot_searches(event, second)
            && self.send_eyebot(event, second)
    }

    /// The work of the last second. BN calls it actualize.
    fn end_event(&mut self, event: &TimedEvent) {
        match event.kind {
            TimedEventKind::RobotAttack => self.send_police_robot(event),
            TimedEventKind::RootsDie => self.wither_roots(event),
            TimedEventKind::TempleOpen => self.open_temple(),
            TimedEventKind::TempleFlood => self.flood_temple(event),
            TimedEventKind::TempleSpawn => self.spawn_temple_monster(event),
            TimedEventKind::SpawnWyrms => self.spawn_dark_wyrms(event),
            TimedEventKind::Amigara => self.call_amigara_horrors(event.stream(event.until)),
            TimedEventKind::Wanted | TimedEventKind::Dim | TimedEventKind::ArtifactLight => {}
        }
    }

    /// Record a front-end notice for the current elapsed second when
    /// `second >= 1` so `restore_timed_events` keeps accepting the snapshot.
    pub(in crate::world) fn set_timed_event_notice(&mut self, notice: TimedEventNotice) {
        let second = self.elapsed_moves / SECOND;
        if second >= 1 {
            self.timed_events.report = Some(TimedEventReport { notice, second });
        }
    }

    /// Like BN, look only at the map where the survivor is now. The roots of a
    /// grove that they have left stay.
    fn wither_roots(&mut self, event: &TimedEvent) {
        if self.in_wave(super::gates::W_TRIFFID_HEART_NOTICE) {
            self.happened(crate::Happening::DestroysTriffidGrove);
        }
        let Some(brush) = self.map.catalog().terrain("t_underbrush") else {
            return;
        };
        let mut rng = event.stream(event.until);
        for p in self.squares() {
            let Some(cell) = self.map.at(p).filter(|c| c.terrain.id == "t_root_wall") else {
                continue;
            };
            if rng.below(3) == 0 {
                self.edit_site(
                    p,
                    Cell {
                        terrain: brush,
                        ..cell
                    },
                );
            }
        }
    }

    /// Every square of the active map, row by row.
    fn squares(&self) -> impl Iterator<Item = Point> {
        let (width, height) = (self.map.width(), self.map.height());
        (0..height).flat_map(move |y| (0..width).map(move |x| Point { x, y }))
    }

    pub(super) fn restore_timed_events(&mut self, saved: &TimedEvents) -> Result<()> {
        ensure!(
            saved.is_empty() || self.in_wave(WAVE),
            "timed events without their rules"
        );
        let now = self.elapsed_moves / SECOND;
        ensure!(
            saved.queue.len() <= MAX_EVENTS
                && saved.report.map_or(true, |r| (1..=now).contains(&r.second)),
            "invalid timed events"
        );
        for event in &saved.queue {
            let length = event.until.checked_sub(event.since);
            ensure!(
                event.since <= now
                    // The clock of events stops with the survivor.
                    && (event.until > now || self.hp == 0)
                    && length.is_some_and(|n| (1..=u64::from(MAX_SECONDS)).contains(&n))
                    && self
                        .zone_map(&event.zone)
                        .is_some_and(|map| map.at(event.square).is_some()),
                "invalid time or place of an event"
            );
            let playable = match event.kind {
                TimedEventKind::Wanted | TimedEventKind::RobotAttack => self.lifecycle.is_some(),
                TimedEventKind::RootsDie => self.settlement_enabled(),
                TimedEventKind::TempleOpen | TimedEventKind::TempleFlood => {
                    self.in_wave(super::gates::W_TEMPLE) && self.settlement_enabled()
                }
                TimedEventKind::TempleSpawn | TimedEventKind::SpawnWyrms => {
                    self.in_wave(super::gates::W_TEMPLE) && self.lifecycle.is_some()
                }
                TimedEventKind::Dim | TimedEventKind::ArtifactLight => true,
                TimedEventKind::Amigara => {
                    self.in_wave(super::gates::W_CONSOLE_ACTIONS) && self.lifecycle.is_some()
                }
            };
            ensure!(playable, "an event that this world cannot play");
        }
        self.timed_events = saved.clone();
        Ok(())
    }
}
