//! Opt-in local climate. The clock and seed determine the weather.
//! Only physical exposure, surviving fields and their own random stream persist.

mod emit;
mod fields;
pub(in crate::world) use fields::roll_remainder;
mod hazards;
pub(in crate::world) use hazards::penetrates;
pub use hazards::FungalInfection;
pub use hazards::{StepDanger, StepWarning};
mod parked;
mod physiology;
mod radiation;
pub use radiation::{RadiationProtection, RadiationReading, Scan};
mod storm;
mod thermal;
pub(super) mod webs;
pub use thermal::{BodyTemperature, ThermalClothing, ThermalPart};

use super::{
    settlement::{index, point},
    World,
};
use crate::{gates, random::Random, Calendar, FieldKind, Point, Weather, MOVES_PER_TURN};
use anyhow::{ensure, Context, Result};
pub(super) use fields::Glow;
use fields::{Fields, Habits};
pub use physiology::{EnvironmentalHarm, EnvironmentalProtection, Exposure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MINUTE: u64 = 60 * SECOND;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Environment {
    #[serde(skip)]
    pub(super) calendar: Calendar,
    #[serde(skip)]
    pub(super) seed: u64,
    #[serde(skip)]
    pub(super) current: Option<Weather>,
    rules: u64,
    rolls: Random,
    pub(super) exposure: Exposure,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    radiation: Option<radiation::Radiation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hazards: Option<hazards::Hazards>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webs: Option<webs::Webs>,
    /// Lightning lights the current turn. The clock tells it after a reload.
    #[serde(skip)]
    flash: bool,
    /// Health lost to each [`EnvironmentalHarm`] during the last action.
    /// Like the flash it is not saved. Read it before the next action.
    #[serde(skip)]
    harm: [u16; EnvironmentalHarm::ALL.len()],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    storm: Option<storm::StormReport>,
    here: Fields,
    #[serde(with = "crate::world::arc_map")]
    parked: BTreeMap<String, Arc<Fields>>,
    /// Per-zone last evaluated field/rain time in moves (`gates::SM_PARKED_FIELDS`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parked_at: BTreeMap<String, u64>,
    #[serde(skip)]
    pub(super) vents_cache: Option<(u64, String, Vec<Point>)>,
}

impl Environment {
    /// Reconstruct the sample held by the live world. Sunset itself still
    /// counts as day, so sampling even one second later can lose sunny weather.
    /// An imported clock can cross a calendar minute between two field ticks.
    pub(super) fn sampled_weather(
        &self,
        data: &crate::Catalog,
        elapsed: u64,
        override_id: Option<&str>,
    ) -> Weather {
        let field_tick = elapsed / MINUTE * MINUTE;
        let sample = self
            .calendar
            .next_tick(field_tick, 60)
            .filter(|&tick| tick <= elapsed)
            .unwrap_or(field_tick);
        match override_id {
            Some(id) => data.weather_with_id(self.calendar, self.seed, sample, id),
            None => data.weather_at(self.calendar, self.seed, sample),
        }
    }

    #[cfg(test)]
    pub(super) fn parked_ptr(&self, zone: &str) -> usize {
        Arc::as_ptr(&self.parked[zone]) as usize
    }
}

impl World<'_> {
    pub fn enable_environment(&mut self, calendar: Calendar, seed: u64) -> Result<()> {
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && self.environment.is_none()
                && self.zones.parked.is_empty(),
            "environment requires a new world"
        );
        ensure!(
            self.senses
                .as_ref()
                .map_or(true, |s| s.calendar == calendar)
                && self
                    .settlement
                    .as_ref()
                    .map_or(true, |s| s.calendar == calendar),
            "conflicting calendar"
        );
        let data = self.map.catalog();
        let mut rules = data.environment_hash(calendar, seed)?;
        if self.storms_enabled() {
            data.check_field_types()?;
            rules = data.storm_hash(rules)?;
        }
        let fuel = self.burns_fuel();
        if fuel {
            rules = data.burn_hash(rules)?;
        }
        self.environment = Some(Environment {
            calendar,
            seed,
            current: Some(data.weather_at(calendar, seed, 0)),
            rules,
            rolls: Random(seed ^ 0x656e_765f_6669_656c),
            exposure: Exposure::default(),
            radiation: None,
            hazards: None,
            webs: None,
            flash: false,
            harm: Default::default(),
            storm: None,
            here: Fields::new(&self.map, fuel),
            parked: BTreeMap::new(),
            parked_at: BTreeMap::new(),
            vents_cache: None,
        });
        self.initialize_sky();
        Ok(())
    }

    /// Rescan the active zone's fields and radiation after unsaved submaps are drawn at turn 0.
    pub(in crate::world) fn refresh_drawn_environment(&mut self) {
        let fuel = self.burns_fuel();
        let Some(e) = &mut self.environment else {
            return;
        };
        e.here = Fields::new(&self.map, fuel);
        if let Some(r) = &mut e.radiation {
            let id = self.zones.active.as_deref().unwrap_or("valley");
            r.visit(id, &self.map);
        }
    }

    pub(super) fn matches_climate(&self, calendar: Calendar) -> bool {
        self.environment
            .as_ref()
            .map_or(true, |e| e.calendar == calendar)
    }

    pub fn weather(&self) -> Option<&Weather> {
        self.environment.as_ref()?.current.as_ref()
    }

    /// True when `zone` currently holds any active field cells (such as fire or cold air).
    pub(in crate::world) fn zone_has_fields(&self, zone: &str) -> bool {
        let Some(e) = &self.environment else {
            return false;
        };
        if zone == self.active_zone() {
            !e.here.cells.is_empty()
        } else {
            e.parked.get(zone).is_some_and(|f| !f.cells.is_empty())
        }
    }

    pub(super) fn soak(&mut self) {
        if self.thermoregulation_enabled() {
            self.soak_parts();
            return;
        }
        if let Some(e) = &mut self.environment {
            e.exposure.wetness = 100;
        }
    }

    pub fn exposure(&self) -> Option<&Exposure> {
        Some(&self.environment.as_ref()?.exposure)
    }

    pub fn sheltered(&self, p: Point) -> bool {
        self.map.at(p).is_some() && !self.map.outdoors(p)
    }

    pub(super) fn until_environment_tick(&self, moves: u32) -> u32 {
        let Some(e) = &self.environment else {
            return moves;
        };
        let tick = if e.here.felt(&self.map, self.player)
            || self.restless_fields()
            || self.field_contact_due()
            || e.hazards.as_ref().is_some_and(hazards::Hazards::corroding)
            || self.radiation_tick_needed()
        {
            SECOND
        } else {
            MINUTE
        };
        let moves = moves.min((tick - self.elapsed_moves % tick) as u32);
        let moves = self.until_lightning(moves);
        // An imported clock can start midway through a forecast minute.
        // Sample the new temperature before a tank check in the next
        // minute without advancing fields or body exposure prematurely.
        if self.tank_liquids_enabled() {
            if let Some(next) = e.calendar.next_tick(self.elapsed_moves, 60) {
                return (next - self.elapsed_moves).min(u64::from(moves)) as u32;
            }
        }
        moves
    }

    pub(super) fn advance_environment(&mut self, start: u64) {
        self.update_lightning();
        if self.environment.is_none() || self.hp == 0 {
            return;
        }
        #[cfg(feature = "lua")]
        if self
            .lua_session
            .as_ref()
            .is_some_and(|s| s.has_weather() || s.has_weather_changed())
        {
            // BN refreshes every five absolute game minutes, including when
            // an imported survivor starts partway through a minute.
            let e = self.environment.as_ref().expect("enabled");
            let (calendar, seed) = (e.calendar, e.seed);
            let mut at = start;
            while let Some(next) = calendar
                .next_tick(at, 300)
                .filter(|n| *n <= self.elapsed_moves)
            {
                let weather = self.map.catalog().weather_at(calendar, seed, next);
                self.lua_weather(&weather.id);
                at = next;
            }
        }
        let layered = self.layered_floors_enabled();
        let vents = self.vents(start);
        let mut previous = start / SECOND;
        let end = self.elapsed_moves / SECOND;
        while previous < end && self.hp > 0 {
            let occupied = self
                .environment
                .as_ref()
                .is_some_and(|e| e.here.felt(&self.map, self.player));
            let restless = self.restless_fields();
            let radiation = self.radiation_tick_needed();
            let corroding = self
                .environment
                .as_ref()
                .and_then(|e| e.hazards.as_ref())
                .is_some_and(hazards::Hazards::corroding);
            let occupied = occupied || self.field_contact_due();
            let tick = if occupied
                || radiation
                || corroding
                || restless
                || self.inhaled_at(previous * SECOND)
            {
                previous + 1
            } else {
                (previous / 60 + 1) * 60
            };
            let tick = self.before_puff(&vents, previous, tick);
            self.storm_turns(previous, tick.min(end));
            if radiation {
                self.irradiate();
            }
            if corroding {
                self.advance_corrosion(tick);
            }
            if occupied && self.hp > 0 {
                self.breathe(tick);
            }
            if !self.items.expiring_filters.is_empty() {
                self.expire_filters();
            }
            if tick <= end {
                self.inhaled_poison_turn(tick);
            }
            let hazards = self.hazard_fields_enabled();
            let fuel = self.burns_fuel();
            if hazards {
                let seconds = tick.min(end) - previous;
                let e = self.environment.as_mut().expect("enabled");
                let changed = e.here.age_hazards(&self.map, seconds, fuel);
                for (id, fields) in &mut e.parked {
                    if !fields.cells.is_empty() {
                        Arc::make_mut(fields).age_hazards(
                            &self.zones.parked[id].map,
                            seconds,
                            fuel,
                        );
                    }
                }
                if changed {
                    self.invalidate_visibility();
                }
            } else if self.arcana_enabled() || self.map.conditions.is_some() || self.in_wave(1) {
                let seconds = tick.min(end) - previous;
                let life = self.map.catalog().climate.fields[&FieldKind::Electricity].half_life;
                let e = self.environment.as_mut().expect("enabled");
                let changed = e.here.age_electricity(life, seconds);
                for fields in e.parked.values_mut() {
                    if !fields.cells.is_empty() {
                        Arc::make_mut(fields).age_electricity(life, seconds);
                    }
                }
                if changed {
                    self.invalidate_visibility();
                }
            }
            self.advance_field_kinds(previous..tick.min(end));
            if tick > end {
                break;
            }
            if tick % 60 == 0 {
                let managed = self.in_wave(gates::SM_PARKED_FIELDS);
                let weather_override = self.debug_weather_override().map(str::to_owned);
                let e = self.environment.as_mut().expect("enabled");
                let next = e.sampled_weather(
                    self.map.catalog(),
                    tick * SECOND,
                    weather_override.as_deref(),
                );
                let changed = e.current.as_ref().is_some_and(|w| w.id != next.id);
                let habits = Habits { hazards, fuel };
                let field_changed = e.here.tick(&self.map, &next, &mut e.rolls, habits);
                if layered && !managed {
                    // Age sparse, inactive plumes on the same minute as the
                    // active weather. Outdoor fire also responds to rainfall.
                    let rain = if next.rain { next.precipitation } else { 0 };
                    for (id, fields) in &mut e.parked {
                        if !fields.cells.is_empty() {
                            Arc::make_mut(fields).age(&self.zones.parked[id].map, 1, rain, habits);
                        }
                    }
                }
                e.current = Some(next);
                self.collect_rain();
                if changed || field_changed {
                    self.invalidate_visibility();
                }
                if self.hp > 0 {
                    self.thermal_tick(tick);
                    self.suffer_water_damage();
                }
            }
            self.vent_furniture(&vents, tick);
            previous = tick;
        }
        // An imported clock need not start on a minute boundary. The
        // forecast uses the calendar minute, whereas fields and exposure
        // age only after a full minute of play. Keep the live weather in
        // sync with restore_environment without charging an extra tick.
        let weather_override = self.debug_weather_override().map(str::to_owned);
        let e = self.environment.as_mut().expect("enabled");
        let sampled = start.max(self.elapsed_moves / MINUTE * MINUTE);
        if e.calendar.ticks_between(sampled, self.elapsed_moves, 60) > 0 {
            let next = e.sampled_weather(
                self.map.catalog(),
                self.elapsed_moves,
                weather_override.as_deref(),
            );
            let changed = e.current.as_ref().is_some_and(|old| old.id != next.id);
            e.current = Some(next);
            if changed {
                self.invalidate_visibility();
            }
        }
        self.advance_parked_fields(self.elapsed_moves);
    }

    pub(in crate::world) fn register_bare_environment(&mut self, id: &str, map: &crate::Map<'_>) {
        let fuel = self.burns_fuel();
        let managed = self.in_wave(gates::SM_PARKED_FIELDS);
        if let Some(e) = &mut self.environment {
            if let Some(radiation) = &mut e.radiation {
                radiation.visit(id, map);
            }
            e.parked
                .entry(id.to_owned())
                .or_insert_with(|| Arc::new(Fields::new(map, fuel)));
        }
        if managed && self.environment.is_some() {
            self.note_parked_zone(id, self.elapsed_moves);
        }
    }

    /// Whether no smoke, fire or fallout has reached this zone.
    pub(in crate::world) fn environment_untouched(&self, id: &str) -> bool {
        self.environment.as_ref().map_or(true, |e| {
            e.parked.get(id).map_or(true, |f| f.cells.is_empty())
                && e.radiation.as_ref().map_or(true, |r| r.untouched(id))
        })
    }

    pub(in crate::world) fn forget_environment(&mut self, id: &str) {
        if let Some(e) = &mut self.environment {
            e.parked.remove(id);
            e.parked_at.remove(id);
        }
    }

    pub(super) fn enter_environment(&mut self, old: &str, new: &str, paused_at: u64) {
        let layered = self.layered_floors_enabled();
        let fuel = self.burns_fuel();
        let managed = self.in_wave(gates::SM_PARKED_FIELDS);
        if managed && self.zones.parked.contains_key(new) {
            self.catch_up_parked_zone(new, self.elapsed_moves);
        }
        let Some(e) = &mut self.environment else {
            return;
        };
        if let Some(r) = &mut e.radiation {
            if !e.parked.contains_key(new) {
                r.visit(new, &self.map);
            }
        }
        let mut next = e
            .parked
            .remove(new)
            .map(|fields| Arc::try_unwrap(fields).unwrap_or_else(|a| (*a).clone()))
            .unwrap_or_else(|| Fields::new(&self.map, fuel));
        // Older campaigns compute the entire absence only on return.
        if !layered && !managed {
            let hazards = e.hazards.is_some();
            next.age(
                &self.map,
                self.elapsed_moves / MINUTE - paused_at / MINUTE,
                0,
                Habits { hazards, fuel },
            );
            let missed = e.missed(paused_at, self.elapsed_moves);
            next.settle(&self.map, missed, fuel);
        }
        let mut prev = std::mem::replace(&mut e.here, next);
        prev.refresh_fire();
        e.parked.insert(old.into(), Arc::new(prev));
        if managed {
            self.clear_parked_timestamp(new);
            self.note_parked_zone(old, self.elapsed_moves);
        }
    }

    pub(super) fn restore_environment(&mut self, saved: Option<&Environment>) -> Result<()> {
        ensure!(
            self.environment.is_some() == saved.is_some(),
            "incompatible environment settings"
        );
        let Some(saved) = saved else { return Ok(()) };
        let e = self.environment.as_ref().expect("enabled");
        ensure!(
            e.rules == saved.rules,
            "weather, field or protection rules changed"
        );
        ensure!(
            e.exposure.parts.is_some() == saved.exposure.parts.is_some(),
            "incompatible body temperature model"
        );
        self.check_hazards(saved)?;
        ensure!(
            e.webs.is_some() == saved.webs.is_some()
                && saved
                    .webs
                    .as_ref()
                    .map_or(true, |state| state.intensity <= 3
                        && (state.intensity == 0
                            || (!self.running && self.boarded_vehicle().is_none()))),
            "invalid web contact state"
        );
        saved.exposure.validate()?;
        self.check_radiation(saved)?;
        self.check_storm(saved)?;
        saved
            .exposure
            .validate_parts(self.elapsed_moves, &e.exposure)?;
        ensure!(
            saved.parked.keys().eq(self.zones.parked.keys()),
            "invalid parked atmosphere"
        );
        ensure!(
            (self.in_wave(gates::SM_PARKED_FIELDS) || saved.parked_at.is_empty())
                && saved
                    .parked_at
                    .iter()
                    .all(|(id, &at)| self.zones.parked.contains_key(id) && at <= self.elapsed_moves),
            "invalid parked field timestamps"
        );
        saved.here.validate(&self.map, self)?;
        for (id, fields) in &saved.parked {
            fields.validate(self.zone_map(id).context("missing field zone")?, self)?;
        }
        self.environment = Some(Environment {
            calendar: e.calendar,
            seed: e.seed,
            current: Some(e.sampled_weather(
                self.map.catalog(),
                self.elapsed_moves,
                self.debug_weather_override(),
            )),
            ..saved.clone()
        });
        self.update_lightning();
        Ok(())
    }
}

