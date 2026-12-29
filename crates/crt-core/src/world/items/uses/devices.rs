//! Devices that act at once and ask for no job: the radio and its antenna,
//! the noise emitter. The rules are those
//! of the functions of the same names in BN `src/iuse.cpp`.

use anyhow::{Context, Result};

use super::{UseReport, Used, World};
use crate::{Direction, Point, Transform};

/// What the survivor reads after the use of a device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceLine {
    RadioOn,
    RadioOff,
    EmitterOn,
    EmitterOff,
    /// The direction of a radio station, or its own submap.
    Signal(Option<Direction>),
}

/// Why a device does nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceDenial {
    NeedsCharges(u32),
    NoRadio,
    NotTuned,
}

impl<'a> World<'a> {
    /// Why this device cannot be used now, as far as the list can tell.
    pub fn device_denial(&self, item: u64, _action: &str) -> Option<DeviceDenial> {
        let batch = self.items.batch(item)?.1;
        let def = self.item_definition(batch.kind)?;
        let needed = def.charges_per_use;
        let level = self.power(item).map_or(0, |(_, level)| level);
        if def.kind.starts_with("TOOL") && level < needed {
            return Some(DeviceDenial::NeedsCharges(needed));
        }
        None
    }

    /// Use a device. `scan` looks for the next station instead of switching
    /// the radio off. A denial changes nothing.
    pub fn use_device(
        &mut self,
        item: u64,
        action: &str,
        scan: bool,
    ) -> Result<Result<Vec<DeviceLine>, DeviceDenial>> {
        let used = self.tool_use(item, action).context("no such device")?;
        if let Some(denial) = self.device_denial(item, action) {
            return Ok(Err(denial));
        }
        if action == "DIRECTIONAL_ANTENNA" {
            return Ok(self.signal_direction().map(|way| vec![way]));
        }
        let mut next = self.clone();
        next.dose_notes.clear();
        let mut paid = false;
        let lines = match action {
            "RADIO_ON" if scan => {
                next.scan_radio(item);
                Vec::new()
            }
            "RADIO_OFF" | "RADIO_ON" | "NOISE_EMITTER_OFF" | "NOISE_EMITTER_ON" => {
                let (to, on, line) = match action {
                    "RADIO_OFF" => ("radio_on", true, DeviceLine::RadioOn),
                    "RADIO_ON" => ("radio", false, DeviceLine::RadioOff),
                    "NOISE_EMITTER_OFF" => ("noise_emitter_on", true, DeviceLine::EmitterOn),
                    _ => ("noise_emitter", false, DeviceLine::EmitterOff),
                };
                next = next.switched(item, to, on)?;
                paid = true;
                vec![line]
            }
            _ => anyhow::bail!("{action} is no device"),
        };
        match action {
            _ if paid => {}
            _ => {
                let cost = next.charges_of_use(item);
                if let Some((holder, _)) = next.power(item).filter(|&(_, n)| n >= cost && cost > 0)
                {
                    next.drain(holder, cost);
                }
            }
        }
        let after = next.items.batch(item).map_or(used.kind, |(_, b)| b.kind);
        let report = UseReport {
            before: used.kind,
            after,
            moves: 0,
            care: None,
        };
        self.commit_use(Used {
            world: next,
            report,
        })?;
        Ok(Ok(lines))
    }

    pub(super) fn charges_of_use(&self, item: u64) -> u32 {
        let kind = self.items.batch(item).map(|(_, batch)| batch.kind);
        let def = kind.and_then(|kind| self.item_definition(kind));
        def.map_or(0, |def| def.charges_per_use)
    }

    /// Switch a device on or off as `iuse_transform` does, for the charge of
    /// one use. This takes no time.
    fn switched(&self, item: u64, to: &str, on: bool) -> Result<World<'a>> {
        let kind = self.map.catalog().item_kind(to).context("unknown item")?;
        let rule = Transform {
            target: to.to_owned(),
            container: None,
            target_ammo: None,
            target_charges: None,
            random_charges: Vec::new(),
            active: on,
            set_timer: false,
            countdown: 0,
            moves: 0,
            need_charges: 0,
            transform_charges: self.charges_of_use(item),
            need_fire: 0,
            need_worn: false,
            need_wielding: false,
            need_dry: false,
            qualities: Default::default(),
            message: None,
            need_charges_message: None,
            need_fire_message: None,
        };
        self.transformed(item, kind, &rule, false)
            .map_err(|denial| anyhow::anyhow!("the device cannot be switched: {denial:?}"))
    }

    /// The antenna listens to a radio that runs, carried or on this square.
    fn signal_direction(&self) -> Result<DeviceLine, DeviceDenial> {
        let on = self.map.catalog().item_kind("radio_on");
        let radio = |here: Option<Point>| {
            let mut all = self.items.batches();
            all.find(|(_, b)| Some(b.kind) == on && b.position == here)
        };
        let found = radio(None).or_else(|| radio(Some(self.player)));
        let (radio, _) = found.ok_or(DeviceDenial::NoRadio)?;
        let signal = self.radio_signal(radio).ok_or(DeviceDenial::NotTuned)?;
        Ok(DeviceLine::Signal(self.signal_bearing(&signal)))
    }
}
