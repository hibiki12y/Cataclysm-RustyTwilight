//! Signs on the map. A mark carries its look, so a client draws every kind
//! with the same code and needs no change when a package adds one.
use crt_core::{Direction, Point};
use serde::{Deserialize, Serialize};

use super::{valley, AMBER, DANGER, DIM, MINT, PALE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Mark {
    pub at: Point,
    pub shape: Shape,
    pub tone: Tone,
    /// Drawn in the middle of the square on top of the shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glyph: Option<char>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Shape {
    /// A small square in the middle, in canvas pixels.
    #[cfg_attr(not(any(test, feature = "graphics")), allow(dead_code))] // Vehicles, for now.
    Dot { size: u8 },
    /// The corners or the outline of the square.
    Frame,
    /// A transparent tint over the whole square.
    Fill,
    /// A way off the map. A client turns the sign with its own projection.
    #[cfg_attr(not(any(test, feature = "graphics")), allow(dead_code))]
    Arrow { to: Direction },
}

/// The meaning of a colour. Each client has its own palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tone {
    Plain,
    Good,
    Warn,
    Danger,
    #[allow(dead_code)] // Belongs to the palette that later packages use.
    Muted,
}

impl Tone {
    /// The colour of a text screen, as an index into the xterm palette.
    pub(crate) fn ink(self) -> u8 {
        match self {
            Self::Plain => PALE,
            Self::Good => MINT,
            Self::Warn => AMBER,
            Self::Danger => DANGER,
            Self::Muted => DIM,
        }
    }
}

impl Mark {
    /// The letter on a text map. A creature or a danger stays visible under a
    /// dot or a tint, but not under a frame or a sign with its own glyph.
    pub(super) fn letter(&self, occupied: bool) -> Option<char> {
        self.glyph.or(match self.shape {
            Shape::Frame => Some('X'),
            _ if occupied => None,
            Shape::Dot { .. } => Some('•'),
            Shape::Fill => Some('▒'),
            Shape::Arrow { to } => Some(valley::arrow(to)),
        })
    }
}
