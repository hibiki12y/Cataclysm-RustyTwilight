//! Where the last action struck. BN draws this for a moment. No rule reads it
//! and no save holds it.
use super::World;
use crate::Point;

/// A blow or shot of the survivor that landed on a creature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Strike {
    pub at: Point,
    pub damage: u16,
    /// The health that the creature had left, and its full health.
    pub left: u16,
    pub max: u16,
}

#[derive(Clone, Debug, Default)]
pub(in crate::world) struct Spectacle {
    strikes: Vec<Strike>,
}

impl World<'_> {
    /// The strikes of the last action in their order.
    pub fn strikes(&self) -> &[Strike] {
        &self.spectacle.strikes
    }

    /// Before the creature loses `damage`.
    pub(in crate::world) fn note_strike(&mut self, index: usize, damage: u16) {
        // An attack over the edge runs in the squares of the next map.
        if self.zones.edge.is_some() {
            return;
        }
        let target = &self.zombies[index];
        self.spectacle.strikes.push(Strike {
            at: target.position,
            damage,
            left: target.hp.saturating_sub(damage),
            max: target.max_hp(),
        });
    }

    pub(in crate::world) fn forget_spectacle(&mut self) {
        self.spectacle = Spectacle::default();
    }
}
