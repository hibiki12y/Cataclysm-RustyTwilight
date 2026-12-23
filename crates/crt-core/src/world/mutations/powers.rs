//! Powers that change the body or the way it lives. Each group of powers is a
//! file of its own: `body` for eating, sensing, sleeping, flying and the
//! chimera shell.

mod body;
mod spawn;

pub(in crate::world) use body::BodyState;
pub use body::{BodyPower, Meal, NectarReport, ShellForm};
