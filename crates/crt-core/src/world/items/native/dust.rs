//! BN's obsolete gun fault "Dusty" (`fault_gun_clogged`). Only a BN save can
//! hold it. It changes no shot, and "Wipe clean" removes it.
use super::super::super::{gates::ITEMS_GUN_UPKEEP_CLOG, World};
use crate::{character::NativeItemState, crafting::GunMaintenance, fingerprint::Fingerprint};
use anyhow::Result;

pub(in crate::world) const DUSTY: &str = "fault_gun_clogged";

/// Whether a game or import with this gate can hold the faults of `state`.
pub(in crate::world) fn faults_allowed(state: &NativeItemState, open: bool) -> bool {
    state.faults.is_empty() || (open && state.faults.iter().all(|id| id == DUSTY))
}

/// The same for a row of an import, which also brings the state of the
/// magazine in a gun. A magazine never has the fault.
pub(in crate::world) fn imported_faults_allowed(state: &NativeItemState, open: bool) -> bool {
    faults_allowed(state, open)
        && state
            .magazine
            .as_ref()
            .map_or(true, |m| faults_allowed(m, false))
}

impl World<'_> {
    /// The item or a part that is fitted to it has BN's fault "Dusty".
    pub fn dusty(&self, id: u64) -> bool {
        let has = |id| {
            self.item_state(id)
                .is_some_and(|state| state.faults.contains(DUSTY))
        };
        has(id) || self.gun_mods(id).any(|(part, _)| has(part))
    }

    /// Whether a saved report of wiping `id` can come from this game.
    pub fn wipe_report_fits(&self, id: u64, completed: bool) -> bool {
        self.in_wave(ITEMS_GUN_UPKEEP_CLOG) && (!completed || !self.dusty(id))
    }

    /// BN's mend_item_finish erases the fault from the gun and each fitted part.
    pub(in crate::world) fn wipe_dust(&mut self, id: u64) -> Result<()> {
        let parts: Vec<_> = self.gun_mods(id).map(|(part, _)| part).collect();
        for id in std::iter::once(id).chain(parts) {
            if self
                .item_state(id)
                .is_some_and(|state| state.faults.contains(DUSTY))
            {
                self.update_item_state(id, |state| {
                    state.faults.remove(DUSTY);
                })?;
            }
        }
        Ok(())
    }

    /// The checksum of the maintenance rules keeps the six methods that
    /// released games have. This binds the whole of the later one.
    pub(in crate::world) fn record_dust_rules(&self, hash: &mut Fingerprint) -> Result<()> {
        if self.gun_maintenance_enabled() && self.in_wave(ITEMS_GUN_UPKEEP_CLOG) {
            let recipes = self.map().catalog().recipe_catalog()?;
            hash.record(&(
                "BN obsolete gun fault",
                recipes.gun_service(GunMaintenance::Wipe),
            ))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};

    /// A current campaign binds the whole wipe rule in its item checksum, so
    /// a changed requirement or skill cannot pass unseen. A campaign of an
    /// earlier wave records nothing and keeps its checksum. Compare the
    /// checksum before and after the rule is recorded.
    #[test]
    fn only_a_current_campaign_binds_the_wipe_rule() {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["..."],"fill_ter":"t_floor"}))
                .unwrap();
        for wave in [None, Some(Wave::CURRENT)] {
            let mut w = World::new(spec.build(data).unwrap(), Point { x: 1, y: 0 }).unwrap();
            if let Some(wave) = wave {
                w.enable_wave(wave).unwrap();
            }
            w.prepare_gun_mods().unwrap();
            w.prepare_advanced_gun_mods().unwrap();
            w.prepare_burst_fire().unwrap();
            w.prepare_gun_reliability().unwrap();
            w.enable_repair_outcomes(7).unwrap();
            w.prepare_gun_maintenance().unwrap();
            let mut hash = Fingerprint::new();
            w.record_dust_rules(&mut hash).unwrap();
            assert_eq!(hash.finish() != Fingerprint::new().finish(), wave.is_some());
        }
    }
}
