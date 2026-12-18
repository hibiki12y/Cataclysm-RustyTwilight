use crt_core::{Calendar, Season, MOVES_PER_TURN};

const SECOND: u64 = MOVES_PER_TURN as u64;
const MINUTE: u64 = 60 * SECOND;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// INITIAL_DAY is zero-based. Check the displayed spring date, serialized
/// names and the last movement point before the first full second.
#[test]
fn default_start_keeps_subsecond_moves() {
    let calendar = Calendar::default();
    assert_eq!(calendar, Calendar::new(15, 8, 30).unwrap());
    let start = calendar.at(0);
    assert_eq!(start.days, 15);
    assert_eq!(
        (start.year, start.season, start.day),
        (1, Season::Spring, 16)
    );
    assert_eq!((start.hour, start.minute, start.second), (8, 0, 0));
    assert_eq!((start.sunrise_minutes, start.sunset_minutes), (330, 1200));
    assert_eq!((start.light, start.solar_light), (112.5, 112.5));
    assert!(start.is_day && !start.is_night && !start.is_dawn && !start.is_dusk);
    assert_eq!(serde_json::to_value(start).unwrap()["season"], "spring");
    assert_eq!(calendar.at(99), start);
    assert_eq!(calendar.at(100).second, 1);
    assert_eq!(calendar.at(MINUTE - 1).second, 59);
    assert_eq!(calendar.at(MINUTE).minute, 1);
}

/// BN labels each endpoint with both adjoining phases. Probe one movement
/// point before and one whole second after to test inclusive boundaries.
#[test]
fn both_twilight_endpoints_overlap() {
    let calendar = Calendar::new(0, 0, 30).unwrap();
    let flags = |moves| {
        let time = calendar.at(moves);
        [time.is_night, time.is_dawn, time.is_day, time.is_dusk]
    };
    for (i, hour) in [6, 7, 19, 20].into_iter().enumerate() {
        let before = std::array::from_fn(|j| j == i);
        let after = std::array::from_fn(|j| j == (i + 1) % 4);
        let at = hour * HOUR;
        assert_eq!(flags(at - 1), before);
        assert_eq!(flags(at), std::array::from_fn(|j| before[j] || after[j]));
        assert_eq!(flags(at + SECOND), after);
    }
    let first = calendar.at(6 * HOUR + SECOND);
    assert_eq!(first.light, 1.0275);
    let dawn = calendar.at(6 * HOUR + 30 * MINUTE);
    assert_eq!((dawn.light, dawn.solar_light), (50.5, 50.0));
    let dusk = calendar.at(19 * HOUR + 30 * MINUTE);
    assert_eq!((dusk.light, dusk.solar_light), (51.5, 50.0));
}

/// Check the four season boundaries and the first morning in year two.
/// Spring days 25 and 26 expose BN's truncation after floating-point interpolation.
#[test]
fn seasons_change_at_midnight_and_shift_the_sun() {
    let calendar = Calendar::default();
    for (days, year, season, sunrise, sunset, light) in [
        (30, 1, Season::Summer, 300, 1260, 125.0),
        (60, 1, Season::Autumn, 360, 1140, 100.0),
        (90, 1, Season::Winter, 420, 1020, 75.0),
        (120, 2, Season::Spring, 360, 1140, 100.0),
    ] {
        let moves = (days - 15) * DAY - 8 * HOUR;
        let last = calendar.at(moves - 1);
        assert_eq!(
            (last.day, last.hour, last.minute, last.second),
            (30, 23, 59, 59)
        );
        let date = calendar.at(moves);
        assert_eq!(
            (date.days, date.year, date.season, date.day),
            (days, year, season, 1)
        );
        assert_eq!((date.hour, date.minute, date.second), (0, 0, 0));
        assert_eq!(
            (date.sunrise_minutes, date.sunset_minutes),
            (sunrise, sunset)
        );
        assert_eq!(calendar.at(moves + 12 * HOUR).light, light);
    }
    assert_eq!(calendar.at(9 * DAY).sunrise_minutes, 311);
    assert_eq!(calendar.at(10 * DAY).sunset_minutes, 1239);
}

/// A moon phase lasts through midnight. Even the brightest full moon
/// should not power a panel before morning.
#[test]
fn noon_changes_the_phase_but_midnight_keeps_the_same_light() {
    let calendar = Calendar::default();
    assert_eq!(calendar.at(4 * HOUR - 1).moon_phase, 4);
    assert_eq!(calendar.at(4 * HOUR).moon_phase, 5);
    let midnight = 16 * HOUR;
    let before = calendar.at(midnight - 1);
    let after = calendar.at(midnight);
    assert_eq!(before.moon_phase, after.moon_phase);
    assert_eq!((after.light, after.solar_light), (7.0, 0.0));
    assert_eq!(before.light, after.light);
    let full = calendar.at(10 * DAY - 8 * HOUR);
    assert_eq!(
        (full.moon_phase, full.light, full.solar_light),
        (4, 10.0, 0.0)
    );
    let new = calendar.at(105 * DAY - 8 * HOUR);
    assert_eq!((new.moon_phase, new.light, new.solar_light), (0, 1.0, 0.0));
}

