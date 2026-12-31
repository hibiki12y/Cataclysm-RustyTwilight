//! Data-driven maps and simulation for Cataclysm: Rusty Twilight.

mod attitude;
mod calendar;
mod catalog;
pub mod character;
pub mod crafting;
mod exports;
mod fingerprint;
mod geometry;
mod map;
mod mapgen;
pub mod overmap;
pub mod parallel;
mod random;
#[cfg(debug_assertions)]
#[doc(hidden)]
pub mod save_formats;
pub mod setup;
mod world;

pub use exports::*;

/// With serde(default), distinguish an omitted field from an explicit, invalid null.
fn present<'de, D: serde::Deserializer<'de>, T: serde::Deserialize<'de>>(
    de: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(de).map(Some)
}
