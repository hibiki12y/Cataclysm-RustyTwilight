//! What a resident keeps and does beyond the base record in [`Npc`].
//!
//! Every feature is one row of [`FEATURES`](super::FEATURES) in `mod.rs`.
//! A new one brings its rules in its own module and adds an optional field to
//! [`Features`](super::Features) and a row to the table. The loop over the
//! residents and the comparison with the starting residents then stay as they
//! are.
//!
//! - State belongs to a wave. It stays out of the snapshot until a resident
//!   has some, and a game without the rules of that wave cannot load it.
//! - A save is trusted only as far as it explains itself. A feature that makes
//!   somebody hostile or changes what they carry repeats that from its state.
//! - Credit, debt and missions are not explained here: `events/restore.rs`
//!   replays them in order, and `save.rs` lets a debt only grow by the loans
//!   in the history. A feature that pays somebody uses `record_trade`, and one
//!   that lends uses `record_loan`. One that adds missions must extend both
//!   files.
use super::{Npc, NpcGear, State, World, FEATURES};
use anyhow::{ensure, Context, Result};

/// One row of the table. The defaults in [`Feature::NONE`] do nothing.
pub(super) struct Feature {
    /// The same as the field in [`Features`](super::Features), if it keeps state.
    pub name: &'static str,
    /// The first wave whose games may hold this state. Zero means no state.
    pub wave: u16,
    /// Runs for every resident of a loaded save, with or without state. Only
    /// a feature that keeps no state can do without.
    pub check: Option<fn(&Case<'_, '_>) -> Result<()>>,
    /// The attitude this state gives, if any. The last row with one decides.
    pub hostile: fn(&Npc) -> Option<bool>,
    /// Repeat on the starting gear what the feature took, gave or moved.
    pub gear: fn(&Npc, &mut NpcGear),
    /// Time has passed since the given moment. Called after every action for
    /// each resident, also for the dead and on floors the player has left.
    pub pass: fn(&mut World<'_>, u32, u64),
    /// Wants its turns even when no monster is near.
    pub busy: fn(&World<'_>, &Npc) -> bool,
    /// Take the turn of a resident on the player's floor and pay its moves,
    /// or change nothing and return `None` to leave the turn to the next row.
    pub act: fn(&mut World<'_>, &Actor) -> Option<Turn>,
}

/// How a resident's turn ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Turn {
    Done,
    /// The resident struck down the player, so the others lose their turns.
    /// An accident is no such blow: when the monster that a resident kills
    /// explodes and takes the player along, the others still act. Something
    /// may revive the player, so campaigns depend on the difference.
    Murder,
}

impl Feature {
    pub const NONE: Self = Self {
        name: "",
        wave: 0,
        check: None,
        hostile: |_| None,
        gear: |_, _| {},
        pass: |_, _, _| {},
        busy: |_, _| false,
        act: |_, _| None,
    };
}

/// One resident of a save that is being loaded.
pub(super) struct Case<'a, 'd> {
    /// The loaded floors, monsters and items, but the starting residents.
    pub world: &'a World<'d>,
    pub saved: &'a State,
    pub npc: &'a Npc,
    /// The same resident at the start of the game, if already there.
    pub start: Option<&'a Npc>,
}

/// A resident with enough moves for a turn.
#[derive(Clone, Copy)]
pub(super) struct Actor {
    pub id: u32,
    pub at: crate::Point,
    /// With the bonuses of a companion.
    pub strength: u16,
}

/// The row that answers for a field of [`Features`](super::Features). Without one, nobody
/// would check that state, so it cannot be loaded.
fn keeper(field: &str) -> Result<&'static Feature> {
    FEATURES
        .iter()
        .find(|f| f.name == field && f.wave > 0 && f.check.is_some())
        .with_context(|| format!("resident state {field} has no row with a wave and a check"))
}

impl Case<'_, '_> {
    pub fn check(&self) -> Result<()> {
        let kept = serde_json::to_value(&self.npc.features)?;
        for name in kept.as_object().expect("a struct").keys() {
            let wave = keeper(name)?.wave;
            ensure!(
                self.world.in_wave(wave),
                "resident state {name} needs the rules of wave {wave}"
            );
        }
        // A body that was controlled no longer follows the start profile, and
        // the currently left body clears its shop restock state. Structural
        // checks for stand and all other features still run.
        let exchanged = self.npc.features.stand.is_some();
        let left = self.world.left_body() == Some(self.npc.id);
        FEATURES
            .iter()
            .filter(|feature| {
                !exchanged || (feature.name != "profile" && (!left || feature.name != "restock"))
            })
            .filter_map(|feature| feature.check)
            .try_for_each(|check| check(self))
    }

    /// What the resident must carry, given what is left of the starting gear
    /// after the missions. The dead have dropped everything.
    pub fn gear(&self, left: Option<NpcGear>) -> Option<NpcGear> {
        let mut gear = left.unwrap_or_default();
        for feature in FEATURES {
            (feature.gear)(self.npc, &mut gear);
        }
        (self.npc.alive() && gear.ids().next().is_some()).then_some(gear)
    }

    pub fn hostile(&self, otherwise: bool) -> bool {
        FEATURES
            .iter()
            .rev()
            .find_map(|f| (f.hostile)(self.npc))
            .unwrap_or(otherwise)
    }
}

#[cfg(test)]
pub(super) mod tests;
