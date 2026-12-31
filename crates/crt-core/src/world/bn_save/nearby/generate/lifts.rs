//! The lifts of drawn buildings (BN `iexamine::elevator`). A lift goes to
//! each floor with a shaft within three squares of the same place. It takes
//! no time and carries the items and the vehicles that stand on it.

use anyhow::{ensure, Context, Result};

use super::{section, Abs, MapLibrary, World, SECTOR_SIZE, SIDE};
use crate::world::community::{is_elevator_tile, lift_tiles};
use crate::{Map, Point};

/// BN `find_elevators_nearby`: how far a shaft may be out of line.
const MISALIGNED: u16 = 3;
/// Terrain without rooms, which is not worth drawing for a look.
const SOLID: [&str; 5] = ["open_air", "empty_rock", "rock", "solid_earth", "deep_rock"];

/// A floor on the panel of a lift.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LiftFloor {
    pub z: i8,
    /// The overmap terrain, whose name BN shows.
    pub terrain: String,
    /// The lift is here now.
    pub here: bool,
}

/// The shaft square nearest to `p`, by rows and then columns among equals.
fn shaft(map: &Map<'_>, p: Point) -> Option<Point> {
    (p.y.saturating_sub(MISALIGNED)..=p.y.saturating_add(MISALIGNED))
        .flat_map(|y| {
            (p.x.saturating_sub(MISALIGNED)..=p.x.saturating_add(MISALIGNED))
                .map(move |x| Point { x, y })
        })
        .filter(|&q| is_elevator_tile(map, q))
        .min_by_key(|&q| (p.x.abs_diff(q.x).max(p.y.abs_diff(q.y)), q.y, q.x))
}

impl World<'_> {
    /// The zone at the height `z` of this place, if the survivor's map has one.
    fn lift_floor_at(&self, z: i8) -> Option<(String, Abs)> {
        let [x, y, _] = self.map.native.as_ref()?.origin;
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let target = [x, y, i32::from(z)];
        Some((self.native_zone_name(target, start), target))
    }

    /// The floors that the controls at `at` offer, from the top. This draws
    /// the rooms of floors that nobody has entered, but keeps none of them.
    pub fn lift_floors(&self, maps: &MapLibrary, at: Point) -> Vec<LiftFloor> {
        let Some((unsaved, [ox, oy, now])) = self
            .unsaved
            .as_ref()
            .zip(self.map.native.as_ref().map(|n| n.origin))
        else {
            return Vec::new();
        };
        let local = Point {
            x: at.x % SECTOR_SIZE,
            y: at.y % SECTOR_SIZE,
        };
        let place = |z: i8| {
            [
                ox.div_euclid(24) + i32::from(at.x / SECTOR_SIZE),
                oy.div_euclid(24) + i32::from(at.y / SECTOR_SIZE),
                i32::from(z),
            ]
        };
        (-10..=10)
            .rev()
            .filter_map(|z: i8| {
                let (id, target) = self.lift_floor_at(z)?;
                let terrain = unsaved.atlas.label(place(z));
                let served = if let Some(map) = self.zone_map(&id) {
                    shaft(map, at).is_some()
                } else {
                    !SOLID.contains(&terrain)
                        && self.undrawn_area(target).is_some()
                        && section(
                            self.map.catalog(),
                            maps,
                            &unsaved.atlas,
                            place(z),
                            unsaved.seed,
                            self.wave,
                        )
                        .is_ok_and(|(drawn, _)| shaft(&drawn.map, local).is_some())
                };
                served.then(|| LiftFloor {
                    z,
                    terrain: terrain.to_owned(),
                    here: i32::from(z) == now,
                })
            })
            .collect()
    }

    /// The lift of the hub asks for clearance (`robofac.lua`).
    pub fn lift_locked(&self, at: Point) -> bool {
        self.drawn_terrain(at)
            .is_some_and(|id| id.starts_with("robofachq_"))
            && !self.hub_clearance()
    }

    /// Ride the lift under the survivor to the height `z`. A refusal changes
    /// nothing.
    pub fn ride_lift(&mut self, maps: &MapLibrary, z: i8) -> Result<()> {
        let from = lift_tiles(&self.map, self.player);
        ensure!(!from.is_empty(), "stand on the elevator first");
        let now = self.map.elevation();
        ensure!(z != now, "already on this floor");
        ensure!(!self.lift_locked(self.player), "no clearance");
        let mut next = self.clone();
        // The floors between are part of the way for the travel graph.
        let mut level = now;
        while level != z {
            level += (z - level).signum();
            let (_, target) = next
                .lift_floor_at(level)
                .context("no floor of this building")?;
            match next.undrawn_area(target) {
                Some((id, origin)) if level == z => {
                    next.draw_area(maps, &id, origin, true, false)?
                }
                // Nobody enters this floor now, but a save needs its clocks.
                Some((id, origin)) => next.draw_neighbor(maps, id, origin, false)?,
                None => {}
            }
        }
        let (id, _) = next.lift_floor_at(z).context("no floor of this building")?;
        let map = next.zone_map(&id).context("the lift does not stop there")?;
        let landing = shaft(map, self.player).context("the lift does not stop there")?;
        let dest = lift_tiles(map, landing);
        let source = self.active_zone().to_owned();
        next.clear_lift(&id, &dest)?;
        next.enter_by_lift(&id, None, landing)?;
        let shift = |p: Point| {
            let moved = |p: u16, from: u16, to: u16| {
                u16::try_from(i32::from(p) + i32::from(to) - i32::from(from)).ok()
            };
            Some(Point {
                x: moved(p.x, self.player.x, landing.x)?,
                y: moved(p.y, self.player.y, landing.y)?,
            })
            .filter(|q| q.x < SIDE && q.y < SIDE)
        };
        for &(x, y) in &from {
            let p = Point { x, y };
            // A smaller shaft leaves the things beside it with the survivor.
            let to = shift(p)
                .filter(|q| dest.contains(&(q.x, q.y)))
                .unwrap_or(landing);
            next.carry_parked(&source, p, to);
        }
        next.validate_native_floors()?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The nearest shaft square counts, also when the shaft is out of line,
    /// but not one that is four squares away. Two rows of floor show it.
    #[test]
    fn a_misaligned_shaft_is_found_within_three_squares() {
        let data = crate::catalog::checkout::data();
        let spec: crate::MapSpec = serde_json::from_value(serde_json::json!({
            "rows": ["........E.", "..E......."],
            "fill_ter": "t_floor",
            "terrain": {"E": "t_elevator"},
        }))
        .unwrap();
        let map = spec.build(data).unwrap();
        let at = |x, y| shaft(&map, Point { x, y });
        assert_eq!(at(0, 0), Some(Point { x: 2, y: 1 }));
        assert_eq!(at(4, 1), Some(Point { x: 2, y: 1 }));
        assert_eq!(at(6, 0), Some(Point { x: 8, y: 0 }));
        assert_eq!(
            lift_tiles(&map, Point { x: 8, y: 0 }),
            std::collections::BTreeSet::from([(8, 0)])
        );
        assert!(lift_tiles(&map, Point { x: 7, y: 0 }).is_empty());
    }
}
