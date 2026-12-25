//! Parked zone field spreading, fuel burning, smoke, and rain collection.
//!
//! Gated strictly on [`gates::SM_PARKED_FIELDS`]. Each parked zone advances
//! deterministically from its own saved timestamp (`parked_at`) with bounded
//! per-call zone count ([`MAX_PARKED_ZONES`]) and time ([`MAX_PARKED_MINUTES`]),
//! reusing the active zone's `Fields::tick`, `burn_second`, and
//! `collect_rain_with` rules without touching the active zone's RNG streams.
use super::{fields::Clock, fields::Habits, Fields, MINUTE, SECOND};
use crate::{gates, random::Random, World};

/// Maximum number of parked zones stepped in a single catch-up call.
pub(super) const MAX_PARKED_ZONES: usize = 32;
/// Maximum minutes caught up per parked zone in a single call.
pub(super) const MAX_PARKED_MINUTES: u64 = 120;

/// FNV-1a mix of the world seed and zone id so every parked zone has its own
/// deterministic RNG independent of the active zone's streams.
fn zone_seed(seed: u64, zone: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ seed;
    for byte in zone.bytes() {
        hash = hash.wrapping_mul(0x0100_0000_01b3) ^ u64::from(byte);
    }
    hash
}

impl World<'_> {
    /// Last evaluated timestamp (in moves) for a parked zone.
    pub(super) fn parked_timestamp(&self, zone: &str) -> u64 {
        self.environment
            .as_ref()
            .and_then(|e| e.parked_at.get(zone).copied())
            .or_else(|| self.zones.parked.get(zone).map(|z| z.paused_at))
            .unwrap_or(self.elapsed_moves)
    }

    /// Advance up to [`MAX_PARKED_ZONES`] parked zones that are behind `to`,
    /// picking the oldest timestamps first (tie-broken by zone id).
    pub(super) fn advance_parked_fields(&mut self, to: u64) {
        if !self.in_wave(gates::SM_PARKED_FIELDS)
            || self.environment.is_none()
            || self.zones.parked.is_empty()
        {
            return;
        }
        let mut due: Vec<(u64, String)> = self
            .zones
            .parked
            .keys()
            .filter_map(|id| {
                let at = self.parked_timestamp(id);
                (at < to).then(|| (at, id.clone()))
            })
            .collect();
        due.sort();
        due.truncate(MAX_PARKED_ZONES);
        for (_, id) in due {
            self.parked_tick(&id, to);
        }
    }

    /// Catch up a single parked zone up to `to`, capped at
    /// [`MAX_PARKED_MINUTES`] per call. Calling repeatedly with smaller steps
    /// produces the exact same state as a single step covering the same range.
    pub(super) fn parked_tick(&mut self, zone: &str, to: u64) {
        if !self.in_wave(gates::SM_PARKED_FIELDS) || !self.zones.parked.contains_key(zone) {
            return;
        }
        let from = self.parked_timestamp(zone);
        if from >= to {
            return;
        }
        let cap = (from / MINUTE).saturating_add(MAX_PARKED_MINUTES) * MINUTE;
        let target = to.min(cap);
        let (calendar, seed, hazards) = {
            let Some(e) = &self.environment else {
                return;
            };
            (e.calendar, e.seed, e.hazards.is_some())
        };
        let fuel = self.burns_fuel();
        let habits = Habits { hazards, fuel };
        let zseed = zone_seed(seed, zone);

        let parked_fields = {
            let e = self.environment.as_mut().expect("enabled");
            let saved = e.parked.remove(zone).unwrap_or_else(|| {
                let map = &self.zones.parked[zone].map;
                Fields::new(map, fuel)
            });
            std::mem::replace(&mut e.here, saved)
        };

        let result = self.on_floor(zone, |w| {
            let start_sec = from / SECOND;
            let end_sec = target / SECOND;
            let start_min = from / MINUTE;
            let end_min = target / MINUTE;
            let has_fields = w
                .environment
                .as_ref()
                .is_some_and(|e| !e.here.cells.is_empty());
            if !has_fields {
                for minute in (start_min + 1)..=end_min {
                    let weather = w.map.catalog().weather_at(calendar, seed, minute * MINUTE);
                    let mut rain_rng = Random(zseed ^ 0x6675_6e6e_656c_7300 ^ minute);
                    w.collect_rain_with(&weather, Some(&mut rain_rng));
                }
                return Ok(());
            }
            for sec in (start_sec + 1)..=end_sec {
                if fuel {
                    let has_fire = w.environment.as_ref().is_some_and(|e| {
                        e.here
                            .cells
                            .values()
                            .any(|c| c.contains_key(&crate::FieldKind::Fire))
                    });
                    if has_fire {
                        let weather = w.map.catalog().weather_at(calendar, seed, sec * SECOND);
                        let rain = if weather.rain {
                            i64::from(weather.precipitation)
                        } else {
                            0
                        };
                        let clock = Clock {
                            calendar,
                            seed: zseed,
                            from: sec - 1,
                            to: sec,
                            rain,
                        };
                        let held: Vec<u32> = w
                            .environment
                            .as_ref()
                            .expect("enabled")
                            .here
                            .cells
                            .keys()
                            .copied()
                            .collect();
                        w.burn_second_local(&clock, &held);
                    }
                }
                if sec % 60 == 0 {
                    let minute = sec / 60;
                    let weather = w.map.catalog().weather_at(calendar, seed, sec * SECOND);
                    let mut field_rng = Random(zseed ^ 0x6669_656c_6473_0000 ^ minute);
                    let e = w.environment.as_mut().expect("enabled");
                    e.here.tick(&w.map, &weather, &mut field_rng, habits);
                    let mut rain_rng = Random(zseed ^ 0x6675_6e6e_656c_7300 ^ minute);
                    w.collect_rain_with(&weather, Some(&mut rain_rng));
                }
            }
            Ok(())
        });

        let e = self.environment.as_mut().expect("enabled");
        let updated = std::mem::replace(&mut e.here, parked_fields);
        e.parked.insert(zone.into(), updated);
        if result.is_ok() {
            e.parked_at.insert(zone.into(), target);
        }
    }

    /// Catch up a parked zone completely before the player enters it (bounded
    /// per iteration by [`MAX_PARKED_MINUTES`]).
    pub(super) fn catch_up_parked_zone(&mut self, zone: &str, to: u64) {
        if !self.in_wave(gates::SM_PARKED_FIELDS) || !self.zones.parked.contains_key(zone) {
            return;
        }
        while self.parked_timestamp(zone) < to {
            let before = self.parked_timestamp(zone);
            self.parked_tick(zone, to);
            if self.parked_timestamp(zone) <= before {
                break;
            }
        }
    }

    /// Record the last evaluated time of a newly parked zone.
    pub(super) fn note_parked_zone(&mut self, zone: &str, at: u64) {
        if !self.in_wave(gates::SM_PARKED_FIELDS) {
            return;
        }
        if let Some(e) = &mut self.environment {
            e.parked_at.insert(zone.into(), at);
        }
    }

    /// Remove the parked timestamp when the player returns to `zone`.
    pub(super) fn clear_parked_timestamp(&mut self, zone: &str) {
        if let Some(e) = &mut self.environment {
            e.parked_at.remove(zone);
        }
    }

    /// Put the fields of a parked zone in front, and take them away again.
    pub(in crate::world) fn swap_parked_fields(&mut self, zone: &str) {
        let fuel = self.burns_fuel();
        let Some(e) = &mut self.environment else {
            return;
        };
        let map = &self.map;
        let fields = e
            .parked
            .entry(zone.into())
            .or_insert_with(|| Fields::new(map, fuel));
        std::mem::swap(&mut e.here, fields);
    }

    /// Read-only accessor for tests and snapshot validation.
    pub fn parked_field_time(&self, zone: &str) -> Option<u64> {
        self.environment.as_ref()?.parked_at.get(zone).copied()
    }
}
