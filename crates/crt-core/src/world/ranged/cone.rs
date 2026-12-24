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
        let tiles = cone_tiles(origin, target, cone, |p| p.x < 12 && p.y < 12, |p| p.x == 4);
        assert!(tiles.contains(&Point { x: 1, y: 5 }));
        assert!(tiles.contains(&Point { x: 3, y: 5 }));
        assert!(tiles.contains(&Point { x: 4, y: 5 }));
        assert!(!tiles.contains(&Point { x: 5, y: 5 }));
        assert!(!tiles.contains(&Point { x: 9, y: 5 }));
        assert!(!tiles.contains(&Point { x: 1, y: 0 }));
    }

    #[test]
    fn fire_cone_skips_adjacent_friendly_monster() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = crate::Catalog::load(&root).unwrap();
        let rows = vec!["............"; 7];
        let spec: crate::MapSpec =
            serde_json::from_value(serde_json::json!({"rows": rows, "fill_ter": "t_floor"}))
                .unwrap();
        let mut w = crate::World::new(spec.build(&data).unwrap(), Point { x: 1, y: 3 }).unwrap();
        w.enable_wave(crate::Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();

        let gun = w
            .give_starting_item(data.item_kind("remington_870").unwrap())
            .unwrap();
        let _ammo = w
            .give_starting_item(data.item_kind("shot_dragon").unwrap())
            .unwrap();
        w.apply(crate::Action::ToggleInstance(gun));
        w.apply(crate::Action::Reload);

        let friend = Point { x: 2, y: 3 };
        let foe = Point { x: 5, y: 3 };
        w.spawn_monster(friend, "mon_dog").unwrap();
        w.spawn_monster(foe, "mon_zombie").unwrap();
        w.zombies[0].timers.friendly_until = Some(u64::MAX);
        let friend_hp = w.zombies[0].hp;
        let foe_hp = w.zombies[1].hp;

        assert_eq!(
            w.apply(crate::Action::Shoot(Point { x: 8, y: 3 })),
            crate::Outcome::Fired
        );
        assert_eq!(
            w.monsters()
                .iter()
                .find(|m| m.kind.id() == "mon_dog")
                .unwrap()
                .hp,
            friend_hp,
            "adjacent friend skipped"
        );
        assert!(
            w.monsters()
                .iter()
                .find(|m| m.kind.id() == "mon_zombie")
                .map_or(true, |m| m.hp < foe_hp),
            "foe in cone hit"
        );
    }
}
