//! One number tells new rules from the ones an earlier release played by.
//!
//! Up to 0.206.0 every new rule came with its own flag in the world, in the
//! import, in the checkpoint and in the campaign. From 0.207.0 all rules of
//! one wave share the number below. A game keeps the number it started with,
//! so an upgrade never changes a campaign that is already being played.
//!
//! To open a wave, set the workspace version in `Cargo.toml` and
//! `Cargo.lock` and append one row to [`RELEASES`]. Nothing else changes: new
//! campaigns, new imports and new checkpoints read the last row. A release
//! that adds no rules repeats the number of the row above it.
//!
//! A rule of wave 3 asks `world.in_wave(3)`, or `save.in_wave(3)` while a BN
//! save is imported. State that only such a rule needs starts empty and stays
//! out of the snapshot while it is empty, so older worlds save as before.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{BnSave, World};

/// Every release that records a wave, oldest first, with its wave number.
const RELEASES: &[(&str, u16)] = &[("0.207.0", 0), ("0.208.0", 1), ("0.209.0", 2)];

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

    pub(super) fn reaches(self, number: u16) -> bool {
        let wanted = Self(number);
        debug_assert!(wanted <= Self::CURRENT, "{wanted:?} is not open yet");
        self >= wanted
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
    use super::*;
    use crate::{Catalog, Cell, Map, Point};
    use std::path::Path;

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
        let data =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json")).unwrap();
        let cell = Cell {
            terrain: data.terrain("t_dirt").unwrap(),
            furniture: None,
        };
        let map = Map::from_cells(&data, 3, 3, vec![cell; 9]);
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
