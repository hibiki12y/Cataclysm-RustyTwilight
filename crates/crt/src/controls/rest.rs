//! Longer waits use the normal simulation clock. Stop at the first
//! attack, detonation, injury or death instead of skipping over it.

use anyhow::{ensure, Context, Result};
use crt_core::{Outcome, MOVES_PER_TURN};

use super::{Mode, Session};
use crate::mission::Phase;

impl Session<'_> {
    pub fn wait_moves(&self, key: char) -> Option<u32> {
        let game = &self.mission;
        let calendar = game.calendar()?;
        let now = game.world.elapsed_moves();
        let seconds = match key {
            '1' => 60,
            '2' => 300,
            '3' => 3600,
            '4' | '5' => return game.until_sun(key == '4'),
            '6' => return u32::try_from(calendar.next_tick(now, 86400)?.checked_sub(now)?).ok(),
            '7' => 86400,
            '8' => 28800,
            _ => return None,
        };
        Some(seconds * MOVES_PER_TURN)
    }

    pub(super) fn rest_key(&mut self, key: char) -> Result<()> {
        if key == '~' {
            self.cancel();
            return Ok(());
        }
        if key == 'z' && self.mission.world.needs().is_some() {
            self.sleeping = !self.sleeping;
            return Ok(());
        }
        let moves = self
            .wait_moves(key)
            .context("choose a wait interval with 1-8 or cancel with ~")?;
        ensure!(!self.mission.phase.finished(), "cannot rest after death");
        if self.sleeping {
            self.act(key, crt_core::Action::Sleep(moves));
            return Ok(());
        }
        self.cancel();
        let game = &mut self.mission;
        game.clear_work_reports();
        let world = &mut game.world;
        let then = world.elapsed_moves();
        let end = then
            .checked_add(u64::from(moves))
            .context("world clock overflow")?;
        while world.elapsed_moves() < end && world.hp() > 0 {
            let now = world.elapsed_moves();
            let remaining = (end - now) as u32;
            let explosives = world.active_explosives().len();
            let mut step = remaining;
            // Fire or gas can hurt every second. The fields of rule wave 1
            // also move every second and can reach a clean square. Without
            // them recheck after each weather update, which moves the others.
            if world.weather().is_some() {
                let tick = if world.harmful_field(world.player()) || world.restless_fields() {
                    MOVES_PER_TURN
                } else {
                    60 * MOVES_PER_TURN
                };
                step = step.min(tick - (now % u64::from(tick)) as u32);
            }
            if world.oxygen().is_some()
                || !world.monsters().is_empty()
                || explosives != 0
                || world
                    .injuries()
                    .is_some_and(|i| i.parts().any(|(_, p)| p.bleeding > 0))
            {
                step = step.min(MOVES_PER_TURN - (now % u64::from(MOVES_PER_TURN)) as u32);
            }
            if let Some(fuse) = world
                .active_explosives()
                .iter()
                .map(|e| e.detonate_at)
                .min()
            {
                step = u64::from(step).min(fuse.saturating_sub(now).max(1)) as u32;
            }
            world.advance_time(step)?;
            if world.combat_report().is_some()
                || world.damage_taken() > 0
                || world.active_explosives().len() != explosives
            {
                break;
            }
        }
        if world.hp() == 0 {
            game.phase = Phase::Dead;
        }
        game.last = Some((Outcome::Waited, world.elapsed_moves() - then));
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.extend(['~', key]);
        self.commit_commands();
        Ok(())
    }

    pub(super) fn begin_rest(&mut self) {
        if !self.mission.phase.finished() {
            self.mode = Mode::Rest;
        }
    }
}
