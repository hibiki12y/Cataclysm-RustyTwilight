//! Engine start time, cold factor, starter battery draw, backfire and grinding
//! rolls from BN `vehicle_use.cpp:1015-1183` and `vehicle.cpp:1603, 1694-1702`.

use super::super::{PartDefinition, VehiclePart};
use crate::random::Random;
use anyhow::Result;

/// Engine faults that `items-engine-faults` populates. Until then every field
/// is false.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::world::vehicles) struct Faults {
    pub glow_plug: bool,
    pub immobiliser: bool,
    pub starter: bool,
    pub pump: bool,
}

/// One working engine at the moment of a start.
#[derive(Clone, Copy, Debug)]
pub(super) struct Starter {
    pub power_w: i32,
    pub epower_w: i32,
    /// `1 - hp / durability`, matching BN `damage / max_damage`.
    pub damage: f64,
    pub cold: bool,
    pub instant: bool,
    pub faults: Faults,
    pub threshold: f32,
    pub freq: u32,
    pub fuelled: bool,
    /// False for battery- and muscle-powered engines (never grind).
    pub combustion: bool,
}

/// BN truncates `(int) temperature_f` toward zero.
pub(super) fn fahrenheit(celsius: f32) -> i32 {
    (f64::from(celsius) * 1.8 + 32.0) as i32
}

/// BN `engine_cold_factor` (`vehicle_use.cpp:1015-1022`). Note that BN caps a
/// **healthy** glow plug at 20 °F (minimum cold factor 1/3) and skips the cap
/// when the plug is broken, opposite to BN's own comment. Port the code.
pub(super) fn cold_factor(starts_cold: bool, broken_plug: bool, fahrenheit: i32) -> f64 {
    if !starts_cold {
        return 0.0;
    }
    let t = if broken_plug {
        fahrenheit
    } else {
        fahrenheit.min(20)
    };
    1.0 - f64::from(t.clamp(0, 30)) / 30.0
}

impl Starter {
    pub fn of(
        part: &VehiclePart,
        def: &PartDefinition,
        fuelled: bool,
        faults: Faults,
    ) -> Result<Self> {
        let durability = f64::from(def.durability.max(1));
        let hp = f64::from(part.hp.min(def.durability));
        Ok(Self {
            power_w: def.power,
            epower_w: def.epower,
            damage: 1.0 - hp / durability,
            cold: def.flags.contains("E_COLD_START"),
            instant: def.flags.contains("E_STARTS_INSTANTLY"),
            faults,
            threshold: def.extra.get::<f32>("backfire_threshold")?.unwrap_or(0.0),
            freq: def.extra.get::<u32>("backfire_freq")?.unwrap_or(1),
            fuelled,
            combustion: !def
                .fuels
                .iter()
                .any(|f| f == "battery" || f == "muscle" || f == "wind" || f == "animal"),
        })
    }

    /// BN `engine_start_time` (`vehicle_use.cpp:1024-1040`), in moves.
    pub fn moves(&self, fahrenheit: i32) -> u32 {
        if !self.fuelled || self.instant {
            return 0;
        }
        let cold = cold_factor(self.cold, self.faults.glow_plug, fahrenheit);
        let raw = f64::from(self.power_w) / 6000.0
            + 100.0 * self.damage
            + 100.0 / (1.0 - cold.min(0.9)).tanh();
        raw.max(0.0) as u32
    }

    /// Joules drawn by the starter motor (`epower < 0`), using integer seconds
    /// of this engine's own start time (`moves / 100`).
    pub fn draw(&self, fahrenheit: i32) -> u64 {
        if self.epower_w >= 0 {
            return 0;
        }
        let cold = cold_factor(self.cold, self.faults.glow_plug, fahrenheit);
        let watts = (f64::from(self.epower_w.unsigned_abs())
            * (1.0 + self.damage / 2.0 + cold / 5.0)
            * 10.0) as u64;
        let seconds = u64::from(self.moves(fahrenheit) / 100);
        watts.saturating_mul(seconds)
    }

    /// BN backfire (`vehicle_use.cpp:1086`, `vehicle.cpp:1603`). Does not stop
    /// the start.
    pub fn backfires(&self, rolls: &mut Random) -> Option<u8> {
        let low = self.threshold != 0.0 && (1.0 - self.damage) < f64::from(self.threshold);
        if !low || (self.freq > 1 && rolls.below(u64::from(self.freq)) != 0) {
            return None;
        }
        Some(100 + rolls.below(21) as u8 + rolls.below(21) as u8)
    }

