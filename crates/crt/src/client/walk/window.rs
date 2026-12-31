//! A cross-area preview stays in the scene's coordinates. Each stride still
//! commits an ordinary direction key with the same safety checks as a local walk.

use super::*;
use crt_core::EdgeSquare;

#[cfg(test)]
mod tests;

impl Walk {
    pub(crate) fn plan_window(game: &Session, target: Point) -> Option<Self> {
        if cannot_walk(game).is_some() {
            return None;
        }
        Self::plan_edge(game, target)
    }

    fn plan_edge(game: &Session, target: Point) -> Option<Self> {
        let mission = &game.mission;
        let window = MapWindow::for_mission(mission)?;
        let route = mission
            .world
            .scenario_walk(mission.scenario_maps()?, window.relative(target)?)?;
        let steps = route
            .into_iter()
            .map(|(dir, at)| Some((dir, window.project(at)?)))
            .collect::<Option<_>>()?;
        Some(Self {
            target,
            steps,
            due: None,
            window: Some(window),
            trip: None,
        })
    }

    /// BN's LOOK travel stops next to the inspected square. Keep the cursor
    /// open on failure and never use neighbors to probe an unknown target.
    pub(in crate::client) fn from_look(game: &Session) -> Option<Self> {
        let cursor = game.look_cursor()?;
        if cursor.dz != 0 {
            return None;
        }
        let mission = &game.mission;
        let world = &mission.world;
        let window = MapWindow::for_mission(mission)?;
        let target = if let Some(relative) = cursor.edge {
            let known = world
                .gaze()
                .scenario_edges(mission.scenario_maps()?)
                .into_iter()
                .any(|square| match square {
                    EdgeSquare::Shown { at, .. } | EdgeSquare::Memory { at, .. } => at == relative,
                });
            if !known {
                return None;
            }
            window.margin(relative, mission)?
        } else {
            if world.senses_enabled()
                && !world.can_see(cursor.at)
                && world.remembered(cursor.at).is_none()
            {
                return None;
            }
            let mut at = cursor.at;
            window.translate(&mut at);
            at
        };
        Self::next_to(game, window, target)
    }

    /// LOOK and the nearby list both request a known square in the web
    /// window. Walk from the survivor's actual position, even during a peek.
    pub(super) fn next_to(game: &Session, window: MapWindow, target: Point) -> Option<Self> {
        let mission = &game.mission;
        if walking_block(game).is_some() || !window.contains(target, mission) {
            return None;
        }
        let mut here = mission.world.player();
        window.translate(&mut here);
        let distance = |p: &Point| here.x.abs_diff(p.x).max(here.y.abs_diff(p.y));
        if distance(&target) <= 1 {
            return None;
        }
        let plan = |p| match window.local(p, mission) {
            Some(at) => Self::plan_local(game, at),
            None => Self::plan_edge(game, p),
        };
        if let Some(mut route) = plan(target) {
            // Opening a door and entering it use the same destination twice.
            while route
                .steps
                .back()
                .is_some_and(|&(_, at)| at == route.target)
            {
                route.steps.pop_back();
            }
            route.target = route.steps.back()?.1;
            return Some(route);
        }
        // An obstacle such as a locker may itself be impassable. BN tries
        // the nearest reachable adjacent square in that case.
        let mut neighbors: Vec<_> = Direction::ALL
            .into_iter()
            .filter_map(|dir| target.neighbor(dir))
            .filter(|&p| window.contains(p, mission))
            .collect();
        neighbors.sort_by_key(distance);
        neighbors.into_iter().find_map(plan)
    }

    pub(in crate::client) fn targets_local(&self, at: Point) -> bool {
        match self.window {
            Some(window) => window.project([at.x as i16, at.y as i16]) == Some(self.target),
            None => self.target == at,
        }
    }

    /// Manual steering with auto travel enabled can fall back to a single
    /// step. At the edge, check the same landing as a click-to-walk stride.
    pub(crate) fn steering_stop(game: &Session, direction: Direction) -> Option<RouteStop> {
        let world = &game.mission.world;
        let here = world.player();
        if let Some(to) = here
            .neighbor(direction)
            .filter(|&p| world.map().at(p).is_some())
        {
            return step_safe(game, direction, to);
        }
        let key = MapWindow::for_mission(&game.mission).and_then(|window| {
            let at = window
                .project([here.x as i16, here.y as i16])?
                .neighbor(direction)?;
            let opening = world.can_operate_neighbor_door(direction, true)
                && game.mission.region_exit(direction) != Some(here);
            Self::crossing_key(game, window, (direction, at), opening, false)
        });
        key.is_none().then_some(RouteStop::Blocked)
    }

