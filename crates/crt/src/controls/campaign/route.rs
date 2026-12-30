//! Multi-region overmap auto-travel and map note actions.
//! Every step executes the same single-key command as manual walking and stops
//! with a clear reason if a hazard, enemy, or blocked path appears.
use std::collections::{BTreeSet, VecDeque};

use anyhow::{bail, ensure, Context, Result};
use crt_core::{gates, overmap::RegionCoord, Direction, Outcome};
use serde::{Deserialize, Serialize};

use crate::{
    client::walk::step_safe,
    controls::{step_key, Mode, Session},
    mission::Mission,
};

/// Active multi-region overmap route persisted in `MissionState`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OvermapRoute {
    pub destination: RegionCoord,
    pub legs: Vec<Direction>,
}

impl OvermapRoute {
    pub(crate) fn validate(&self, mission: &Mission) -> Result<()> {
        ensure!(!self.legs.is_empty(), "empty overmap route");
        let mut cursor = mission.region_coord();
        let visited: BTreeSet<(i32, i32)> = mission.visited_regions().map(|c| (c.x, c.y)).collect();
        for &dir in &self.legs {
            cursor = cursor
                .neighbor(dir)
                .context("overmap route out of bounds")?;
            ensure!(
                visited.contains(&(cursor.x, cursor.y)),
                "overmap route crosses unexplored region"
            );
        }
        ensure!(cursor == self.destination, "overmap route mismatch");
        Ok(())
    }
}

/// Reason why automatic travel stopped before reaching its destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteStop {
    NotMoveMode,
    Finished,
    InVehicle,
    Restrained,
    Unseen,
    Trap,
    Hazard,
    Radiation,
    DeepWater,
    Npc,
    VehicleBlocked,
    Enemy,
    Blocked,
    Damaged,
    NoExit,
}

impl RouteStop {
    #[allow(dead_code)]
    pub(crate) fn text(self, ko: bool) -> &'static str {
        let pick = |k, e| if ko { k } else { e };
        match self {
            Self::NotMoveMode => pick("이동 화면이 아님", "Not in move mode"),
            Self::Finished => pick("임무 종료", "Mission finished"),
            Self::InVehicle => pick("차량 탑승 중", "In a vehicle"),
            Self::Restrained => pick("움직일 수 없음", "Restrained"),
            Self::Unseen => pick("시야 밖", "Out of sight"),
            Self::Trap => pick("함정 발견", "Trap ahead"),
            Self::Hazard => pick("위험 구역", "Hazard ahead"),
            Self::Radiation => pick("방사선 구역", "Radiation ahead"),
            Self::DeepWater => pick("깊은 물", "Deep water ahead"),
            Self::Npc => pick("주민이 앞을 막음", "Resident ahead"),
            Self::VehicleBlocked => pick("차량이 앞을 막음", "Vehicle blocking"),
            Self::Enemy => pick("적 발견", "Enemy spotted"),
            Self::Blocked => pick("길이 막힘", "Path blocked"),
            Self::Damaged => pick("피해를 입음", "Took damage"),
            Self::NoExit => pick("출구 없음", "No exit"),
        }
    }
}

/// Outcome of one `step_overmap_route` call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RouteStep {
    Moved(Direction),
    Crossed(Direction),
    Arrived,
    Stopped(RouteStop),
}

/// BN excludes dangerous destinations and intermediate tiles from player routes.
pub(crate) fn plan_overmap_route(session: &Session, target: RegionCoord) -> Option<Vec<Direction>> {
    let mission = &session.mission;
    let start = mission.region_coord();
    if start == target {
        return None;
    }
    let visited: BTreeSet<(i32, i32)> = mission
        .visited_regions()
        .filter(|c| !session.map_notes.is_dangerous([c.x, c.y, 0]))
        .map(|c| (c.x, c.y))
        .collect();
    if !visited.contains(&(target.x, target.y)) {
        return None;
    }
    let mut queue = VecDeque::new();
    let mut seen = BTreeSet::new();
    queue.push_back((start, Vec::new()));
    seen.insert((start.x, start.y));
    let dirs = [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ];
    while let Some((cur, path)) = queue.pop_front() {
        for dir in dirs {
            let Some(next) = cur.neighbor(dir) else {
                continue;
            };
            if !visited.contains(&(next.x, next.y)) || !seen.insert((next.x, next.y)) {
                continue;
            }
            let mut next_path = path.clone();
            next_path.push(dir);
            if next == target {
                return Some(next_path);
            }
            queue.push_back((next, next_path));
        }
    }
    None
}