/// The seven-minute interval starts two minutes into its cycle at spawn.
/// Splitting at (and either side of) its next boundary must count it once.
#[test]
fn periodic_work_is_anchored_to_world_time() {
    let calendar = Calendar::default();
    let tick = 5 * MINUTE;
    assert_eq!(calendar.next_tick(0, 420), Some(tick));
    assert_eq!(calendar.next_tick(tick - 1, 420), Some(tick));
    assert_eq!(calendar.next_tick(tick, 420), Some(tick + 7 * MINUTE));
    assert_eq!(calendar.ticks_between(0, tick - 1, 420), 0);
    assert_eq!(calendar.ticks_between(tick - 1, tick, 420), 1);
    assert_eq!(calendar.ticks_between(tick, tick + 1, 420), 0);
    let end = 1_307 * DAY + tick + 99;
    for period in [1, 60, 420, 3600, 86_400, 120 * 86_400] {
        let total = calendar.ticks_between(0, end, period);
        for cut in [0, 31, tick - 1, tick, tick + 1, DAY, end] {
            assert_eq!(
                total,
                calendar.ticks_between(0, cut, period) + calendar.ticks_between(cut, end, period)
            );
        }
    }
    assert_eq!(calendar.next_tick(0, 86_400), Some(16 * HOUR));
    assert_eq!(calendar.ticks_between(0, end, 86_400), 1_307);
    assert_eq!(calendar.ticks_between(0, end, 120 * 86_400), 11);
    assert_eq!(calendar.ticks_between(end, 0, 1), 0);
    assert_eq!(calendar.ticks_between(0, end, 0), 0);
    assert_eq!(calendar.next_tick(0, 0), None);
}

/// At the final representable tick, account for the last fifteen partial
/// movement points without overflowing the counter or scheduling a past tick.
#[test]
fn maximum_elapsed_time_keeps_the_last_boundary() {
    let calendar = Calendar::default();
    let last = u64::MAX - 15;
    assert_eq!(calendar.next_tick(last - 1, 1), Some(last));
    assert_eq!(calendar.next_tick(last, 1), None);
    assert_eq!(calendar.next_tick(u64::MAX, 1), None);
    assert_eq!(calendar.next_tick(0, u64::MAX), None);
    assert_eq!(calendar.ticks_between(0, u64::MAX, 1), u64::MAX / 100);
    assert_eq!(calendar.ticks_between(last - 1, u64::MAX, 1), 1);
    let date = calendar.at(u64::MAX);
    assert_eq!(date, calendar.at(last));
    assert_eq!(date.days, 2_135_039_823_361);
    assert_eq!(
        (date.year, date.season, date.day),
        (17_791_998_529, Season::Spring, 2)
    );
    assert_eq!((date.hour, date.minute, date.second), (8, 18, 36));
}

/// Check the legal extremes of BN's season length and a delayed scenario
/// that spawns just before a new year on the shortest calendar.
#[test]
fn scenario_start_respects_calendar_bounds() {
    assert!(Calendar::new(0, 24, 30).is_err());
    assert!(Calendar::new(0, 0, 13).is_err());
    assert!(Calendar::new(0, 0, 128).is_err());
    assert_eq!(Calendar::new(126, 0, 127).unwrap().at(0).day, 127);
    let calendar = Calendar::new(55, 23, 14).unwrap();
    assert_eq!(calendar.at(0).season, Season::Winter);
    assert_eq!(calendar.next_tick(0, 56 * 86_400), Some(HOUR));
    let spring = calendar.at(HOUR);
    assert_eq!(
        (spring.year, spring.season, spring.day),
        (2, Season::Spring, 1)
    );
    assert_eq!(calendar.at(HOUR + 12 * HOUR).moon_phase, 2);
}

/// Save one movement point before year six, beyond a 32-bit clock. A
/// reload in a second zone must reach the same midnight exactly once.
#[test]
fn one_move_to_new_year_survives_a_parked_zone_and_snapshot() -> anyhow::Result<()> {
    use crt_core::{Catalog, MapSpec, Point, World, WorldSnapshot};

    let data = Catalog::from_json(
        r#"[{"type":"terrain","id":"floor","name":"floor","move_cost":2,"symbol":"."}]"#,
    )?;
    let map: MapSpec = serde_json::from_str(r#"{"rows":[".."],"fill_ter":"floor"}"#)?;
    let fresh = || World::new(map.build(&data)?, Point { x: 0, y: 0 });
    let calendar = Calendar::default();
    let midnight = (600 - 15) * DAY - 8 * HOUR;
    let mut live = fresh()?;
    live.advance_time(u32::MAX)?;
    live.enter_zone("town", Some(fresh()?))?;
    live.advance_time(u32::try_from(midnight - 1 - u64::from(u32::MAX))?)?;
    let saved: WorldSnapshot = serde_json::from_slice(&serde_json::to_vec(&live.snapshot()?)?)?;
    let mut resumed = fresh()?;
    resumed.restore_snapshot(&saved, |id| {
        assert_eq!(id, "town");
        fresh()
    })?;
    for world in [&mut live, &mut resumed] {
        let before = world.elapsed_moves();
        assert_eq!(calendar.at(before).year, 5);
        assert_eq!(calendar.next_tick(before, 86_400), Some(midnight));
        world.advance_time(1)?;
        let now = world.elapsed_moves();
        assert_eq!(calendar.ticks_between(before, now, 86_400), 1);
        let date = calendar.at(now);
        assert_eq!((date.year, date.season, date.day), (6, Season::Spring, 1));
        assert_eq!((date.hour, date.minute, date.second), (0, 0, 0));
        world.enter_zone("valley", None)?;
        world.advance_time(1)?;
        assert_eq!(
            calendar.ticks_between(now, world.elapsed_moves(), 86_400),
            0
        );
    }
    assert_eq!(
        serde_json::to_vec(&live.snapshot()?)?,
        serde_json::to_vec(&resumed.snapshot()?)?
    );
    Ok(())
}