    /// Check the current view again, then try just the crossing on a copy.
    /// Unvisited terrain has no population until this step. A blocked landing,
    /// a newly drawn trap or a nearby enemy stops the walk before the real key.
    /// A trip only stops for a creature on the landing itself.
    pub(super) fn crossing_key(
        game: &Session,
        window: MapWindow,
        (direction, at): (Direction, Point),
        opening: bool,
        trip: bool,
    ) -> Option<char> {
        let world = &game.mission.world;
        let here = world.player();
        if cannot_walk(game).is_some()
            || window
                .project([here.x as i16, here.y as i16])?
                .neighbor(direction)
                != Some(at)
        {
            return None;
        }
        let next = window.relative(at)?;
        if !trip && enemy_near(world, next.map(i32::from)) {
            return None;
        }
        let reach = u16::from(!trip);
        let mut visible = false;
        for square in world.gaze().scenario_edges(game.mission.scenario_maps()?) {
            if let EdgeSquare::Shown {
                at, objects, cell, ..
            } = square
            {
                if objects.monster.is_some()
                    && at[0].abs_diff(next[0]) <= reach
                    && at[1].abs_diff(next[1]) <= reach
                {
                    return None;
                }
                if at == next {
                    if opening
                        && (cell.move_cost().is_some()
                            || objects.trap.is_some()
                            || objects.field.is_some())
                    {
                        return None;
                    }
                    visible = true;
                }
            }
        }
        if !visible {
            return None;
        }
        let mut trial = game.mission.clone();
        if opening {
            // An ordinary step bumps the shut door on its own floor. Only
            // the second direction key can be a real boundary crossing.
            if trial.region_exit(direction) == Some(here)
                || !world.can_operate_neighbor_door(direction, true)
            {
                return None;
            }
            trial.apply(crt_core::Action::Step(direction));
            if !matches!(trial.last, Some((Outcome::Opened, _))) {
                return None;
            }
        } else {
            if world.shifts_furniture(direction) {
                return None;
            }
            trial.cross_boundary(direction).ok()?;
        }
        let landed = &trial.world;
        let [x, y, _] = landed.map().absolute_position(landed.player())?;
        let expected = if opening {
            window.project([here.x as i16, here.y as i16])?
        } else {
            at
        };
        if x != window.origin[0] + i32::from(expected.x)
            || y != window.origin[1] + i32::from(expected.y)
            || trial.phase.finished()
            || landed.trap_alert()
            || landed.damage_taken() > 0
            || landed.last_hit_part().is_some()
            || danger(&trial, landed.player()).is_some_and(|stop| !trip || stop != RouteStop::Enemy)
        {
            return None;
        }
        Some(step_key(direction))
    }

    /// Keep the original world-space destination. Refuse to steer toward
    /// another square if safe mode stopped a stride or an effect moved us.
    pub(super) fn follow_step(&mut self, game: &Session, dir: Direction, step: Point) -> bool {
        let Some(previous) = self.window else {
            return true;
        };
        let Some(current) = MapWindow::for_mission(&game.mission) else {
            return false;
        };
        let world = &game.mission.world;
        if matches!(game.mission.last, Some((Outcome::Opened, _)))
            && current.local(step, &game.mission).is_none()
        {
            // West and north exits have negative active-map coordinates.
            // Verify the still-pending entry in the original window.
            let here = world.player();
            return previous == current
                && self.steps.front() == Some(&(dir, step))
                && current
                    .project([here.x as i16, here.y as i16])
                    .and_then(|p| p.neighbor(dir))
                    == Some(step);
        }
        let project = |p: Point| {
            let x = u16::try_from(previous.origin[0] - current.origin[0] + i32::from(p.x)).ok()?;
            let y = u16::try_from(previous.origin[1] - current.origin[1] + i32::from(p.y)).ok()?;
            (x < world.map().width() + 2 * current.padding
                && y < world.map().height() + 2 * current.padding)
                .then_some(Point { x, y })
        };
        let expected = match game.mission.last {
            Some((Outcome::Moved, _)) => Some(world.player()),
            Some((Outcome::Opened, _)) => world.player().neighbor(dir),
            _ => return false,
        };
        if expected.is_none()
            || project(step).and_then(|p| current.local(p, &game.mission)) != expected
        {
            return false;
        }
        if previous != current {
            let Some(target) = project(self.target) else {
                return false;
            };
            self.target = target;
            for (_, step) in &mut self.steps {
                let Some(next) = project(*step) else {
                    return false;
                };
                *step = next;
            }
            self.window = Some(current);
        }
        true
    }
}
