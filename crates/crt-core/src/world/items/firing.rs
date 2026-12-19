//! Firing mode belongs to a physical gun. Choosing a mode does not cost
//! time or disturb aim. DEFAULT can itself be a multi-round mode.
use super::World;
use anyhow::{ensure, Context, Result};

impl World<'_> {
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
                .weapon_instance()
                .and_then(|id| self.fitted_gun_stats(id))
                .is_some_and(|g| g.modes.len() > 1)
    }

    pub fn fire_mode(&self, id: u64) -> Option<&str> {
        if !self.burst_fire_enabled() {
            return None;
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
        let id = self.weapon_instance().context("no weapon")?;
        let mode = self.fire_mode(id).context("firing modes disabled")?;
        let gun = self.fitted_gun_stats(id).context("not a gun")?;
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
        if next == "DEFAULT" {
            self.items.ammo.modes.remove(&id);
        } else {
            self.items.isolate(id);
            self.items.ammo.modes.insert(id, next.clone());
        }
        Ok(())
    }
}
