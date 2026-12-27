//! A cross-area preview stays in the scene's coordinates. Each stride still
//! commits an ordinary direction key with the same safety checks as a local walk.

use super::*;
use crt_core::EdgeSquare;

impl Walk {
    pub(crate) fn plan_window(game: &Session, target: Point) -> Option<Self> {
        if cannot_walk(game).is_some() {
            return None;
        }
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
        })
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
            Self::crossing_key(game, window, direction, at)
        });
        key.is_none().then_some(RouteStop::Blocked)
    }

    /// Check the current view again, then try just the crossing on a copy.
    /// Unvisited terrain has no population until this step. A blocked landing,
    /// a newly drawn trap or a nearby enemy stops the walk before the real key.
    pub(super) fn crossing_key(
        game: &Session,
        window: MapWindow,
        direction: Direction,
        at: Point,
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
        if enemy_near(world, next.map(i32::from)) {
            return None;
        }
        let mut visible = false;
        for square in world.gaze().scenario_edges(game.mission.scenario_maps()?) {
            if let EdgeSquare::Shown { at, objects, .. } = square {
                if objects.monster.is_some()
                    && at[0].abs_diff(next[0]) <= 1
                    && at[1].abs_diff(next[1]) <= 1
                {
                    return None;
                }
                visible |= at == next;
            }
        }
        if !visible {
            return None;
        }
        let mut trial = game.mission.clone();
        trial.cross_boundary(direction).ok()?;
        let landed = &trial.world;
        let [x, y, _] = landed.map().absolute_position(landed.player())?;
        if x != window.origin[0] + i32::from(at.x)
            || y != window.origin[1] + i32::from(at.y)
            || trial.phase.finished()
            || landed.trap_alert()
            || landed.damage_taken() > 0
            || landed.last_hit_part().is_some()
            || danger(landed, landed.player()).is_some()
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
