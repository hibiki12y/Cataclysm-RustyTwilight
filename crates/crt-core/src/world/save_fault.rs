//! Refusals of a damaged save or BN world that the client words in the
//! language of the player. Their English text is the `Display` form.
use std::{error::Error, fmt};

#[derive(Debug)]
pub enum SaveFault {
    TileVarsTwice,
    TileVarsTruncated,
    TileVarsTooLong,
    /// The variables of a square of a saved game, against its map.
    TileVarsMisplaced,
    TileVarPosition(serde_json::Error),
    TileVarValue(serde_json::Error),
    OutsideSubmap,
    /// The name of the resident.
    Conversation(String),
    TalkMemory,
    TalkVariables,
    /// The id of the effect.
    EffectDose(String),
}

impl fmt::Display for SaveFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::TileVarsTwice => "duplicate BN tile variables",
            Self::TileVarsTruncated => "truncated BN tile variables",
            Self::TileVarsTooLong => "BN tile variables are too long",
            Self::TileVarsMisplaced => "invalid or duplicate BN tile variables",
            Self::TileVarPosition(_) => "invalid BN tile variable position",
            Self::TileVarValue(_) => "invalid BN tile variables",
            Self::OutsideSubmap => "BN position outside submap",
            Self::Conversation(name) => return write!(f, "invalid conversation with {name}"),
            Self::TalkMemory => "invalid memory of conversations",
            Self::TalkVariables => "invalid variables of conversations",
            Self::EffectDose(id) => {
                return write!(f, "invalid BN {id} duration or intensity");
            }
        };
        f.write_str(text)
    }
}

impl Error for SaveFault {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::TileVarPosition(cause) | Self::TileVarValue(cause) => Some(cause),
            _ => None,
        }
    }
}