#[cfg_attr(not(test), allow(dead_code))]
impl Session<'_> {
    pub(crate) fn overmap_route(&self) -> Option<&OvermapRoute> {
        self.overmap_route.as_ref()
    }

    pub(crate) fn start_overmap_route(&mut self, destination: RegionCoord) -> Result<()> {
        ensure!(
            self.mission.world.in_wave(gates::UI_OVERMAP_TRAVEL),
            "overmap travel requires its rule wave"
        );
        ensure!(self.mission.campaign.is_some(), "no campaign");
        ensure!(
            self.mission.world.elevation() == 0,
            "travel between regions on the surface"
        );
        let legs =
            plan_overmap_route(self, destination).context("no explored route to destination")?;
        self.overmap_route = Some(OvermapRoute { destination, legs });
        Ok(())
    }

    #[allow(dead_code)]
    pub(crate) fn stop_overmap_route(&mut self) {
        self.overmap_route = None;
    }

    /// Take one ordinary step along the active overmap route, recording the
    /// exact same key as manual movement. Stops on any hazard or enemy.
    pub(crate) fn step_overmap_route(&mut self) -> Result<RouteStep> {
        let Some(route) = self.overmap_route.clone() else {
            bail!("no active overmap route");
        };
        let Some(&dir) = route.legs.first() else {
            self.overmap_route = None;
            return Ok(RouteStep::Arrived);
        };
        if self.mode != Mode::Move {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::NotMoveMode));
        }
        if self.mission.phase.finished() {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Finished));
        }
        // A mark can change while a route is paused or saved.
        if self
            .mission
            .region_coord()
            .neighbor(dir)
            .is_some_and(|next| self.map_notes.is_dangerous([next.x, next.y, 0]))
        {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Hazard));
        }
        let Some(exit) = self.mission.region_exit(dir) else {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::NoExit));
        };
        let here = self.mission.world.player();
        if here == exit {
            // A step to the side of held furniture does not leave the area.
            let shifts = self.mission.world.shifts_furniture(dir);
            let zone = self.mission.world.active_zone().to_owned();
            if shifts
                || self.cross_boundary(dir).is_err()
                || self.mission.world.active_zone() == zone
            {
                self.overmap_route = None;
                return Ok(RouteStep::Stopped(RouteStop::Blocked));
            }
            let Some(active) = &mut self.overmap_route else {
                return Ok(RouteStep::Stopped(RouteStop::Blocked));
            };
            if !active.legs.is_empty() {
                active.legs.remove(0);
            }
            if active.legs.is_empty() {
                self.overmap_route = None;
                return Ok(RouteStep::Arrived);
            }
            return Ok(RouteStep::Crossed(dir));
        }
        let Some(plan) = self.mission.world.walking_route(exit) else {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Blocked));
        };
        let Some(&next_dir) = plan.steps.first() else {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Blocked));
        };
        let Some(next_pos) = here.neighbor(next_dir) else {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Blocked));
        };
        if let Some(reason) = step_safe(self, next_dir, next_pos) {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(reason));
        }
        self.key(step_key(next_dir))?;
        let world = &self.mission.world;
        if self.mission.phase.finished() {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Finished));
        }
        if world.trap_alert() {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Trap));
        }
        if world.damage_taken() > 0 || world.last_hit_part().is_some() {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Damaged));
        }
        if world.webbed() > 0 || world.mount_webbed() > 0 || world.grabbed() {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Restrained));
        }
        if !matches!(
            self.mission.last,
            Some((Outcome::Moved | Outcome::Opened, _))
        ) {
            self.overmap_route = None;
            return Ok(RouteStep::Stopped(RouteStop::Blocked));
        }
        Ok(RouteStep::Moved(next_dir))
    }

    pub(crate) fn set_map_note(
        &mut self,
        coord: RegionCoord,
        symbol: char,
        text: String,
    ) -> Result<()> {
        ensure!(
            self.mission.world.in_wave(gates::UI_OVERMAP_TRAVEL),
            "map notes require their rule wave"
        );
        self.map_notes.set(coord, symbol, text)
    }

    pub(crate) fn delete_map_note(&mut self, coord: RegionCoord) -> Result<bool> {
        ensure!(
            self.mission.world.in_wave(gates::UI_OVERMAP_TRAVEL),
            "map notes require their rule wave"
        );
        Ok(self.map_notes.remove(coord))
    }

    #[allow(dead_code)]
    pub(crate) fn map_notes_ref(&self) -> &crate::map_notes::MapNotes {
        &self.map_notes
    }
}
