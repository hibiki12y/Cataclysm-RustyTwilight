//! BN's arithmetic of active furniture (`active_tile_data.cpp`). Every clock
//! is a signed turn and every division truncates toward zero, as in C++.
//! Nothing here needs a world.

use crate::Direction;

/// The interval that one update covers, from the clock of the tile.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    pub last: i64,
    pub now: i64,
}

impl Span {
    /// `calendar::ticks_between`. It is negative for a clock in the future.
    pub fn ticks(&self, period: i64) -> i64 {
        if period <= 0 {
            0
        } else {
            self.now / period - self.last / period
        }
    }

    /// The bounds that solar panels sample, aligned to ten minutes.
    pub fn solar(&self) -> Option<(i64, i64)> {
        let (from, to) = (self.last / 600 * 600, self.now / 600 * 600);
        (from < to).then_some((from, to))
    }
}

/// `weather::sum_conditions`: a sample at the start of each step. The step
/// is one hour while more than seven days remain, then one minute, and one
/// turn below ten turns.
pub(super) fn sunlight(from: i64, to: i64, light: impl Fn(i64) -> f32) -> f32 {
    let mut sum = 0.0f32;
    let mut turn = from;
    while turn < to {
        let left = to - turn;
        let step = if left < 10 {
            1
        } else if left > 7 * 86_400 {
            3_600
        } else {
            60
        };
        sum += light(turn).max(0.0).trunc() * step as f32;
        turn += step;
    }
    sum
}

/// The sum is a `float`, the product a `double`, then one `float` again.
pub(super) fn solar_kj(watts: u32, sunlight: f32) -> u64 {
    let product = (f64::from(watts) * (f64::from(sunlight) / 100.0)) as f32;
    ((product as i64) / 1000).clamp(0, i64::from(i32::MAX)) as u64
}

/// What one turbine sees of the wind.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wind {
    pub global: f64,
    pub z: i32,
    pub forest: bool,
    pub blocked: bool,
}

/// `get_local_windpower` and the output of one turbine of `rated` watts.
pub(super) fn wind_watts(rated: u32, wind: Wind) -> u64 {
    let mut local = wind.global;
    if wind.z < 0 {
        local = 0.0;
    } else {
        if wind.forest {
            local /= 2.0;
        }
        if wind.z > 0 {
            // At most 8 km/h per level.
            local += f64::from(wind.z) * local.min(8.0 / 3.6);
        }
        if wind.blocked {
            local /= 10.0;
        }
    }
    if local <= wind.global / 10.0 {
        0
    } else {
        (f64::from(rated) * local).round() as u64
    }
}

/// BN's `convert_wind_to_coord`: the neighbor whose obstacle stops the wind.
/// Its sectors are uneven.
pub(super) fn upwind(degrees: u16) -> Direction {
    use Direction::*;
    match degrees {
        330.. => North,
        301.. => NorthWest,
        240.. => West,
        211.. => SouthWest,
        150.. => South,
        121.. => SouthEast,
        60.. => East,
        31.. => NorthEast,
        _ => North,
    }
}

/// Each turbine is truncated by itself.
pub(super) fn wind_kj(watts: u64, ticks: i64) -> u64 {
    let kj = i128::from(watts) * 300 * i128::from(ticks) / 1000;
    kj.clamp(0, i128::from(i32::MAX)) as u64
}

pub(super) fn charger_kj(watts: u32, seconds: i64) -> u64 {
    (i128::from(watts) * i128::from(seconds.max(0)) / 1000).min(i128::from(u32::MAX)) as u64
}

/// Seconds that a countdown still runs. Zero or less means that it is due.
/// A saved `ticks` of -1 has not started.
pub(super) fn remaining(ticks: i32, timer: u32, elapsed: i64) -> i64 {
    let ticks = if ticks == -1 {
        i64::from(timer)
    } else {
        i64::from(ticks)
    };
    ticks - elapsed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(last: i64, now: i64) -> Span {
        Span { last, now }
    }

    /// Ticks follow C++ division also for negative and future clocks.
    #[test]
    fn ticks_are_signed_and_truncate_toward_zero() {
        assert_eq!(span(-300, 0).ticks(300), 1);
        assert_eq!(span(-5, 300).ticks(600), 0);
        assert_eq!(span(43800, 43200).ticks(300), -2);
        assert_eq!(span(0, 100).ticks(0), 0);
        assert_eq!(span(43199, 43200).solar(), Some((42600, 43200)));
        assert_eq!(span(43200, 43200).solar(), None);
        assert_eq!(span(50000, 43200).solar(), None);
    }

    /// The steps of BN's sum decide which turns are sampled.
    #[test]
    fn sunlight_samples_by_hour_minute_and_turn() {
        let mark = |t: i64| if t % 3600 == 0 { 1.0 } else { 0.0 };
        assert_eq!(sunlight(0, 120, mark), 60.0);
        assert_eq!(sunlight(0, 9, |_| 2.9), 18.0);
        // Eight days: the first day is sampled once an hour.
        assert_eq!(sunlight(0, 8 * 86_400, mark), (24 * 3600 + 168 * 60) as f32);
        assert_eq!(sunlight(0, 7 * 86_400, mark), (168 * 60) as f32);
    }

    /// The conversion must use the precision of BN: all `f32` gives 38608.
    #[test]
    fn solar_energy_rounds_once_in_double_precision() {
        assert_eq!(solar_kj(40, 96_522_496.0), 38_609);
        assert_eq!(solar_kj(80, 60_000.0), 48);
    }

    /// Forest, height, obstacle and BN's cutoff, then one truncation each.
    #[test]
    fn wind_follows_the_place_of_the_turbine() {
        let wind = |global, z, forest, blocked| {
            wind_watts(
                603,
                Wind {
                    global,
                    z,
                    forest,
                    blocked,
                },
            )
        };
        assert_eq!(wind_kj(wind(1.0, 0, false, false), 1), 180);
        assert_eq!(wind_kj(wind(2.0, 0, true, false), 1), 180);
        assert_eq!(wind(1.0, 1, false, false), 1206);
        assert_eq!(wind(1.0, 0, false, true), 0);
        assert_eq!(wind(1.0, 1, false, true), 121);
        assert_eq!(wind(1.0, -1, false, false), 0);
        assert_eq!(wind_kj(u64::from(u32::MAX), i64::MAX), i32::MAX as u64);
        assert_eq!(wind_kj(603, -2), 0);
    }

    /// The obstacle of a turbine stands where BN looks for it, also at the
    /// forecast directions where an even 45 degree rounding would differ.
    #[test]
    fn upwind_square_follows_the_sectors_of_bn() {
        use Direction::*;
        for (degrees, side) in [
            (0, North),
            (30, North),
            (31, NorthEast),
            (67, East),
            (157, South),
            (247, West),
            (337, North),
        ] {
            assert_eq!(upwind(degrees), side, "{degrees}");
        }
    }

    /// A countdown keeps its saved rest, also a longer one than its timer.
    #[test]
    fn countdowns_keep_the_saved_rest() {
        assert_eq!(remaining(4, 5, 1), 3);
        assert_eq!(remaining(-1, 5, 1), 4);
        assert_eq!(remaining(8, 5, 1), 7);
        assert_eq!(remaining(4, 5, -100), 104);
        assert!(remaining(3, 5, 5) <= 0);
    }
}
