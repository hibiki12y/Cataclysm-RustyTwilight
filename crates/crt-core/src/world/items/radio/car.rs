//! Remote-controlled car (`radio_car` / `radio_car_on`) payload loading,
//! power toggling and driving (BN `iuse::radiocar`, `iuse::radiocaron`,
//! `rcdrive`).
//!
//! A remote control in control of a car is a running tool that holds the id
//! of the car in `NativeItemState::vars`, so this adds no saved state.

use anyhow::{ensure, Context, Result};

use super::{super::World, RADIO_SOUND_VOLUME};
use crate::{gates, world::consumption::DoseNote, Direction, Point};

/// BN `src/iuse.cpp` payload size limits for RC cars.
const MAX_PAYLOAD_VOLUME_ML: i64 = 1250;
const MAX_PAYLOAD_WEIGHT_MG: i64 = 2_000_000;
/// BN's seconds for putting a bomb on a car and for taking it off.
const LOAD_MOVES: u32 = 300;
const UNLOAD_MOVES: u32 = 200;
/// BN `rcdrive`: moves of one square.
const DRIVE_MOVES: u32 = 50;
const COLLISION_VOLUME: u8 = 65;
const CAR_VAR: &str = "remote_car";

/// Whether the use of a radio tool leaves it running.
pub fn radio_runs(def: &crate::ItemDefinition) -> bool {
    def.uses
        .values()
        .any(|a| matches!(a.action.as_str(), "RADIOCONTROL" | "RADIOCARON"))
}

