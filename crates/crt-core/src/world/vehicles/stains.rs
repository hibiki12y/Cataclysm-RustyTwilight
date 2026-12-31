//! Blood on the parts of a vehicle, and the rain that washes it off, after BN
//! `vehicle::do_environmental_effects`. A part with more than [`SOAKED`] is
//! drawn red.

use super::{
    systems::{Case, System},
    World,
};
use crate::{world::gates, MOVES_PER_TURN};
use anyhow::{ensure, Result};

/// BN `vehicle_display.cpp`: above this the mount is red, not light red.
pub const SOAKED: u32 = 200;

pub(super) const BLOOD: System = System {
    name: "blood",
    wave: gates::B_VEHICLE_PARTS,
    check: Some(check),
    pass,
    ..System::NONE
};

/// Rain takes one unit each second.
fn washed(blood: u32, seconds: u64) -> u32 {
    blood.saturating_sub(u32::try_from(seconds).unwrap_or(u32::MAX))
}

impl World<'_> {
    /// The most blood on a part of the mount at `at`, 0 without any.
    pub fn vehicle_stain(&self, at: crate::Point) -> u32 {
        let Some(v) = self.vehicle_at(at) else {
            return 0;
        };
        v.parts
            .iter()
            .filter(|p| v.position(p.offset) == Some(at))
            .map(|p| p.systems.blood)
            .max()
            .unwrap_or(0)
    }

    /// The seconds since `start` of rain that washes, at most `enough`. The
    /// weather of a minute is the one at its start, however a wait is split.
    fn rained(&self, start: u64, enough: u64) -> u64 {
        let Some(environment) = &self.environment else {
            return 0;
        };
        let second = u64::from(MOVES_PER_TURN);
        let (mut from, to) = (start / second, self.elapsed_moves / second);
        let mut wet = 0;
        while from < to && wet < enough {
            let minute = from / 60 * 60;
            let next = to.min(minute + 60);
            let weather = self.map.catalog().weather_at(
                environment.calendar,
                environment.seed,
                minute * second,
            );
            // BN skips very light rain.
            if weather.rain && weather.precipitation >= 2 {
                wet += next - from;
            }
            from = next;
        }
        wet.min(enough)
    }
}

/// Wash the parts under the open sky. The roof of the vehicle itself does not
/// count, as in BN `is_outside`.
fn pass(world: &mut World<'_>, id: u32, start: u64) {
    let Some(v) = world.vehicle(id) else { return };
    let most = v.parts.iter().map(|p| p.systems.blood).max().unwrap_or(0);
    if most == 0 {
        return;
    }
    let wet = world.rained(start, u64::from(most));
    let Some(map) = world.zone_map(world.sky_zone(v)).filter(|_| wet > 0) else {
        return;
    };
    let outside: Vec<usize> = (0..v.parts.len())
        .filter(|&i| v.parts[i].systems.blood > 0)
        .filter(|&i| {
            v.position(v.parts[i].offset)
                .is_some_and(|at| map.at(at).is_some() && map.outdoors(at))
        })
        .collect();
    let v = world.vehicle_mut(id);
    for i in outside {
        v.parts[i].systems.blood = washed(v.parts[i].systems.blood, wet);
    }
}

/// BN keeps blood in an int. Any part may have some, also a broken one.
fn check(case: &Case<'_, '_>) -> Result<()> {
    ensure!(
        case.vehicle
            .parts
            .iter()
            .all(|p| i32::try_from(p.systems.blood).is_ok()),
        "too much blood on a part"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One unit each second, never below nothing, also after a wait longer
    /// than the number can hold.
    #[test]
    fn rain_stops_at_clean() {
        assert_eq!(washed(250, 60), 190);
        assert_eq!(washed(40, 60), 0);
        assert_eq!(washed(40, u64::MAX), 0);
    }
}
