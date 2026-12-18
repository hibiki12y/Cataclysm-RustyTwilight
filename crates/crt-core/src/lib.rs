//! Data-driven maps and simulation for Cataclysm: Rusty Twilight.

mod catalog;
mod geometry;
mod map;
mod world;

pub use catalog::{Catalog, Definition};
pub use geometry::{Direction, Point};
pub use map::{Cell, Distance, Map, MapSpec};
pub use world::{Action, Outcome, World, MOVES_PER_TURN};
