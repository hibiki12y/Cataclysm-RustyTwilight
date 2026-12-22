//! Why a list of mods cannot be loaded. A client can match on the reason to
//! explain it in the language of the player and to say what to do about it.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Misfit {
    /// The mod directory does not hold this mod. `needed_by` names the mod
    /// that depends on it, or is None for a mod that the list itself names.
    Missing {
        id: String,
        needed_by: Option<String>,
    },
    /// Hidden from new games.
    Obsolete {
        id: String,
    },
    /// The mod depends on itself through other mods.
    Cycle {
        id: String,
    },
    /// The list needs exactly one core, which loads first.
    Core,
    Conflict {
        id: String,
        other: String,
    },
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing {
                id,
                needed_by: None,
            } => write!(f, "mod {id} is not installed"),
            Self::Missing {
                id,
                needed_by: Some(by),
            } => write!(f, "mod {by} needs {id}, which is not installed"),
            Self::Obsolete { id } => write!(f, "obsolete mod {id}"),
            Self::Cycle { id } => write!(f, "mod dependency cycle involving {id}"),
            Self::Core => write!(f, "expected one core mod first"),
            Self::Conflict { id, other } => write!(f, "mod {id} conflicts with {other}"),
        }
    }
}

impl std::error::Error for Misfit {}
