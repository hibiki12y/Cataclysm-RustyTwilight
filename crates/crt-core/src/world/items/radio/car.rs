//! Remote-controlled car (`radio_car` / `radio_car_on`) payload loading,
//! power toggling, driving, and impact triggering (BN `iuse::radiocar`,
//! `iuse::radiocaron`).

use anyhow::{ensure, Context, Result};

use super::{super::World, RADIO_SOUND_VOLUME};
use crate::{gates, Direction, Point};

/// BN `src/iuse.cpp` payload size limits for RC cars.
const MAX_PAYLOAD_VOLUME_ML: i64 = 1250;
const MAX_PAYLOAD_WEIGHT_MG: i64 = 2_000_000;

/// Result of commanding an active RC car to move one tile.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RcCarReport {
    /// New square of the car when movement succeeded.
    pub moved_to: Option<Point>,
    /// True when the car struck an obstacle (wall, creature, vehicle, or edge).
    pub impact: bool,
    /// Payload items activated on impact.
    pub activated: Vec<u64>,
    /// Payload explosives detonated on impact.
    pub detonated: Vec<u64>,
}

impl World<'_> {
    /// Direct payload items currently loaded onto `car_id`.
    pub fn rc_car_payload(&self, car_id: u64) -> Vec<u64> {
        self.items.nested.children(car_id).to_vec()
    }

    /// Load a `RADIOCARITEM` or radio-modded item onto an RC car, reusing
    /// CRT's item nesting so payloads persist across save/restore.
    pub fn load_rc_car(&mut self, car_id: u64, item_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        ensure!(car_id != item_id, "cannot load an RC car onto itself");
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            self.has_use_action(car.kind, "RADIOCAR")
                || self.has_use_action(car.kind, "RADIOCARON"),
            "item is not an RC car"
        );
        ensure!(
            self.rc_car_payload(car_id).is_empty(),
            "RC car already holds a payload"
        );
        let payload = self.instance(item_id).context("payload item not found")?;
        ensure!(!payload.equipped, "cannot load an equipped item");
        let def = self
            .item_definition(payload.kind)
            .context("payload definition missing")?;
        ensure!(
            def.flags.contains("RADIOCARITEM") || self.radio_channel(item_id).is_some(),
            "item cannot be loaded onto an RC car"
        );
        ensure!(
            def.volume_ml <= MAX_PAYLOAD_VOLUME_ML || def.weight_mg <= MAX_PAYLOAD_WEIGHT_MG,
            "item is too large and heavy for an RC car"
        );
        let mut batch = self.items.remove_batch_for_rc(item_id);
        match batch.position.take() {
            Some(at) => self
                .items
                .remove_ground(at, batch.kind, u32::from(batch.count)),
            None => {
                if let Some(q) = self.items.quantities.get_mut(&batch.kind) {
                    q.carried = q.carried.saturating_sub(u32::from(batch.count));
                }
            }
        }
        let root = self.items.nested.root(car_id);
        self.items.isolate(root);
        self.items.nested.insert(car_id, item_id, batch);
        self.invalidate_visibility();
        Ok(())
    }

    /// Remove a payload item from an RC car, placing it on the car's square
    /// (or into the survivor's inventory if the car is carried).
    pub fn unload_rc_car(&mut self, car_id: u64, item_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        ensure!(
            self.items.nested.parent(item_id) == Some(car_id),
            "item is not loaded on that RC car"
        );
        let car_pos = self.instance(car_id).and_then(|it| it.position);
        let mut batch = self.items.nested.remove(item_id);
        batch.position = car_pos;
        match car_pos {
            Some(at) => self
                .items
                .add_ground(at, batch.kind, u32::from(batch.count)),
            None => {
                self.items.quantities.entry(batch.kind).or_default().carried +=
                    u32::from(batch.count);
            }
        }
        self.items.batches.insert(item_id, batch);
        self.invalidate_visibility();
        Ok(())
    }

    /// Switch an RC car on (`radio_car` -> `radio_car_on`), consuming 1 charge
    /// from its battery or a compatible carried cell.
    pub fn turn_on_rc_car(&mut self, car_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            self.has_use_action(car.kind, "RADIOCAR"),
            "item is not a powered-off RC car"
        );
        let on_kind = self
            .map
            .catalog()
            .item_kind("radio_car_on")
            .context("catalog missing radio_car_on")?;
        let (cell, level) = self.power(car_id).context("RC car needs a battery")?;
        ensure!(level >= 1, "RC car battery is empty");
        let _ = self.change_battery(cell, 1, false);
        ensure!(
            self.retype_radio_item(car_id, on_kind),
            "failed to turn on RC car"
        );
        Ok(())
    }

    /// Switch an active RC car off (`radio_car_on` -> `radio_car`).
    pub fn turn_off_rc_car(&mut self, car_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            self.has_use_action(car.kind, "RADIOCARON"),
            "item is not an active RC car"
        );
        let off_kind = self
            .map
            .catalog()
            .item_kind("radio_car")
            .context("catalog missing radio_car")?;
        ensure!(
            self.retype_radio_item(car_id, off_kind),
            "failed to turn off RC car"
        );
        Ok(())
    }

    /// Command an active RC car on the ground to move one square in `dir`.
    /// On impact with a wall, creature, vehicle, or map edge, any loaded
    /// payload triggers immediately using the shared radio trigger path.
    pub fn drive_rc_car(&mut self, car_id: u64, dir: Direction) -> Result<RcCarReport> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            self.has_use_action(car.kind, "RADIOCARON"),
            "RC car is not turned on"
        );
        let from = car.position.context("RC car must be on the ground")?;
        let next = from.neighbor(dir);
        let blocked = next.map_or(true, |to| self.rc_car_blocked(to));
        if blocked {
            self.noise(from, RADIO_SOUND_VOLUME, self.elapsed_moves);
            let payload = self.rc_car_payload(car_id);
            let mut report = RcCarReport {
                moved_to: None,
                impact: true,
                ..Default::default()
            };
            for child in payload {
                let (activated, detonated) = self.trigger_radio_item(child, from);
                if activated {
                    report.activated.push(child);
                }
                if detonated {
                    report.detonated.push(child);
                }
            }
            return Ok(report);
        }
        let to = next.expect("checked");
        let batch = self.items.isolate(car_id);
        let kind = batch.kind;
        let count = u32::from(batch.count);
        batch.position = Some(to);
        self.items.remove_ground(from, kind, count);
        self.items.add_ground(to, kind, count);
        self.noise(to, RADIO_SOUND_VOLUME, self.elapsed_moves);
        self.invalidate_visibility();
        Ok(RcCarReport {
            moved_to: Some(to),
            impact: false,
            ..Default::default()
        })
    }

    fn rc_car_blocked(&self, to: Point) -> bool {
        if self.map.at(to).and_then(|c| c.move_cost()).is_none() {
            return true;
        }
        if self.vehicle_at(to).is_some() {
            return true;
        }
        if self.zombies.iter().any(|z| z.position == to) {
            return true;
        }
        false
    }
}

impl super::super::Items {
    fn remove_batch_for_rc(&mut self, id: u64) -> super::super::Batch {
        self.isolate(id);
        self.batches.remove(&id).expect("isolated batch")
    }
}
