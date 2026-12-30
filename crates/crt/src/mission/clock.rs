//! The date is derived from world time. Never keep a second clock which
//! could drift across a map transition, a pause or a save.

use crt_core::{Calendar, ClockReading, MOVES_PER_TURN};
use serde::{Deserialize, Serialize};

use super::Mission;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockStart {
    pub day: Option<u16>,
    pub hour: Option<u8>,
    pub season_days: Option<u8>,
}

impl ClockStart {
    /// Refuse an hour or a season length that no calendar has.
    pub fn check(self) -> anyhow::Result<()> {
        let season = self.season_days.unwrap_or(30);
        Calendar::new(self.day.unwrap_or(0), self.hour.unwrap_or(0), season)?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct ForecastTime {
    #[serde(flatten)]
    pub reading: ClockReading,
    pub partial_moves: u64,
}

#[derive(Serialize)]
pub struct Forecast {
    pub hours: u64,
    pub at: ForecastTime,
    pub weather: crt_core::Weather,
}

impl Mission<'_> {
    pub fn forecast(&self) -> [Forecast; 3] {
        let calendar = self.calendar().expect("campaign calendar");
        let seed = self.seed().expect("campaign seed");
        [1, 3, 6].map(|hours| {
            let moves = self
                .world
                .elapsed_moves()
                .saturating_add(hours * 3600 * u64::from(MOVES_PER_TURN));
            Forecast {
                hours,
                at: ForecastTime {
                    reading: calendar.at(moves),
                    partial_moves: moves % u64::from(MOVES_PER_TURN),
                },
                weather: self.world.map().catalog().weather_at(calendar, seed, moves),
            }
        })
    }

    pub fn calendar(&self) -> Option<Calendar> {
        self.campaign.as_ref().map(|c| c.calendar)
    }

    pub fn clock(&self) -> Option<ClockReading> {
        Some(self.calendar()?.at(self.world.elapsed_moves()))
    }

    /// Return the first event strictly after the current instant. Tomorrow's
    /// solar times can differ even if midnight is within the same season.
    pub(crate) fn until_sun(&self, sunrise: bool) -> Option<u32> {
        let calendar = self.calendar()?;
        let moves = self.world.elapsed_moves();
        let now = calendar.at(moves);
        let event = |day: ClockReading| {
            u64::from(if sunrise {
                day.sunrise_minutes
            } else {
                day.sunset_minutes
            }) * 60
                * u64::from(MOVES_PER_TURN)
        };
        let midnight = calendar.next_tick(moves, 86400)?;
        let next = midnight
            .checked_add(event(now))?
            .checked_sub(86400 * u64::from(MOVES_PER_TURN));
        let absolute = if let Some(next) = next.filter(|&t| t > moves) {
            next
        } else {
            midnight.checked_add(event(calendar.at(midnight)))?
        };
        u32::try_from(absolute.checked_sub(moves)?).ok()
    }
}
