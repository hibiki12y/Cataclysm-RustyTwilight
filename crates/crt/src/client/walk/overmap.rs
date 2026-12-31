//! Turn one BN overmap tile into a normal, interruptible walk. A route
//! through the atlas does not grant sight of the map squares underneath.

use super::{cannot_walk, MapWindow, Point, Session, Walk};
use crt_core::overmap::SECTOR_SIZE;

/// BN travel_do_turn clamps the current tile's midpoint to the next tile's
/// inclusive bounds, except on the final leg where it aims for the center.
fn waypoint([x, y, z]: [i32; 3], [tx, ty, tz]: [i32; 3], last: bool) -> Option<[i32; 2]> {
    if z != tz {
        return None;
    }
    match (x.abs_diff(tx), y.abs_diff(ty)) {
        (1, 0) | (0, 1) => {}
        (0, 0) if last => {}
        _ => return None,
    }
    let side = i32::from(SECTOR_SIZE);
    let axis = |from, to: i32| {
        let offset = if last || from == to {
            side / 2
        } else if from < to {
            0
        } else {
            side - 1
        };
        to.checked_mul(side)?.checked_add(offset)
    };
    Some([axis(x, tx)?, axis(y, ty)?])
}

pub(super) fn destination(
    game: &Session,
    next: [i32; 3],
    last: bool,
) -> Option<(MapWindow, Point)> {
    let [tx, ty] = waypoint(game.overmap_player(), next, last)?;
    let window = MapWindow::for_mission(&game.mission)?;
    let target = Point {
        x: u16::try_from(tx.checked_sub(window.origin[0])?).ok()?,
        y: u16::try_from(ty.checked_sub(window.origin[1])?).ok()?,
    };
    window
        .contains(target, &game.mission)
        .then_some((window, target))
}

pub(super) fn distance(a: Point, b: Point) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

impl Walk {
    /// Being in the final OMT is insufficient. Only a visibly blocked center
    /// allows a substitute within BN's two-square search radius.
    pub(crate) fn overmap_arrived(game: &Session, target: [i32; 3]) -> bool {
        let world = &game.mission.world;
        let Some((window, goal)) = destination(game, target, true) else {
            return false;
        };
        let Some(center) = window.local(goal, &game.mission) else {
            return false;
        };
        let here = world.player();
        here == center
            || (distance(here, center) <= 2
                && world.senses_enabled()
                && world.peeked().is_none()
                && world.peeked_edge().is_none()
                && world.can_see(center)
                && !world.scenario_walkable(center))
    }

