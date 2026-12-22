//! Signs on the map. A mark carries its look, so a client draws every kind
//! with the same code and needs no change when a package adds one.
use crt_core::{Direction, Point};
use serde::Serialize;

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
    Dot { size: u8 },
    /// The corners or the outline of the square.
    Frame,
    /// A transparent tint over the whole square.
    #[allow(dead_code)] // Zones and areas use it in later packages.
    Fill,
    /// A way off the map. A client turns the sign with its own projection.
    Arrow { to: Direction },
}

/// The meaning of a colour. Each client has its own palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tone {
    Plain,
    Good,
    Warn,
    Danger,
    #[allow(dead_code)] // Belongs to the palette that later packages use.
    Muted,
}
