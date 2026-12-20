//! The revision gate and data fingerprint for direct mounted hits,
//! livestock activities and rideable mechs. Old campaigns retain their rules.
use super::{Fingerprint, MonsterDefinition, World};
use anyhow::{ensure, Result};

impl MonsterDefinition {
    pub(in crate::world) fn rideable_mech(&self) -> bool {
        self.flags.contains("RIDEABLE_MECH") && self.mech_battery.is_some()
    }

    pub(in crate::world) fn milk_source(&self) -> Option<(&str, u16)> {
        if !self.flags.contains("MILKABLE") {
            return None;
        }
        let (id, n) = self.starting_ammo.first_key_value()?;
        let capacity = u16::try_from(*n).ok()?;
        (capacity > 0).then_some((id, capacity))
    }
}

impl World<'_> {
    pub fn enable_native_companions(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_pet_push_enabled()
                && !self.native_companions_enabled(),
            "companions require a new native campaign with pet pushing"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for def in data.monster_definitions() {
            if def.animal_mount()
                || def.rideable_mech()
                || def.milk_source().is_some()
                || def.flags.contains("SHEARABLE")
            {
                hash.record(&(
                    &def.id,
                    def.milk_source(),
                    &def.mech_battery,
                    &def.mech_weapon,
                    def.mech_str_bonus,
                    def.capacity(),
                    &def.flags,
                ))?;
                if let Some(id) = &def.mech_weapon {
                    hash.record(&data.mech_gun(id))?;
                }
            }
        }
        for d in data.item_ids().filter_map(|id| data.item_definition(id)) {
            if d.shear_quality > 0 || d.flags.contains("MECH_BAT") || d.id == "wool_staple" {
                hash.record(&(
                    &d.id,
                    d.shear_quality,
                    d.charges_per_use,
                    d.tool_capacity,
                    d.battery,
                ))?;
            }
        }
        hash.record(&self.animal_work)?;
        let mut next = self.clone();
        next.mounts.as_mut().expect("mount rules").companions = Some(hash.finish());
        next.install_native_cells()?;
        if let Some(task) = next.animal_work {
            let index = task.partner(&next)?;
            next.zombies[index].timers.work_tie = task.temporary_tie;
        }
        next.validate_livestock()?;
        next.validate_mount()?;
        *self = next;
        Ok(())
    }

    pub fn native_companions_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.companions.is_some())
    }

    /// Use creature-size ordinals, not the unequally spaced melee penalties.
    /// None means there is no roll, including for a defensive cockpit.
    pub fn rider_hit_denominator(&self) -> Option<u64> {
        let mount = self.ridden_animal()?;
        if !self.native_companions_enabled() || mount.has_monster_flag("MECH_DEFENSIVE") {
            return None;
        }
        let size = |penalty| match penalty {
            30 => 0i32,
            15 => 1,
            -10 => 3,
            -20 => 4,
            _ => 2,
        };
        let delta = size(mount.definition?.combat.size_penalty) - size(self.rider_size().0);
        Some(delta.max(2) as u64)
    }
}
