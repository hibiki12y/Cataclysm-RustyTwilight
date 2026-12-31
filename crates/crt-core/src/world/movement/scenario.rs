//! Plan across the same visible square as the terrain view. This transient
//! map contains no saved population, fogged terrain or remembered objects.

use std::collections::BTreeMap;

use super::{elapsed_at_speed, World, MOVES_PER_TURN};
use crate::{
    overmap::SECTOR_SIZE,
    world::{gates, items::has_flag, senses::VIEW},
    Cell, Direction, EdgeSquare, Map, MapLibrary, Point,
};

const SIDE: u16 = VIEW * 2 + 1;

impl World<'_> {
    /// A closed door may be the only entrance to the next OMT. Check
    /// the floor after a bump, without actually changing the door. A door
    /// with LOCKED and an open transition can be unlatched from inside.
    fn walk_opens_door(&self, cell: Cell<'_>) -> bool {
        cell.move_cost().is_none()
            && cell.can_bump_open()
            && self.map.door_transition(cell, true).is_some_and(|opened| {
                self.map.supported(opened)
                    && opened.move_cost().is_some()
                    && !opened.terrain.flags.contains("DEEP_WATER")
            })
    }

    /// Entry and opening are separate actions. Even a walkable vehicle
    /// mount can require the survivor to move a curtain first.
    pub fn can_enter_on_step(&self, at: Point) -> bool {
        !self.door_ahead(self.player, at) && self.walk_cost(self.player, at).is_some()
    }

    /// Recheck the opening step of a planned walk. A vehicle can have
    /// a closed curtain on a square that already supports a walker.
    pub fn can_open_on_step(&self, at: Point) -> bool {
        if !self.can_operate_door(at, true) {
            return false;
        }
        if self.vehicle_at(at).is_some() {
            return self.door_ahead(self.player, at)
                && self.door_refusal(self.player, at, true).is_none();
        }
        self.map
            .at(at)
            .is_some_and(|cell| self.walk_opens_door(cell))
    }

    /// A visibly blocked center allows a substitute. An ordinary closed
    /// door is still a valid goal: the route must open it before entry.
    pub fn scenario_walkable(&self, at: Point) -> bool {
        self.foothold(at).is_some()
            || (self.vehicle_at(at).is_none()
                && self
                    .map
                    .at(at)
                    .is_some_and(|cell| self.walk_opens_door(cell)))
    }

    /// Check exposure only at a visible approach to an inside latch. The
    /// search window omits sky data and fills unseen cells with walls.
    /// A preview without a populated floor cannot establish an inside.
    fn route_inside(&self, [x, y]: [i16; 2]) -> bool {
        let Some(native) = &self.map.native else {
            return false;
        };
        let axis = |delta: i16, side: u16| {
            let offset = i32::from(delta).rem_euclid(i32::from(side));
            (i32::from(delta) - offset, offset as u16)
        };
        let (dx, x) = axis(x, self.map.width());
        let (dy, y) = axis(y, self.map.height());
        let from = Point { x, y };
        if dx == 0 && dy == 0 {
            return self.map.inside(from);
        }
        let [sx, sy, z] = native.origin;
        let origin = [sx + dx, sy + dy, z];
        self.zones.parked.values().any(|area| {
            area.map
                .native
                .as_ref()
                .is_some_and(|floor| floor.origin == origin)
                && area.map.inside(from)
        })
    }

    /// Walk to a currently visible square beyond the active area. Both the
    /// destination and each step use signed coordinates on the active axes.
    /// A door occurs twice, matching the ordinary walking route.
    pub fn scenario_walk(
        &self,
        maps: &MapLibrary,
        destination: [i16; 2],
    ) -> Option<Vec<(Direction, [i16; 2])>> {
        self.scenario_route(maps, destination, false)
    }

    /// Walk toward a local or adjacent OMT waypoint. Only this kind of
    /// travel may end a leg at a closer square when sight limits the route.
    pub fn scenario_approach(
        &self,
        maps: &MapLibrary,
        destination: [i16; 2],
    ) -> Option<Vec<(Direction, [i16; 2])>> {
        self.scenario_route(maps, destination, true)
    }

    fn scenario_route(
        &self,
        maps: &MapLibrary,
        destination: [i16; 2],
        approach: bool,
    ) -> Option<Vec<(Direction, [i16; 2])>> {
        self.scenario_origin()?;
        if !self.senses_enabled()
            || self.peeked_edge().is_some()
            || (approach && (self.peeked.is_some() || self.is_riding()))
            || self.webbed() > 0
            || self.mount_webbed() > 0
            || self.knocked_down()
            || self.grabbed()
            || self.boarded_vehicle().is_some()
            || self.mutation_powered("SHELL2")
        {
            return None;
        }
        let pass = self.sight_pass_at(self.peeked.unwrap_or(self.player));
        let x0 = pass.player.x as i16 - VIEW as i16;
        let y0 = pass.player.y as i16 - VIEW as i16;
        let project = |[x, y]: [i16; 2]| {
            let x = u16::try_from(x.checked_sub(x0)?).ok()?;
            let y = u16::try_from(y.checked_sub(y0)?).ok()?;
            (x < SIDE && y < SIDE).then_some(Point { x, y })
        };
        let local = |p: Point| project([p.x as i16, p.y as i16]);
        let target = project(destination)?;
        let start = local(self.player)?;
        let relative = |p: Point| [x0 + p.x as i16, y0 + p.y as i16];
        let active = |p: Point| {
            let [x, y] = relative(p);
            let at = Point {
                x: x.try_into().ok()?,
                y: y.try_into().ok()?,
            };
            self.map.at(at).map(|_| at)
        };
        let [sx, sy, _] = self.map.absolute_position(self.player)?;
        let tile = |p: Point| {
            let axis = |base, offset, origin| {
                (i64::from(base) + i64::from(offset) - i64::from(origin))
                    .div_euclid(i64::from(SECTOR_SIZE))
            };
            [axis(sx, p.x, start.x), axis(sy, p.y, start.y)]
        };
        let origin = tile(start);
        let goal = tile(target);
        if approach && origin[0].abs_diff(goal[0]) + origin[1].abs_diff(goal[1]) > 1 {
            return None;
        }
        let selected = |p| !approach || tile(p) == origin || tile(p) == goal;
        let map_x0 = i64::from(sx) - i64::from(self.player.x);
        let map_y0 = i64::from(sy) - i64::from(self.player.y);
        let view_inside = i32::from(x0) >= 0
            && i32::from(y0) >= 0
            && i32::from(x0) + i32::from(SIDE) <= i32::from(self.map.width())
            && i32::from(y0) + i32::from(SIDE) <= i32::from(self.map.height());
        let edges = if view_inside || (approach && active(target).is_some()) {
            Vec::new()
        } else {
            self.visible_scenario_edges_at(&pass, maps)
        };
        if !approach
            && !edges.iter().any(|square| {
                matches!(
                    square, EdgeSquare::Shown { at, .. } if *at == destination
                )
            })
        {
            return None;
        }
        let data = self.map.catalog();
        // Unseen squares are impassable even if a shorter route exists in the
        // complete map. It would disclose both the path and the obstruction.
        let blocked = Cell {
            terrain: data.terrain("t_wall")?,
            furniture: None,
        };
        let mut cells = vec![blocked; usize::from(SIDE).pow(2)];
        let index = |p: Point| usize::from(p.y) * usize::from(SIDE) + usize::from(p.x);
        let mut goal_blocked = false;
        let mut visit_local = |p: Point| {
            let Some(at) = local(p) else { return };
            if selected(at) && self.can_see_with(&pass, p) {
                if approach && at == target && !self.scenario_walkable(p) {
                    goal_blocked = true;
                    return;
                }
                let Some(cell) = self.map.at(p) else { return };
                if p == self.player || !cell.terrain.flags.contains("DEEP_WATER") {
                    cells[index(at)] = cell;
                }
            }
        };
        if approach {
            let side = i64::from(SECTOR_SIZE);
            let win_x0 = i64::from(pass.player.x.saturating_sub(VIEW));
            let win_y0 = i64::from(pass.player.y.saturating_sub(VIEW));
            let win_x1 =
                (i64::from(pass.player.x) + i64::from(VIEW)).min(i64::from(self.map.width()) - 1);
            let win_y1 =
                (i64::from(pass.player.y) + i64::from(VIEW)).min(i64::from(self.map.height()) - 1);
            let tiles = [origin, goal];
            let count = if origin == goal { 1 } else { 2 };
            for t in &tiles[..count] {
                let tx0 = (t[0] * side - map_x0).max(win_x0);
                let ty0 = (t[1] * side - map_y0).max(win_y0);
                let tx1 = (t[0] * side + side - 1 - map_x0).min(win_x1);
                let ty1 = (t[1] * side + side - 1 - map_y0).min(win_y1);
                if tx0 <= tx1 && ty0 <= ty1 {
                    for y in ty0..=ty1 {
                        for x in tx0..=tx1 {
                            visit_local(Point {
                                x: x as u16,
                                y: y as u16,
                            });
                        }
                    }
                }
            }
        } else {
            for p in crate::world::senses::square(&self.map, pass.player, VIEW) {
                visit_local(p);
            }
        }
        for square in edges {
            if let EdgeSquare::Shown {
                at, cell, objects, ..
            } = square
            {
                let Some(point) = project(at).filter(|&p| selected(p)) else {
                    continue;
                };
                let doorway =
                    self.in_wave(gates::B_SCENARIO_NEIGHBORS) && self.walk_opens_door(cell);
                if approach && point == target && cell.move_cost().is_none() && !doorway {
                    goal_blocked = true;
                }
                if objects.monster.is_none()
                    && objects.resident.is_none()
                    && objects.vehicle.is_none()
                    && (cell.move_cost().is_some() || doorway)
                    && (!doorway || (objects.trap.is_none() && objects.field.is_none()))
                    && !cell.terrain.flags.contains("DEEP_WATER")
                {
                    cells[index(point)] = cell;
                }
            }
        }
        let mut map = Map::from_cells(data, SIDE, SIDE, cells);
        map.set_elevation(self.elevation());
        let ramps = if approach {
            self.ramps_in_the_way(self.player)
        } else {
            Vec::new()
        };
        // The route search applies Avoid after Deck overrides. Blocking every
        // mount here would remove even the visible, passable vehicle aisles.
        let use_decks = approach && self.in_wave(gates::VEH_ACCESS_DOORS);
        let keep_local = |p: Point| local(p).filter(|&at| selected(at));
        let active_zone = self.active_zone();
        let avoid = self
            .known_traps()
            .filter_map(|(p, _)| keep_local(p).filter(|_| self.trap_on_the_way(p)))
            .chain(ramps.into_iter().filter_map(keep_local))
            .chain(
                self.occupied_mounts()
                    .filter(|_| !use_decks)
                    .filter_map(keep_local),
            )
            .chain(self.monsters().iter().filter_map(|m| {
                keep_local(m.position).filter(|_| self.can_see_monster_with(&pass, m))
            }))
            .chain(
                self.npcs()
                    .filter(|n| n.alive() && n.zone == active_zone)
                    .filter_map(|n| keep_local(n.position)),
            );
        let mut decks = BTreeMap::new();
        if use_decks
            && self.vehicles().any(|v| {
                v.zone == active_zone
                    && v.parts
                        .iter()
                        .filter_map(|p| v.position(p.offset))
                        .any(|p| keep_local(p).is_some())
            })
        {
            for (p, mut deck) in self.vehicle_decks(crate::world::vehicles::Walker::Player) {
                if let Some(at) = keep_local(p).filter(|_| self.can_see_with(&pass, p)) {
                    if at == target && goal_blocked {
                        continue;
                    }
                    deck.leaves = deck.leaves.into_iter().filter_map(local).collect();
                    decks.insert(at, deck);
                }
            }
        }
        let diagonal_blocked = |a: Point, b: Point| {
            if !approach {
                return false;
            }
            if let (Some(from), Some(to)) = (active(a), active(b)) {
                if self.vehicle_wall(from, to) {
                    return true;
                }
            }
            [Point { x: a.x, y: b.y }, Point { x: b.x, y: a.y }]
                .into_iter()
                .all(|p| {
                    map.standing_cost(p).is_none()
                        || active(p).is_some_and(|at| self.foothold(at).is_none())
                })
        };
        let gap = |p: Point| p.x.abs_diff(target.x).max(p.y.abs_diff(target.y));
        let may_stop = |p| {
            if goal_blocked {
                tile(p) == goal && gap(p) <= 2
            } else {
                gap(p) < gap(start)
            }
        };
        let speed = self.speed();
        let latch_yields = |door, from| {
            !self.in_wave(gates::W_LOCKS)
                || !map
                    .at(door)
                    .is_some_and(|cell| has_flag(cell, "OPENCLOSE_INSIDE"))
                || self.route_inside(relative(from))
        };
        let route = map.route_search(
            start,
            target,
            self.distance,
            elapsed_at_speed(MOVES_PER_TURN, speed),
            avoid,
            &latch_yields,
            self.movement_pricer(false, speed),
            (&decks, &diagonal_blocked),
            None,
            false,
            approach.then_some(&may_stop as &dyn Fn(Point) -> bool),
        )?;
        let mut here = start;
        route
            .steps
            .into_iter()
            .zip(route.squares)
            .map(|(dir, after)| {
                let next = here.neighbor(dir)?;
                here = after;
                Some((dir, relative(next)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::checkout, overmap::ScenarioStart, Calendar, Survivor, Wave};
    use anyhow::Result;

    /// The straight line east hits a wall. A short passage beside it ends
    /// closer to the hidden waypoint. Sealing it must not let a remembered
    /// exit or a diagonal squeeze between two walls stand in for sight.
    #[test]
    fn overmap_approach_uses_a_visible_side_exit_and_stops_without_progress() -> Result<()> {
        let (data, maps) = checkout();
        let (scenario, _) = World::new_scenario(
            data,
            maps,
            ScenarioStart {
                seed: 42,
                location: data
                    .character_catalog()?
                    .start_location("sloc_shelter")
                    .unwrap(),
                bordered: false,
                map_extra: None,
                survivor: Survivor::new(data),
                wave: Wave::CURRENT,
            },
        )?;
        let cell = |id| Cell {
            terrain: data.terrain(id).unwrap(),
            furniture: None,
        };
        let mut map = Map::from_cells(data, 120, 120, vec![cell("t_wall"); 120 * 120]);
        map.native = scenario.map.native.clone();
        let start = Point { x: 60, y: 60 };
        let north = Point { x: 60, y: 59 };
        let exit = Point { x: 61, y: 59 };
        let goal = Point { x: 84, y: 60 };
        for p in [start, north, exit, goal] {
            map.rebuild_tile(p, cell("t_floor_olight"));
        }
        let mut world = World::new(map, start)?;
        world.unsaved = scenario.unsaved;
        world.zones.active = Some(world.initial_zone_id().into());
        world.set_survivor(Survivor::new(data))?;
        world.enable_senses(Calendar::new(15, 12, 30)?)?;
        assert!(world.can_see(exit));
        assert!(!world.can_see(goal));
        assert!(world.reveal_tile(goal));
        let path = world.scenario_approach(maps, [84, 60]).unwrap();
        assert_eq!(path.last().unwrap().1, [61, 59]);
        assert!(path.iter().all(|&(_, [x, y])| world.can_see(Point {
            x: x as u16,
            y: y as u16
        })));
        assert!(world.scenario_walk(maps, [61, 59]).is_none());
        world.player = exit;
        world.observe();
        assert!(world.scenario_approach(maps, [84, 60]).is_none());
        world.player = start;
        world.map.rebuild_tile(north, cell("t_wall"));
        world.observe();
        assert!(world.scenario_approach(maps, [84, 60]).is_none());
        Ok(())
    }
}
