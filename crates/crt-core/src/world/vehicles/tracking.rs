//! BN tracks a vehicle's pivot on the surface overmap. Keep the flag on
//! the chassis and derive its location, so a move or rename cannot leave
//! an obsolete marker and a vehicle on a rack has no separate marker.
use super::{systems::System, Vehicle, World};
use crate::{overmap::SECTOR_SIZE, world::gates};
use anyhow::{ensure, Context, Result};

pub(super) const ROW: System = System {
    name: "tracking_on",
    wave: gates::VEH_TRACKING,
    check: Some(|case| {
        ensure!(
            !case.vehicle.systems.tracking_on || !case.vehicle.is_upper_deck(),
            "only the base deck can be tracked"
        );
        Ok(())
    }),
    ..System::NONE
};

impl World<'_> {
    /// Whether the survivor can remember or forget this vehicle, and its
    /// current setting. Observing a vehicle does not require its owner's consent.
    pub fn vehicle_tracking(&self, id: u32) -> Option<bool> {
        let v = self.vehicle(id)?;
        if !self.in_wave(gates::VEH_TRACKING)
            || self.hp == 0
            || v.folded_item.is_some()
            || v.systems.racked.is_some()
        {
            return None;
        }
        let base = self.lead_deck(v);
        let accessible = self.is_aboard(id)
            || base.is_remote()
            || v.zone == self.active_zone()
                && v.parts
                    .iter()
                    .filter_map(|p| v.position(p.offset))
                    .any(|at| {
                        self.player.x.abs_diff(at.x) <= 1
                            && self.player.y.abs_diff(at.y) <= 1
                            && self.can_see(at)
                            && !self.vehicle_wall(self.player, at)
                    });
        accessible.then_some(base.systems.tracking_on)
    }

    /// Toggle BN's tracking flag without changing time or ownership.
    pub fn toggle_vehicle_tracking(&mut self, id: u32) -> Result<bool> {
        let on = !self.vehicle_tracking(id).context("vehicle out of reach")?;
        let base = self.vehicle(id).context("unknown vehicle")?.base();
        self.vehicle_mut(base).systems.tracking_on = on;
        Ok(on)
    }

    /// The surface overmap coordinates of every remembered vehicle still
    /// on the map. The chart decides which of these squares the survivor knows.
    pub fn tracked_vehicles(&self) -> impl Iterator<Item = ([i32; 3], &Vehicle)> {
        self.vehicles()
            .filter(|v| v.systems.tracking_on)
            .filter_map(|v| {
                let [x, y, _] = self.pivot_square(v)?;
                let side = i32::from(SECTOR_SIZE);
                Some(([x.div_euclid(side), y.div_euclid(side), 0], v))
            })
    }
}