    /// BN grinding check (`vehicle_use.cpp:1150`): `x_in_y(dmg * 100, 120)`.
    pub fn grinds(&self, rolls: &mut Random) -> bool {
        self.combustion && self.damage > 0.0 && rolls.uniform() <= self.damage / 1.2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(power_w: i32, epower_w: i32, damage: f64, cold: bool, instant: bool) -> Starter {
        Starter {
            power_w,
            epower_w,
            damage,
            cold,
            instant,
            faults: Faults::default(),
            threshold: 0.25,
            freq: 20,
            fuelled: true,
            combustion: true,
        }
    }

    /// Confirm the cold factor matches BN's code (healthy glow plug capped at
    /// 20 °F -> 1/3, broken plug uncapped so 30 °F -> 0.0).
    #[test]
    fn cold_factor_matches_bn_code() {
        let approx = |a: f64, b: f64| assert!((a - b).abs() < 1e-4, "{a} != {b}");
        approx(cold_factor(false, false, -20), 0.0);
        approx(cold_factor(true, false, fahrenheit(25.0)), 1.0 / 3.0);
        approx(cold_factor(true, false, fahrenheit(-6.0)), 1.0 / 3.0);
        approx(cold_factor(true, false, fahrenheit(-7.0)), 11.0 / 30.0);
        approx(cold_factor(true, false, fahrenheit(-12.3)), 0.7);
        approx(cold_factor(true, false, fahrenheit(-18.0)), 1.0);
        approx(cold_factor(true, true, 30), 0.0);
        approx(cold_factor(true, true, fahrenheit(25.0)), 0.0);
    }

    /// Confirm start times and starter battery draws match the BN table in the
    /// brief across small, large, damaged, cold, instant, and electric engines.
    #[test]
    fn start_times_and_draws_match_bn_table() {
        let cases = [
            ("1cyl", engine(5_370, 0, 0.0, false, false), 20, 132, 0),
            (
                "vtwin",
                engine(37_300, -50, 0.0, false, false),
                20,
                137,
                500,
            ),
            (
                "inline4",
                engine(93_250, -150, 0.0, false, false),
                20,
                146,
                1_500,
            ),
            (
                "inline4_50",
                engine(93_250, -150, 0.5, false, false),
                20,
                196,
                1_875,
            ),
            (
                "inline4_80",
                engine(93_250, -150, 0.8, false, false),
                20,
                226,
                4_200,
            ),
            (
                "v6",
                engine(149_200, -200, 0.0, false, false),
                20,
                156,
                2_000,
            ),
            (
                "v8",
                engine(242_450, -250, 0.0, false, false),
                20,
                171,
                2_500,
            ),
            (
                "v12",
                engine(447_600, -350, 0.0, false, false),
                20,
                205,
                7_000,
            ),
            (
                "diesel_v8_20f",
                engine(242_450, -350, 0.0, true, false),
                20,
                211,
                7_466,
            ),
            (
                "diesel_v8_19f",
                engine(242_450, -350, 0.0, true, false),
                19,
                218,
                7_512,
            ),
            (
                "diesel_v8_10f",
                engine(242_450, -350, 0.0, true, false),
                10,
                351,
                11_898,
            ),
            (
                "diesel_v8_9f",
                engine(242_450, -350, 0.0, true, false),
                9,
                383,
                3_989 * 3,
            ),
            (
                "diesel_v8_0f",
                engine(242_450, -350, 0.0, true, false),
                0,
                1_043,
                42_000,
            ),
            ("steam_20f", engine(93_250, 0, 0.0, true, false), 20, 187, 0),
            (
                "turbine_large",
                engine(4_474_199, -10, 0.0, false, false),
                20,
                877,
                800,
            ),
            ("electric", engine(36_000, 0, 0.0, false, false), 20, 137, 0),
            (
                "electric_super",
                engine(475_000, 0, 0.0, false, false),
                20,
                210,
                0,
            ),
            ("pedals", engine(150, 0, 0.0, false, true), 20, 0, 0),
        ];
        for (name, starter, temp, moves, draw) in cases {
            assert_eq!(starter.moves(temp), moves, "{name} moves");
            assert_eq!(starter.draw(temp), draw, "{name} draw");
        }
        let mut broken = engine(242_450, -350, 0.0, true, false);
        broken.faults.glow_plug = true;
        assert_eq!(broken.moves(30), 171);
        assert_eq!(broken.draw(30), 3_500);
    }

    /// Backfire only triggers below the health threshold (1 in freq, volume
    /// 100..=140); grinding only triggers on damaged combustion engines.
    #[test]
    fn backfire_and_grinding_probabilities() {
        let mut rolls = Random(7);
        let at_limit = engine(93_250, -150, 0.75, false, false);
        assert!((0..500).all(|_| at_limit.backfires(&mut rolls).is_none()));
        let worn = engine(93_250, -150, 0.76, false, false);
        let bangs: Vec<u8> = (0..4_000)
            .filter_map(|_| worn.backfires(&mut rolls))
            .collect();
        assert!((140..=260).contains(&bangs.len()), "{}", bangs.len());
        assert!(bangs.iter().all(|&v| (100..=140).contains(&v)));

        let half = engine(93_250, -150, 0.5, false, false);
        let ground = (0..12_000).filter(|_| half.grinds(&mut rolls)).count();
        assert!((4_780..=5_220).contains(&ground), "{ground}");

        let mut electric = half;
        electric.combustion = false;
        assert!((0..1_000).all(|_| !electric.grinds(&mut rolls)));

        let fresh = engine(93_250, -150, 0.0, false, false);
        assert!((0..1_000).all(|_| !fresh.grinds(&mut rolls)));
    }
}