impl World<'_> {
    /// BN's default underground base is the annual mean, 6 °C. The offsets
    /// supplied by lab.ice_draw are integer Fahrenheit differences.
    fn terrain_temperature_c(&self) -> Option<f32> {
        self.terrain_temperature_at(&self.map, self.player)
    }

    /// Blend factor from surface weather when `UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE`
    /// is enabled (`underground_dynamic_temperature`: z=-1 50%, z=-2 25%, z<=-3 0%).
    fn underground_surface_influence(&self, elevation: i8) -> f32 {
        if !self.in_wave(gates::UNDERGROUND_DYNAMIC_TEMP)
            || !self.option_effects_enabled()
            || self
                .map
                .catalog()
                .options()
                .bool("UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE")
                != Some(true)
        {
            return 0.;
        }
        match elevation {
            -1 => 0.5,
            -2 => 0.25,
            _ => 0.,
        }
    }

    fn underground_base_f(&self, elevation: i8) -> i32 {
        let influence = self.underground_surface_influence(elevation);
        if influence <= 0. {
            return 42;
        }
        let Some(weather) = self.weather() else {
            return 42;
        };
        let surface_f = weather.temperature_c * 1.8 + 32.;
        (42. + influence * (surface_f - 42.)).round() as i32
    }

    fn underground_base_c(&self, elevation: i8) -> f32 {
        let influence = self.underground_surface_influence(elevation);
        if influence <= 0. {
            return 6.;
        }
        let Some(weather) = self.weather() else {
            return 6.;
        };
        6. + influence * (weather.temperature_c - 6.)
    }

    fn terrain_temperature_at(&self, map: &crate::Map<'_>, at: Point) -> Option<f32> {
        if !self.layered_floors_enabled() {
            return None;
        }
        if let Some(native) = &map.native {
            let offset = *native.offsets.get(&(at.x / 12, at.y / 12)).unwrap_or(&0);
            let base_f = if map.elevation() < 0 {
                self.underground_base_f(map.elevation())
            } else {
                (self.weather()?.temperature_c * 1.8 + 32.) as i32
            };
            return Some(((base_f + i32::from(offset) - 32) as f32 / 1.8).round());
        }
        let offset = map.lab.map_or(0, |m| m.offset_f);
        let base_f = if map.elevation() < 0 {
            self.underground_base_f(map.elevation())
        } else {
            let down = map.lab?.down?;
            if offset == 0
                || crate::overmap::Overmap::sector_of(at)
                    != crate::overmap::Overmap::sector_of(down)
            {
                return None;
            }
            (self.weather()?.temperature_c * 1.8 + 32.) as i32
        };
        Some(((base_f + i32::from(offset) - 32) as f32 / 1.8).round())
    }

    pub(in crate::world) fn ambient_temperature_at(&self, zone: &str, at: Point) -> f32 {
        let Some(map) = self.zone_map(zone) else {
            // Only the upper deck of a vehicle is on a floor that nobody
            // visited, and that floor is open air.
            return self.weather().expect("enabled weather").temperature_c;
        };
        let ambient = self.terrain_temperature_at(map, at).unwrap_or_else(|| {
            if map.elevation() < 0 {
                self.underground_base_c(map.elevation())
            } else {
                self.weather().expect("enabled weather").temperature_c
            }
        });
        if self.hazard_fields_enabled() {
            let (_, offset) = self.field_temperature_at(zone, at, false);
            return ambient + offset as f32 / 1.8;
        }
        ambient
    }

    /// Match BN `Character::suffer_water_damage` (`src/suffer.cpp:188-206`) on
    /// the 1-minute tick (`src/suffer.cpp:1722-1723`).
    fn suffer_water_damage(&mut self) {
        if !self.in_wave(gates::MUTATION_WATER_WEAKNESS)
            || !self.mutations_enabled()
            || self.injuries.is_none()
            || self.hp == 0
        {
            return;
        }
        let weaknesses: Vec<i32> = self
            .mutations()
            .map(|m| m.traits.values.weakness_to_water)
            .filter(|&w| w > 0)
            .collect();
        if weaknesses.is_empty() {
            return;
        }
        let hits: Vec<(crate::BodyPart, i32)> = {
            let Some(exposure) = self.environment.as_ref().map(|e| &e.exposure) else {
                return;
            };
            let damage_for = |wetness: u8| -> i32 {
                let ratio = f32::from(wetness) / 100.0;
                weaknesses
                    .iter()
                    .map(|&w| (w as f32 * ratio) as i32)
                    .filter(|&d| d > 0)
                    .sum()
            };
            if let Some(parts) = &exposure.parts {
                parts
                    .iter()
                    .filter_map(|p| {
                        let dmg = damage_for(p.wetness);
                        (dmg > 0).then_some((p.part.main(), dmg))
                    })
                    .collect()
            } else {
                let dmg = damage_for(exposure.wetness);
                if dmg > 0 {
                    crate::BodyPart::MAIN
                        .into_iter()
                        .map(|p| (p, dmg))
                        .collect()
                } else {
                    Vec::new()
                }
            }
        };
        for (part, dmg) in hits {
            self.effect_damage(part, dmg, true);
        }
    }

    pub fn local_temperature_c(&self) -> Option<f32> {
        let ambient = self
            .terrain_temperature_c()
            .or_else(|| self.weather().map(|w| w.temperature_c))?;
        if self.hazard_fields_enabled() {
            let (_, offset) = self.field_temperature(false);
            return Some(ambient + offset as f32 / 1.8);
        }
        Some(ambient)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Catalog, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn before_sunset() -> World<'static> {
        let data = crate::catalog::checkout::data();
        let calendar = Calendar::from_bn_turn(15 * 86_400 + 20 * 3_600 - 1);
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_dirt"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_environment(calendar, 7).unwrap();
        w
    }

    /// An import at 19:59:59 samples sunset one second into play. Check that
    /// a long wait, split waits and reload all keep that sample until the
    /// first full minute of play, even on the last partial turn.
    #[test]
    fn an_offset_clock_samples_weather_at_both_minute_boundaries() {
        let mut split = before_sunset();
        let before = split.weather().unwrap().clone();
        split.advance_time(100).unwrap();
        let sunset = split.weather().unwrap().clone();
        assert_ne!(before, sunset);
        assert_eq!(sunset.id, "sunny");
        split.advance_time(5_899).unwrap();
        assert_eq!(split.weather(), Some(&sunset));

        let mut single = before_sunset();
        single.advance_time(5_999).unwrap();
        assert_eq!(single.weather(), Some(&sunset));
        let mut resumed = before_sunset();
        resumed
            .restore_snapshot(&split.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.weather(), Some(&sunset));
        resumed.advance_time(1).unwrap();
        assert_eq!(resumed.weather().unwrap().id, "clear");
    }

    /// A time jump past sunset must use the same clock as a wait. Force a
    /// different sky afterwards to check that reload also honors overrides.
    #[test]
    fn a_debug_jump_keeps_the_sunset_sample_until_overridden() {
        let mut w = before_sunset();
        assert!(w.unlock_debug_menu());
        w.debug_advance_seconds(2).unwrap();
        assert_eq!(w.weather().unwrap().id, "sunny");
        w.debug_set_weather("cloudy").unwrap();
        assert_eq!(w.weather().unwrap().id, "cloudy");
        let mut resumed = before_sunset();
        resumed
            .restore_snapshot(&w.snapshot().unwrap(), |_| unreachable!())
            .unwrap();
        assert_eq!(resumed.weather(), w.weather());
    }

    /// Checks: `UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE` blends `z = -1`
    /// by 50%, `z = -2` by 25%, leaves `z = -3` at annual average, stays inert
    /// on pre-gate `0.238.0`, and is marked applied in `Catalog::options()`.
    /// Why: `#361`. How: load option=true catalog and compare elevations.
    #[test]
    fn underground_dynamic_temperature_blends_with_surface_in_wave() {
        let data = Catalog::from_json(
            &json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2},
                {"type":"EXTERNAL_OPTION","name":"UNDERGROUND_TEMPERATURE_INFLUENCED_BY_SURFACE","stype":"bool","value":true}
            ])
            .to_string(),
        )
        .unwrap();
        assert!(data.options().without_effect(&[]).next().is_none());

        let make = |wave: Wave| -> World<'_> {
            let spec: MapSpec =
                serde_json::from_value(json!({"rows":["..."],"fill_ter":"t_floor"})).unwrap();
            let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(Survivor::new(&data)).unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
                .unwrap();
            w
        };
        let w = make(Wave::CURRENT);
        let surface_c = w.weather().unwrap().temperature_c;
        assert!((w.underground_base_c(-1) - (6. + 0.5 * (surface_c - 6.))).abs() < 0.001);
        assert!((w.underground_base_c(-2) - (6. + 0.25 * (surface_c - 6.))).abs() < 0.001);
        assert_eq!(w.underground_base_c(-3), 6.);
        assert_eq!(w.underground_base_f(-3), 42);

        let old = make(Wave::of_release("0.238.0").unwrap());
        assert_eq!(old.underground_base_c(-1), 6.);
        assert_eq!(old.underground_base_c(-2), 6.);
        assert_eq!(old.underground_base_f(-1), 42);
    }
}
