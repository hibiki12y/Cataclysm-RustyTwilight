//! BN #9909 lets the survivor reload and unload a friendly robot through
//! monexamine. Old missions keep the v0.200.0 robot rules.
use crate::{fingerprint::Fingerprint, world::World};
use anyhow::{ensure, Result};

/// The monster flags these rules read.
const AMMO_FLAGS: [&str; 2] = ["DROPS_AMMO", "INTERIOR_AMMO"];

impl World<'_> {
    /// Enable robot reloading and unloading for a new native campaign. The
    /// hash covers the monster and item data that the rules read.
    pub fn enable_native_robot_items(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_robot_controls_enabled()
                && !self.native_robot_items_enabled(),
            "robot items require a new native campaign with robot controls"
        );
        let mut hash = Fingerprint::new();
        let data = self.map.catalog();
        for d in data.monster_definitions() {
            let marked: Vec<_> = AMMO_FLAGS
                .into_iter()
                .filter(|f| d.flags.contains(*f))
                .collect();
            if marked.is_empty() && d.starting_ammo.is_empty() && d.revert_to_itype.is_none() {
                continue;
            }
            // Each slot with every id it accepts, and how each id counts.
            let slots: Vec<_> = d
                .starting_ammo
                .iter()
                .map(|(slot, n)| {
                    let items: Vec<_> = data
                        .ammo_slot_items(d, slot)
                        .into_iter()
                        .map(|id| {
                            let kind = data
                                .item_definition(&id)
                                .map(|it| (&it.kind, it.count_by_charges));
                            (id, kind)
                        })
                        .collect();
                    (slot, n, items)
                })
                .collect();
            hash.record(&(&d.id, marked, slots))?;
        }
        self.mounts.as_mut().expect("mount rules").robot_items = Some(hash.finish());
        Ok(())
    }

    pub fn native_robot_items_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.robot_items.is_some())
    }
}
