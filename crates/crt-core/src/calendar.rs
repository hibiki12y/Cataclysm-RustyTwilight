//! BN's base world clock. The only running counter is the world's elapsed
//! movement points. Reading the calendar never consumes a partial turn.

use anyhow::{ensure, Result};
use serde::Serialize;

use crate::MOVES_PER_TURN;

const SECOND: u64 = MOVES_PER_TURN as u64;
const HOUR: u64 = 3_600;
const DAY: u64 = 24 * HOUR;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

/// Year and day within the season start at one, as on BN's clock.
/// Both ends of dawn and dusk are inclusive, so two flags can be true.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ClockReading {
    /// Complete days since the start of the first spring, including days before play.
    pub days: u64,
    pub year: u64,
    pub season: Season,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Minutes since local midnight.
    pub sunrise_minutes: u16,
    pub sunset_minutes: u16,
    pub is_day: bool,
    pub is_night: bool,
    pub is_dawn: bool,
    pub is_dusk: bool,
    /// New moon is zero, full moon four. The phase changes at noon.
    pub moon_phase: u8,
    /// Ambient light for vision, including moonlight.
    pub light: f32,
    /// Solar power uses only the sunlight component.
    pub solar_light: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Calendar {
    start_seconds: u64,
    season_days: u8,
    /// ETERNAL_SEASON keeps the initial season, 0 for spring to 3 for winter.
    #[serde(skip_serializing_if = "Option::is_none")]
    eternal: Option<u8>,
    #[serde(skip_serializing_if = "SunHours::is_default")]
    sun: SunHours,
}

/// The hours of sunrise and sunset on the first day of each season, from
/// spring to winter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct SunHours {
    pub rise: [u8; 4],
    pub set: [u8; 4],
}

impl Default for SunHours {
    fn default() -> Self {
        // The SUNRISE and SUNSET options in src/options.cpp.
        Self {
            rise: [6, 5, 6, 7],
            set: [19, 21, 19, 17],
        }
    }
}

impl SunHours {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Default for Calendar {
    fn default() -> Self {
        // INITIAL_DAY, SPAWN_DELAY, INITIAL_TIME and SEASON_LENGTH in src/options.cpp.
        Self {
            start_seconds: 15 * DAY + 8 * HOUR,
            season_days: 30,
            eternal: None,
            sun: SunHours::default(),
        }
    }
}

impl Calendar {
    pub(crate) fn from_bn_turn(turn: u32) -> Self {
        Self {
            start_seconds: u64::from(turn),
            season_days: 30,
            eternal: None,
            sun: SunHours::default(),
        }
    }

    /// The season length and the frozen season of an imported world.
    pub(crate) fn with_world(self, season_days: u8, eternal: Option<u8>) -> Self {
        Self {
            season_days,
            eternal: eternal.filter(|season| *season < 4),
            ..self
        }
    }

    /// The hours of the sun that a new world set.
    pub(crate) fn with_sun(self, sun: SunHours) -> Self {
        Self { sun, ..self }
    }

    /// Where the year stands, from zero at the start of spring. A frozen
    /// season stays at the middle of its quarter, as in BN's weather.
    pub fn year_fraction(self, days: f64) -> f64 {
        match self.eternal {
            Some(season) => 0.25 * f64::from(season) + 0.125,
            None => (days / (4. * f64::from(self.season_days))).fract(),
        }
    }
    /// Use the zero-based start day after applying the scenario and spawn delay.
    pub fn new(start_day: u16, start_hour: u8, season_days: u8) -> Result<Self> {
        ensure!(start_hour < 24, "invalid starting hour");
        ensure!((14..=127).contains(&season_days), "invalid season length");
        Ok(Self {
            start_seconds: u64::from(start_day) * DAY + u64::from(start_hour) * HOUR,
            season_days,
            eternal: None,
            sun: SunHours::default(),
        })
    }

    /// Growth scaling uses the selected season length relative to 14 days.
    pub fn season_days(self) -> u8 {
        self.season_days
    }

    /// The day of the year from zero, if the season never changes. BN names no
    /// season then.
    pub fn eternal_day(self, moves: u64) -> Option<u64> {
        self.eternal?;
        Some(self.at(moves).days % (4 * u64::from(self.season_days)))
    }

