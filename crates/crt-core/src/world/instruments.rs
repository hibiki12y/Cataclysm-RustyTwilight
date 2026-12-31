//! Watch, thermometer and alarm clock rules (`ui-clock-alarm`, BN
//! `Character::has_watch`, `Character::has_alarm_clock`, and
//! `src/handle_action.cpp` sleep alarm menu).
//!
//! Gated strictly on `gates::UI_CLOCK_ALARM`: earlier-wave saves continue to
//! display the exact clock and numeric temperature and reject tampered
//! `alarm_at` values.

use anyhow::{ensure, Context, Result};

use super::World;
use crate::{gates, ClockReading, Wake, MOVES_PER_TURN};

/// BN plays the ring of an alarm clock at this volume.
const ALARM_VOLUME: u8 = 70;
const HOUR_MOVES: u64 = 3_600 * MOVES_PER_TURN as u64;
const SNOOZE_MOVES: u64 = HOUR_MOVES / 6;
const MAX_ALARM_HOURS: u8 = 24;

impl World<'_> {
    fn has_carried_item_flag(&self, flag: &str) -> bool {
        self.instances().any(|it| {
            it.position.is_none()
                && self
                    .item_definition(it.kind)
                    .is_some_and(|def| def.flags.contains(flag))
        })
    }

    /// True if the survivor carries a `WATCH` item or has a watch bionic.
    pub fn has_watch(&self) -> bool {
        self.has_carried_item_flag("WATCH")
            || self.has_bionic("bio_watch")
            || self.has_bionic("bio_smart_watch")
    }

    /// True if the survivor carries a `THERMOMETER` item.
    pub fn has_thermometer(&self) -> bool {
        self.has_carried_item_flag("THERMOMETER")
    }

    /// True if the survivor carries an `ALARMCLOCK` item or has an internal
    /// alarm bionic.
    pub fn has_alarm_clock(&self) -> bool {
        self.has_carried_item_flag("ALARMCLOCK") || self.has_internal_alarm_clock()
    }

    /// True if the survivor has an internal alarm that wakes them even while
    /// deaf (BN `INTERNAL_ALARMCLOCK`).
    pub fn has_internal_alarm_clock(&self) -> bool {
        self.has_bionic("bio_smart_watch")
    }

    /// Whether the UI should display exact `HH:MM` time. Always `true` on
    /// waves before `gates::UI_CLOCK_ALARM`.
    pub fn shows_exact_time(&self) -> bool {
        !self.in_wave(gates::UI_CLOCK_ALARM) || self.has_watch()
    }

    /// Whether the UI should display exact numeric temperature. Always `true`
    /// on waves before `gates::UI_CLOCK_ALARM`.
    pub fn shows_temperature(&self) -> bool {
        !self.in_wave(gates::UI_CLOCK_ALARM) || self.has_thermometer()
    }

    /// Approximate time-of-day label shown when the survivor has no watch.
    pub fn approx_time_label(reading: ClockReading, ko: bool) -> &'static str {
        if reading.is_dawn {
            if ko {
                "새벽"
            } else {
                "Dawn"
            }
        } else if reading.is_dusk {
            if ko {
                "해질녘"
            } else {
                "Dusk"
            }
        } else if reading.is_night {
            if ko {
                "밤"
            } else {
                "Night"
            }
        } else if reading.hour < 11 {
            if ko {
                "아침"
            } else {
                "Morning"
            }
        } else if reading.hour < 14 {
            if ko {
                "한낮"
            } else {
                "Midday"
            }
        } else if reading.hour < 18 {
            if ko {
                "오후"
            } else {
                "Afternoon"
            }
        } else if ko {
            "저녁"
        } else {
            "Evening"
        }
    }

    /// Scheduled alarm timestamp in absolute `elapsed_moves`, if any.
    pub fn alarm_at(&self) -> Option<u64> {
        self.needs.as_ref()?.alarm_at
    }

    /// Schedule an alarm to ring `in_hours` (1..=24) from now.
    pub fn set_alarm(&mut self, in_hours: u8) -> Result<u64> {
        ensure!(
            (1..=MAX_ALARM_HOURS).contains(&in_hours),
            "alarm hours must be between 1 and {MAX_ALARM_HOURS}"
        );
        self.set_alarm_in(u64::from(in_hours) * HOUR_MOVES)
    }

    /// The BN wait menu also offers half an hour and the next daylight,
    /// noon, night and midnight. All of them are at most one day away.
    pub fn set_alarm_in(&mut self, moves: u64) -> Result<u64> {
        ensure!(
            self.in_wave(gates::UI_CLOCK_ALARM),
            "alarm clock rules are not active in this world"
        );
        ensure!(self.has_alarm_clock(), "no alarm clock carried");
        ensure!(
            (1..=u64::from(MAX_ALARM_HOURS) * HOUR_MOVES).contains(&moves),
            "alarm must be within the next day"
        );
        let at = self
            .elapsed_moves
            .checked_add(moves)
            .context("alarm time overflow")?;
        let needs = self.needs.as_mut().context("alarm requires needs")?;
        needs.alarm_at = Some(at);
        Ok(at)
    }

    /// Cancel any scheduled alarm.
    pub fn clear_alarm(&mut self) {
        if let Some(needs) = &mut self.needs {
            needs.alarm_at = None;
            needs.slept_through = false;
        }
    }

    /// True if a scheduled alarm is currently due and audible to the survivor
    /// (deaf survivors only hear internal alarms).
    pub fn alarm_rings(&self) -> bool {
        self.alarm_at().is_some_and(|at| self.elapsed_moves >= at)
            && (!self.is_deaf() || self.has_internal_alarm_clock())
    }

    /// Consume a due alarm and return whether it woke the survivor.
    pub fn check_alarm(&mut self) -> bool {
        let Some(at) = self.alarm_at() else {
            return false;
        };
        if self.elapsed_moves < at {
            return false;
        }
        self.clear_alarm();
        !self.is_deaf() || self.has_internal_alarm_clock()
    }

    /// Ring a due alarm (BN `effect_alarm_clock`). It wakes a sleeper. An
    /// awake survivor hears it only while the clock is still carried. A ring
    /// that is not internal also makes noise. A deaf survivor sleeps on.
    pub(in crate::world) fn tick_alarm(&mut self) {
        if !self.alarm_at().is_some_and(|at| self.elapsed_moves >= at) {
            return;
        }
        let asleep = self.needs().is_some_and(|n| n.sleeping);
        let in_bed = self.in_sleep_state();
        // BN snoozes for ten minutes when the sleeper did not wake.
        if asleep && self.is_deaf() && !self.has_internal_alarm_clock() {
            let needs = self.needs.as_mut().expect("an alarm needs needs");
            needs.alarm_at = needs.alarm_at.map(|at| at + SNOOZE_MOVES);
            needs.slept_through = true;
            self.noise(self.player, ALARM_VOLUME, self.elapsed_moves);
            return;
        }
        if !self.check_alarm() || !in_bed && !self.has_alarm_clock() {
            return;
        }
        if !self.has_internal_alarm_clock() {
            self.noise(self.player, ALARM_VOLUME, self.elapsed_moves);
        }
        let needs = self.needs.as_mut().expect("an alarm needs needs");
        needs.live.rang = Some(asleep);
        if !in_bed {
            return;
        }
        if self.sleep_rules() {
            self.wake(Wake::Alarm);
        } else {
            let needs = self.needs.as_mut().expect("needs");
            needs.sleeping = false;
            needs.live.woken = true;
        }
    }

    /// BN removes the alarm of a survivor who wakes before it.
    pub(in crate::world) fn drop_alarm_on_waking(&mut self) {
        if self.alarm_at().is_some() {
            let slept = self.needs.as_ref().is_some_and(|n| n.slept_through);
            self.clear_alarm();
            if let Some(needs) = &mut self.needs {
                needs.live.slept_through = slept;
                needs.live.early = !slept;
            }
        }
    }

    /// Moves until the alarm is due, so that time stops there.
    pub fn until_alarm(&self) -> Option<u64> {
        self.alarm_at()
            .and_then(|at| at.checked_sub(self.elapsed_moves))
            .filter(|&moves| moves > 0)
    }

    /// An alarm rang and the report has not been taken yet. It ends a wait.
    pub fn alarm_rang(&self) -> bool {
        self.needs().is_some_and(|n| n.live.rang.is_some())
    }

    pub(in crate::world) fn alarm_snapshot(&self) -> Option<u64> {
        self.in_wave(gates::UI_CLOCK_ALARM)
            .then(|| self.alarm_at())
            .flatten()
    }

    /// A BN import starts at zero moves. The initial deadline stays fixed
    /// even when the survivor later cancels or replaces the live alarm.
    pub(in crate::world) fn imported_alarm_at(&self) -> Option<u64> {
        let seconds = self.imported_effects?.alarm_seconds?;
        Some(u64::from(seconds) * u64::from(MOVES_PER_TURN))
    }

    pub(in crate::world) fn restore_alarm(&mut self, saved: Option<u64>) -> Result<()> {
        let Some(at) = saved else {
            ensure!(
                self.needs.as_ref().map_or(true, |n| !n.slept_through),
                "slept_through requires a scheduled alarm"
            );
            self.clear_alarm();
            return Ok(());
        };
        ensure!(
            self.in_wave(gates::UI_CLOCK_ALARM),
            "alarm clock state requires wave rules"
        );
        let max_future = u64::from(MAX_ALARM_HOURS) * HOUR_MOVES;
        // BN can add a sleep alarm to an existing one. Only the original
        // deadline can exceed the one-day limit on a new CRT alarm.
        ensure!(
            at <= self.elapsed_moves.saturating_add(max_future)
                || self.imported_alarm_at() == Some(at),
            "invalid alarm timestamp"
        );
        let needs = self.needs.as_mut().context("alarm requires needs")?;
        needs.alarm_at = Some(at);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
