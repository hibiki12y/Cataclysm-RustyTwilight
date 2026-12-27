//! Choose a survivor's square on the prepared starting floor.

use super::{World, SECTOR_SIZE};
use crate::{overmap::Vertical, random::Random, world::items::has_flag, Direction, Point};
use anyhow::{ensure, Context, Result};

impl World<'_> {
    /// The provisional player position identifies the starting overmap tile.
    /// Stay on that tile while rating escapes across the whole loaded floor.
    /// A failed search leaves the provisional position and map unchanged.
    pub fn choose_start_square(&mut self, seed: u64, allow_outside: bool) -> Result<Point> {
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && !self.is_riding()
                && self.boarded_vehicle().is_none(),
            "expected a new survivor on foot"
        );
        let position = self
            .find_start_square(seed, allow_outside)
            .context("no free starting square on this floor")?;
        self.player = position;
        if self.senses_enabled() {
            self.finish_start_observation()?;
        }
        Ok(position)
    }

    fn find_start_square(&self, seed: u64, allow_outside: bool) -> Option<Point> {
        let width = self.map.width();
        let height = self.map.height();
        let span = |coordinate: u16, size: u16| {
            let origin = coordinate / SECTOR_SIZE * SECTOR_SIZE;
            origin..origin.saturating_add(SECTOR_SIZE).min(size)
        };
        let xs = span(self.player.x, width);
        let ys = span(self.player.y, height);
        let site = xs
            .clone()
            .flat_map(|x| ys.clone().map(move |y| Point { x, y }));
        // A roof or a wholly open site can have no indoor floor at all.
        let allow_outside = allow_outside
            || !site
                .clone()
                .any(|p| self.map.standing_cost(p).is_some() && self.map.inside(p));
        let mut rng = Random(seed ^ 0x7374_6172_745f_7879);
        let nearby = (0..100).map(|_| Point {
            x: xs.start + rng.below(xs.len() as u64) as u16,
            y: ys.start + rng.below(ys.len() as u64) as u16,
        });
        let strength = self.spell_survivor().map_or(8, |s| u16::from(s.strength));
        let index = |p: Point| usize::from(p.y) * usize::from(width) + usize::from(p.x);
        let mut seen = vec![0; usize::from(width) * usize::from(height)];
        let mut pending = Vec::new();
        let mut largest = 0;
        let mut best = None;
        for (attempt, start) in nearby.chain(site).enumerate() {
            if seen[index(start)] != 0 || !self.free_start_square(start, allow_outside) {
                continue;
            }
            // A one-way latch can lead into a previously searched room.
            // Count each square once per search, including such rooms.
            let mark = attempt + 1;
            seen[index(start)] = mark;
            pending.push(start);
            let mut area = 0;
            while let Some(p) = pending.pop() {
                if p.x == 0
                    || p.y == 0
                    || p.x == width - 1
                    || p.y == height - 1
                    || self.map.at(p).is_some_and(|c| {
                        Vertical::Up.available(c)
                            || self.map.elevation() > 0 && Vertical::Down.available(c)
                    })
                {
                    return Some(start);
                }
                area += 1;
                for q in Direction::ALL.into_iter().filter_map(|d| p.neighbor(d)) {
                    let stamp = &mut seen[index(q)];
                    if *stamp != mark && self.start_passage(p, q, strength) {
                        *stamp = mark;
                        pending.push(q);
                    }
                }
            }
            if area > largest {
                largest = area;
                best = Some(start);
            }
        }
        best
    }

    fn free_start_square(&self, p: Point, allow_outside: bool) -> bool {
        let Some(cell) = self.map.resident(p) else {
            return false;
        };
        self.map.standing_cost(p).is_some()
            && (allow_outside || self.map.inside(p))
            && ![
                "GOES_UP",
                "GOES_DOWN",
                "NO_FLOOR",
                "NOITEM",
                "SEALED",
                "DEEP_WATER",
                "WATER_CUBE",
                "LAVA",
                "SHARP",
            ]
            .iter()
            .any(|flag| has_flag(cell, flag))
            && self.work_site_clear(p)
            && self.items_at(p).is_empty()
            && !self.hostile_trap(p)
            && self.fields_at(p).next().is_none()
            && (self.environment.is_some()
                || !self.map.initial_fields().iter().any(|f| f.position == p))
    }

    /// Assess the route without opening doors, breaking furniture or rolling
    /// for damage. Only the initial square is required to be indoors.
    fn start_passage(&self, from: Point, to: Point, strength: u16) -> bool {
        let Some(cell) = self.map.resident(to) else {
            return false;
        };
        if self.vehicle_wall(from, to) || has_flag(cell, "NO_FLOOR") {
            return false;
        }
        if self.foothold(to).is_some() {
            return true;
        }
        if self.vehicle_at(to).is_some() {
            return self.vehicle_door(to) == Some(false)
                && self.door_refusal(from, to, true).is_none();
        }
        if self.map.can_walk_or_open(to) && self.map.latch_yields(to, from) {
            return true;
        }
        cell.furniture
            .and_then(|f| self.bash_rule(&f.site))
            .or_else(|| self.bash_rule(&cell.terrain.site).filter(|b| !b.below))
            .is_some_and(|bash| bash.min <= strength)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, MapSpec, Survivor, Wave};
    use serde_json::json;

    fn room(rows: &[&str], player: Point, strength: u8) -> World<'static> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": rows, "fill_ter": "t_rock",
            "terrain": {
                ".": "t_floor", "g": "t_grass", "D": "t_door_locked_interior",
                "L": "t_door_locked", "<": "t_stairs_up", ">": "t_stairs_down"
            }
        }))
        .unwrap();
        let mut world = World::new(spec.build(data()).unwrap(), player).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world
            .set_survivor(Survivor {
                strength,
                ..Survivor::new(data())
            })
            .unwrap();
        world
    }

    /// A wholly open site can still start without ALLOW_OUTSIDE. Repeat the
    /// roll on a fresh copy, then refuse to move the survivor after play.
    #[test]
    fn outdoor_permission_and_seed_apply_before_the_first_move() {
        let old = Point { x: 0, y: 0 };
        let mut field = room(&["ggggg", "ggggg"], old, 8);
        let mut replay = field.clone();
        let at = field.choose_start_square(42, false).unwrap();
        assert_eq!(field.player(), at);
        assert_eq!(replay.choose_start_square(42, true).unwrap(), at);
        assert_eq!(field.elapsed_moves(), 0);
        field.advance_time(100).unwrap();
        assert!(field.choose_start_square(99, true).is_err());
        assert_eq!(field.player(), at);
    }

    /// Only the selected site's squares can be starting points. A path
    /// through the next site is an escape when it reaches the map boundary.
    #[test]
    fn the_edge_of_a_house_is_not_the_edge_of_the_loaded_map() {
        let wall = "#".repeat(48);
        let mut row = wall.clone();
        row.replace_range(0..1, ".");
        row.replace_range(23..25, "..");
        row.replace_range(28..32, "....");
        let start = Point { x: 24, y: 1 };
        let mut closed = room(&[&wall, &row, &wall], start, 8);
        assert!((28..32).contains(&closed.choose_start_square(42, false).unwrap().x));
        row.replace_range(0..24, &".".repeat(24));
        let mut open = room(&[&wall, &row, &wall], start, 8);
        assert_eq!(open.choose_start_square(42, false).unwrap(), start);
    }

    /// A pitched roof has no interior. A way downstairs beats a larger
    /// isolated patch, and a floor made up of only stairs stays unoccupied.
    #[test]
    fn a_roof_can_escape_downstairs_but_never_starts_on_the_landing() {
        let old = Point { x: 4, y: 1 };
        let mut roof = room(&["########", "#>g#ggg#", "########"], old, 8);
        roof.map.set_elevation(1);
        assert_eq!(
            roof.choose_start_square(42, false).unwrap(),
            Point { x: 2, y: 1 }
        );
        let landing = Point { x: 0, y: 0 };
        let mut blocked = room(&["<>"], landing, 8);
        assert!(blocked.choose_start_square(42, true).is_err());
        assert_eq!(blocked.player(), landing);
    }

    /// A room with an exit beats a larger sealed one at the exact strength
    /// required to break the lock. The simulated escape leaves the lock intact.
    #[test]
    fn strength_can_turn_a_sealed_room_into_the_best_escape() {
        let rows = ["#######", "D.#...#", "#######"];
        let old = Point { x: 3, y: 1 };
        let mut weak = room(&rows, old, 7);
        assert!(weak.choose_start_square(42, false).unwrap().x >= 3);
        let mut strong = room(&rows, old, 8);
        assert_eq!(
            strong.choose_start_square(42, false).unwrap(),
            Point { x: 1, y: 1 }
        );
        assert_eq!(
            strong.map.at(Point { x: 0, y: 1 }).unwrap().terrain.id,
            "t_door_locked_interior"
        );
    }

    /// A weak survivor can turn the deadbolt from the indoor tile, but
    /// replacing the floor with grass leaves only the larger room to choose.
    #[test]
    fn a_deadbolt_uses_the_approach_side() {
        let old = Point { x: 3, y: 1 };
        let mut inside = room(&["#######", "L.#...#", "#######"], old, 1);
        let mut outside = room(&["#######", "Lg#...#", "#######"], old, 1);
        assert_eq!(
            inside.choose_start_square(42, true).unwrap(),
            Point { x: 1, y: 1 }
        );
        assert!(outside.choose_start_square(42, true).unwrap().x >= 3);
    }

    /// The upstairs landing is an escape even when reached diagonally, but
    /// both stairs, the loose rock and the monster keep their own squares.
    #[test]
    fn start_beside_the_stairs_without_displacing_anything() {
        let mut world = room(
            &["###########", "#<####....#", "##...#>...#", "###########"],
            Point { x: 6, y: 1 },
            8,
        );
        let rock = Point { x: 3, y: 2 };
        let zombie = Point { x: 4, y: 2 };
        world.map.set_elevation(-1);
        world.place_item_by_id(rock, "rock", 1).unwrap();
        world.spawn_monster(zombie, "mon_zombie").unwrap();
        let at = world.choose_start_square(42, false).unwrap();
        assert_eq!(at, Point { x: 2, y: 2 });
        assert_eq!(world.player(), at);
        assert!(!world.items_at(rock).is_empty());
        assert_eq!(world.monsters()[0].position, zombie);
    }
}
