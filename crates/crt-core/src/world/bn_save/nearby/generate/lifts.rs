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

/// Whether a generated sector map contains a sarcophagus elevator control tile.
fn sector_has_elevator_control(map: &Map<'_>) -> bool {
    (0..map.height()).any(|y| {
        (0..map.width()).any(|x| {
            map.at(Point { x, y }).is_some_and(|c| {
                matches!(
                    c.terrain.id.as_str(),
                    "t_elevator_control_off" | "t_elevator_control"
                )
            })
        })
    })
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

    /// Draw the surface or `z = -2` floor of the current column before
    /// running `srcf_elevator` when that floor holds an elevator control panel
    /// (matching BN `action_srcf_elevator` seeing `z = -2` without a prior visit).
    pub fn prepare_srcf_elevator(&mut self, maps: &MapLibrary) -> Result<()> {
        if !self.in_wave(crate::world::gates::W_SRCF_ELEVATOR_UNVISITED) {
            return Ok(());
        }
        let Some([ox, oy, _]) = self.map.native.as_ref().map(|n| n.origin) else {
            return Ok(());
        };
        if self.unsaved.is_none() {
            return Ok(());
        }
        let sectors = i32::from(SIDE / SECTOR_SIZE);
        for z in [0_i8, -2_i8] {
            if self.has_elevator_control(z) {
                continue;
            }
            let Some((_, target)) = self.lift_floor_at(z) else {
                continue;
            };
            let Some((id, origin)) = self.undrawn_area(target) else {
                continue;
            };
            let has_control = {
                let unsaved = self.unsaved.as_ref().expect("checked");
                (0..sectors).any(|sy| {
                    (0..sectors).any(|sx| {
                        let place = [ox.div_euclid(24) + sx, oy.div_euclid(24) + sy, i32::from(z)];
                        !SOLID.contains(&unsaved.atlas.label(place))
                            && section(
                                self.map.catalog(),
                                maps,
                                &unsaved.atlas,
                                place,
                                unsaved.seed,
                                self.wave,
                            )
                            .is_ok_and(|(drawn, _)| sector_has_elevator_control(&drawn.map))
                    })
                })
            };
            if has_control {
                self.draw_neighbor(maps, id, origin, false)?;
            }
        }
        Ok(())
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
        // The floors between are part of the way for the travel graph, except
        // solid rock levels bridged directly by an elevator shaft (`haz_sar`).
        let skip_solid = next.in_wave(crate::world::gates::W_SRCF_ELEVATOR_UNVISITED);
        let sectors = i32::from(SIDE / SECTOR_SIZE);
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
                Some((id, origin)) => {
                    let all_solid = skip_solid
                        && next.unsaved.as_ref().is_some_and(|u| {
                            (0..sectors).all(|sy| {
                                (0..sectors).all(|sx| {
                                    let place = [
                                        origin[0].div_euclid(24) + sx,
                                        origin[1].div_euclid(24) + sy,
                                        origin[2],
                                    ];
                                    SOLID.contains(&u.atlas.label(place))
                                })
                            })
                        });
                    if !all_solid {
                        if let Err(err) = next.draw_neighbor(maps, id, origin, false) {
                            if !(next
                                .in_wave(crate::world::gates::W_SRCF_ELEVATOR_SOLID_INTERMEDIATE)
                                && err.is::<super::SolidGround>())
                            {
                                return Err(err);
                            }
                        }
                    }
                }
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

    /// What: activating `srcf_elevator` from the surface before visiting
    /// `z = -2` draws the unvisited basement across solid `z = -1`, powers
    /// both control panels with one access code, rides down via `ride_lift`,
    /// and passes `connected_areas_with_shafts` / `validate_native_floors`.
    /// Why: `hazardous_waste_sarcophagus` has no stairs or ladders between
    /// `z = 0` and `z = -2` (`#337`), unlike BN `action_srcf_elevator`.
    /// How: build a 3-floor `PracticeGround` (`z = 0`, solid `z = -1`,
    /// `z = -2`) over the real BN catalog, run `prepare_srcf_elevator`,
    /// `power_elevator`, `ride_lift(-2)`, and assert state invariants.
    #[test]
    fn srcf_elevator_prepares_and_rides_across_solid_intermediate_floor() {
        use crate::{overmap::PracticeGround, Survivor, Wave};
        use serde_json::json;

        let (data, maps) = crate::catalog::checkout::checkout();
        let mut rows = vec![vec!['.'; 24]; 24];
        rows[12][12] = 'E';
        rows[13][12] = 'e';
        let text =
            |r: Vec<Vec<char>>| -> Vec<String> { r.into_iter().map(String::from_iter).collect() };
        let ground = PracticeGround::read(
            &json!({
                "start": { "x": 12, "y": 12 },
                "tiles": [
                    {
                        "at": [0, 0, 0],
                        "terrain": "haz_sar_1_4",
                        "map": {
                            "fill_ter": "t_floor",
                            "rows": text(rows.clone()),
                            "terrain": { "E": "t_elevator", "e": "t_elevator_control_off" }
                        }
                    },
                    {
                        "at": [0, 0, -1],
                        "terrain": "empty_rock",
                        "map": {
                            "fill_ter": "t_rock",
                            "rows": text(vec![vec!['#'; 24]; 24]),
                            "terrain": { "#": "t_rock" }
                        }
                    },
                    {
                        "at": [0, 0, -2],
                        "terrain": "haz_sar_b_4",
                        "map": {
                            "fill_ter": "t_floor",
                            "rows": text(rows),
                            "terrain": { "E": "t_elevator", "e": "t_elevator_control_off" }
                        }
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let (mut world, _) =
            World::new_practice(data, maps, ground, (42, Survivor::new(data), Wave::CURRENT))
                .unwrap();
        world.enable_settlement(crate::Calendar::default()).unwrap();
        world.enable_lifecycle(42).unwrap();
        let code = data.item_kind("sarcophagus_access_code").unwrap();
        world.give_starting_item(code).unwrap();

        let off = 2 * SECTOR_SIZE;
        let control = Point {
            x: off + 12,
            y: off + 13,
        };
        assert!(!world.has_elevator_control(-2));
        world.prepare_srcf_elevator(maps).unwrap();
        assert!(world.has_elevator_control(-2));

        let mut lines = Vec::new();
        world.power_elevator(&mut lines).unwrap();
        assert!(
            lines.iter().any(|(_, en)| en.contains("Overridden")),
            "{lines:?}"
        );
        assert_eq!(world.count(code), 0);
        assert_eq!(
            world.map().at(control).unwrap().terrain.id,
            "t_elevator_control"
        );

        world.ride_lift(maps, -2).unwrap();
        assert_eq!(world.elevation(), -2);
        assert_eq!(
            world.map().at(control).unwrap().terrain.id,
            "t_elevator_control"
        );
        world.validate_native_floors().unwrap();
        let start = world
            .zone_map(world.initial_zone_id())
            .unwrap()
            .native
            .as_ref()
            .unwrap()
            .origin;
        assert!(super::super::scenario::connected_areas_with_shafts(
            start,
            &[start, [start[0], start[1], -2]]
        ));
    }

    /// What: an elevator bridging `0F -> -2F` must skip an intermediate `Z=-1`
    /// area whose OMT label is outside `SOLID` when that area has zero walkable
    /// tiles, while pre-gate `0.246.0` keeps failing with `SolidGround`.
    /// Why: reproduces #432 (SRCF elevator blocked when `nuclear_plant` shares
    /// the `5x5` `Z=-1` area).
    /// How: place `nuclear_plant_13_0_-1` filled with `t_rock` at `[0, 0, -1]`,
    /// run `ride_lift(maps, -2)` on `Wave::CURRENT` and `0.246.0`.
    #[test]
    fn srcf_elevator_skips_non_solid_empty_intermediate_floor() {
        use crate::{overmap::PracticeGround, Survivor, Wave};
        use serde_json::json;

        let (data, maps) = crate::catalog::checkout::checkout();
        let mut rows = vec![vec!['.'; 24]; 24];
        rows[12][12] = 'E';
        rows[13][12] = 'e';
        let text =
            |r: Vec<Vec<char>>| -> Vec<String> { r.into_iter().map(String::from_iter).collect() };
        let make = |wave: Wave| {
            let ground = PracticeGround::read(
                &json!({
                    "start": { "x": 12, "y": 12 },
                    "tiles": [
                        {
                            "at": [0, 0, 0],
                            "terrain": "haz_sar_1_4",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(rows.clone()),
                                "terrain": { "E": "t_elevator", "e": "t_elevator_control" }
                            }
                        },
                        {
                            "at": [0, 0, -1],
                            "terrain": "nuclear_plant_13_0_-1",
                            "map": {
                                "fill_ter": "t_rock",
                                "rows": text(vec![vec!['#'; 24]; 24]),
                                "terrain": { "#": "t_rock" }
                            }
                        },
                        {
                            "at": [0, 0, -2],
                            "terrain": "haz_sar_b_4",
                            "map": {
                                "fill_ter": "t_floor",
                                "rows": text(rows.clone()),
                                "terrain": { "E": "t_elevator", "e": "t_elevator_control" }
                            }
                        }
                    ]
                })
                .to_string(),
            )
            .unwrap();
            let (mut world, _) =
                World::new_practice(data, maps, ground, (42, Survivor::new(data), wave)).unwrap();
            world.enable_settlement(crate::Calendar::default()).unwrap();
            world.enable_lifecycle(42).unwrap();
            world
        };

        let mut cur = make(Wave::CURRENT);
        cur.ride_lift(maps, -2).unwrap();
        assert_eq!(cur.elevation(), -2);
        cur.validate_native_floors().unwrap();

        let mut old = make(Wave::of_release("0.246.0").unwrap());
        let err = old.ride_lift(maps, -2).unwrap_err();
        assert!(err.is::<super::super::SolidGround>(), "{err:#}");
        assert_eq!(err.to_string(), "the ground beyond is solid");
    }
}
