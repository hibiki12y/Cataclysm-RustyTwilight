//! Unlike the exit guide, a stair key is a single paid action. Clear a
//! surface route only after the destination has accepted the player.

use super::Session;
use anyhow::Result;
use crt_core::overmap::Vertical;

impl Session<'_> {
    pub(super) fn vertical_step(&mut self, key: char) -> Result<()> {
        if self.mission.phase.finished() {
            return Ok(());
        }
        let direction = if key == '[' {
            Vertical::Down
        } else {
            Vertical::Up
        };
        self.mission.travel_vertical(direction)?;
        self.guide_exit = None;
        self.guide = false;
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push(key);
        self.commit_commands();
        Ok(())
    }
}
