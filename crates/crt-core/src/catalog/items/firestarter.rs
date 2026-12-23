//! BN's `firestarter_actor` without the world: its parameters and formulas.

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;

/// BN moves of one turn.
const TURN: f64 = 100.;

/// `moves`, `moves_slow` and `need_sunlight` of the action.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Firestarter {
    pub moves: u32,
    pub moves_slow: u32,
    pub need_sunlight: bool,
}

/// The best fuel on a square. Whatever burns is at least `Slow`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Fuel {
    Slow,
    Middle,
    Fast,
}

impl Firestarter {
    pub(super) fn read(value: &Value) -> Result<Self> {
        let number = |key: &str, default: u32| -> Result<u32> {
            value.get(key).map_or(Ok(default), |v| {
                v.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| i32::try_from(n).is_ok())
                    .with_context(|| format!("invalid {key}"))
            })
        };
        let moves = number("moves", 100)?;
        let need_sunlight = value
            .get("need_sunlight")
            .map_or(Ok(false), |v| v.as_bool().context("invalid need_sunlight"))?;
        let moves_slow = number("moves_slow", moves.saturating_mul(10))?;
        // The formulas add both and count in whole turns.
        ensure!(i32::try_from(moves_slow).is_ok(), "invalid moves_slow");
        Ok(Self {
            moves,
            moves_slow,
            need_sunlight,
        })
    }

    /// BN `moves_cost_by_fuel`.
    pub fn base_moves(&self, fuel: Fuel) -> u32 {
        match fuel {
            Fuel::Fast => self.moves,
            Fuel::Middle => (self.moves_slow + self.moves) / 2,
            Fuel::Slow => self.moves_slow,
        }
    }

    /// The moves of `firestarter_actor::use`. `light` is the sun power, and 1
    /// for a tool without `need_sunlight`.
    pub fn use_moves(&self, fuel: Fuel, survival: u8, light: f32) -> u32 {
        let base = self.base_moves(fuel);
        let floor = (1. + f64::from(base) / TURN).sqrt() * TURN;
        let floor = base.min(floor as u32);
        let fast = (base as f32 * modifier(survival)) as u32;
        (floor.max(fast) as f32 / light) as u32
    }

    /// The practice after a long ignition.
    pub fn gain(&self, survival: u8) -> u32 {
        (f64::from(modifier(survival)) + f64::from(self.moves) / TURN + 2.) as u32
    }
}

fn modifier(survival: u8) -> f32 {
    0.8_f64.powi(i32::from(survival.min(5))) as f32
}

/// `light_mod` of a place that lets a lens work, from the sky light.
pub fn sun_power(level: f32) -> f32 {
    if level < 60. {
        return 0.;
    }
    f64::from(level / 80.).powi(8) as f32
}

/// `moves_left` after one turn in this light.
pub fn after_turn(left: i32, light: f32) -> i32 {
    (left as f32 - light * TURN as f32) as i32
}

/// The turns that are left at this light, at least one.
pub fn turns(left: u32, light: f32) -> u32 {
    let step = ((light * TURN as f32).ceil() as u32).max(1);
    left.div_ceil(step).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(moves: u32, moves_slow: u32) -> Firestarter {
        Firestarter {
            moves,
            moves_slow,
            need_sunlight: false,
        }
    }

    /// The defaults of iuse_actor.h and of `load`: 100 fast moves and ten
    /// times as many slow ones. A wrong value refuses the action.
    #[test]
    fn parameters_have_the_defaults_of_bn() {
        let read = |v| Firestarter::read(&v);
        assert_eq!(read(json!({})).unwrap(), tool(100, 1000));
        assert_eq!(read(json!({"moves": 40})).unwrap(), tool(40, 400));
        assert!(read(json!({"moves": -1})).is_err());
        assert!(read(json!({"need_sunlight": 1})).is_err());
        // The default slow time would not fit.
        assert!(read(json!({"moves": 500_000_000})).is_err());
    }

    /// The time of BN for six tools, three fuels and survival 0 to 5, worked
    /// out by hand from `firestarter_actor::use`.
    #[test]
    fn the_time_follows_fuel_and_survival() {
        let row = |t: Firestarter, fuel| [0, 1, 2, 3, 4, 9].map(|s| t.use_moves(fuel, s, 1.));
        let lighter = tool(50, 500);
        assert_eq!(row(lighter, Fuel::Fast), [50; 6]);
        assert_eq!(row(lighter, Fuel::Middle), [275, 220, 193, 193, 193, 193]);
        assert_eq!(row(lighter, Fuel::Slow), [500, 400, 320, 256, 244, 244]);
        let drill = tool(500, 25000);
        assert_eq!(
            row(drill, Fuel::Slow),
            [25000, 20000, 16000, 12800, 10240, 8192]
        );
        assert_eq!(
            row(drill, Fuel::Middle),
            [12750, 10200, 8160, 6528, 5222, 4177]
        );
        let steel = tool(1000, 5000);
        assert_eq!(row(steel, Fuel::Fast), [1000, 800, 640, 512, 409, 331]);
        assert_eq!(
            [tool(40, 1000).gain(0), steel.gain(0), steel.gain(5)],
            [3, 13, 12]
        );
    }

    /// The light of a lens is (level / 80)^8 from level 60 on. It divides the
    /// time at the start and scales each turn, as BN does.
    #[test]
    fn a_lens_is_timed_by_the_light() {
        assert_eq!(sun_power(59.99), 0.);
        assert!((sun_power(60.) - 0.100_112_9).abs() < 1e-6);
        assert_eq!(sun_power(80.), 1.);
        assert!((sun_power(100.) - 5.960_464_5).abs() < 1e-5);
        let lens = tool(1000, 25000);
        let at = |level| lens.use_moves(Fuel::Slow, 0, sun_power(level));
        assert_eq!([at(80.), at(100.), at(125.)], [25000, 4194, 703]);
        assert_eq!(turns(4194, sun_power(100.)), 8);
        let left = (0..3).fold(4194, |left, _| after_turn(left, sun_power(100.)));
        assert_eq!(left, 2403);
    }
}
