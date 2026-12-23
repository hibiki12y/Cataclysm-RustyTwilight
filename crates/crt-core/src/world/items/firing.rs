//! Firing mode belongs to a physical gun. Choosing a mode does not cost
//! time or disturb aim. DEFAULT can itself be a multi-round mode.

mod auxiliary;

use super::World;
use anyhow::{ensure, Context, Result};

impl<'a> World<'a> {
    /// Physical ids begin at one. Zero identifies an integrated gun only
    /// for the current pilot, without adding a disposable item to inventory.
    pub fn firing_weapon_id(&self) -> Option<u64> {
        self.mech_weapon()
            .map(|_| 0)
            .or_else(|| self.weapon_instance())
    }

    pub(in crate::world) fn firing_gun(
        &self,
        id: u64,
    ) -> Option<std::borrow::Cow<'a, crate::GunStats>> {
        if id == 0 {
            return Some(std::borrow::Cow::Borrowed(self.mech_gun()?.1));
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
        self.burst_fire_enabled()
            && self.hp > 0
            && self
                .firing_weapon_id()
                .and_then(|id| self.firing_gun(id))
                .is_some_and(|g| g.modes.len() > 1)
    }

    pub fn fire_mode(&self, id: u64) -> Option<&str> {
        if !self.burst_fire_enabled() {
            return None;
        }
        if id == 0 && self.mech_weapon().is_some() {
            return Some(self.mech_fire_mode());
        }
        let kind = self.items.batch(id)?.1.kind;
        self.map.catalog().gun_stats(kind)?;
        Some(
            self.items
                .ammo
                .modes
                .get(&id)
                .map_or("DEFAULT", String::as_str),
        )
    }

    /// The BN ballistic cycle starts with DEFAULT, AUTO and any other
    /// modes. Keep case-sensitive ids such as the bionic gun's "burst".
    pub fn cycle_fire_mode(&mut self) -> Result<()> {
        let id = self.firing_weapon_id().context("no weapon")?;
        let mode = self.fire_mode(id).context("firing modes disabled")?;
        let gun = self.firing_gun(id).context("not a gun")?;
        ensure!(
            self.hp > 0 && gun.modes.len() > 1,
            "no alternative firing mode"
        );
        let order = |id: &str| match id {
            "DEFAULT" => 0,
            "AUTO" => 1,
            _ => 2,
        };
        let mut modes: Vec<_> = gun.modes.keys().collect();
        modes.sort_by_key(|m| order(m));
        let index = modes
            .iter()
            .position(|&m| m == mode)
            .context("invalid firing mode")?;
        let next = modes[(index + 1) % modes.len()];
        if id == 0 {
            self.set_mech_mode((next != "DEFAULT").then(|| next.clone()));
        } else if next == "DEFAULT" {
            self.items.ammo.modes.remove(&id);
        } else {
            self.items.isolate(id);
            self.items.ammo.modes.insert(id, next.clone());
        }
        Ok(())
    }
}
