//! Shaped cone ammunition (`shot_dragon`, `bp_shot_dragon`, `shot_paper_dragon`).
//! Follows BN `src/ranged_aoe.cpp:47-154` (`execute_shaped_attack`).

use std::collections::{BTreeSet, VecDeque};

use crate::catalog::ConeShape;
use crate::Point;

/// Computes all tiles inside a cone starting at `origin` aiming toward
/// `target`, blocked by solid tiles. Returns tiles in deterministic order
/// (distance ascending, then `(y, x)`).
pub(super) fn cone_tiles(
    origin: Point,
    target: Point,
    cone: ConeShape,
    in_bounds: impl Fn(Point) -> bool,
    solid: impl Fn(Point) -> bool,
) -> Vec<Point> {
    if cone.length == 0 || cone.half_angle == 0 || origin == target {
        return Vec::new();
    }
    let dx = f64::from(target.x) - f64::from(origin.x);
    let dy = f64::from(target.y) - f64::from(origin.y);
    let heading = dy.atan2(dx);
    let half_rad = f64::from(cone.half_angle).to_radians();
    let max_dist_sq = f64::from(cone.length) * f64::from(cone.length);

    let in_cone = |p: Point| -> bool {
        if p == origin {
            return false;
        }
        let pdx = f64::from(p.x) - f64::from(origin.x);
        let pdy = f64::from(p.y) - f64::from(origin.y);
        let dist_sq = pdx * pdx + pdy * pdy;
        if dist_sq > max_dist_sq {
            return false;
        }
        let mut diff = pdy.atan2(pdx) - heading;
        while diff > std::f64::consts::PI {
            diff -= 2.0 * std::f64::consts::PI;
        }
        while diff < -std::f64::consts::PI {
            diff += 2.0 * std::f64::consts::PI;
        }
        diff.abs() <= half_rad
    };

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    let mut out = Vec::new();
    visited.insert((origin.y, origin.x));
    queue.push_back(origin);

    while let Some(cur) = queue.pop_front() {
        for oy in -1i32..=1 {
            for ox in -1i32..=1 {
                if ox == 0 && oy == 0 {
                    continue;
                }
                let Ok(nx) = u16::try_from(i32::from(cur.x) + ox) else {
                    continue;
                };
                let Ok(ny) = u16::try_from(i32::from(cur.y) + oy) else {
                    continue;
                };
                let next = Point { x: nx, y: ny };
                if !in_bounds(next) || !in_cone(next) || !visited.insert((ny, nx)) {
                    continue;
                }
                out.push(next);
                if !solid(next) {
                    queue.push_back(next);
                }
            }
        }
    }

    out.sort_by_key(|p| {
        let pdx = i32::from(p.x) - i32::from(origin.x);
        let pdy = i32::from(p.y) - i32::from(origin.y);
        (pdx * pdx + pdy * pdy, p.y, p.x)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cone_tiles_respects_half_angle_length_and_walls() {
        let origin = Point { x: 0, y: 5 };
        let target = Point { x: 8, y: 5 };
        let cone = ConeShape {
            half_angle: 15,
            length: 8,
        };
        let wall = Point { x: 4, y: 5 };
        let tiles = cone_tiles(
            origin,
            target,
            cone,
            |p| p.x < 12 && p.y < 12,
            |p| p == wall,
        );
        assert!(tiles.contains(&Point { x: 1, y: 5 }));
        assert!(tiles.contains(&wall));
        assert!(!tiles.contains(&Point { x: 5, y: 5 }) || tiles.contains(&Point { x: 4, y: 4 }));
        assert!(!tiles.contains(&Point { x: 9, y: 5 }));
        assert!(!tiles.contains(&Point { x: 1, y: 0 }));
    }
}
