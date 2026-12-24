//! Powers that change the body or the way it lives. Each group of powers is a
//! file of its own: `body` for eating, sensing, sleeping, flying and the
//! chimera shell; `spawn` for active mutation birth causes.

mod body;
mod spawn;

pub(in crate::world) use body::BodyState;
pub use body::{BodyPower, Meal, NectarReport, ShellForm};
pub(in crate::world) use spawn::SLIMESPRING;
pub use spawn::SLIMESPRING_HEMMED_IN;
