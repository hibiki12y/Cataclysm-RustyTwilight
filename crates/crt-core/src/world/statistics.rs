//! What the survivor did, counted (BN `stats_tracker`). [`World::happened`]
//! is the one place that hears of it. The values of BN's `event_statistic`
//! records come from the [`StatisticsCatalog`] of the data.

mod definitions;
mod goals;
mod import;
mod ledger;

use std::sync::OnceLock;

use anyhow::{ensure, Result};

use super::{features::subsystem::Subsystem, gates, Monster, Posture, World, MOVES_PER_TURN};

pub(crate) use definitions::RECORDS;
pub use definitions::{StatisticValue, StatisticsCatalog};
pub use goals::{AchievementState, AchievementView};
pub(super) use import::read as read_bn;
pub use ledger::{Gait, Happening, Statistics};

impl World<'_> {
    /// Tell the rest of the game what the survivor did. This is the one place
    /// for listeners: statistics now, later the hooks of Lua mods. It draws no
    /// random number and changes nothing that the rules read.
    pub(in crate::world) fn happened(&mut self, event: Happening) {
        if !self.in_wave(gates::MISC_STATISTICS_EVENTS) {
            return;
        }
        match event {
            // A change of nothing adds to no total, and BN counts nothing for
            // a dead survivor.
            Happening::Hurt { amount } if amount == 0 || self.hp == 0 => {}
            Happening::Healed { amount } if amount == 0 || self.hp == 0 => {}
            event => {
                // As BN, only the goals that watch what changes are checked.
                let goals = self.in_wave(gates::MISC_STATISTICS_GOALS);
                let before = goals.then(|| self.features.statistics.clone().unwrap_or_default());
                self.features
                    .statistics
                    .get_or_insert_with(Default::default)
                    .add(event.clone(), 1);
                if let Some(before) = before {
                    self.evaluate_achievements(&before, &event);
                }
            }
        }
    }

    /// The survivor killed `slain`.
    pub(in crate::world) fn happened_to_monster(&mut self, slain: &Monster<'_>) {
        let monster = slain.kind.id().to_owned();
        self.happened(Happening::Kill { monster });
    }

    /// The counters. None in a game that started before they existed.
    pub fn statistics(&self) -> Option<&Statistics> {
        static NOTHING: OnceLock<Statistics> = OnceLock::new();
        self.in_wave(gates::MISC_STATISTICS_EVENTS).then(|| {
            self.features
                .statistics
                .as_deref()
                .unwrap_or_else(|| NOTHING.get_or_init(Statistics::default))
        })
    }

    /// Survivor-attributed kills for display. Falls back to `world.kills()`
    /// before statistics events exist so legacy campaigns stay unchanged.
    pub fn survivor_kills(&self) -> u64 {
        self.statistics().map_or_else(
            || u64::from(self.kills),
            |stats| stats.kills().map(|(_, n)| n).sum(),
        )
    }

    /// Seconds since the cataclysm, as on BN's gravestone.
    pub fn seconds_survived(&self) -> u64 {
        let before = self.statistics().map_or(0, |s| s.survived_before);
        (self.elapsed_moves / u64::from(MOVES_PER_TURN)).saturating_add(before)
    }

    /// Seconds that the survivor was played, the time in BN included.
    pub fn seconds_played(&self) -> u64 {
        self.seconds_played_at(self.elapsed_moves)
    }

    /// Seconds played at a specific world move count without double rounding (#336).
    pub(in crate::world) fn seconds_played_at(&self, moves: u64) -> u64 {
        let before = self.statistics().map_or(0, |s| s.played_before);
        (moves / u64::from(MOVES_PER_TURN)).saturating_add(before)
    }

    /// The movement mode of the next step.
    pub(in crate::world) fn move_gait(&self) -> Gait {
        if self.running {
            return Gait::Run;
        }
        match self.posture() {
            Posture::Standing => Gait::Walk,
            Posture::Crouching => Gait::Crouch,
            Posture::Prone => Gait::Prone,
        }
    }

    /// The survivor has arrived from level `from` with `gait`. BN counts a
    /// move only for a swim, a change of level and an elevator: the event of
    /// an ordinary step is commented out in `game::walk_move`. A boat or
    /// other vehicle keeps the survivor out of the water.
    pub(in crate::world) fn moved_to(&mut self, from: i8, gait: Gait) {
        let at = self.player;
        let swam = self.deep(at) && self.vehicle_at(at).is_none();
        if !self.in_wave(gates::MISC_STATISTICS_EVENTS) || (self.elevation() == from && !swam) {
            return;
        }
        let Some(cell) = self.map.at(at) else {
            return;
        };
        let terrain = cell.terrain.id.clone();
        let mount = self
            .ridden_animal()
            .map_or_else(String::new, |m| m.kind.id().to_owned());
        self.happened(Happening::Move {
            terrain,
            mount,
            gait,
            underwater: self.oxygen().is_some(),
            z: self.elevation(),
        });
    }

    /// The counters of a BN save take the place of what the import itself has
    /// recorded: BN already counted the starting skills.
    pub(super) fn import_statistics(&mut self, saved: Option<&Statistics>) {
        if let Some(saved) = saved {
            self.features.statistics =
                (*saved != Statistics::default()).then(|| Box::new(saved.clone()));
        }
    }
}

impl Subsystem for Statistics {
    fn wave() -> u16 {
        gates::MISC_STATISTICS_EVENTS
    }

    fn for_navigation() -> bool {
        false
    }

    /// Play only adds, so the start of the game is the least that a save has.
    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()> {
        self.check()?;
        ensure!(
            self.achievements.is_empty() || world.in_wave(gates::MISC_STATISTICS_GOALS),
            "achievements need wave {}",
            gates::MISC_STATISTICS_GOALS
        );
        if !self.achievements.is_empty() {
            let now = world.seconds_survived();
            let catalog = world.map.catalog().achievements_catalog()?;
            for (id, &at_seconds) in &self.achievements {
                ensure!(at_seconds <= now, "achievement timestamp in the future");
                ensure!(catalog.get(id).is_some(), "unknown achievement {id}");
            }
        }
        let start = initial.features.statistics.as_deref();
        let none = Statistics::default();
        let start = start.unwrap_or(&none);
        ensure!(*self != none, "empty statistics");
        ensure!(
            self.survived_before == start.survived_before
                && self.played_before == start.played_before,
            "changed statistics times"
        );
        ensure!(self.holds(start), "statistics lost a row");
        Ok(())
    }

    fn validate_missing(_: &World<'_>, initial: &World<'_>) -> Result<()> {
        ensure!(
            initial.features.statistics.is_none(),
            "statistics are missing"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;
