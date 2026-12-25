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
        // Fast path 1: no fire (or fuel disabled) and same calendar minute —
        // skip removing from `e.parked` and skip `on_floor` swaps entirely.
        if from / MINUTE == target / MINUTE {
            if let Some(e) = &mut self.environment {
                if let Some(saved) = e.parked.get_mut(zone) {
                    if !fuel || !saved.has_fire_cached() {
                        e.parked_at.insert(zone.into(), target);
                        return;
                    }
                }
            }
        }
        let habits = Habits { hazards, fuel };
        let zseed = zone_seed(seed, zone);

        let parked_fields = {
            let e = self.environment.as_mut().expect("enabled");
            let mut saved = e
                .parked
                .remove(zone)
                .map(|fields| std::sync::Arc::try_unwrap(fields).unwrap_or_else(|a| (*a).clone()))
                .unwrap_or_else(|| {
                    let map = &self.zones.parked[zone].map;
                    Fields::new(map, fuel)
                });
            saved.refresh_fire();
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
            // Fast path 2: without fuel-burning fire, only minute boundaries
            // run work — step by minute (<= 120 iters) instead of by second.
            let has_burning_fire =
                fuel && w.environment.as_ref().is_some_and(|e| e.here.has_fire());
            if !has_burning_fire {
                for minute in (start_min + 1)..=end_min {
                    let weather = w.map.catalog().weather_at(calendar, seed, minute * MINUTE);
                    let mut field_rng = Random(zseed ^ 0x6669_656c_6473_0000 ^ minute);
                    let e = w.environment.as_mut().expect("enabled");
                    e.here.tick(&w.map, &weather, &mut field_rng, habits);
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
        let mut updated = std::mem::replace(&mut e.here, parked_fields);
        updated.refresh_fire();
        e.parked.insert(zone.into(), std::sync::Arc::new(updated));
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
            .or_insert_with(|| std::sync::Arc::new(Fields::new(map, fuel)));
        std::mem::swap(&mut e.here, std::sync::Arc::make_mut(fields));
        std::sync::Arc::make_mut(e.parked.get_mut(zone).expect("inserted")).refresh_fire();
    }

    /// Read-only accessor for tests and snapshot validation.
    pub fn parked_field_time(&self, zone: &str) -> Option<u64> {
        self.environment.as_ref()?.parked_at.get(zone).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, Calendar, FieldKind, MapSpec, Wave};
    use serde_json::json;

    fn make_parked_world(with_fire: bool) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["....."; 5],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data()).unwrap(), crate::Point { x: 2, y: 2 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(data())).unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        let mut other = spec.build(data()).unwrap();
        other.set_elevation(0);
        w.zones.parked.insert(
            "yard".into(),
            std::sync::Arc::new(crate::world::zones::Zone {
                map: other,
                player: crate::Point { x: 2, y: 2 },
                ground: Default::default(),
                monsters: Vec::new(),
                unplaced: 0,
                charger: None,
                paused_at: 0,
            }),
        );
        let mut fields = Fields::default();
        fields.add(0, FieldKind::Blood, 2);
        fields.add(6, FieldKind::Smoke, 3);
        if with_fire {
            fields.add(12, FieldKind::Fire, 2);
        }
        fields.refresh_fire();
        let e = w.environment.as_mut().unwrap();
        e.parked.insert("yard".into(), std::sync::Arc::new(fields));
        e.parked_at.insert("yard".into(), 0);
        w
    }

    /// What: minute-stepped and sub-minute cached `parked_tick` produce
    /// identical `Fields` JSON and timestamps to per-second stepping.
    /// Why: `[SAFE-2]` must not alter decay, fire, rain, or save serialization.
    #[test]
    fn parked_tick_fast_paths_match_per_second_stepping() {
        for with_fire in [false, true] {
            let mut stepped = make_parked_world(with_fire);
            let mut jumped = make_parked_world(with_fire);
            let end = 10 * MINUTE;
            let mut t = 0;
            while t < end {
                t += SECOND;
                stepped.parked_tick("yard", t);
            }
            jumped.parked_tick("yard", end);
            let a = serde_json::to_value(
                stepped
                    .environment
                    .as_ref()
                    .unwrap()
                    .parked
                    .get("yard")
                    .map(std::sync::Arc::as_ref),
            )
            .unwrap();
            let b = serde_json::to_value(
                jumped
                    .environment
                    .as_ref()
                    .unwrap()
                    .parked
                    .get("yard")
                    .map(std::sync::Arc::as_ref),
            )
            .unwrap();
            assert_eq!(a, b, "with_fire={with_fire}");
            assert_eq!(
                stepped.parked_field_time("yard"),
                jumped.parked_field_time("yard")
            );
            // Verify Fields stays a flat JSON map (no wrapper object).
            assert!(a
                .as_object()
                .unwrap()
                .keys()
                .all(|k| k.parse::<u32>().is_ok()));
        }
    }

    /// What: sub-minute `parked_tick` still burns fire after (a) parking an
    /// empty zone, re-entering it, lighting fire, and leaving again, and
    /// (b) calling `Fields::set` directly on a parked zone with `fire_tiles == Some(0)`.
    /// Why: stale `fire_tiles == Some(0)` previously skipped burning for up to 59 s.
    #[test]
    fn parked_fire_cache_refreshes_on_reentry_and_direct_set() {
        // (a) park empty -> enter -> light fire -> leave -> sub-minute parked_tick.
        let mut reentered = make_parked_world(false);
        assert!(reentered.burns_fuel());
        let initial_fire = super::super::fields::Cloud {
            intensity: 2,
            age: 0,
        };
        reentered.enter_environment("home", "yard", 0);
        reentered
            .environment
            .as_mut()
            .unwrap()
            .here
            .set(12, FieldKind::Fire, initial_fire);
        reentered.enter_environment("yard", "home", 0);
        let before_reentry = serde_json::to_value(
            reentered
                .environment
                .as_ref()
                .unwrap()
                .parked
                .get("yard")
                .map(std::sync::Arc::as_ref),
        )
        .unwrap();
        reentered.parked_tick("yard", 30 * SECOND);
        let after_reentry = serde_json::to_value(
            reentered
                .environment
                .as_ref()
                .unwrap()
                .parked
                .get("yard")
                .map(std::sync::Arc::as_ref),
        )
        .unwrap();
        assert_ne!(
            before_reentry, after_reentry,
            "re-entered zone fire must burn within the first minute"
        );
        let mut ref_a = make_parked_world(true);
        let mut t = 0;
        while t < 30 * SECOND {
            t += SECOND;
            ref_a.parked_tick("yard", t);
        }
        assert_eq!(
            after_reentry,
            serde_json::to_value(
                ref_a
                    .environment
                    .as_ref()
                    .unwrap()
                    .parked
                    .get("yard")
                    .map(std::sync::Arc::as_ref)
            )
            .unwrap()
        );

        // (b) direct Fields::set on a parked zone cached with fire_tiles == Some(0).
        let mut direct = make_parked_world(false);
        std::sync::Arc::make_mut(
            direct
                .environment
                .as_mut()
                .unwrap()
                .parked
                .get_mut("yard")
                .unwrap(),
        )
        .set(12, FieldKind::Fire, initial_fire);
        let before_direct = serde_json::to_value(
            direct
                .environment
                .as_ref()
                .unwrap()
                .parked
                .get("yard")
                .map(std::sync::Arc::as_ref),
        )
        .unwrap();
        direct.parked_tick("yard", SECOND);
        let after_direct = serde_json::to_value(
            direct
                .environment
                .as_ref()
                .unwrap()
                .parked
                .get("yard")
                .map(std::sync::Arc::as_ref),
        )
        .unwrap();
        assert_ne!(
            before_direct, after_direct,
            "direct parked Fire insert must invalidate fire_tiles"
        );
        let mut ref_b = make_parked_world(true);
        ref_b.parked_tick("yard", SECOND);
        assert_eq!(
            after_direct,
            serde_json::to_value(
                ref_b
                    .environment
                    .as_ref()
                    .unwrap()
                    .parked
                    .get("yard")
                    .map(std::sync::Arc::as_ref)
            )
            .unwrap()
        );
    }
}
