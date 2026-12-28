//! A walking preview consults known overmap terrain only. Local obstacles
//! and the safety of each actual step are checked separately during travel.

use super::{Tile, Water, SIZE};
use crate::overmap::SECTOR_SIZE;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

const RADIUS: u32 = 4 * SIZE as u32;
const MAX_TILES: usize = 100_000;

/// Both corners must be representable as absolute map squares. The search
/// radius uses octile distance, even though the walker crosses shared edges.
fn in_range(from: Tile, [x, y, z]: Tile) -> bool {
    let dx = from[0].abs_diff(x);
    let dy = from[1].abs_diff(y);
    if z != from[2] || !(-10..=10).contains(&z) || dx.max(dy) > RADIUS {
        return false;
    }
    let side = i32::from(SECTOR_SIZE);
    let fits = |n: i32| {
        n.checked_mul(side)
            .and_then(|v| v.checked_add(side - 1))
            .is_some()
    };
    let diagonal = dx.min(dy);
    let straight = dx.abs_diff(dy);
    2 * diagonal * diagonal <= (RADIUS - straight).pow(2) && fits(x) && fits(y)
}

/// Terrain types have already been resolved from rotations and connections.
/// A path mark cannot turn open water, air or a solid wall into a road.
fn walking_cost(kind: &str, marked: bool) -> Option<u32> {
    if matches!(
        kind,
        "" | "null"
            | "unknown"
            | "open_air"
            | "empty_rock"
            | "deep_rock"
            | "solid_earth"
            | "rock_border"
            | "microlab_rock_border"
            | "bridge_under"
            | "lake_underwater_shore"
            | "water"
            | "wall"
    ) || kind.starts_with("wall_")
        || kind.ends_with("_wall")
        || Water::neighbor(Some(kind)) == Water::Lake
    {
        return None;
    }
    Some(match kind {
        _ if marked => 10,
        "road" | "bridge" | "bridge_road" | "bridgehead_ground" | "bridgehead_ramp"
        | "road_nesw_manhole" | "subway" | "lab_subway" | "rural_road" | "dirt_road" => 10,
        id if id.starts_with("rural_road_") || id.starts_with("dirt_road_") => 10,
        "field" => 15,
        "forest_trail" => 18,
        "river" | "lake_shore" => 20,
        id if id.starts_with("river_") || id.starts_with("lake_") => 20,
        "forest_water" => 100,
        _ => 30,
    })
}

