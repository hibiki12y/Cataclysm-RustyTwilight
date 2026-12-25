//! The questions a subsystem answers, and what the world does with the table.

use super::super::World;
use anyhow::{ensure, Context, Result};

/// The state of one subsystem. It is one per game, not per map or monster.
pub(in crate::world) trait Subsystem {
    /// The gate of the package in `world::gates`. Games with older rules
    /// neither run [`Subsystem::pass`] nor load or save the state.
    fn wave() -> u16
    where
        Self: Sized;

    /// Time has passed since the clock `start`. Called after every action,
    /// also without any state, at zero cost and after a death. A preview of
    /// a route calls it on a copy without residents and with no monster but
    /// the mount.
    fn pass(_world: &mut World<'_>, _start: u64)
    where
        Self: Sized,
    {
    }

    /// The clock at which this state wants its next step. A long wait stops
    /// there first, so it ends like the same wait in parts.
    fn due(&self) -> Option<u64> {
        None
    }

    /// Refuse a state that play cannot reach from `initial`, the world that
    /// restores the save: the fresh import or the start of a scenario. Its
    /// `features` hold the imported state, which the save must not change in
    /// ways that play cannot. `world` is restored already, the other
    /// subsystems included.
    ///
    /// The state itself is in place from the start of the restore, so that
    /// weights and limits are checked with it. Code that the restore calls
    /// therefore must not trust it yet. A subsystem that others need checked
    /// before the maps, items or residents are restored keeps its own field
    /// in the world and in the snapshot, outside of this table.
    fn validate(&self, world: &World<'_>, initial: &World<'_>) -> Result<()>;

    /// Refuse a save without this state, if play cannot have dropped what
    /// `initial` has. Asked only in games with the rules of the wave. The
    /// default suits a subsystem that imports no state.
    fn validate_missing(_world: &World<'_>, _initial: &World<'_>) -> Result<()>
    where
        Self: Sized,
    {
        Ok(())
    }

    /// Whether [`World::navigation_copy`] preserves this subsystem's state.
    fn for_navigation() -> bool
    where
        Self: Sized,
    {
        true
    }
}

// Unused only until the first line that is not a test.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn check<T: Subsystem>(
    name: &str,
    state: Option<&T>,
    world: &World<'_>,
    initial: &World<'_>,
) -> Result<()> {
    match state {
        Some(state) => state.validate(world, initial),
        None if world.in_wave(T::wave()) => T::validate_missing(world, initial),
        None => Ok(()),
    }
    .with_context(|| format!("invalid state of {name}"))
}

/// One used line of the table: its name, its wave and its state.
pub(super) type Row<'a> = (&'static str, u16, &'a dyn Subsystem);

/// The wave and the step in time of a line, used or not.
pub(super) type Pass = (fn() -> u16, fn(&mut World<'_>, u64));

// Unused only until the first line that is not a test.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) const fn pass_of<T: Subsystem>() -> Pass {
    (T::wave, T::pass)
}

/// Also gives an empty table a type.
pub(super) fn used<const N: usize>(rows: [Option<Row<'_>>; N]) -> impl Iterator<Item = Row<'_>> {
    rows.into_iter().flatten()
}

macro_rules! subsystems {
    ($($(#[cfg($cfg:meta)])? $name:ident: $state:ty,)*) => {
        /// Every field is one subsystem's own state, boxed because a game
        /// starts without it.
        #[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(super) struct Features {
            $($(#[cfg($cfg)])?
            #[serde(
                default,
                deserialize_with = "crate::present",
                skip_serializing_if = "Option::is_none"
            )]
            pub(super) $name: Option<Box<$state>>,)*
        }

        impl Features {
            #[allow(unused_variables)] // while the table has test lines only
            fn validate(&self, world: &super::World<'_>, initial: &super::World<'_>) -> anyhow::Result<()> {
                $($(#[cfg($cfg)])?
                subsystem::check(stringify!($name), self.$name.as_deref(), world, initial)?;)*
                Ok(())
            }

            fn rows(&self) -> impl Iterator<Item = subsystem::Row<'_>> {
                subsystem::used([$($(#[cfg($cfg)])?
                    self.$name.as_deref().map(|state| {
                        let wave = <$state as subsystem::Subsystem>::wave();
                        (stringify!($name), wave, state as &dyn subsystem::Subsystem)
                    }),)*])
            }

            pub(in crate::world) fn clone_for_navigation(&self) -> Self {
                Self {
                    $($(#[cfg($cfg)])?
                    $name: self.$name.as_ref()
                        .filter(|_| <$state as subsystem::Subsystem>::for_navigation())
                        .cloned(),)*
                }
            }
        }

        const PASSES: &[subsystem::Pass] =
            &[$($(#[cfg($cfg)])? subsystem::pass_of::<$state>(),)*];
    };
}

impl super::Features {
    pub(in crate::world) fn empty(&self) -> bool {
        self.rows().next().is_none()
    }
}

impl World<'_> {
    pub(in crate::world) fn advance_features(&mut self, start: u64) {
        for (wave, pass) in super::PASSES {
            if self.in_wave(wave()) {
                pass(self, start);
            }
        }
    }

    /// Shorten a wait to the next step that a subsystem asked for.
    pub(in crate::world) fn until_feature(&self, moves: u32) -> u32 {
        let now = self.elapsed_moves;
        self.features
            .rows()
            .filter_map(|(_, _, state)| state.due())
            .filter(|&due| due > now)
            .fold(moves, |moves, due| u64::from(moves).min(due - now) as u32)
    }

    /// State without its rules would be lost or played wrongly.
    pub(in crate::world) fn check_feature_waves(&self) -> Result<()> {
        for (name, wave, _) in self.features.rows() {
            ensure!(
                self.in_wave(wave),
                "state of {name} needs the rules of wave {wave}"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn validate_features(&self, initial: &World<'_>) -> Result<()> {
        self.features.validate(self, initial)
    }
}
