//! The radio stations of the overmap and the radio that receives them (BN
//! `overmap::place_radios`, `overmapbuffer::find_radio_station` and
//! `iuse::radio_on`), with the noise emitter, which runs in the same way.
//!
//! BN rolls the stations with the overmap and saves them. CRT draws them
//! again from the seed of the overmap, so they need no saved state. The tuned
//! frequency of a radio is in `NativeItemState::frequency`.

use super::super::{super::World, active::Place};
use crate::{
    calendar::ClockReading, random::Random, world::survey::offset_bearing, Direction, Point,
};

const MIN_STRENGTH: i32 = 80;
const MAX_STRENGTH: i32 = 200;
/// The overmap around the survivor that is always generated, also right after
/// a load. Stations in other overmaps are not on the air.
const KNOWN_TILES: i32 = 12;
const RADIO_VOLUME: u8 = 60;
const EMITTER_VOLUME: u8 = 100;
const STATIONS: u64 = 0x7261_6469_6f73_7461;
const STATIC: u64 = 0x7261_6469_6f5f_6e6f;
const PERIODS: usize = 6;

/// What a station sends. The numbers are its place in its overmap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RadioWords {
    /// The place of a text in the snippets `radio_archive`.
    Archive(usize),
    Weather,
    Shelter([i32; 2]),
    Camp([i32; 2]),
    Probe,
}

/// A station as one radio receives it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RadioSignal {
    pub words: RadioWords,
    pub frequency: i32,
    /// Its strength less the way in submaps, at least 1.
    pub strength: i32,
    tile: [i32; 2],
}

/// How one sign of a message arrives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reception {
    Clear,
    Lost,
    /// Another sign, with a random number for it.
    Wrong(u64),
}

impl RadioSignal {
    /// The reception of the signs of a message on this turn, one after the
    /// other. BN rolls the signal against the static for each of them.
    pub fn reception(&self, turn: u64) -> impl FnMut() -> Reception {
        let strength = u64::try_from(self.strength).unwrap_or(1).max(1);
        let mut rolls =
            Random(STATIC ^ turn.rotate_left(32) ^ u64::from(self.frequency.unsigned_abs()));
        move || {
            let mut dice = |sides: u64| (0..10).map(|_| 1 + rolls.below(sides)).sum::<u64>();
            let (signal, noise) = (dice(strength * 3), dice(100));
            if noise <= signal {
                Reception::Clear
            } else if noise * 10 < signal * 11 && rolls.below(4) == 0 {
                Reception::Wrong(rolls.next())
            } else {
                Reception::Lost
            }
        }
    }
}

/// What a running device lets the survivor hear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceNote {
    Radio {
        from: Point,
        signal: Option<RadioSignal>,
        turn: u64,
    },
    Emitter {
        from: Point,
    },
}

/// Half a day of the weather forecast.
#[derive(Clone, Debug, PartialEq)]
pub struct RadioForecast {
    pub is_day: bool,
    /// Complete days since the first spring.
    pub days: u64,
    pub weather: String,
    pub high_c: f32,
    pub low_c: f32,
}

