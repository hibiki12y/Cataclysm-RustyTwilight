//! One number tells new rules from the ones an earlier release played by.
//!
//! Up to 0.206.0 every new rule came with its own flag in the world, in the
//! import, in the checkpoint and in the campaign. From 0.207.0 all rules of
//! one wave share the number below. A game keeps the number it started with,
//! so an upgrade never changes a campaign that is already being played.
//!
//! To open a wave, set the workspace version in `Cargo.toml` and
//! `Cargo.lock`, append one row to [`RELEASES`] and raise `OPEN` in
//! `gates.rs`. Nothing else changes: new campaigns, new imports and new
//! checkpoints read the last row. A release that adds no rules repeats the
//! number of the row above it.
//!
//! From wave 3 on a rule never names a number. `gates.rs` has a constant for
//! each package, and the rule asks `world.in_wave(gates::ITS_PACKAGE)`, or
//! `save.in_wave(gates::ITS_PACKAGE)` while a BN save is imported. State that
//! only such a rule needs starts empty and stays out of the snapshot while it
//! is empty, so older worlds save as before.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{BnSave, World};

/// Every release that records a wave, oldest first, with its wave number.
const RELEASES: &[(&str, u16)] = &[
    ("0.207.0", 0),
    ("0.208.0", 1),
    ("0.209.0", 2),
    ("0.210.0", 3),
    ("0.211.0", 4),
    ("0.212.0", 5),
    ("0.213.0", 6),
    ("0.214.0", 7),
    ("0.215.0", 8),
    ("0.216.0", 9),
    ("0.217.0", 10),
    ("0.218.0", 11),
    ("0.219.0", 12),
    ("0.220.0", 13),
    ("0.221.0", 14),
    ("0.222.0", 15),
    ("0.223.0", 16),
    ("0.224.0", 17),
    ("0.225.0", 18),
    ("0.226.0", 19),
    ("0.227.0", 20),
    ("0.228.0", 21),
    ("0.229.0", 22),
    ("0.230.0", 23),
    ("0.231.0", 24),
    ("0.232.0", 25),
    ("0.233.0", 26),
    ("0.234.0", 27),
    ("0.235.0", 28),
    ("0.236.0", 29),
    ("0.237.0", 30),
    ("0.238.0", 31),
    ("0.239.0", 32),
    ("0.240.0", 33),
    ("0.241.0", 34),
    ("0.242.0", 35),
    ("0.243.0", 36),
    ("0.244.0", 37),
    ("0.245.0", 38),
    ("0.246.0", 39),
    ("0.247.0", 40),
    ("0.248.0", 41),
    ("0.249.0", 42),
    ("0.250.0", 43),
    ("0.251.0", 44),
    ("0.252.0", 45),
    ("0.253.0", 46),
    ("0.254.0", 47),
    ("0.255.0", 48),
    ("0.256.0", 49),
    ("0.257.0", 50),
    ("0.258.0", 51),
    ("0.259.0", 52),
    ("0.260.0", 53),
    ("0.261.0", 54),
    ("0.262.0", 55),
    ("0.263.0", 56),
    ("0.264.0", 57),
    ("0.265.0", 58),
    ("0.266.0", 59),
    ("0.267.0", 60),
    ("0.268.0", 61),
    ("0.269.0", 62),
    ("0.270.0", 63),
    ("0.271.0", 64),
    ("0.272.0", 65),
    ("0.273.0", 66),
    ("0.274.0", 67),
    ("0.275.0", 68),
    ("0.276.0", 69),
    ("0.277.0", 70),
    ("0.278.0", 71),
    ("0.279.0", 72),
    ("0.280.0", 73),
    ("0.281.0", 74),
    ("0.282.0", 75),
    ("0.283.0", 76),
    ("0.284.0", 77),
    ("0.285.0", 78),
];

/// The rules a game started with. Worlds, imports and campaigns of 0.206.0
/// and earlier have none.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "u16")]
pub struct Wave(u16);

impl Wave {
    /// The rules of a game that starts in this release.
    pub const CURRENT: Self = Self(RELEASES[RELEASES.len() - 1].1);

    /// The rules that `version` gave to a new game. `None` means a release
    /// before the first wave or one this build does not know.
    pub fn of_release(version: &str) -> Option<Self> {
        RELEASES
            .iter()
            .find(|(release, _)| *release == version)
            .map(|&(_, number)| Self(number))
    }

    pub(crate) fn reaches(self, number: u16) -> bool {
        let wanted = Self(number);
        debug_assert!(wanted <= Self::CURRENT, "{wanted:?} is not open yet");
        self >= wanted
    }

    /// Whether this wave enables wild monsters hunting shelter residents.
    pub fn hunts_residents(self) -> bool {
        self.reaches(super::gates::COMBAT_RESIDENT_TARGETS)
    }

    /// Whether explicit CLI `--campaign --scenario` enables `map_start`.
    pub fn applies_cli_scenario_start(self) -> bool {
        self.reaches(super::gates::W_CLI_SCENARIO_MAP_START)
    }

    /// Whether explicit CLI `--campaign --scenario` enables starting implant rules (`#751`).
    pub fn applies_cli_scenario_implants(self) -> bool {
        self.reaches(super::gates::W_CLI_SCENARIO_IMPLANTS)
    }
}

