//! Data-driven maps and simulation for Cataclysm: Rusty Twilight.

mod catalog;
mod geometry;
mod map;
mod mapgen;
pub mod overmap;
mod random;
mod world;

pub use catalog::{BandageStats, Catalog, Definition, ZombieKind, ZombieStats};
pub use geometry::{Direction, Point};
pub use map::{Cell, Distance, Map, Route};
pub use mapgen::{MapLibrary, MapSpec};
pub use world::{
    Action, Item, Outcome, World, Zombie, MOVES_PER_TURN, PLAYER_DAMAGE, PLAYER_MAX_HP,
};
