//! When a new game starts, see `game::start_calendar` in game.cpp.

use anyhow::Result;

use crate::{
    calendar::SunHours, fingerprint::Fingerprint, random::Random, world::gates, Calendar, Catalog,
};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
/// The seasons of the character catalog, which knows no season length.
const SEASON: u16 = 30;
/// The first day of a scenario without a season of its own.
const FIRST_DAY: u16 = 15;

/// What decides the start beside the options of the world.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asked {
    /// Values that outrank the options, such as those of the command line or
    /// of a save. The day is that of the survivor and not of the cataclysm.
    pub day: Option<u16>,
    pub hour: Option<u8>,
    pub season_days: Option<u8>,
    /// `CharacterProfile::start_day` of the chosen scenario.
    pub scenario_day: Option<u16>,
    pub seed: u64,
    /// The rules of the game. An option that a mod sets needs new ones.
    pub wave: Option<crate::world::Wave>,
}

/// The first moment of a game.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beginning {
    pub calendar: Calendar,
    pub day: u16,
    pub hour: u8,
    pub season_days: u8,
    /// Seconds from turn zero to the start of the cataclysm, unless that is
    /// midnight of the first day of play.
    pub cataclysm: Option<i64>,
    /// INITIAL_DAY is -1, so the seed decides the day.
    pub random: bool,
}

impl Catalog {
    /// The start of a new game with the options INITIAL_DAY, SPAWN_DELAY,
    /// INITIAL_TIME, SEASON_LENGTH, ETERNAL_SEASON, SUNRISE and SUNSET.
    pub fn beginning(&self, asked: Asked) -> Result<Beginning> {
        let mods = asked.wave.is_some_and(|w| w.reaches(gates::UI_WORLD_SETUP));
        let options = self.options();
        let int = |name: &str| options.asked_int(name, mods);
        let season_days = asked
            .season_days
            .or(int("SEASON_LENGTH").map(|n| n as u8))
            .unwrap_or(30);
        let hour = asked
            .hour
            .or(int("INITIAL_TIME").map(|n| n as u8))
            .unwrap_or(8);
        let length = u16::from(season_days);
        let scenario = asked.scenario_day.filter(|&day| day != FIRST_DAY);
        let delay = int("SPAWN_DELAY").unwrap_or(0) as u16;
        let day = asked.day.unwrap_or_else(|| match scenario {
            Some(day) => day / SEASON * length,
            None => {
                let first = match int("INITIAL_DAY") {
                    // BN draws a day of the first year.
                    Some(-1) => {
                        let mut hash = Fingerprint::new();
                        hash.record(&("INITIAL_DAY", asked.seed))
                            .expect("a seed has a fingerprint");
                        Random(hash.finish()).below(4 * u64::from(length)) as u16
                    }
                    Some(day) => day as u16,
                    None => FIRST_DAY,
                };
                first + delay
            }
        });
        let mut calendar = Calendar::new(day, hour, season_days)?;
        // A scenario with a season starts the cataclysm in spring, whatever
        // the options say. BN keeps the hour there.
        let cataclysm = match scenario {
            Some(_) => Some(i64::from(hour) * HOUR),
            None => (delay > 0).then(|| (i64::from(day) - i64::from(delay)) * DAY),
        };
        if options.asked_bool("ETERNAL_SEASON", mods) == Some(true) {
            let season = match scenario {
                Some(day) => day / SEASON % 4,
                None => day.saturating_sub(delay) / length % 4,
            };
            calendar = calendar.with_world(season_days, Some(season as u8));
        }
        let mut sun = SunHours::default();
        for (hours, event) in [(&mut sun.rise, "SUNRISE"), (&mut sun.set, "SUNSET")] {
            for (hour, time) in hours
                .iter_mut()
                .zip(["EQUINOX", "SUMMER", "EQUINOX", "WINTER"])
            {
                if let Some(chosen) = int(&format!("{event}_{time}")) {
                    *hour = chosen as u8;
                }
            }
        }
        Ok(Beginning {
            calendar: calendar.with_sun(sun),
            day,
            hour,
            season_days,
            cataclysm,
            random: asked.day.is_none() && scenario.is_none() && int("INITIAL_DAY") == Some(-1),
        })
    }
}