impl World<'_> {
    /// Every station that is strong enough here, the closest overmaps only.
    pub fn radio_stations(&self) -> Vec<RadioSignal> {
        let (Some(seed), Some(origin)) = (self.scenario_seed(), self.scenario_origin()) else {
            return Vec::new();
        };
        let texts = self.map.catalog().terminal_texts.get("radio_archive").len();
        let here = self.atlas_position();
        let mut found = Vec::new();
        for ([x, y], id) in self.scenario_landmarks(here, KNOWN_TILES) {
            let [mx, my] = [x, y].map(|n| n.div_euclid(crate::overmap::SIZE));
            let local = [x, y].map(|n| n.rem_euclid(crate::overmap::SIZE));
            let place = (x as u32 as u64) << 32 | y as u32 as u64;
            let mut rolls = Random(seed ^ STATIONS ^ place.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let mut strength = MIN_STRENGTH;
            let span = (MAX_STRENGTH - MIN_STRENGTH + 1) as u64;
            strength += rolls.below(span) as i32;
            let mut count = 1;
            let words = if starts(id, "radio_tower") {
                if texts == 0 || rolls.below(3) == 0 {
                    RadioWords::Weather
                } else {
                    RadioWords::Archive(rolls.below(texts as u64) as usize)
                }
            } else if starts(id, "lmoe") {
                strength /= 2;
                RadioWords::Shelter(local)
            } else if starts(id, "fema_entrance") {
                RadioWords::Camp(local)
            } else if id == "central_lab_entrance"
                && [mx, my] == [origin[0], origin[1]].map(|n| n.div_euclid(crate::overmap::SIZE))
            {
                (strength, count) = (MAX_STRENGTH, 10);
                RadioWords::Probe
            } else {
                continue;
            };
            for _ in 0..count {
                let frequency = rolls.below(i32::MAX as u64) as i32 + 1;
                let strength = strength - self.submaps_to([x, y]);
                if strength > 0 {
                    found.push(RadioSignal {
                        words,
                        frequency,
                        strength,
                        tile: [x, y],
                    });
                }
            }
        }
        found
    }

    /// The recording that [`RadioWords::Archive`] names.
    pub fn radio_archive(&self, place: usize) -> &str {
        let texts = self.map.catalog().terminal_texts.get("radio_archive");
        texts.get(place).map_or("", String::as_str)
    }

    /// The position of the survivor in submaps, two for each overmap tile.
    fn submap_position(&self) -> [i32; 2] {
        match self.map.absolute_position(self.player) {
            Some([x, y, _]) => [x.div_euclid(12), y.div_euclid(12)],
            None => self.atlas_position().map(|n| n * 2),
        }
    }

    fn submaps_to(&self, tile: [i32; 2]) -> i32 {
        let here = self.submap_position();
        let far = |i: usize| u16::try_from((tile[i] * 2 - here[i]).abs()).unwrap_or(u16::MAX);
        let zero = Point { x: 0, y: 0 };
        let there = Point {
            x: far(0),
            y: far(1),
        };
        i32::from(self.distance_to(zero, there))
    }

    /// The station that this radio is tuned to, if it is heard here.
    pub fn radio_signal(&self, radio: u64) -> Option<RadioSignal> {
        let tuned = self.item_state(radio)?.frequency;
        let mut stations = self.radio_stations().into_iter();
        stations.find(|it| it.frequency == tuned)
    }

    /// The direction of a station. None is the submap of the survivor.
    pub(in crate::world::items) fn signal_bearing(&self, it: &RadioSignal) -> Option<Direction> {
        let here = self.submap_position();
        let far = |i: usize| i64::from(it.tile[i] * 2 - here[i]);
        offset_bearing(far(0), far(1))
    }

    /// Tune to the next higher frequency, or else to the lowest other one.
    pub(in crate::world::items) fn scan_radio(&mut self, radio: u64) {
        let old = self.item_state(radio).map_or(0, |state| state.frequency);
        let known: Vec<_> = self.radio_stations().iter().map(|s| s.frequency).collect();
        let higher = known.iter().filter(|&&n| n > old).min();
        let next = higher.or_else(|| known.iter().filter(|&&n| n != old).min());
        if let Some(&frequency) = next {
            let mut state = self.item_state(radio).cloned().unwrap_or_default();
            state.frequency = frequency;
            self.items.native.insert(radio, state);
        }
    }

    /// The forecast of a weather station: the coming days and nights, without
    /// the hours of dawn and dusk (BN `weather_forecast`).
    pub fn radio_forecast(&self) -> Vec<RadioForecast> {
        let Some(environment) = &self.environment else {
            return Vec::new();
        };
        let data = self.map.catalog();
        let hour = 60 * 60 * u64::from(crate::MOVES_PER_TURN);
        let clock = |moves| -> ClockReading { environment.calendar.at(moves) };
        // The clock starts at any minute, so step back to the full hour later.
        let reading = clock(self.elapsed_moves);
        let into = (u64::from(reading.minute) * 60 + u64::from(reading.second))
            * u64::from(crate::MOVES_PER_TURN);
        let first = (self.elapsed_moves + hour).saturating_sub(into);
        let mut day = reading.is_day;
        let mut found: Vec<(RadioForecast, Vec<(String, u32)>)> = Vec::new();
        // Four days always hold more than six half days.
        for moves in (0..24 * 8).map(|n| first + n * hour) {
            let reading = clock(moves);
            if reading.is_dusk || reading.is_dawn {
                continue;
            }
            if reading.is_day != day {
                day = reading.is_day;
                if found.len() == PERIODS {
                    break;
                }
                let period = RadioForecast {
                    is_day: day,
                    days: reading.days,
                    weather: String::new(),
                    high_c: f32::MIN,
                    low_c: f32::MAX,
                };
                found.push((period, Vec::new()));
            }
            let Some((period, counts)) = found.last_mut() else {
                continue;
            };
            let weather = data.weather_at(environment.calendar, environment.seed, moves);
            period.high_c = period.high_c.max(weather.temperature_c);
            period.low_c = period.low_c.min(weather.temperature_c);
            match counts.iter_mut().find(|(id, _)| *id == weather.id) {
                Some((_, n)) => *n += 1,
                None => counts.push((weather.id, 1)),
            }
        }
        // BN takes the worse one of two equally frequent weathers.
        let named = found.into_iter().map(|(period, counts)| {
            let common = counts
                .into_iter()
                .max_by_key(|(id, n)| (*n, data.weather_rank(id)));
            RadioForecast {
                weather: common.map(|(id, _)| id).unwrap_or_default(),
                ..period
            }
        });
        named.collect()
    }

    /// The sound of a running radio or noise emitter. One pass of time makes
    /// one sound, and the survivor reads the last one of an action.
    pub(in crate::world::items) fn tick_loud_device(
        &mut self,
        id: u64,
        place: Place,
        second: u64,
        radio: bool,
    ) {
        if !self.senses_enabled() {
            return;
        }
        let from = match place {
            Place::Carried => self.player,
            Place::Ground(p) | Place::Cargo(p, _) => p,
        };
        let volume = if radio { RADIO_VOLUME } else { EMITTER_VOLUME };
        let at = self.elapsed_moves;
        self.noise(from, volume, at);
        let unheard = self.is_deaf() || self.asleep();
        if unheard || self.noise_volume_from(from, self.player, volume, at) == 0 {
            return;
        }
        let note = if radio {
            DeviceNote::Radio {
                from,
                signal: self.radio_signal(id),
                turn: second,
            }
        } else {
            DeviceNote::Emitter { from }
        };
        let radio_note = |note: &DeviceNote| matches!(note, DeviceNote::Radio { .. });
        self.device_notes.retain(|old| radio_note(old) != radio);
        self.device_notes.push(note);
    }

    /// The sounds of the running devices in the last action.
    pub fn device_notes(&self) -> &[DeviceNote] {
        &self.device_notes
    }
}

/// `is_ot_match` with `ot_match_type::prefix`.
fn starts(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
}