/// Result of commanding an active RC car to move one tile.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RcCarReport {
    /// New square of the car when movement succeeded.
    pub moved_to: Option<Point>,
    /// True when the car struck an obstacle (wall, furniture, vehicle or
    /// edge).
    pub impact: bool,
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
            car.position.map_or(true, |p| self.can_access_items(p)),
            "RC car is out of reach"
        );
        ensure!(
            !self
                .item_definition(car.kind)
                .is_some_and(|d| d.count_by_charges),
            "item cannot hold a payload"
        );
        ensure!(
            self.has_use_action(car.kind, "RADIOCAR")
                || self.has_use_action(car.kind, "RADIOCARON"),
            "item is not an RC car"
        );
        ensure!(
            self.contents(car_id).is_none(),
            "item cannot hold a payload"
        );
        ensure!(
            self.rc_car_payload(car_id).is_empty(),
            "RC car already holds a payload"
        );
        let payload = self.instance(item_id).context("payload item not found")?;
        ensure!(!payload.equipped, "cannot load an equipped item");
        ensure!(
            payload.position.map_or(true, |p| self.can_access_items(p)),
            "payload is out of reach"
        );
        let def = self
            .item_definition(payload.kind)
            .context("payload definition missing")?;
        ensure!(
            !(def.liquid && def.count_by_charges),
            "cannot load loose liquid onto an RC car"
        );
        ensure!(
            !def.flags.contains("NO_DROP") && !def.flags.contains("DIGITAL"),
            "item cannot be loaded onto an RC car"
        );
        ensure!(
            self.folded_dimensions(item_id).is_none(),
            "cannot load a folded vehicle onto an RC car"
        );
        ensure!(
            !self.holds_animal(item_id)
                && self.conjured_seconds(item_id).is_none()
                && self.conjured_seconds(car_id).is_none(),
            "item cannot be loaded onto an RC car"
        );
        ensure!(
            !self.fuse_burning(item_id)
                && !self.item_state(item_id).is_some_and(|s| s.fuse.is_some()),
            "a lit explosive cannot be loaded onto an RC car"
        );
        ensure!(
            !self.tool_running(item_id),
            "a running tool cannot be loaded onto an RC car"
        );
        ensure!(
            !self.items.nested.holds(item_id, car_id)
                && self.items.nested.level(car_id) + 1 + self.items.nested.height(item_id)
                    < super::super::nesting::MAX_LEVEL,
            "items are nested too deep"
        );
        ensure!(
            def.flags.contains("RADIOCARITEM") || self.radio_channel(item_id).is_some(),
            "item cannot be loaded onto an RC car"
        );
        ensure!(
            def.volume_ml <= MAX_PAYLOAD_VOLUME_ML || def.weight_mg <= MAX_PAYLOAD_WEIGHT_MG,
            "item is too large and heavy for an RC car"
        );
        if car.position.is_none() && payload.position.is_some() {
            let (weight, volume) = self.dimensions(payload);
            let load = self.load();
            ensure!(
                self.survivor.is_none() || load.can_store(weight, volume, false),
                "not enough room to carry that payload"
            );
        }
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
        self.work(self.elapsed_cost(LOAD_MOVES))
    }

    /// Remove a payload item from an RC car within reach, placing it on the
    /// car's square (or into the survivor's inventory if the car is carried).
    pub fn unload_rc_car(&mut self, car_id: u64, item_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            car.position.map_or(true, |p| self.can_access_items(p)),
            "RC car is out of reach"
        );
        self.detach_rc_payload(car_id, item_id)
    }

    /// Detach a payload from a live RC car without a reach check (used by
    /// remote canister detonation as well as `unload_rc_car`).
    pub(super) fn detach_rc_payload(&mut self, car_id: u64, item_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let car = self.instance(car_id).context("RC car not found")?;
        ensure!(
            self.has_use_action(car.kind, "RADIOCAR")
                || self.has_use_action(car.kind, "RADIOCARON"),
            "item is not an RC car"
        );
        ensure!(
            self.items.nested.parent(item_id) == Some(car_id),
            "item is not loaded on that RC car"
        );
        let car_pos = car.position;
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

    /// Take the bomb off a car, which takes BN's two seconds.
    pub fn disarm_rc_car(&mut self, car_id: u64, item_id: u64) -> Result<()> {
        self.unload_rc_car(car_id, item_id)?;
        self.work(self.elapsed_cost(UNLOAD_MOVES))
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
        let (holder, level) = self.power(car_id).context("RC car needs a battery")?;
        ensure!(level >= 1, "RC car battery is empty");
        ensure!(self.drain(holder, 1), "RC car battery is empty");
        self.items.isolate(car_id);
        ensure!(
            self.retype_radio_item(car_id, on_kind),
            "failed to turn on RC car"
        );
        if self.active_tools_enabled() {
            self.switch_tool(car_id, true, Some(holder), None)
                .context("RC car needs a battery")?;
        }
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
        if self.tool_running(car_id) {
            self.switch_tool(car_id, false, None, None);
        }
        ensure!(
            self.retype_radio_item(car_id, off_kind),
            "failed to turn off RC car"
        );
        Ok(())
    }

    /// Active RC cars on the ground, which a remote control can take.
    pub fn active_rc_cars(&self) -> Vec<u64> {
        self.items
            .batches()
            .filter(|(_, b)| b.position.is_some() && self.has_use_action(b.kind, "RADIOCARON"))
            .map(|(id, _)| id)
            .collect()
    }

    /// The carried remote control that drives a car, if one does.
    pub fn rc_controller(&self) -> Option<u64> {
        if !self.in_wave(gates::ITEMS_RADIO_CONTROL) || !self.active_tools_enabled() {
            return None;
        }
        self.items.batches().map(|(id, _)| id).find(|&id| {
            self.tool_running(id)
                && self.instance(id).is_some_and(|it| it.position.is_none())
                && self
                    .item_state(id)
                    .is_some_and(|s| s.vars.contains_key(CAR_VAR))
        })
    }

    /// The car of the controller, while it is still on the ground and on.
    pub fn rc_car_controlled(&self) -> Option<u64> {
        let state = self.item_state(self.rc_controller()?)?;
        let car = state.vars.get(CAR_VAR)?.parse().ok()?;
        self.active_rc_cars().contains(&car).then_some(car)
    }

    /// BN "Take control of RC car": the control takes one charge and stays on.
    pub fn take_rc_control(&mut self, controller_id: u64, car_id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL) && self.active_tools_enabled(),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        let controller = self
            .instance(controller_id)
            .filter(|it| it.position.is_none())
            .context("remote control must be carried")?;
        ensure!(
            self.has_use_action(controller.kind, "RADIOCONTROL"),
            "item is not a radio remote control"
        );
        ensure!(
            self.rc_controller().is_none(),
            "a car is under control already"
        );
        ensure!(
            self.active_rc_cars().contains(&car_id),
            "no active RC car on the ground"
        );
        let (holder, _) = self
            .power(controller_id)
            .context("the remote control has no charges")?;
        self.pay_control(controller_id, 1)?;
        self.items.isolate(controller_id);
        self.switch_tool(controller_id, true, Some(holder), None)
            .context("the remote control has no battery")?;
        self.update_item_state(controller_id, |state| {
            state.vars.insert(CAR_VAR.to_owned(), car_id.to_string());
        })
    }

    /// BN "Stop controlling RC car".
    pub fn stop_rc_control(&mut self) -> Result<()> {
        let id = self.rc_controller().context("no car is under control")?;
        self.update_item_state(id, |state| {
            state.vars.remove(CAR_VAR);
        })?;
        self.switch_tool(id, false, None, None);
        Ok(())
    }

    /// Command an active RC car on the ground to move one square in `dir`.
    /// A wall, furniture or vehicle stops it with a loud collision; creatures
    /// do not.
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
        let Some(to) = next.filter(|&to| !self.rc_car_blocked(to)) else {
            self.noise(next.unwrap_or(from), COLLISION_VOLUME, self.elapsed_moves);
            return Ok(RcCarReport {
                moved_to: None,
                impact: true,
            });
        };
        let batch = self.items.isolate(car_id);
        let kind = batch.kind;
        let count = u32::from(batch.count);
        batch.position = Some(to);
        self.items.remove_ground(from, kind, count);
        self.items.add_ground(to, kind, count);
        self.noise(from, RADIO_SOUND_VOLUME, self.elapsed_moves);
        self.invalidate_visibility();
        Ok(RcCarReport {
            moved_to: Some(to),
            impact: false,
        })
    }

    /// One press of a movement key while a remote control is on. Returns the
    /// moves of the survivor.
    pub(in crate::world) fn drive_controlled_car(&mut self, dir: Direction) -> u32 {
        let report = self
            .rc_car_controlled()
            .and_then(|car| self.drive_rc_car(car, dir).ok());
        match report {
            Some(report) if report.impact => {
                self.push_dose_note(DoseNote::RadioCarBlocked);
                0
            }
            Some(_) => DRIVE_MOVES,
            None => {
                self.push_dose_note(DoseNote::RadioCarGone);
                let _ = self.stop_rc_control();
                0
            }
        }
    }

    /// The buzz of the cars that are on (BN `iuse::radiocaron`).
    pub(in crate::world) fn tick_radio_cars(&mut self) {
        if !self.in_wave(gates::ITEMS_RADIO_CONTROL) {
            return;
        }
        let cars: Vec<Point> = self
            .active_rc_cars()
            .into_iter()
            .filter(|&id| self.tool_running(id))
            .filter_map(|id| self.instance(id)?.position)
            .collect();
        for at in cars {
            self.noise(at, RADIO_SOUND_VOLUME, self.elapsed_moves);
        }
    }

    fn rc_car_blocked(&self, to: Point) -> bool {
        let open = self
            .map
            .at(to)
            .is_some_and(|c| c.move_cost().is_some() && c.furniture.is_none());
        !open || self.vehicle_at(to).is_some()
    }
}

impl super::super::Items {
    fn remove_batch_for_rc(&mut self, id: u64) -> super::super::Batch {
        self.isolate(id);
        self.batches.remove(&id).expect("isolated batch")
    }
}
