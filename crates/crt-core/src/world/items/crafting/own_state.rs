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
        if let Some(state) = &self.native {
            // These have a clock or a body of their own that stops here.
            let held = state.magazine.is_some()
                || state.conjured.is_some()
                || state.running.is_some()
                || state.fuse.is_some()
                || state.corpse.is_some();
            ensure!(
                state.valid() && !held && (!state.singed() || w.burns_fuel()),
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
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::{character::CorpseState, Catalog, MapSpec, Point, Wave};

    /// A craft keeps what made its ingredients special. A burning fuse or a
    /// dead body would stop there, so an edited save cannot hide one in it.
    #[test]
    fn a_craft_holds_no_fuse_and_no_body() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let data = Catalog::load(&root).unwrap();
        let spec: MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["...."],"fill_ter":"t_floor"}))
                .unwrap();
        let mut w = World::new(spec.build(&data).unwrap(), Point { x: 1, y: 0 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        let kind = data.item_kind("rag").unwrap();
        let check = |native| {
            let state = OwnState {
                native: Some(native),
                ..OwnState::default()
            };
            state.validate(&w, kind, None).is_ok()
        };
        let labelled = NativeItemState {
            vars: [("item_label".to_owned(), "mine".to_owned())].into(),
            ..Default::default()
        };
        assert!(check(labelled.clone()));
        assert!(!check(NativeItemState {
            fuse: Some(5),
            ..labelled.clone()
        }));
        let corpse = Some(CorpseState {
            monster: "mon_zombie".into(),
            ..Default::default()
        });
        assert!(!check(NativeItemState { corpse, ..labelled }));
    }
}
