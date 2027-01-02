//! Firing mode belongs to a physical gun. Choosing a mode does not cost
//! time or disturb aim. DEFAULT can itself be a multi-round mode.

mod auxiliary;
pub(in crate::world) use auxiliary::{format_aux_mode, parse_aux_mode, AUX_MODE_PREFIX};

use super::World;
use anyhow::{ensure, Context, Result};

impl<'a> World<'a> {
    /// Physical ids begin at one. Zero identifies an integrated gun only
    /// on a mech or an extended arm, without inventing an inventory item.
    /// Under `WORN_GUN`, a worn firearm (such as `briefcase_smg`) answers
    /// when no gun is wielded (`#227`).
    pub fn firing_weapon_id(&self) -> Option<u64> {
        self.mech_weapon()
            .map(|_| 0)
            .or_else(|| self.shotgun_arm().map(|_| 0))
            .or_else(|| {
                self.weapon_instance().filter(|&id| {
                    !self.in_wave(crate::world::gates::WORN_GUN) || self.firing_gun(id).is_some()
                })
            })
            .or_else(|| self.worn_gun_id())
    }

    pub(in crate::world) fn worn_gun_id(&self) -> Option<u64> {
        if !self.in_wave(crate::world::gates::WORN_GUN) {
            return None;
        }
        let catalog = self.map.catalog();
        self.worn_armor_ids().find(|&id| {
            self.items.batch(id).is_some_and(|(_, item)| {
                self.item_definition(item.kind)
                    .is_some_and(|d| d.flags.contains("WORN_GUN"))
                    && catalog.gun_stats(item.kind).is_some()
            })
        })
    }

    /// Whether `firing_weapon_id` resolves solely to a worn `WORN_GUN`
    /// because the player is not holding a gun or using a mech/bionic weapon.
    pub fn firing_worn_gun_only(&self) -> bool {
        self.mech_weapon().is_none()
            && self.shotgun_arm().is_none()
            && !self
                .weapon_instance()
                .is_some_and(|id| self.firing_gun(id).is_some())
            && self.worn_gun_id().is_some()
    }

    pub(in crate::world) fn firing_gun(
        &self,
        id: u64,
    ) -> Option<std::borrow::Cow<'a, crate::GunStats>> {
        if id == 0 {
            let gun = self
                .mech_gun()
                .map(|(_, gun)| gun)
                .or_else(|| self.map.catalog().gun_stats(self.shotgun_arm()?))?;
            return Some(std::borrow::Cow::Borrowed(gun));
        }
        self.fitted_gun_stats(id)
    }

    pub fn prepare_burst_fire(&mut self) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0 && self.advanced_gun_mods && !self.burst_fire,
            "burst fire requires a new campaign with advanced gun modifications"
        );
        self.burst_fire = true;
        Ok(())
    }

    pub fn burst_fire_enabled(&self) -> bool {
        self.burst_fire && self.advanced_gun_mods_enabled()
    }

    pub fn can_cycle_fire_mode(&self) -> bool {
        let has_aux = self.auxiliary_guns_enabled()
            && self.hp > 0
            && self
                .firing_weapon_id()
                .is_some_and(|id| id != 0 && !self.auxiliary_guns(id).is_empty());
        has_aux
            || (self.burst_fire_enabled()
                && self.hp > 0
                && self
                    .firing_weapon_id()
                    .and_then(|id| self.firing_gun(id))
                    .is_some_and(|g| g.modes.len() > 1))
    }

    /// A mech displays its own fire mode together with its power reserve.
    pub fn wielded_fire_mode(&self) -> Option<&str> {
        if self.mech_weapon().is_some() {
            return None;
        }
        self.fire_mode(self.firing_weapon_id()?)
    }

    pub fn fire_mode(&self, id: u64) -> Option<&str> {
        if self.auxiliary_guns_enabled() {
            if let Some(mode) = self.items.ammo.modes.get(&id) {
                if let Some(mid) = parse_aux_mode(mode) {
                    if self.auxiliary_spec(id, mid).is_some() {
                        return Some(mode.as_str());
                    }
                }
            }
        }
        if !self.burst_fire_enabled() {
            return None;
        }
        if id == 0 {
            return if self.mech_weapon().is_some() {
                Some(self.mech_fire_mode())
            } else {
                self.shotgun_mode()
            };
        }
        let kind = self.items.batch(id)?.1.kind;
        let catalog = self.map.catalog();
        catalog.gun_stats(kind).or_else(|| self.ups_gun(kind))?;
        Some(
            self.items
                .ammo
                .modes
                .get(&id)
                .map_or("DEFAULT", String::as_str),
        )
    }

    /// The BN ballistic cycle starts with DEFAULT, AUTO, other gun modes, and
    /// then any installed auxiliary barrels. Keep case-sensitive ids.
    pub fn cycle_fire_mode(&mut self) -> Result<()> {
        let id = self.firing_weapon_id().context("no weapon")?;
        let aux_modes: Vec<String> = if id != 0 && self.auxiliary_guns_enabled() {
            self.auxiliary_guns(id)
                .into_iter()
                .map(|a| format_aux_mode(a.mod_id))
                .collect()
        } else {
            Vec::new()
        };
        let mode = self
            .fire_mode(id)
            .or_else(|| (!aux_modes.is_empty()).then_some("DEFAULT"))
            .context("firing modes disabled")?;
        let gun = self.firing_gun(id).context("not a gun")?;
        let order = |id: &str| match id {
            "DEFAULT" => 0,
            "AUTO" => 1,
            _ => 2,
        };
        let mut modes: Vec<String> = if self.burst_fire_enabled() {
            let mut list: Vec<&String> = gun.modes.keys().collect();
            list.sort_by_key(|m| order(m));
            list.into_iter().cloned().collect()
        } else {
            vec!["DEFAULT".to_owned()]
        };
        modes.extend(aux_modes);
        ensure!(self.hp > 0 && modes.len() > 1, "no alternative firing mode");
        let index = modes
            .iter()
            .position(|m| m == mode)
            .context("invalid firing mode")?;
        let next = &modes[(index + 1) % modes.len()];
        if id == 0 {
            let mode = (next != "DEFAULT").then(|| next.clone());
            if self.mech_weapon().is_some() {
                self.set_mech_mode(mode);
            } else {
                self.set_shotgun_mode(mode);
            }
        } else if let Some(mod_id) = parse_aux_mode(next) {
            self.select_auxiliary(id, Some(mod_id))?;
        } else if next == "DEFAULT" {
            self.items.ammo.modes.remove(&id);
        } else {
            self.items.isolate(id);
            self.items.ammo.modes.insert(id, next.clone());
        }
        Ok(())
    }
}
