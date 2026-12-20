//! Use the same visible threats for the movement panel and the replay report.
use crt_core::{Direction, World};

/// Several enemies can frighten the same mount in one turn. Show the
/// largest individual chance and leave the separate rolls to the world.
pub(crate) fn max_spook_chance(world: &World) -> f64 {
    world
        .monsters()
        .iter()
        .map(|m| world.mount_spook_chance(m))
        .fold(0.0, f64::max)
}

/// A step into an occupied tile interacts with its occupant. Skip those
/// tiles and impassable ground when listing the directions a mount fears.
pub(crate) fn refused_directions(world: &World) -> Vec<Direction> {
    let origin = world.player();
    Direction::ALL
        .into_iter()
        .filter(|&d| {
            origin.neighbor(d).is_some_and(|to| {
                world.map().step_cost(origin, to, world.distance).is_some()
                    && world.can_see(to)
                    && world.npc_at(to).is_none()
                    && !world.monsters().iter().any(|m| m.position == to)
                    && !world.mount_will_move(to)
            })
        })
        .collect()
}
