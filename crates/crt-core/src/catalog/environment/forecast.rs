//! Seasonal interpolation, hourly wind draws and BN's ordered weather tests.
//! A local map shares one smooth, seeded time series. It has no absolute
//! overmap coordinates, so it does not sample BN's spatial noise volume.

use crate::{fingerprint::Fingerprint, random::Random, Calendar, Catalog};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::f64::consts::TAU;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Weather {
    pub id: String,
    pub temperature_c: f32,
    pub humidity: u8,
    pub pressure_hpa: u16,
    pub wind_kmh: u16,
    pub wind_degrees: u16,
    /// Dry, very light, light, medium and heavy are 0 through 4.
    pub precipitation: u8,
    pub rain: bool,
    pub acidic: bool,
    pub light_modifier: i16,
    pub sight_penalty: f32,
    pub sound_attenuation: u8,
    pub ranged_penalty: u8,
}

/// What a weather does to the survivor beside rain. The numbers are BN's
/// intensities: snow soaks up to twice `wet` percent, and thunder and
/// lightning come once in so many turns.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub(crate) struct StormEffects {
    pub wet: Option<i32>,
    pub thunder: Option<i32>,
    pub lightning: Option<i32>,
}

impl StormEffects {
    fn read(row: &Value) -> Result<Self> {
        let mut out = Self::default();
        let Some(effects) = row.get("effects") else {
            return Ok(out);
        };
        for effect in effects.as_array().context("expected a list of effects")? {
            let name = effect["name"].as_str().context("missing effect name")?;
            let intensity = effect["intensity"]
                .as_i64()
                .and_then(|n| i32::try_from(n).ok())
                .with_context(|| format!("invalid intensity of {name}"))?;
            let slot = match name {
                "wet" => &mut out.wet,
                "thunder" => &mut out.thunder,
                "lightning" => &mut out.lightning,
                // Acid rain keeps its own rule. Morale is not simulated.
                "effect" | "morale" => continue,
                _ => anyhow::bail!("unknown effect {name}"),
            };
            ensure!(slot.replace(intensity).is_none(), "repeated effect {name}");
        }
        Ok(out)
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Base {
    temps: [f64; 4],
    humidity: [f64; 4],
    pressure: f64,
    wind: f64,
    peaks: u16,
    variation: f64,
    daily: f64,
    noise: f64,
    order: Vec<String>,
}

impl Default for Base {
    fn default() -> Self {
        Self {
            temps: [8., 16., 7., -14.],
            humidity: [70., 53., 70., 87.],
            pressure: 1016.,
            wind: 16.,
            peaks: 100,
            variation: 30.,
            daily: 5.,
            noise: 8.,
            order: vec!["clear".into()],
        }
    }
}
impl Base {
    pub(super) fn read(v: &Value) -> Result<Self> {
        let mut out = Self::default();
        let humidity = v["base_humidity"].as_f64().unwrap_or(70.);
        for (i, season) in ["spring", "summer", "autumn", "winter"].iter().enumerate() {
            if let Some(t) = v[format!("{season}_temp")].as_f64() {
                out.temps[i] = t;
            }
            out.humidity[i] = humidity
                + v[format!("{season}_humidity_manual_mod")]
                    .as_f64()
                    .unwrap_or(0.);
        }
        for (id, to) in [
            ("base_pressure", &mut out.pressure),
            ("base_wind_season_variation", &mut out.variation),
            ("temperature_daily_amplitude", &mut out.daily),
            ("temperature_noise_amplitude", &mut out.noise),
        ] {
            if let Some(n) = v.get(id) {
                *to = n.as_f64().with_context(|| format!("invalid {id}"))?;
            }
        }
        if let Some(n) = v.get("base_wind_distrib_peaks") {
            out.peaks = serde_json::from_value(n.clone())?;
        }
        if let Some(s) = v.get("base_wind") {
            out.wind = s
                .as_str()
                .and_then(|s| s.strip_suffix("km/h"))
                .context("expected km/h")?
                .trim()
                .parse()?;
        }
        if let Some(types) = v.get("weather_types") {
            out.order = serde_json::from_value(types.clone())?;
        }
        ensure!(
            !out.order.is_empty()
                && out.variation > 0.
                && out.pressure > 50.
                && out.wind.is_finite()
                && out.wind >= 0.,
            "invalid base weather"
        );
        Ok(out)
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(default)]
struct Requirements {
    pressure_min: Option<f64>,
    pressure_max: Option<f64>,
    humidity_min: Option<f64>,
    humidity_max: Option<f64>,
    humidity_and_pressure: Option<bool>,
    temperature_min: Option<f64>,
    temperature_max: Option<f64>,
    time: Option<String>,
    required_weathers: Vec<String>,
    required_weather_patterns: std::collections::BTreeMap<String, f64>,
}
impl Requirements {
    fn matches(&self, current: &str, pressure: f64, humidity: f64, c: f64, day: bool) -> bool {
        let within = |v: f64, lo: Option<f64>, hi: Option<f64>| {
            lo.map_or(true, |n| n < v) && hi.map_or(true, |n| n > v)
        };
        let p = within(pressure, self.pressure_min, self.pressure_max);
        let h = within(humidity, self.humidity_min, self.humidity_max);
        let wet = if self.humidity_and_pressure.unwrap_or(true) {
            p && h
        } else {
            p || h
        };
        wet && within(c * 1.8 + 32., self.temperature_min, self.temperature_max)
            && (self.required_weathers.is_empty()
                || self.required_weathers.iter().any(|w| w == current))
            && self.required_weather_patterns.is_empty()
            && match self.time.as_deref() {
                Some("day") => day,
                Some("night") => !day,
                _ => true,
            }
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub(super) struct Condition {
    light_modifier: i16,
    sound_attn: u8,
    sight_penalty: f32,
    ranged_penalty: u8,
    #[serde(skip_deserializing)]
    precipitation: u8,
    rains: bool,
    acidic: bool,
    requirements: Requirements,
    // Older games never read the effects, so they stay out of the older
    // fingerprint and a bad entry only stops a game that would use it.
    #[serde(skip)]
    storm: StormEffects,
    #[serde(skip)]
    storm_fault: Option<String>,
    /// `sun_intensity` is normal or high, which a lens needs.
    #[serde(skip)]
    sunny: bool,
    /// `sun_intensity` none: the weather lets no sunlight through.
    #[serde(skip)]
    sunless: bool,
    /// Overmap overlay color and glyph from BN `weather_type`.
    #[serde(skip)]
    map_color: String,
    #[serde(skip)]
    glyph: Option<char>,
}
impl Condition {
    pub(super) fn read(mut row: Value) -> Result<Self> {
        // weather_type::load treats the list form as presence tests with
        // a minimum value of zero, alongside the explicit threshold map.
        if row["requirements"]["required_weather_patterns"].is_array() {
            let patterns = &mut row["requirements"]["required_weather_patterns"];
            let names = serde_json::from_value::<Vec<String>>(patterns.take())?;
            *patterns = Value::Object(
                names
                    .into_iter()
                    .map(|name| (name, Value::from(0.0)))
                    .collect(),
            );
        }
        let precipitation = match row["precip"].as_str().unwrap_or("none") {
            "none" => 0,
            "very_light" => 1,
            "light" => 2,
            "medium" => 3,
            "heavy" => 4,
            other => anyhow::bail!("unknown precipitation {other}"),
        };
        let (storm, storm_fault) = match StormEffects::read(&row) {
            Ok(storm) => (storm, None),
            Err(fault) => (StormEffects::default(), Some(format!("{fault:#}"))),
        };
        let sunny = matches!(row["sun_intensity"].as_str(), Some("normal" | "high"));
        let sunless = row["sun_intensity"] == "none";
        let map_color = row["map_color"].as_str().unwrap_or_default().to_owned();
        let glyph = row["glyph"].as_str().and_then(|s| s.chars().next());
        Ok(Self {
            sunny,
            precipitation,
            sunless,
            storm,
            storm_fault,
            map_color,
            glyph,
            ..serde_json::from_value(row)?
        })
    }
}

fn noise(seed: u64, days: f64) -> f64 {
    // Two knots per day, with zero derivative at every join.
    let x = days * 2.;
    let base = x.floor() as u64;
    let u = x.fract();
    let t = u * u * (3. - 2. * u);
    let sample = |i| Random(seed.rotate_left(32) ^ i).uniform() * 2. - 1.;
    sample(base) * (1. - t) + sample(base + 1) * t
}

fn direction(seed: u64, hours: u64, season: usize) -> u16 {
    const WEIGHTS: [[u64; 16]; 4] = [
        [3, 3, 5, 8, 11, 10, 5, 2, 5, 6, 6, 5, 8, 10, 8, 6],
        [3, 4, 4, 8, 8, 9, 8, 3, 7, 8, 10, 7, 7, 7, 5, 3],
        [4, 6, 6, 7, 6, 5, 4, 3, 5, 6, 8, 8, 10, 10, 8, 5],
        [5, 3, 2, 3, 2, 2, 2, 2, 4, 6, 10, 8, 12, 19, 13, 9],
    ];
    let weights = WEIGHTS[season];
    let mut pick =
        Random(Random(seed).next().wrapping_add(hours / 6)).next() % weights.iter().sum::<u64>();
    for (i, w) in weights.into_iter().enumerate() {
        if pick < w {
            return i as u16 * 45 / 2;
        }
        pick -= w;
    }
    unreachable!()
}

/// Walks forward through the storm effects of a forecast, which can change
/// only once a minute.
pub(crate) struct StormSky<'a> {
    catalog: &'a Catalog,
    calendar: Calendar,
    seed: u64,
    effects: StormEffects,
    until: u64,
}

impl StormSky<'_> {
    /// The effects at `moves`, which may not lie before the previous call.
    pub fn at(&mut self, moves: u64) -> StormEffects {
        if moves >= self.until {
            let weather = self.catalog.weather_at(self.calendar, self.seed, moves);
            let kind = self.catalog.climate.types.get(&weather.id);
            self.effects = kind.map_or_else(StormEffects::default, |w| w.storm);
            self.until = self.calendar.next_tick(moves, 60).unwrap_or(u64::MAX);
        }
        self.effects
    }
}

/// Gear that keeps snow off, or its wearer from hearing thunder.
const STORM_GEAR: [&str; 4] = ["DEAF", "RAINPROOF", "RAIN_PROTECT", "WATERPROOF"];

impl super::Climate {
    /// Whether the weather `id` lets no sunlight through.
    pub(crate) fn sunless(&self, id: &str) -> bool {
        self.types.get(id).is_some_and(|c| c.sunless)
    }
}

impl Catalog {
    /// Overmap glyph and BN color name for a weather type.
    pub fn weather_map_display(&self, id: &str) -> Option<(char, &str)> {
        let w = self.climate.types.get(id)?;
        let glyph = w.glyph?;
        (!w.map_color.is_empty()).then_some((glyph, w.map_color.as_str()))
    }

    /// Whether the sun of this weather is strong enough for a lens.
    pub(crate) fn sunny_weather(&self, id: &str) -> bool {
        self.climate.types.get(id).is_some_and(|w| w.sunny)
    }

    pub(crate) fn sunny_weathers(&self) -> Vec<&str> {
        let types = self.climate.types.iter();
        types
            .filter(|(_, w)| w.sunny)
            .map(|(id, _)| id.as_str())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn cloud_over(&mut self, id: &str) {
        self.climate.types.get_mut(id).expect("weather").sunny = false;
    }

    pub(crate) fn storm_sky(&self, calendar: Calendar, seed: u64) -> StormSky<'_> {
        StormSky {
            catalog: self,
            calendar,
            seed,
            effects: StormEffects::default(),
            until: 0,
        }
    }

    /// Add the storm rules to the fingerprint of an older climate.
    pub(crate) fn storm_hash(&self, legacy: u64) -> Result<u64> {
        let mut hash = Fingerprint::new();
        hash.record(&legacy)?;
        for (id, weather) in &self.climate.types {
            if let Some(fault) = &weather.storm_fault {
                anyhow::bail!("weather {id}: {fault}");
            }
            hash.record(&(id, weather.storm))?;
        }
        for item in self.item_definitions() {
            let flags = STORM_GEAR.map(|flag| item.flags.contains(flag));
            if flags.contains(&true) {
                hash.record(&(&item.id, flags))?;
            }
        }
        Ok(hash.finish())
    }

    /// The place of a weather in BN's list, in which later ones are worse.
    pub(crate) fn weather_rank(&self, id: &str) -> Option<usize> {
        let mut order = self.climate.base.order.iter();
        order.position(|known| known == id)
    }

    /// Pure forecast. Repeated reads and previews do not move any random stream.
    pub fn weather_at(&self, calendar: Calendar, seed: u64, moves: u64) -> Weather {
        let clock = calendar.at(moves);
        let b = &self.climate.base;
        let season = clock.season as usize;
        let hours = clock.days * 24 + u64::from(clock.hour);
        let day = (f64::from(clock.hour) + f64::from(clock.minute) / 60.) / 24.;
        let days = clock.days as f64 + day;
        let year = calendar.year_fraction(days);
        let q = (year * 4. + 3.5) % 4.;
        let i = q.floor() as usize;
        let seasonal = b.temps[i] * (1. - q.fract()) + b.temps[(i + 1) % 4] * q.fract();
        let mod_seed = seed % 32768;
        let winter = (TAU * (year + 0.125)).cos();
        let temperature = seasonal
            + b.daily * (TAU * (day + 0.5 - 5. / 24.)).cos()
            + b.noise * noise(mod_seed, days);
        let humidity = (b.humidity[season]
            + 100. * (-0.15 * winter + noise(mod_seed + 101, days) * 0.2 * (winter + 2.)))
            .clamp(0., 100.);
        let pressure = b.pressure + noise(mod_seed + 211, days) * 10. * (winter + 2.);
        let draws = Random((seed << 32) ^ hours).next();
        let peaks = u64::from(9.min(b.peaks)) + (draws >> 2) % (u64::from(b.peaks.abs_diff(9)) + 1);
        let wind = b.wind * (1 + (draws & 1)) as f64
            / ((pressure + noise(mod_seed, days / 200.) * 10.) / 1014.78).powi(peaks as i32)
            - winter * 1.6 / b.variation * (1 + ((draws >> 1) & 1)) as f64;
        let mut id = b.order[0].as_str();
        for candidate in b.order.iter().chain(&self.climate.extra_weather) {
            if self.climate.types.get(candidate).is_some_and(|t| {
                t.requirements
                    .matches(id, pressure, humidity, temperature, clock.is_day)
            }) {
                id = candidate;
            }
        }
        let fallback = Condition::default();
        let w = self.climate.types.get(id).unwrap_or(&fallback);
        Weather {
            id: id.into(),
            temperature_c: temperature as f32,
            humidity: humidity as u8,
            pressure_hpa: pressure as u16,
            wind_kmh: wind as u16,
            wind_degrees: direction(seed, hours, season),
            precipitation: w.precipitation,
            rain: w.rains,
            acidic: w.acidic,
            light_modifier: w.light_modifier,
            sight_penalty: w.sight_penalty.max(1.),
            sound_attenuation: w.sound_attn,
            ranged_penalty: w.ranged_penalty,
        }
    }

    /// Weather type ids available in the loaded climate catalog.
    pub fn weather_ids(&self) -> impl Iterator<Item = &str> {
        self.climate.types.keys().map(String::as_str)
    }

    /// Whether `id` is a known weather type in the loaded climate catalog.
    pub fn has_weather(&self, id: &str) -> bool {
        self.climate.types.contains_key(id)
    }

    /// Forecast using an explicit weather type id (debug override), keeping
    /// the calendar/seed temperature, humidity, pressure and wind values.
    pub fn weather_with_id(&self, calendar: Calendar, seed: u64, moves: u64, id: &str) -> Weather {
        let mut weather = self.weather_at(calendar, seed, moves);
        if let Some(w) = self.climate.types.get(id) {
            weather.id = id.into();
            weather.precipitation = w.precipitation;
            weather.rain = w.rains;
            weather.acidic = w.acidic;
            weather.light_modifier = w.light_modifier;
            weather.sight_penalty = w.sight_penalty.max(1.);
            weather.sound_attenuation = w.sound_attn;
            weather.ranged_penalty = w.ranged_penalty;
        }
        weather
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pin the effects of BN's own weather. Rain and acid rain must stay
    /// without one, because they already follow an older rule.
    #[test]
    fn bn_storms_have_their_intensities() {
        let data = crate::catalog::checkout::data();
        let mut found = Vec::new();
        for (id, weather) in &data.climate.types {
            assert_eq!(weather.storm_fault, None, "{id}");
            let StormEffects {
                wet,
                thunder,
                lightning,
            } = weather.storm;
            if weather.storm != StormEffects::default() {
                found.push((id.as_str(), wet, thunder, lightning));
            }
        }
        assert_eq!(
            found,
            [
                ("lightning", None, Some(50), Some(600)),
                ("snowing", Some(10), None, None),
                ("snowstorm", Some(40), None, None),
                ("thunder", None, Some(50), None),
            ]
        );
    }
}