    pub(crate) fn seconds(self, moves: u64) -> u64 {
        self.start_seconds + moves / SECOND
    }

    /// Count boundaries in (from, to], aligned with BN turn zero, in constant time.
    pub fn ticks_between(self, from: u64, to: u64, period_seconds: u64) -> u64 {
        if period_seconds == 0 || to <= from {
            return 0;
        }
        self.seconds(to) / period_seconds - self.seconds(from) / period_seconds
    }

    /// Absolute elapsed moves of the next boundary strictly after `moves`.
    /// Zero periods and boundaries beyond the movement counter have no next tick.
    pub fn next_tick(self, moves: u64, period_seconds: u64) -> Option<u64> {
        let next = self.seconds(moves).checked_div(period_seconds)? + 1;
        (next.checked_mul(period_seconds)? - self.start_seconds).checked_mul(SECOND)
    }

    /// Derive time, season and both BN sunlight readings from the same instant.
    pub fn at(self, moves: u64) -> ClockReading {
        let seconds = self.seconds(moves);
        let now = seconds % DAY;
        let days = seconds / DAY;
        let length = u64::from(self.season_days);
        let index = self
            .eternal
            .map_or((days / length % 4) as usize, usize::from);
        let season = [
            Season::Spring,
            Season::Summer,
            Season::Autumn,
            Season::Winter,
        ][index];
        let progress = (days % length) as f64 / length as f64;
        // Mirror calc_sun_event's double interpolation and truncation to minutes.
        // Rounding or simplifying to an integer slope changes some dates by a minute.
        let event = |hours: [u8; 4]| {
            let hours = hours.map(f64::from);
            let time = hours[index] * (1.0 - progress) + hours[(index + 1) % 4] * progress;
            (time * 60.0) as u16
        };
        let sunrise_minutes = event(self.sun.rise);
        let sunset_minutes = event(self.sun.set);
        let sunrise = u64::from(sunrise_minutes) * 60;
        let sunset = u64::from(sunset_minutes) * 60;
        let is_day = (sunrise + HOUR..=sunset).contains(&now);
        let is_night = now <= sunrise || now >= sunset + HOUR;
        let is_dawn = (sunrise..=sunrise + HOUR).contains(&now);
        let is_dusk = (sunset..=sunset + HOUR).contains(&now);
        let daylight = 100.0
            * match season {
                Season::Spring => 1.0 + progress * 0.25,
                Season::Summer => 1.25 - progress * 0.25,
                Season::Autumn => 1.0 - progress * 0.25,
                Season::Winter => 0.75 + progress * 0.25,
            };
        let moon_phase = self.moon_phase(seconds % (4 * length * DAY));
        let quarters = moon_phase.min(8 - moon_phase);
        let moonlight = 1.0 + (f64::from(quarters) * 2.25).trunc();
        let sunlight = |moon: f64| {
            let level = if is_night {
                moon
            } else if is_dawn {
                let fraction = (now - sunrise) as f64 / HOUR as f64;
                moon * (1.0 - fraction) + daylight * fraction
            } else if is_dusk {
                let fraction = (now - sunset) as f64 / HOUR as f64;
                daylight * (1.0 - fraction) + moon * fraction
            } else {
                daylight
            };
            level as f32
        };
        ClockReading {
            days,
            year: days / (4 * length) + 1,
            season,
            day: (days % length) as u8 + 1,
            hour: (now / HOUR) as u8,
            minute: (now / 60 % 60) as u8,
            second: (now % 60) as u8,
            sunrise_minutes,
            sunset_minutes,
            is_day,
            is_night,
            is_dawn,
            is_dusk,
            moon_phase,
            light: sunlight(moonlight),
            solar_light: sunlight(0.0),
        }
    }

    fn moon_phase(self, year_seconds: u64) -> u8 {
        // BN scales a 14-day season's synodic month using single precision.
        // Both time_duration conversions truncate to whole seconds.
        const MONTH: u64 = (14.0_f32 / 3.0 * DAY as f32) as u64;
        let period = (f32::from(self.season_days) / 14.0 * MONTH as f32) as u64;
        let midnight = (year_seconds + DAY / 2) / DAY * DAY;
        (midnight as f64 / period as f64 * 8.0).round() as u8 % 8
    }
}
