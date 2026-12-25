//! A route uses ordinary steps, including opening doors. Stop at the
//! boundary so a second, explicit movement key selects the destination.

pub(crate) mod route;

use anyhow::{ensure, Context, Result};
use crt_core::{Action, Direction, Outcome};

use super::{step_key, Notice, Session};

impl Session<'_> {
    pub(super) fn next_exit(&mut self) {
        use Direction::*;
        if self.mission.native_driver() {
            return;
        }
        if self.mission.world.elevation() != 0 {
            if self.mission.stair_guide_enabled() && !self.mission.phase.finished() {
                let next = self.known_stairs().find(|p| {
                    self.guide_stair
                        .map_or(true, |at| (p.y, p.x) > (at.y, at.x))
                });
                self.guide_stair = next;
                self.guide = next.is_some();
            }
            return;
        }
        let order = [East, South, West, North];
        let start = self
            .guide_exit
            .and_then(|d| order.iter().position(|&e| d == e))
            .map_or(0, |i| i + 1);
        self.guide_exit = order
            .into_iter()
            .skip(start)
            .find(|&dir| self.mission.region_exit(dir).is_some());
        self.guide = self.guide_exit.is_some();
    }

    pub(super) fn approach_exit(&mut self) -> Result<()> {
        if self.mission.phase.finished() {
            return Ok(());
        }
        let (target, error) = if self.mission.stair_guide_enabled() {
            let at = self
                .guide_stair
                .filter(|&p| self.known_stair(p))
                .context("choose stairs with g first")?;
            (at, "no walking route to stairs")
        } else {
            let dir = self.guide_exit.context("choose an exit with g first")?;
            (
                self.mission.region_exit(dir).context("no exit here")?,
                "no walking route to exit",
            )
        };
        let route = self.mission.world.walking_route(target).context(error)?;
        for step in route.steps {
            // Respect safe mode before each auto-walk step, matching manual steps.
            if let Some(message) = self.safe_mode.check_step(&self.mission.world) {
                self.tell(message);
                self.remember();
                break;
            }
            // Never spend an entire trip fighting an unseen enemy or
            // walking while hit. Resolve the first collision and stop.
            self.act(step_key(step), Action::Step(step));
            // Finish each step like the single key that the record keeps.
            let slept = self.settle()?;
            let game = &self.mission;
            if slept
                || game.phase.finished()
                || game.world.trap_alert()
                || game.world.damage_taken() > 0
                || game.world.last_hit_part().is_some()
                || !matches!(game.last, Some((Outcome::Moved | Outcome::Opened, _)))
            {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn cross_boundary(&mut self, dir: Direction) -> Result<()> {
        ensure!(self.mission.campaign.is_some(), "no campaign");
        let before = self.mission.world.elapsed_moves();
        if let Err(error) = self.mission.cross_boundary(dir) {
            if !self.mission.world.active_explosives().is_empty() {
                self.notice = Some(Notice::FuseHolds);
            }
            return Err(error);
        }
        if self.mission.world.elapsed_moves() > before {
            if self.guide_stair.take().is_some() {
                self.guide = false;
            }
            if self
                .guide_exit
                .is_some_and(|d| self.mission.region_exit(d).is_none())
            {
                self.guide = false;
                self.guide_exit = None;
            }
            self.legacy_pickup = None;
            self.commands.truncate(self.committed);
            self.commands.push(step_key(dir));
            self.commit_commands();
        }
        Ok(())
    }
}
