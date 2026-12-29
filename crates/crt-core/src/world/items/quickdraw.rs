//! The guns that BN `fire` offers to empty hands (`handle_action.cpp`).
use super::World;
use crate::gates;

/// The first gun in a worn holster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QuickDraw {
    pub holster: u64,
    pub gun: u64,
    /// The rounds that are ready in it.
    pub rounds: u16,
}

impl World<'_> {
    /// Worn holsters in the order in which they were put on, if a gun is on
    /// top and nothing makes the holster slow to open.
    pub fn quick_draws(&self) -> Vec<QuickDraw> {
        if !self.in_wave(gates::ITEMS_HOLSTERS) {
            return Vec::new();
        }
        let ready = |holster: u64| {
            let kind = self.instance(holster)?.kind;
            self.holster_spec(holster)?;
            let gun = self.nested(holster).find(|held| held.depth == 1)?;
            let is_gun = self.map.catalog().gun_stats(gun.kind).is_some();
            (is_gun && !self.has_item_flag(kind, "NO_QUICKDRAW")).then(|| QuickDraw {
                holster,
                gun: gun.id,
                rounds: self.rounds_in_gun(gun.id),
            })
        };
        self.items.worn.ids().filter_map(ready).collect()
    }
}
