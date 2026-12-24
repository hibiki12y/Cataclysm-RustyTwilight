//! Active mutation powers of wave 3. Re-exports birth causes used by
//! `world/lifecycle/births.rs`.

mod body;
mod spawn;

pub(in crate::world) use spawn::SLIMESPRING;
pub use spawn::SLIMESPRING_HEMMED_IN;
