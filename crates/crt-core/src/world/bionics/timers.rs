//! The charge timers of devices. BN runs a device for the turns that its
//! timer holds, then takes the cost and starts `time - 1` free turns. A BN
//! import brings its timers, and play starts one for a device with a charge
//! time above one second.

use super::{Bionics, World};
use crate::world::gates;
use crate::{Bionic, Catalog};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

impl Bionics {
    /// Whether an import of `wave` keeps a device that no earlier import kept.
    pub(in crate::world) fn importable(id: &str, wave: crate::Wave) -> bool {
        let wave = Some(wave);
        super::senses::supported_in_wave(id, wave)
            || super::weapons::supported_in_wave(id, wave)
            || super::defense::supported_in_wave(id, wave)
            || id == "bio_ups" && wave.is_some_and(|w| w.reaches(gates::ITEMS_UPS))
    }

    /// Whether such a device can be imported switched on.
    pub(in crate::world) fn importable_switch(id: &str, wave: crate::Wave) -> bool {
        let wave = Some(wave);
        super::senses::switch_in_wave(id, wave)
            || super::weapons::switch_in_wave(id, wave)
            || super::defense::switch_in_wave(id, wave)
            || id == "bio_ups" && wave.is_some_and(|w| w.reaches(gates::ITEMS_UPS))
    }

    /// Pay the seconds in which a timer counts, one by one. Return the seconds
    /// that no timer is left to decide.
    pub(super) fn pay_timed(&mut self, data: &Catalog, mut seconds: u64) -> u64 {
        while seconds > 0 {
            let Some(devices) = &mut self.devices else {
                break;
            };
            let time = |id: &str| data.bionic(id).map_or(0, |b| b.time);
            let counts = |id: &String| {
                devices
                    .timers
                    .get(id)
                    .is_some_and(|&left| left > 0 || time(id) > 1)
            };
            if !self.active.iter().any(counts) {
                break;
            }
            let mut free = devices.take_free_switches(data, self.wave);
            let mut due = Vec::new();
            for id in &self.active {
                match devices.timers.get_mut(id) {
                    Some(0) => due.push(id.clone()),
                    Some(left) => {
                        *left -= 1;
                        free.push(id.clone());
                    }
                    None => {}
                }
            }
            self.pay_second(data, &free);
            if let Some(devices) = &mut self.devices {
                for id in due.iter().filter(|id| self.active.contains(*id)) {
                    if let Some(left) = devices.timers.get_mut(id) {
                        *left = data.bionic(id).map_or(0, |b| b.time.saturating_sub(1));
                    }
                }
            }
            seconds -= 1;
        }
        seconds
    }
}

/// A timer belongs to an installed switch and never exceeds its charge time.
pub(super) fn validate(
    data: &Catalog,
    state: &Bionics,
    timers: &BTreeMap<String, u32>,
) -> Result<()> {
    ensure!(
        timers.is_empty() || state.wave.is_some_and(|w| w.reaches(gates::SM_IMPORT_BODY)),
        "implant timers from a newer rule"
    );
    let rules = state.module_rules();
    ensure!(
        state.active.iter().all(|id| timers.contains_key(id)
            || !data
                .bionic(id)
                .is_some_and(|b| rules.scenario_switch(b) && b.time > 1)),
        "missing implant charge timer"
    );
    ensure!(
        timers
            .iter()
            .all(|(id, &left)| state.installed.contains_key(id)
                && data.bionic(id).is_some_and(|b: &Bionic| {
                    !super::generators::is_generator(data, b, state.wave)
                        && left <= b.time
                        && (!rules.scenario_module(b) || b.time > 1)
                })),
        "invalid implant timer"
    );
    Ok(())
}

impl World<'_> {
    /// Seconds that an imported device still runs before it takes power.
    pub fn implant_timer(&self, id: &str) -> Option<u32> {
        self.bionics
            .as_ref()?
            .devices
            .as_ref()?
            .timers
            .get(id)
            .copied()
    }

    pub(in crate::world) fn import_implant_timers(
        &mut self,
        timers: &BTreeMap<String, u32>,
    ) -> Result<()> {
        if timers.is_empty() {
            return Ok(());
        }
        let s = self.bionics.as_mut().context("missing BN implants")?;
        validate(self.map.catalog(), s, timers)?;
        s.devices
            .as_mut()
            .context("missing implant devices")?
            .timers
            .clone_from(timers);
        Ok(())
    }
}
