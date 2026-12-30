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
        self.advance_parked_fields_with_options(
            to,
            crate::parallel::Options::new(crate::parallel::PoolKind::Turn),
        );
    }

    /// Parallel-capable variant of [`Self::advance_parked_fields`]. Detached
    /// non-fire, rain-no-op zones step concurrently using their independent
    /// per-zone `zone_seed` streams when at least `4` zones qualify.
    pub(super) fn advance_parked_fields_with_options(
        &mut self,
        to: u64,
        opts: crate::parallel::Options,
    ) {
        if !self.in_wave(gates::SM_PARKED_FIELDS)
            || self.environment.is_none()
            || self.zones.parked.is_empty()
        {
            return;
        }
        let fuel = self.burns_fuel();
        let trap_rain = self.trap_effects_enabled();

        // Zero-allocation fast path: when every parked zone is within `MAX_PARKED_ZONES`
        // and each due zone needs only a timestamp advance (same minute with no fire,
        // or empty fields with no rain-collecting ground containers), update `parked_at`
        // in place without allocating a `Vec` or cloning any zone keys.
        if self.zones.parked.len() <= MAX_PARKED_ZONES {
            let can_fast_path = {
                let e = self.environment.as_ref().expect("enabled");
                e.parked_at.len() == self.zones.parked.len()
                    && e.parked.len() == self.zones.parked.len()
                    && e.parked_at.iter().zip(e.parked.iter()).all(
                        |((at_k, &from), (f_k, saved))| {
                            if at_k != f_k {
                                return false;
                            }
                            if from >= to {
                                return true;
                            }
                            let cap = (from / MINUTE).saturating_add(MAX_PARKED_MINUTES) * MINUTE;
                            let target = to.min(cap);
                            if from / MINUTE == target / MINUTE {
                                !fuel || !saved.has_fire_cached()
                            } else {
                                saved.cells.is_empty()
                                    && !(trap_rain
                                        && self.zones.parked.get(at_k).is_some_and(|z| {
                                            z.ground.has_ground_batch(|b| {
                                                b.position.is_some()
                                                    && self
                                                        .item_definition(b.kind)
                                                        .is_some_and(|d| d.container.is_some())
                                            })
                                        }))
                            }
                        },
                    )
            };
            if can_fast_path {
                let e = self.environment.as_mut().expect("enabled");
                for at in e.parked_at.values_mut() {
                    if *at < to {
                        let cap = (*at / MINUTE).saturating_add(MAX_PARKED_MINUTES) * MINUTE;
                        *at = to.min(cap);
                    }
                }
                return;
            }
        }

        // Borrow `&str` zone keys while selecting the oldest `MAX_PARKED_ZONES` due zones,
        // updating timestamp-only zones in place and only cloning keys that need field/rain work.
        let due_work: Vec<(u64, String)> = {
            let mut due: Vec<(u64, &str)> = self
                .zones
                .parked
                .keys()
                .filter_map(|id| {
                    let at = self.parked_timestamp(id);
                    (at < to).then_some((at, id.as_str()))
                })
                .collect();
            if due.len() > MAX_PARKED_ZONES {
                due.select_nth_unstable(MAX_PARKED_ZONES);
                due.truncate(MAX_PARKED_ZONES);
            }
            due.sort_unstable();
            let mut work = Vec::new();
            let data = self.map.catalog();
            let parked_zones = &self.zones.parked;
            let e = self.environment.as_mut().expect("enabled");
            for (from, id) in due {
                let cap = (from / MINUTE).saturating_add(MAX_PARKED_MINUTES) * MINUTE;
                let target = to.min(cap);
                let skip = match e.parked.get(id) {
                    Some(saved) if from / MINUTE == target / MINUTE => {
                        !fuel || !saved.has_fire_cached()
                    }
                    Some(saved) if saved.cells.is_empty() => {
                        !(trap_rain
                            && parked_zones[id].ground.has_ground_batch(|b| {
                                b.position.is_some()
                                    && data
                                        .definition_for_item(b.kind)
                                        .is_some_and(|d| d.container.is_some())
                            }))
                    }
                    _ => false,
                };
                if skip {
                    if let Some(slot) = e.parked_at.get_mut(id) {
                        *slot = target;
                    } else {
                        e.parked_at.insert(id.to_owned(), target);
                    }
                } else {
                    work.push((from, id.to_owned()));
                }
            }
            work
        };
        if due_work.is_empty() {
            return;
        }
        if opts.threads <= 1 || due_work.len() < 4 {
            for (_, id) in due_work {
                self.parked_tick(&id, to);
            }
            return;
        }

        struct ParkedJob {
            id: String,
            from: u64,
            target: u64,
            fields: Fields,
        }

        let (calendar, seed, hazards) = {
            let e = self.environment.as_ref().expect("enabled");
            (e.calendar, e.seed, e.hazards.is_some())
        };
        let habits = Habits { hazards, fuel };
        let catalog = self.map.catalog();
        let mut parallel_jobs = Vec::new();
        let mut serial_due: Vec<(u64, String)> = Vec::new();
        for (from, id) in due_work {
            let cap = (from / MINUTE).saturating_add(MAX_PARKED_MINUTES) * MINUTE;
            let target = to.min(cap);
            if from / MINUTE == target / MINUTE {
                if let Some(e) = &mut self.environment {
                    if let Some(saved) = e.parked.get(&id) {
                        if !fuel || !saved.has_fire_cached() {
                            e.parked_at.insert(id, target);
                            continue;
                        }
                    }
                }
                serial_due.push((from, id));
                continue;
            }
            let may_collect_rain = trap_rain
                && self.zones.parked[&id].ground.has_ground_batch(|b| {
                    b.position.is_some()
                        && self
                            .item_definition(b.kind)
                            .is_some_and(|d| d.container.is_some())
                });
            if may_collect_rain {
                serial_due.push((from, id));
                continue;
            }
            let existing = self
                .environment
                .as_mut()
                .expect("enabled")
                .parked
                .remove(&id);
            let mut saved = match existing {
                Some(fields) => std::sync::Arc::try_unwrap(fields).unwrap_or_else(|a| (*a).clone()),
                None => Fields::new(&self.zones.parked[&id].map, fuel),
            };
            saved.refresh_fire();
            if fuel && saved.has_fire() {
                self.environment
                    .as_mut()
                    .expect("enabled")
                    .parked
                    .insert(id.clone(), std::sync::Arc::new(saved));
                serial_due.push((from, id));
                continue;
            }
            if saved.cells.is_empty() {
                let e = self.environment.as_mut().expect("enabled");
                e.parked.insert(id.clone(), std::sync::Arc::new(saved));
                e.parked_at.insert(id, target);
                continue;
            }
            parallel_jobs.push(ParkedJob {
                id,
                from,
                target,
                fields: saved,
            });
        }

        if parallel_jobs.len() >= 4 {
            let parked_zones = &self.zones.parked;
            crate::parallel::par_for_chunks_mut(&mut parallel_jobs, opts, |_, chunk| {
                for job in chunk {
                    let start_min = job.from / MINUTE;
                    let end_min = job.target / MINUTE;
                    let zseed = zone_seed(seed, &job.id);
                    let map = &parked_zones[&job.id].map;
                    for minute in (start_min + 1)..=end_min {
                        let weather = catalog.weather_at(calendar, seed, minute * MINUTE);
                        let mut field_rng = Random(zseed ^ 0x6669_656c_6473_0000 ^ minute);
                        job.fields.tick(map, &weather, &mut field_rng, habits);
                    }
                    job.fields.refresh_fire();
                }
            });
            let e = self.environment.as_mut().expect("enabled");
            for job in parallel_jobs {
                e.parked
                    .insert(job.id.clone(), std::sync::Arc::new(job.fields));
                e.parked_at.insert(job.id, job.target);
            }
        } else {
            let e = self.environment.as_mut().expect("enabled");
            for job in parallel_jobs {
                e.parked
                    .insert(job.id.clone(), std::sync::Arc::new(job.fields));
                serial_due.push((job.from, job.id));
            }
            serial_due.sort();
        }
        for (_, id) in serial_due {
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
                if let Some(saved) = e.parked.get(zone) {
                    if !fuel || !saved.has_fire_cached() {
                        if let Some(slot) = e.parked_at.get_mut(zone) {
                            *slot = target;
                        } else {
                            e.parked_at.insert(zone.into(), target);
                        }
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
    pub(in crate::world) fn note_parked_zone(&mut self, zone: &str, at: u64) {
        if !self.in_wave(gates::SM_PARKED_FIELDS) {
            return;
        }
        if let Some(e) = &mut self.environment {
            e.parked_at.insert(zone.into(), at);
        }
    }

    /// Remove the parked timestamp when the player returns to `zone`.
    pub(in crate::world) fn clear_parked_timestamp(&mut self, zone: &str) {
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

    /// The floor of the survivor and `zone` have changed places for a while:
    /// keep the fields in front under the name of the floor they belong to.
    pub(in crate::world) fn rename_parked_fields(&mut self, zone: &str, home: &str) {
        let Some(e) = &mut self.environment else {
            return;
        };
        if let Some(fields) = e.parked.remove(zone) {
            e.parked.insert(home.into(), fields);
        }
        if let Some(at) = e.parked_at.remove(zone) {
            e.parked_at.insert(home.into(), at);
        }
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

    /// What: advancing 10 parked zones (8 non-fire, 1 burning fire, 1 empty)
    /// across 2 hours via `advance_parked_fields_with_options` yields
    /// byte-identical `Fields` and `WorldSnapshot` JSON for
    /// `T in [1, 2, 7, 32]` and `DispatchOrder::Reverse`.
    /// Why: `[SAFE-PARALLEL-7]` steps detached non-fire, rain-no-op zones
    /// concurrently using their independent `zone_seed` PRNG streams.
    #[test]
    fn parallel_parked_fields_matches_single_thread_across_thread_counts() {
        use crate::parallel::{DispatchOrder, Options, PoolKind};
        let make_multi = || {
            let spec: MapSpec = serde_json::from_value(json!({
                "rows": vec!["....."; 5],
                "fill_ter": "t_pavement",
            }))
            .unwrap();
            let mut w =
                World::new(spec.build(data()).unwrap(), crate::Point { x: 2, y: 2 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(crate::Survivor::new(data())).unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 99)
                .unwrap();
            for i in 0..10_usize {
                let id = format!("zone_{i:02}");
                let mut other = spec.build(data()).unwrap();
                other.set_elevation(0);
                w.zones.parked.insert(
                    id.clone(),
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
                if i < 8 {
                    fields.add(i as u32 % 25, FieldKind::Blood, 2);
                    fields.add((i as u32 + 3) % 25, FieldKind::Smoke, 3);
                } else if i == 8 {
                    fields.add(12, FieldKind::Fire, 2);
                }
                fields.refresh_fire();
                let e = w.environment.as_mut().unwrap();
                e.parked.insert(id.clone(), std::sync::Arc::new(fields));
                e.parked_at.insert(id, 0);
            }
            w
        };
        let end = 120 * MINUTE;
        let mut baseline = make_multi();
        baseline
            .advance_parked_fields_with_options(end, Options::new(PoolKind::Turn).with_threads(1));
        let baseline_json = serde_json::to_vec(&baseline.snapshot().unwrap()).unwrap();
        for threads in [1, 2, 7, 32] {
            for order in [DispatchOrder::Forward, DispatchOrder::Reverse] {
                let mut w = make_multi();
                w.advance_parked_fields_with_options(
                    end,
                    Options::new(PoolKind::Turn)
                        .with_threads(threads)
                        .with_order(order)
                        .with_grain(2),
                );
                let got_json = serde_json::to_vec(&w.snapshot().unwrap()).unwrap();
                assert_eq!(got_json, baseline_json, "threads={threads} order={order:?}");
            }
        }
    }

    /// What: advancing empty-field parked zones through both the zero-alloc
    /// fast path (`<= MAX_PARKED_ZONES`) and the overflow path (`40 > 32`)
    /// produces byte-identical snapshots to explicit per-zone `parked_tick`.
    /// Why: verifies P1-3 parked-zone key cloning removal never alters
    /// `parked_at` timestamps or selection order across sub- and multi-minute ticks.
    /// How: populate 16 and 40 empty parked zones with staggered timestamps,
    /// step sub-minute (+30s) and multi-minute (+5m), and compare JSON bytes.
    #[test]
    fn empty_parked_zones_fast_path_and_overflow_match_per_zone_tick() {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec!["....."; 5],
            "fill_ter": "t_pavement",
        }))
        .unwrap();
        let build = |count: usize| {
            let mut w =
                World::new(spec.build(data()).unwrap(), crate::Point { x: 2, y: 2 }).unwrap();
            w.enable_wave(Wave::CURRENT).unwrap();
            w.set_survivor(crate::Survivor::new(data())).unwrap();
            w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 55)
                .unwrap();
            for i in 0..count {
                let id = format!("empty_{i:02}");
                let mut other = spec.build(data()).unwrap();
                other.set_elevation(0);
                let paused_at = (i as u64 % 5) * SECOND;
                w.zones.parked.insert(
                    id.clone(),
                    std::sync::Arc::new(crate::world::zones::Zone {
                        map: other,
                        player: crate::Point { x: 2, y: 2 },
                        ground: Default::default(),
                        monsters: Vec::new(),
                        unplaced: 0,
                        charger: None,
                        paused_at,
                    }),
                );
                let mut fields = Fields::default();
                fields.refresh_fire();
                let e = w.environment.as_mut().unwrap();
                e.parked.insert(id.clone(), std::sync::Arc::new(fields));
                e.parked_at.insert(id, paused_at);
            }
            w
        };

        for count in [16usize, 40usize] {
            let mut fast = build(count);
            let mut reference = build(count);
            for target in [30 * SECOND, 5 * MINUTE, 5 * MINUTE + 45 * SECOND] {
                fast.advance_parked_fields(target);
                let mut due: Vec<(u64, String)> = reference
                    .zones
                    .parked
                    .keys()
                    .filter_map(|id| {
                        let at = reference.parked_timestamp(id);
                        (at < target).then(|| (at, id.clone()))
                    })
                    .collect();
                due.sort();
                due.truncate(MAX_PARKED_ZONES);
                for (_, id) in due {
                    reference.parked_tick(&id, target);
                }
                assert_eq!(
                    serde_json::to_vec(&fast.snapshot().unwrap()).unwrap(),
                    serde_json::to_vec(&reference.snapshot().unwrap()).unwrap(),
                    "count={count} target={target}"
                );
            }
        }
    }
}