    /// Plan at most one visible leg. The caller rechecks the route after
    /// every stride and asks again if the waypoint was beyond sight.
    pub(in crate::client) fn overmap_leg(
        game: &Session,
        next: [i32; 3],
        last: bool,
    ) -> Option<Self> {
        let mission = &game.mission;
        let world = &mission.world;
        if cannot_walk(game).is_some()
            || !world.senses_enabled()
            || world.peeked().is_some()
            || world.peeked_edge().is_some()
            || (last && Self::overmap_arrived(game, next))
        {
            return None;
        }
        let (window, goal) = destination(game, next, last)?;
        let steps = world.scenario_approach(mission.scenario_maps()?, window.relative(goal)?)?;
        let mut steps = steps
            .into_iter()
            .map(|(dir, at)| Some((dir, window.project(at)?)))
            .collect::<Option<std::collections::VecDeque<_>>>()?;
        // Keep local routes in active-map coordinates, as with a click.
        // A crossing keeps its window so follow_step can reproject the rest.
        let crossing = steps
            .iter()
            .any(|&(_, p)| window.local(p, mission).is_none());
        if !crossing {
            for (_, p) in &mut steps {
                *p = window.local(*p, mission)?;
            }
        }
        let route = Self {
            target: steps.back()?.1,
            steps,
            due: None,
            window: crossing.then_some(window),
            trip: None,
        };
        // The itinerary is attached only after this first stride is validated.
        route.stride_key(game, true)?;
        Some(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client::tests::{encode, shelter},
        controls::step_key,
    };
    use crt_core::Direction;

    /// Clamp to the near edge in all directions across zero. Only the final
    /// leg may keep targeting the current tile after stepping over its edge.
    #[test]
    fn overmap_waypoints_use_inclusive_edges_and_signed_centers() {
        let from = [-1, -1, -2];
        for (next, edge, center) in [
            ([0, -1, -2], [0, -12], [12, -12]),
            ([-2, -1, -2], [-25, -12], [-36, -12]),
            ([-1, 0, -2], [-12, 0], [-12, 12]),
            ([-1, -2, -2], [-12, -25], [-12, -36]),
        ] {
            assert_eq!(waypoint(from, next, false), Some(edge));
            assert_eq!(waypoint(from, next, true), Some(center));
            assert_eq!(waypoint(next, next, true), Some(center));
            assert_eq!(waypoint(next, next, false), None);
        }
        for invalid in [
            [0, 0, -2],
            [0, -1, 0],
            [-1, 1, -2],
            [i32::MIN, i32::MAX, -2],
        ] {
            assert_eq!(waypoint(from, invalid, true), None);
        }
        assert_eq!(waypoint([i32::MAX, 0, 0], [i32::MAX, 0, 0], true), None);
    }

    /// The shelter walls hide at least one neighboring midpoint. Walk only
    /// to the visible approach, and never plan using a paid corner peek.
    #[test]
    fn overmap_approach_does_not_scout_past_the_survivors_sight() {
        let mut game = shelter();
        let before = encode(&game);
        let world = &game.mission.world;
        let [x, y] = world.atlas_position();
        let (next, goal, route) = [[x + 1, y, 0], [x - 1, y, 0], [x, y - 1, 0], [x, y + 1, 0]]
            .into_iter()
            .find_map(|next| {
                let (window, goal) = destination(&game, next, true)?;
                let goal = window.local(goal, &game.mission)?;
                if world.can_see(goal) {
                    return None;
                }
                Some((next, goal, Walk::overmap_leg(&game, next, true)?))
            })
            .expect("a visible approach to a hidden OMT center");
        assert!(route.window.is_none());
        assert!(distance(route.target, goal) < distance(world.player(), goal));
        assert!(route.steps.iter().all(|&(_, at)| world.can_see(at)));
        assert!(route.next(&game).is_some());
        assert!(before == encode(&game));
        let peek = Direction::ALL
            .into_iter()
            .filter_map(|dir| world.player().neighbor(dir))
            .find(|&at| world.peek_block(at).is_none())
            .unwrap();
        game.mission.world.peek(peek).unwrap();
        assert!(Walk::overmap_leg(&game, next, true).is_none());
    }

    /// A window crossing is one normal stride. Entering the final OMT is
    /// not arrival until reaching its center or a visible blocked substitute.
    #[test]
    fn overmap_walk_crosses_the_area_boundary_without_early_arrival() {
        let mut game = shelter();
        let world = &game.mission.world;
        let (border, [x, y, z]) = world.native_exit(Direction::East).unwrap();
        for step in world.walking_route(border).unwrap().steps {
            game.key(step_key(step)).unwrap();
        }
        assert_eq!(game.mission.world.player(), border);
        let next = [x.div_euclid(24), y.div_euclid(24), z];
        let before = encode(&game);
        let route = Walk::overmap_leg(&game, next, false).expect("a visible edge waypoint");
        let window = route.window.expect("cross-area route");
        let (_, goal) = destination(&game, next, false).unwrap();
        assert!(distance(route.target, goal) <= 2);
        assert!(window.local(route.target, &game.mission).is_none());
        assert!(before == encode(&game));
        game.key('6').unwrap();
        assert_eq!(game.mission.world.atlas_position(), [next[0], next[1]]);
        assert!(!Walk::overmap_arrived(&game, next));
        assert!(Walk::overmap_leg(&game, next, false).is_none());
        let last = Walk::overmap_leg(&game, next, true).expect("continue toward the center");
        assert!(last.window.is_none());
        assert!(last
            .steps
            .iter()
            .all(|&(_, p)| game.mission.world.can_see(p)));
    }
}
