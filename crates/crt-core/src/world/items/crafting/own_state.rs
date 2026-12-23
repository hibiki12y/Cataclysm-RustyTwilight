//! What makes one ingredient differ from others of its kind, beyond wear,
//! charges, fit and history. BN keeps the real objects inside the craft, so
//! they come back with their names, filters and dirt.
use super::World;
use crate::{
    character::{NativeItemState, RobotItemState},
    world::items::{GasMask, GunCondition},
    Item,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

/// From wave 2 on. A new table by item id belongs here too, or an abandoned
/// job returns a different item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct OwnState {
    #[serde(skip_serializing_if = "Option::is_none")]
    native: Option<NativeItemState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    robot: Option<RobotItemState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gas_mask: Option<GasMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    relic_turn: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gun_condition: Option<GunCondition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fire_mode: Option<String>,
    /// The imported files of a data drive or laptop, and what a mission log
    /// says about them, stay under this id.
    #[serde(skip_serializing_if = "Option::is_none")]
    medium: Option<u64>,
}

impl OwnState {
    /// The rules for the same state of a loose item, see restore_object.
    pub(super) fn validate(&self, w: &World<'_>, kind: Item, charges: Option<u32>) -> Result<()> {
        let data = w.map().catalog();
        let def = data.definition_for_item(kind).context("unknown item")?;
        let only_native = Self {
            native: self.native.clone(),
            ..Self::default()
        };
        ensure!(
            w.in_wave(2)
                && *self != Self::default()
                && (!def.count_by_charges || !def.liquid && *self == only_native),
            "unexpected state of an ingredient"
        );
        ensure!(
            self.medium.map_or(true, |id| id > 0),
            "invalid medium of an ingredient"
        );
        if let Some(state) = &self.native {
            ensure!(
                state.valid()
                    && state.magazine.is_none()
                    && state.conjured.is_none()
                    && state.running.is_none(),
                "invalid item state"
            );
        }
        if let Some(state) = &self.robot {
            ensure!(
                w.robot_item_state_enabled() && w.valid_robot_item(kind, state),
                "invalid robot item state"
            );
        }
        if let Some(mask) = self.gas_mask {
            w.check_gas_mask(kind, mask, charges)?;
        }
        if let Some(turn) = self.relic_turn {
            w.check_relic_clock(kind, turn)?;
        }
        if self.gun_condition.is_none() && self.fire_mode.is_none() {
            return Ok(());
        }
        // An ingredient has no attachments, only what is part of the gun.
        let gun = data
            .assembled_gun(kind, &[], w.gun_mod_rules())
            .ok()
            .context("gun state without a gun")?;
        if let Some(condition) = self.gun_condition {
            ensure!(w.gun_reliability_enabled(), "unexpected gun condition");
            condition.validate(gun.reliability)?;
        }
        if let Some(mode) = &self.fire_mode {
            ensure!(
                w.burst_fire_enabled() && mode != "DEFAULT" && gun.modes.contains_key(mode),
                "invalid saved firing mode"
            );
        }
        Ok(())
    }
}

impl World<'_> {
    pub(super) fn own_state(&self, id: u64) -> Option<Box<OwnState>> {
        let (_, batch) = self.items.batch(id).filter(|_| self.in_wave(2))?;
        let state = OwnState {
            native: self.items.native.get(id).cloned(),
            robot: self.items.robot_items.get(&id).cloned(),
            gas_mask: batch.gas_mask.filter(|_| self.fungal_infections_enabled()),
            relic_turn: batch.relic_turn,
            gun_condition: self.items.ammo.condition.get(&id).copied(),
            fire_mode: self.items.ammo.modes.get(&id).cloned(),
            medium: self.recorded_medium(id),
        };
        (state != OwnState::default()).then(|| Box::new(state))
    }

    /// Counted charges can come back as several packs, which are then all
    /// alike, as after item::split.
    pub(super) fn return_own_state(&mut self, ids: &[u64], state: &OwnState) {
        for &id in ids {
            let batch = self.items.isolate(id);
            batch.gas_mask = state.gas_mask;
            batch.relic_turn = state.relic_turn;
            let spent = batch.stored_charges == Some(0);
            if spent && state.gas_mask.is_some_and(|mask| mask.active) {
                self.items.expiring_filters.push(id);
            }
            if let Some(native) = &state.native {
                self.items.native.insert(id, native.clone());
            }
            if let Some(robot) = &state.robot {
                self.items.robot_items.insert(id, robot.clone());
            }
            if let Some(condition) = state.gun_condition {
                self.items.ammo.condition.insert(id, condition);
            }
            if let Some(mode) = &state.fire_mode {
                self.items.ammo.modes.insert(id, mode.clone());
            }
            if let Some(origin) = state.medium {
                self.carry_records(id, origin);
            }
        }
    }

    /// The id under which imported files and mission logs know this item.
    pub(in crate::world) fn medium(&self, id: u64) -> u64 {
        self.items.moved_media.get(&id).copied().unwrap_or(id)
    }

    fn recorded_medium(&self, id: u64) -> Option<u64> {
        let origin = self.medium(id);
        let files = self.items.analysis_files.as_ref();
        (self.items.native_tags.contains_key(&origin)
            || files.is_some_and(|f| f.contains_key(&origin)))
        .then_some(origin)
    }

    /// Give a new id the imported files of the medium it was before.
    pub(in crate::world::items) fn carry_records(&mut self, id: u64, origin: u64) {
        self.items.moved_media.insert(id, origin);
        if let Some(tags) = self.items.native_tags.get(&origin).cloned() {
            self.items.native_tags.insert(id, tags);
        }
        if let Some(files) = &mut self.items.analysis_files {
            if let Some(&data) = files.get(&origin) {
                files.insert(id, data);
            }
        }
    }
}
