//! Unlike the exit guide, a stair key is a single paid action. Clear a
//! surface route only after the destination has accepted the player.

use super::Session;
use anyhow::Result;
use crt_core::{overmap::Vertical, Point};

impl Session<'_> {
    /// Only expose a stair the player has seen on this floor. Direction
    /// flags describe the tile. A crossing still checks the destination.
    pub(crate) fn known_stair(&self, p: Point) -> bool {
        let w = &self.mission.world;
        self.mission.stair_guide_enabled()
            && w.map().at(p).is_some_and(|cell| {
                (Vertical::Up.available(cell) || Vertical::Down.available(cell))
                    && (!w.senses_enabled()
                        || w.player() == p
                        || w.remembered(p).is_some()
                        || w.can_see(p))
            })
    }

    /// Stable reading order keeps selection independent of the player's
    /// position and of newly discovered stairs earlier on the same row.
    pub(crate) fn known_stairs(&self) -> impl Iterator<Item = Point> + '_ {
        let map = self.mission.world.map();
        (0..map.height())
            .flat_map(move |y| (0..map.width()).map(move |x| Point { x, y }))
            .filter(|&p| self.known_stair(p))
    }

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
        self.guide_stair = None;
        self.guide = false;
        self.legacy_pickup = None;
        self.commands.truncate(self.committed);
        self.commands.push(key);
        self.commit_commands();
        Ok(())
    }
}
