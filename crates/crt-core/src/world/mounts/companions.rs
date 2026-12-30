//! The revision gate and data fingerprint for direct mounted hits,
//! livestock activities and rideable mechs. Old campaigns retain their rules.
use super::{Fingerprint, MonsterDefinition, World};
use crate::world::gates;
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
    /// Whether this campaign can take the rules for pets, mounts and robots
    /// that began with BN imports. A new game has starting pets too.
    pub fn companion_rules_open(&self) -> bool {
        self.map.native.is_some() || self.in_wave(gates::ROBOT_NEW_GAMES)
    }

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
        for d in data.item_definitions() {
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
        if next.mech_recon_vision() {
            next.invalidate_visibility();
            next.observe();
        }
        *self = next;
        Ok(())
    }

    pub fn native_companions_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.companions.is_some())
    }

    /// Keep the original v0.198.0 attack stream, work menu and battery
    /// behavior for old missions, even after saving them in a newer format.
    pub fn enable_native_companion_actions(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.native_companions_enabled()
                && !self.native_companion_actions_enabled(),
            "companion actions require a new native campaign with companions"
        );
        let mut hash = Fingerprint::new();
        let data = self.map.catalog();
        hash.record(&self.companion_calendar())?;
        for (kind, rules) in &data.climate.fields {
            if kind.companion_field() {
                hash.record(&(kind, rules, rules.underwater_age, rules.gas_absorption))?;
            }
        }
        for d in data.monster_definitions() {
            hash.record(&(
                &d.id,
                &d.tactics.projectiles,
                d.weight_mg,
                d.hp,
                d.combat.size_penalty,
                d.combat.resistance(crate::DamageType::Bash),
                d.combat.resistance(crate::DamageType::Cut),
                d.flags.contains("FLIES"),
                d.flags.contains("HARDTOSHOOT"),
            ))?;
            if let Some((id, _)) = d.milk_source() {
                hash.record(&(
                    data.item_definition(id).map(|def| (def, def.spills_milk)),
                    data.item_kind(id).and_then(|kind| data.food_stats(kind)),
                ))?;
            }
        }
        for def in data.item_definitions() {
            if def.flags.contains("MECH_BAT") {
                hash.record(&(&def.id, def.self_charge))?;
            }
        }
        self.mounts.as_mut().expect("mount rules").companion_actions = Some(hash.finish());
        Ok(())
    }

    pub fn native_companion_actions_enabled(&self) -> bool {
        self.mounts.is_some_and(|s| s.companion_actions.is_some())
    }

    pub(in crate::world) fn validate_companion_clocks(&self) -> Result<()> {
        let enabled = self.native_companion_actions_enabled();
        let until = self
            .elapsed_moves
            .saturating_add(1800 * u64::from(crate::MOVES_PER_TURN));
        for m in self
            .zombies
            .iter()
            .chain(self.zones.parked.values().flat_map(|z| &z.monsters))
            .chain(self.contained_creatures())
        {
            ensure!(
                if enabled {
                    m.sap_until() <= until
                } else {
                    m.sap_until() == 0
                        && [
                            crate::SpecialAttack::SpitSap,
                            crate::SpecialAttack::AcidAccurate,
                        ]
                        .into_iter()
                        .all(|k| m.special_ready_at(k).is_none() && !m.special_disabled(k))
                },
                "invalid companion attack clock"
            );
        }
        Ok(())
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
