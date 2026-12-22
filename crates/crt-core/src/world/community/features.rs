//! What a resident keeps and does beyond the base record in [`Npc`].
//!
//! Every feature is one row of [`FEATURES`](super::FEATURES) in `mod.rs`.
//! A new one brings its rules in its own module and adds an optional field to
//! [`Features`] and a row to the table. The loop over the residents and the
//! comparison with the starting residents then stay as they are.
//!
//! - State belongs to a wave. It stays out of the snapshot until a resident
//!   has some, and a game without the rules of that wave cannot load it.
//! - A save is trusted only as far as it explains itself. A feature that makes
//!   somebody hostile or changes what they carry repeats that from its state.
//! - Credit, debt and missions are not explained here: `events/restore.rs`
//!   replays them in order. A feature that pays somebody uses `record_trade`.
use super::{Features, Npc, NpcGear, State, World, FEATURES};
use anyhow::{ensure, Context, Result};

/// One row of the table. The defaults in [`Feature::NONE`] do nothing.
pub(super) struct Feature {
    pub name: &'static str,
    /// The first wave whose games may hold this state.
    pub wave: u16,
    /// Whether the resident has state of this feature.
    pub kept: fn(&Features) -> bool,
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
    /// Take the turn of a resident on the player's floor, pay its moves and
    /// return true, or change nothing and leave the turn to the next row.
    pub act: fn(&mut World<'_>, &Actor) -> bool,
}

impl Feature {
    pub const NONE: Self = Self {
        name: "",
        wave: 0,
        kept: |_| false,
        check: None,
        hostile: |_| None,
        gear: |_, _| {},
        pass: |_, _, _| {},
        busy: |_, _| false,
        act: |_, _| false,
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

impl Case<'_, '_> {
    pub fn check(&self) -> Result<()> {
        for feature in FEATURES {
            let name = feature.name;
            if (feature.kept)(&self.npc.features) {
                ensure!(
                    self.world.in_wave(feature.wave),
                    "resident state {name} needs the rules of wave {}",
                    feature.wave
                );
                feature.check.context("resident state without a check")?;
            }
            if let Some(check) = feature.check {
                check(self)?;
            }
        }
        Ok(())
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
