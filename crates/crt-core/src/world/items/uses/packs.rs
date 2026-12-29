//! A folded vehicle that is carried as a package (BN `iuse::unfold_generic`).

use anyhow::{Context, Result};

use super::{
    devices::{DeviceDenial, DeviceLine},
    World,
};

impl World<'_> {
    pub(super) fn pack_denial(&self, item: u64, action: &str) -> Option<DeviceDenial> {
        if action != "UNFOLD_GENERIC" {
            return None;
        }
        if self.is_riding() {
            return Some(DeviceDenial::Mounted);
        }
        let fits = self
            .packed_vehicle(item)
            .is_some_and(|id| self.clone().unfold_vehicle(id, self.player).is_ok());
        (!fits).then_some(DeviceDenial::NoRoom)
    }

    fn packed_vehicle(&self, item: u64) -> Option<u32> {
        let mut all = self.folded_vehicles();
        all.find(|(_, package)| package.id == item)
            .map(|(vehicle, _)| vehicle.id)
    }

    /// The vehicle stands on the square of the survivor.
    pub(super) fn unfold_package(&mut self, item: u64) -> Result<Vec<DeviceLine>> {
        let id = self.packed_vehicle(item).context("no folded vehicle")?;
        self.unfold_vehicle(id, self.player)?;
        Ok(vec![DeviceLine::Unfolded(id)])
    }
}