/// Plot a same-floor walk in absolute OMTs, omitting the start and including
/// the destination. The caller supplies the known terrain type and path mark,
/// or None for a hidden or dangerous tile. Each tile is queried at most once.
pub fn walking_path<'a>(
    from: Tile,
    to: Tile,
    mut terrain: impl FnMut(Tile) -> Option<(&'a str, bool)>,
) -> Option<Vec<Tile>> {
    if from == to || !in_range(from, from) || !in_range(from, to) {
        return None;
    }
    let mut costs = HashMap::new();
    let mut cost = |at| {
        if !in_range(from, at) || (costs.len() >= MAX_TILES && !costs.contains_key(&at)) {
            return None;
        }
        *costs.entry(at).or_insert_with(|| {
            let (kind, marked) = terrain(at)?;
            walking_cost(kind, marked)
        })
    };
    cost(from)?;
    cost(to)?;

    // Crossing between adjacent edge midpoints is shorter than going straight.
    // Keep the best arrival on each axis, since the next turn depends on it.
    let start = (from, 0);
    let mut reached = HashMap::from([(start, (0, start))]);
    let mut order = 0;
    let mut open = BinaryHeap::from([Reverse((0, order, 0, start))]);
    while let Some(Reverse((_, _, spent, state @ (at, axis)))) = open.pop() {
        let &(best, parent) = reached.get(&state)?;
        if spent != best {
            continue;
        }
        if at == to {
            let mut route = Vec::new();
            let mut cursor = state;
            while cursor != start {
                route.push(cursor.0);
                cursor = reached.get(&cursor)?.1;
            }
            route.reverse();
            return Some(route);
        }

        let base = if at == from { 0 } else { cost(at)? };
        // Stable ties follow BN's east, south, west, north expansion order.
        for [dx, dy] in [[1, 0], [0, 1], [-1, 0], [0, -1]] {
            let next = [at[0] + dx, at[1] + dy, at[2]];
            if next == from || next == parent.0 || cost(next).is_none() {
                continue;
            }
            let direction = usize::from(dy != 0);
            let price = if direction == axis {
                base
            } else {
                base * 99 / 140
            };
            let total = spent + price;
            let arrival = (next, direction);
            if reached.get(&arrival).is_some_and(|&(old, _)| old <= total) {
                continue;
            }
            reached.insert(arrival, (total, state));
            // Even a turn on a road costs at least seven units.
            let remaining = next[0].abs_diff(to[0]) + next[1].abs_diff(to[1]);
            order += 1;
            open.push(Reverse((total + 7 * remaining, order, total, arrival)));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand-drawn path lowers the price of dry terrain but cannot make a
    /// submerged or impassable terrain traversable, even as a destination.
    #[test]
    fn walking_costs_keep_water_and_rock_closed_to_marks() {
        for (kind, price) in [
            ("road", 10),
            ("bridge", 10),
            ("road_nesw_manhole", 10),
            ("dirt_road_ne", 10),
            ("field", 15),
            ("forest_trail", 18),
            ("lake_shore", 20),
            ("river_ne", 20),
            ("forest", 30),
            ("house", 30),
            ("forest_water", 100),
        ] {
            assert_eq!(walking_cost(kind, false), Some(price), "{kind}");
            assert_eq!(walking_cost(kind, true), Some(10), "{kind}");
        }
        for kind in [
            "river_center",
            "lake_surface",
            "lake_water_cube",
            "lake_underwater_shore",
            "bridge_under",
            "open_air",
            "solid_earth",
            "rock_border",
            "microlab_rock_border",
            "empty_rock",
            "deep_rock",
            "wall",
            "unknown",
        ] {
            assert_eq!(walking_cost(kind, true), None, "{kind}");
        }
    }

    /// Invalid endpoints are rejected before consulting the atlas. Check
    /// the axial and diagonal limits separately, including signed extremes.
    #[test]
    fn walking_bounds_precede_any_terrain_lookup() {
        let here = [0, 0, 0];
        assert!(in_range(here, [-720, 0, 0]));
        assert!(in_range(here, [509, -509, 0]));
        for there in [
            here,
            [0, 0, -1],
            [721, 0, 0],
            [510, 510, 0],
            [i32::MAX, i32::MIN, 0],
        ] {
            assert_eq!(walking_path(here, there, |_| unreachable!()), None);
        }
        for start in [[i32::MAX, 0, 0], [i32::MIN, 0, 0], [0, 0, -11]] {
            let goal = [start[0], 1, start[2]];
            assert_eq!(walking_path(start, goal, |_| unreachable!()), None);
        }
    }

    /// Equal costs keep the east-first preview stable. Going one step
    /// farther south makes the other approach cheaper by a second turn.
    #[test]
    fn walking_preview_accounts_for_the_arrival_axis() {
        let start = [-2, -2, -1];
        let field = |_| Some(("field", false));
        let middle = [-1, -1, -1];
        let end = [-1, 0, -1];
        assert_eq!(
            walking_path(start, middle, field),
            Some(vec![[-1, -2, -1], middle])
        );
        assert_eq!(
            walking_path(start, end, field),
            Some(vec![[-2, -1, -1], middle, end])
        );
    }

    /// Compare the direct forest path with a longer road and a matching
    /// line of private path marks. Never query a hidden tile twice.
    #[test]
    fn walking_prefers_a_road_or_marked_detour() {
        let route = |kind, marked| {
            let mut scanned = std::collections::BTreeSet::new();
            walking_path([0, 0, 0], [4, 0, 0], |at @ [x, y, _]| {
                assert!(scanned.insert(at));
                match (x, y) {
                    (0..=4, 0) => Some(("forest", false)),
                    (0..=4, 1) => Some((kind, marked)),
                    _ => None,
                }
            })
            .unwrap()
        };
        assert_eq!(
            route("forest", false),
            [[1, 0, 0], [2, 0, 0], [3, 0, 0], [4, 0, 0]]
        );
        let detour = [
            [0, 1, 0],
            [1, 1, 0],
            [2, 1, 0],
            [3, 1, 0],
            [4, 1, 0],
            [4, 0, 0],
        ];
        assert_eq!(route("road", false), detour);
        assert_eq!(route("forest", true), detour);
    }

    /// A known goal cannot be reached by jumping across an unseen tile or
    /// cutting a blocked corner, irrespective of a path mark on the barrier.
    #[test]
    fn walking_requires_a_contiguous_known_route() {
        for gap in [
            None,
            Some(("rock_border", true)),
            Some(("river_center", true)),
        ] {
            let route = walking_path([0, 0, 0], [2, 0, 0], |at| match at {
                [0 | 2, 0, 0] | [1, 1, 0] => Some(("road", false)),
                [1, 0, 0] => gap,
                _ => None,
            });
            assert_eq!(route, None);
        }
    }
}
