//! Why the row of an option stops the load. As with [`crate::mods::Misfit`], a
//! client can match on the reason to explain it in the language of the player.

use std::fmt;
use std::path::PathBuf;

/// The row of one option that its rule cannot use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionMisfit {
    pub name: String,
    pub fault: OptionFault,
    /// None for the core data.
    pub mod_id: Option<String>,
    pub file: PathBuf,
    /// The place in the file, counted from one.
    pub entry: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionFault {
    /// The same mod already has a row for this option.
    Twice,
    /// The row has to declare this stype.
    Stype(&'static str),
    Value(Wanted),
}

/// The value that a rule can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Bool,
    /// Without `min` the rule raises a number that is too low.
    Whole {
        min: Option<u32>,
        max: u32,
    },
    AtLeastZero,
    AboveZero,
}

impl fmt::Display for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool => write!(f, "true or false"),
            Self::Whole { min: None, max } => write!(f, "a whole number up to {max}"),
            Self::Whole {
                min: Some(min),
                max,
            } => write!(f, "a whole number from {min} to {max}"),
            Self::AtLeastZero => write!(f, "a number of at least zero"),
            Self::AboveZero => write!(f, "a number above zero"),
        }
    }
}

impl fmt::Display for OptionMisfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(id) = &self.mod_id {
            write!(f, "mod {id}: ")?;
        }
        let name = &self.name;
        write!(f, "{}: entry {}: ", self.file.display(), self.entry)?;
        match self.fault {
            OptionFault::Twice => write!(f, "duplicate EXTERNAL_OPTION {name}"),
            OptionFault::Stype(stype) => write!(f, "{name} expected stype {stype}"),
            OptionFault::Value(wanted) => write!(f, "{name} expected {wanted}"),
        }
    }
}

impl std::error::Error for OptionMisfit {}