impl TryFrom<u16> for Wave {
    type Error = anyhow::Error;

    /// A save from a later release can name rules this build cannot play.
    fn try_from(number: u16) -> Result<Self> {
        let wave = Self(number);
        ensure!(
            wave <= Self::CURRENT,
            "rules of wave {number} need a newer CRT"
        );
        Ok(wave)
    }
}

impl World<'_> {
    /// Whether this game has the rules of wave `number`.
    pub fn in_wave(&self, number: u16) -> bool {
        self.wave.is_some_and(|wave| wave.reaches(number))
    }

    pub fn wave(&self) -> Option<Wave> {
        self.wave
    }

    /// Choose the rules of a new game. They cannot change once it has them.
    pub fn enable_wave(&mut self, wave: Wave) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "wave rules need a new game");
        ensure!(
            *self.wave.get_or_insert(wave) == wave,
            "the game already has the rules of another wave"
        );
        self.hand_over_variables();
        Ok(())
    }

    /// A character brings the rules of the import into a world without any.
    pub(super) fn adopt_wave(&mut self, save: &BnSave) -> Result<()> {
        match save.wave {
            Some(wave) => self
                .enable_wave(wave)
                .context("BN import has other rules than the world"),
            None => {
                ensure!(
                    self.wave.is_none(),
                    "BN import has older rules than the world"
                );
                Ok(())
            }
        }
    }
}

impl BnSave {
    /// Whether this import was read with the rules of wave `number`.
    pub fn in_wave(&self, number: u16) -> bool {
        self.wave.is_some_and(|wave| wave.reaches(number))
    }

    pub fn wave(&self) -> Option<Wave> {
        self.wave
    }
}

#[cfg(test)]
mod tests {
    use super::super::gates;
    use super::*;
    use crate::{Cell, Map, Point};

    /// Opening a wave means one new row and a new workspace version. Check
    /// that both were changed, that no wave number was skipped and that a
    /// release was not listed twice.
    #[test]
    fn the_last_row_belongs_to_this_release() {
        assert_eq!(
            RELEASES.last().map(|row| row.0),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(RELEASES[0], ("0.207.0", 0));
        for pair in RELEASES.windows(2) {
            assert!((pair[0].1..=pair[0].1 + 1).contains(&pair[1].1), "{pair:?}");
        }
        for (i, (version, number)) in RELEASES.iter().enumerate() {
            assert!(RELEASES[..i].iter().all(|row| row.0 != *version));
            assert_eq!(Wave::of_release(version), Some(Wave(*number)));
        }
        assert_eq!(Wave::of_release("0.206.0"), None);
    }

    /// A gate above the last wave would ask for rules that no game can have,
    /// and one that waits for the next release has to follow `OPEN`. Read the
    /// list as text, as constants cannot be counted. This also finds an entry
    /// that is not on one line, which Git could not merge.
    #[test]
    fn no_gate_is_above_the_open_wave() {
        assert_eq!(gates::OPEN, Wave::CURRENT.0);
        let lines = include_str!("gates.rs").lines();
        for line in lines.filter(|line| line.contains("const ")) {
            let row = line.strip_prefix("pub const ").unwrap();
            let (name, wave) = row.split_once(": u16 = ").unwrap();
            let (wave, _) = wave.split_once(';').unwrap();
            let open = wave == "OPEN" || wave.parse::<u16>().unwrap() <= gates::OPEN;
            assert!(open, "{name} asks for wave {wave}");
        }
    }

    /// The number is all that a save holds. Read back every known one and
    /// refuse the next, which only a later release can explain.
    #[test]
    fn a_wave_is_stored_as_its_number() {
        for number in 0..=Wave::CURRENT.0 {
            let wave: Wave = serde_json::from_str(&number.to_string()).unwrap();
            assert_eq!(serde_json::to_string(&wave).unwrap(), number.to_string());
            assert!((0..=number).all(|n| wave.reaches(n)));
            assert!((number + 1..=Wave::CURRENT.0).all(|n| !wave.reaches(n)));
        }
        let next = Wave::CURRENT.0 + 1;
        let error = serde_json::from_str::<Wave>(&next.to_string()).unwrap_err();
        assert!(error.to_string().contains("need a newer CRT"), "{error}");
    }

    /// The rules are chosen once, before the first move. Repeating the choice
    /// is harmless, but another wave or a game in progress is refused.
    #[test]
    fn a_game_keeps_the_wave_it_started_with() {
        let data = crate::catalog::checkout::data();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(data, 3, 3, vec![cell; 9]);
        let mut w = World::new(map, Point { x: 1, y: 1 }).unwrap();
        let mut late = w.clone();
        assert!(!w.in_wave(0));
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        assert!(w.in_wave(0));
        assert!(w.enable_wave(Wave(Wave::CURRENT.0 + 1)).is_err());
        assert_eq!(w.wave(), Some(Wave::CURRENT));
        late.advance_time(100).unwrap();
        assert!(late.enable_wave(Wave::CURRENT).is_err());
        assert_eq!(late.wave(), None);
    }
}
