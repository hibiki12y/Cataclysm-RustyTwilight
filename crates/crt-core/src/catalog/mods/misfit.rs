//! Why a list of mods cannot be loaded. A client can match on the reason to
//! explain it in the language of the player and to say what to do about it.

use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Misfit {
    /// All mods that the mod directory does not hold, each once. Those that
    /// the list itself names come first.
    Missing(Vec<MissingMod>),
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingMod {
    pub id: String,
    /// The mod that depends on it, or None if the list itself names it.
    pub needed_by: Option<String>,
}

/// The context of an error in a file of a mod. The causes below it say what
/// is wrong with the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenFile {
    pub mod_id: String,
    pub file: PathBuf,
}

impl fmt::Display for BrokenFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mod {}: {}", self.mod_id, self.file.display())
    }
}

/// The approved scripts are not the ones that the game was saved with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptsChanged;

impl fmt::Display for ScriptsChanged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Lua source fingerprint mismatch")
    }
}

impl std::error::Error for ScriptsChanged {}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(mods) => {
                let listed = mods.iter().filter(|m| m.needed_by.is_none());
                let listed = listed.map(|m| m.id.as_str()).collect::<Vec<_>>();
                let mut parts = match listed[..] {
                    [] => vec![],
                    [id] => vec![format!("mod {id} is not installed")],
                    _ => vec![format!("mods {} are not installed", listed.join(", "))],
                };
                parts.extend(mods.iter().filter_map(|m| {
                    let by = m.needed_by.as_ref()?;
                    Some(format!("mod {by} needs {}, which is not installed", m.id))
                }));
                f.write_str(&parts.join("; "))
            }
            Self::Obsolete { id } => write!(f, "obsolete mod {id}"),
            Self::Cycle { id } => write!(f, "mod dependency cycle involving {id}"),
            Self::Core => write!(f, "expected one core mod first"),
            Self::Conflict { id, other } => write!(f, "mod {id} conflicts with {other}"),
        }
    }
}

impl std::error::Error for Misfit {}
