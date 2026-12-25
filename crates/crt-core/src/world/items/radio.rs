//! Radio activation mods and remote control signals (BN `iuse::radio_mod`,
//! `iuse::radiocontrol`).
//!
//! Per-item receiving channels live on `NativeItemState::radio_channel` so
//! they stay attached to the physical copy across drops, vehicle cargo,
//! nesting inside RC cars, and save/restore without a duplicate state table.

mod car;

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};

use super::{Item, World};
use crate::{character::RadioChannel, gates, Point, UseRule};

pub use car::{radio_runs, RcCarReport};

/// Sound volume emitted by an activated radio device (`"beep"`) and RC car
/// movement (`"buzzz..."`), matching BN `src/iuse.cpp`.
pub(super) const RADIO_SOUND_VOLUME: u8 = 50;

/// BN `iuse::radiocontrol` takes two seconds for a button.
const SIGNAL_MOVES: u32 = 200;

/// What happened when a remote control emitted a signal on a channel.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RadioReport {
    pub channel: Option<RadioChannel>,
    /// Number of matching devices that emitted a beep.
    pub beeps: usize,
    /// Items activated (transformed or detonated).
    pub activated: Vec<u64>,
    /// Explosives detonated by the signal.
    pub detonated: Vec<u64>,
}

impl World<'_> {
    /// The radio channel assigned to `id`, either via a `radio_mod` stored in
    /// `NativeItemState::radio_channel` or from BN's built-in
    /// `RADIO_ACTIVATION` + `RADIOSIGNAL_1..3` flags.
    pub fn radio_channel(&self, id: u64) -> Option<RadioChannel> {
        if let Some(ch) = self.item_state(id).and_then(|s| s.radio_channel) {
            return Some(ch);
        }
        let kind = self.kind_anywhere(id)?;
        let def = self.item_definition(kind)?;
        if !def.flags.contains("RADIO_ACTIVATION") {
            return None;
        }
        if def.flags.contains("RADIOSIGNAL_1") {
            Some(RadioChannel::Red)
        } else if def.flags.contains("RADIOSIGNAL_2") {
            Some(RadioChannel::Blue)
        } else if def.flags.contains("RADIOSIGNAL_3") {
            Some(RadioChannel::Green)
        } else {
            None
        }
    }

    /// Attach a `radio_mod` to a `RADIO_MODABLE` item on `channel`
    /// (Red/Blue/Green). Consumes the mod item.
    pub fn install_radio_mod(
        &mut self,
        mod_id: u64,
        target_id: u64,
        channel: RadioChannel,
    ) -> Result<()> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
            "radio control needs wave {}",
            gates::ITEMS_RADIO_CONTROL
        );
        ensure!(mod_id != target_id, "cannot attach a radio mod to itself");
        let mod_item = self
            .instance(mod_id)
            .filter(|it| it.position.is_none())
            .context("radio mod must be carried")?;
        ensure!(
            self.has_use_action(mod_item.kind, "RADIO_MOD"),
            "item is not a radio activation mod"
        );
        let target_kind = self
            .kind_anywhere(target_id)
            .context("target item not found")?;
        let def = self
            .item_definition(target_kind)
            .context("target item definition missing")?;
        ensure!(
            def.flags.contains("RADIO_MODABLE")
                || self
                    .item_state(target_id)
                    .is_some_and(|s| s.radio_channel.is_some()),
            "item cannot be modified with a radio activation mod"
        );
        ensure!(
            self.radio_channel(target_id) != Some(channel),
            "item is already set to that radio channel"
        );
        // BN takes the old mod out and gives it back, so a change of the
        // channel leaves the count of mods as it is.
        let modded = self
            .item_state(target_id)
            .is_some_and(|s| s.radio_channel.is_some());
        self.update_item_state(target_id, |state| {
            state.radio_channel = Some(channel);
        })?;
        if !modded {
            self.dismiss_item(mod_id);
        }
        Ok(())
    }

    /// The carried explosive that a signal on `channel` would set off.
    pub fn radio_carried_bomb(&self, channel: RadioChannel) -> Option<u64> {
        self.radio_targets(channel)
            .into_iter()
            .map(|(id, _)| id)
            .find(|&id| {
                let root = self.items.nested.root(id);
                self.instance(root).is_some_and(|it| it.position.is_none())
                    && self
                        .kind_anywhere(id)
                        .and_then(|kind| self.item_definition(kind))
                        .is_some_and(|def| def.flags.contains("BOMB"))
            })
    }

    /// Spend `charges` of a remote control, running or not.
    fn pay_control(&mut self, controller_id: u64, charges: u32) -> Result<()> {
        let (holder, level) = self
            .power(controller_id)
            .context("the remote control has no charges")?;
        ensure!(level >= charges, "the remote control has no charges");
        if self.running_cell(controller_id).is_some() {
            self.drain_running(controller_id, charges);
        } else {
            ensure!(
                self.drain(holder, charges),
                "the remote control has no charges"
            );
        }
        Ok(())
    }

    /// Press a button of a carried `RADIOCONTROL` device (BN
    /// `iuse::radiocontrol`). Only items tuned to `channel` respond: they beep
    /// with volume 50 and activate or detonate. It takes one charge and two
    /// seconds, and is refused while a bomb of that channel is carried.
    pub fn emit_radio_signal(
        &mut self,
        controller_id: u64,
        channel: RadioChannel,
    ) -> Result<RadioReport> {
        ensure!(
            self.in_wave(gates::ITEMS_RADIO_CONTROL),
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
            self.radio_carried_bomb(channel).is_none(),
            "a carried bomb would explode on this signal"
        );
        self.pay_control(controller_id, 1)?;
        let targets = self.radio_targets(channel);
        let mut report = RadioReport {
            channel: Some(channel),
            ..Default::default()
        };
        for (id, pos) in targets {
            self.noise(pos, RADIO_SOUND_VOLUME, self.elapsed_moves);
            report.beeps += 1;
            let (activated, detonated) = self.trigger_radio_item(id, pos);
            if activated {
                report.activated.push(id);
            }
            if detonated {
                report.detonated.push(id);
            }
        }
        // The blast of an explosive next to the survivor can end the game.
        if self.hp > 0 {
            self.work(self.elapsed_cost(SIGNAL_MOVES))?;
        }
        Ok(report)
    }

    /// Deterministic sorted list of `(item_id, world_position)` for all live
    /// items tuned to `channel` on the current floor, carried, or nested
    /// (including inside RC cars).
    fn radio_targets(&self, channel: RadioChannel) -> Vec<(u64, Point)> {
        let mut ids = BTreeSet::new();
        for (id, _) in self.items.batches() {
            if self.radio_channel(id) == Some(channel) {
                ids.insert(id);
            }
        }
        for (id, _) in self.items.nested.batches() {
            if self.radio_channel(id) == Some(channel) {
                ids.insert(id);
            }
        }
        for &id in self.items.cargo.keys() {
            if self.radio_channel(id) == Some(channel) {
                ids.insert(id);
            }
        }
        ids.into_iter()
            .map(|id| {
                let root = self.items.nested.root(id);
                let pos = self
                    .instance(root)
                    .and_then(|it| it.position)
                    .or_else(|| self.cargo_tile(root).map(|(at, _)| at))
                    .unwrap_or(self.player);
                (id, pos)
            })
            .collect()
    }

    /// Activate one radio-triggered item at `at`. Explosives detonate using
    /// existing explosion rules; other items with a `transform` action switch
    /// to their target type while keeping `NativeItemState`.
    ///
    /// Returns `(activated, detonated)`.
    pub(super) fn trigger_radio_item(&mut self, id: u64, at: Point) -> (bool, bool) {
        let Some(kind) = self.kind_anywhere(id) else {
            return (false, false);
        };
        let robot = self
            .item_definition(kind)
            .is_some_and(|def| def.robot_use.is_some());
        if let Some(channel) = self.radio_channel(id).filter(|_| robot) {
            let deployed = self.trigger_radio_robot(id, channel);
            return (matches!(deployed, Ok(Some(_))), false);
        }
        let stats = self
            .map
            .catalog()
            .explosion_stats(kind)
            .or_else(|| self.transform_explosion(kind));
        if let Some(stats) = stats {
            let item_id = self.item_id(kind).to_owned();
            let on_ground = self
                .instance(self.items.nested.root(id))
                .and_then(|it| it.position)
                .is_some();
            if self.items.cargo.contains_key(&id) {
                self.destroy_tool(id);
            } else {
                self.dismiss_item(id);
            }
            self.detonate_tool(&item_id, at, stats, self.elapsed_moves, on_ground);
            return (true, true);
        }
        // A canister grenade: the signal pulls the pin.
        if self.lit_canister(kind) {
            if let Some(car) = self.items.nested.parent(id) {
                if self.detach_rc_payload(car, id).is_err() {
                    return (false, false);
                }
            }
            return (self.start_emitter(id).is_ok(), false);
        }
        let target = self
            .uses_of(kind)
            .into_iter()
            .flatten()
            .find_map(|(_, action)| match &action.rule {
                UseRule::Transform(rule) => self.map.catalog().item_kind(&rule.target),
                _ => None,
            });
        if let Some(target) = target {
            if self.retype_radio_item(id, target) {
                return (true, false);
            }
        }
        (false, false)
    }

    fn transform_explosion(&self, kind: Item) -> Option<crate::ExplosionStats> {
        let data = self.map.catalog();
        let target =
            self.uses_of(kind)
                .into_iter()
                .flatten()
                .find_map(|(_, action)| match &action.rule {
                    UseRule::Transform(rule) => data.item_kind(&rule.target),
                    _ => None,
                })?;
        data.explosion_stats(target)
            .or_else(|| data.timed_blast(target).flatten())
    }

    fn retype_radio_item(&mut self, id: u64, target: Item) -> bool {
        if self.instance(id).is_some() {
            let batch = self.items.isolate(id);
            let old = batch.kind;
            let count = u32::from(batch.count);
            let pos = batch.position;
            batch.kind = target;
            if let Some(q) = self.items.quantities.get_mut(&old) {
                q.total = q.total.saturating_sub(count);
                if pos.is_none() {
                    q.carried = q.carried.saturating_sub(count);
                }
            }
            let q = self.items.quantities.entry(target).or_default();
            q.total = q.total.saturating_add(count);
            if pos.is_none() {
                q.carried = q.carried.saturating_add(count);
            }
            if let Some(at) = pos {
                self.items.remove_ground(at, old, count);
                self.items.add_ground(at, target, count);
            }
            self.invalidate_visibility();
            return true;
        }
        if let Some(batch) = self.items.nested.get_mut(id) {
            let old = batch.kind;
            let count = u32::from(batch.count);
            batch.kind = target;
            if let Some(q) = self.items.quantities.get_mut(&old) {
                q.total = q.total.saturating_sub(count);
            }
            self.items.quantities.entry(target).or_default().total += count;
            return true;
        }
        false
    }

    pub(super) fn has_use_action(&self, kind: Item, action: &str) -> bool {
        self.uses_of(kind)
            .into_iter()
            .flatten()
            .any(|(_, a)| a.action == action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Direction, MapSpec, Outcome, Survivor, Wave};
    use serde_json::json;

    const HERE: Point = Point { x: 1, y: 1 };
    const EAST: Point = Point { x: 2, y: 1 };
    const FAR: Point = Point { x: 3, y: 1 };

    fn world(wave: Option<Wave>) -> World<'static> {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [
                "#####",
                "#...#",
                "#...#",
                "#####"
            ],
            "terrain": { "#": "t_wall_wood", ".": "t_floor" },
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        if let Some(wave) = wave {
            w.enable_wave(wave).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_senses(crate::Calendar::default()).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).expect(id);
        w.give_starting_item(kind).unwrap()
    }

    /// Verify RADIO_MOD attaches Red/Blue/Green channels to RADIO_MODABLE
    /// items, consumes the mod, rejects non-moddable targets and duplicate
    /// channels, and allows switching to a different channel.
    #[test]
    fn radio_mod_attaches_channels_and_rejects_invalid_targets() {
        let mut w = world(Some(Wave::CURRENT));
        let mod_a = give(&mut w, "radio_mod");
        let mod_b = give(&mut w, "radio_mod");
        let mod_c = give(&mut w, "radio_mod");
        let mod_d = give(&mut w, "radio_mod");
        let grenade = give(&mut w, "grenade");
        let lantern = give(&mut w, "electric_lantern");
        let rock = give(&mut w, "rock");

        // Rejects non-RADIO_MODABLE target.
        assert!(w.install_radio_mod(mod_a, rock, RadioChannel::Red).is_err());
        assert!(w.instance(mod_a).is_some());

        // Attaches Red, Blue, Green.
        w.install_radio_mod(mod_a, grenade, RadioChannel::Red)
            .unwrap();
        assert_eq!(w.radio_channel(grenade), Some(RadioChannel::Red));
        assert!(w.instance(mod_a).is_none());

        // Rejects re-modding to the same channel.
        assert!(w
            .install_radio_mod(mod_b, grenade, RadioChannel::Red)
            .is_err());
        assert!(w.instance(mod_b).is_some());

        // Allows changing channel.
        w.install_radio_mod(mod_b, grenade, RadioChannel::Blue)
            .unwrap();
        assert_eq!(w.radio_channel(grenade), Some(RadioChannel::Blue));

        w.install_radio_mod(mod_c, lantern, RadioChannel::Green)
            .unwrap();
        assert_eq!(w.radio_channel(lantern), Some(RadioChannel::Green));
        assert!(w.instance(mod_d).is_some());
    }

    /// Verify RADIOCONTROL emits a signal that only activates items tuned to
    /// the matching channel, detonates explosives via existing explosion
    /// rules, and leaves other channels untouched.
    #[test]
    fn radiocontrol_activates_only_matching_channel_and_detonates_explosives() {
        let mut w = world(Some(Wave::CURRENT));
        let ctrl = give(&mut w, "radiocontrol");
        let red_mod = give(&mut w, "radio_mod");
        let blue_mod = give(&mut w, "radio_mod");
        let green_mod = give(&mut w, "radio_mod");
        let red_bomb = give(&mut w, "grenade");
        let blue_bomb = give(&mut w, "grenade");
        let green_light = give(&mut w, "electric_lantern");
        let cell = give(&mut w, "light_battery_cell");
        w.set_initial_charge(cell, 10).unwrap();

        w.install_radio_mod(red_mod, red_bomb, RadioChannel::Red)
            .unwrap();
        w.install_radio_mod(blue_mod, blue_bomb, RadioChannel::Blue)
            .unwrap();
        w.install_radio_mod(green_mod, green_light, RadioChannel::Green)
            .unwrap();

        assert!(matches!(
            w.drop_item(red_bomb, 1, EAST),
            Outcome::Dropped(_)
        ));
        assert!(matches!(
            w.drop_item(blue_bomb, 1, EAST),
            Outcome::Dropped(_)
        ));
        assert!(matches!(
            w.drop_item(green_light, 1, EAST),
            Outcome::Dropped(_)
        ));

        // The light goes first: the blast reaches the survivor, who stands next
        // to the grenade, in the two seconds of the button.
        let green_report = w.emit_radio_signal(ctrl, RadioChannel::Green).unwrap();
        assert_eq!(green_report.beeps, 1);
        assert_eq!(green_report.activated, vec![green_light]);
        assert!(green_report.detonated.is_empty());
        assert_eq!(
            w.item_id(w.instance(green_light).unwrap().kind),
            "electric_lantern_on"
        );
        assert_eq!(w.radio_channel(green_light), Some(RadioChannel::Green));
        let report = w.emit_radio_signal(ctrl, RadioChannel::Red).unwrap();
        assert_eq!(report.channel, Some(RadioChannel::Red));
        assert_eq!(report.beeps, 1);
        assert_eq!(report.activated, vec![red_bomb]);
        assert_eq!(report.detonated, vec![red_bomb]);
        assert!(w.instance(red_bomb).is_none());
        assert!(w.instance(blue_bomb).is_some());
        assert!(w.sound_at(EAST) >= RADIO_SOUND_VOLUME.saturating_sub(5));

        assert!(w.instance(blue_bomb).is_some());
    }

    /// Verify RC car loads allowed items (rejecting unmodded/non-RADIOCARITEM),
    /// turns on consuming battery power, drives across open floor emitting a
    /// sound, and stops at a wall with its payload still aboard, as BN's does.
    #[test]
    fn rc_car_loads_drives_and_stops_at_a_wall() {
        let mut w = world(Some(Wave::CURRENT));
        let car = give(&mut w, "radio_car");
        let cell = give(&mut w, "light_minus_battery_cell");
        w.set_initial_charge(cell, 10).unwrap();
        let mod_id = give(&mut w, "radio_mod");
        let bomb = give(&mut w, "grenade");
        let rock = give(&mut w, "rock");

        w.install_radio_mod(mod_id, bomb, RadioChannel::Red)
            .unwrap();

        // Rejects unmodded non-RADIOCARITEM.
        assert!(w.load_rc_car(car, rock).is_err());
        assert!(w.rc_car_payload(car).is_empty());

        // Loads modded grenade.
        w.load_rc_car(car, bomb).unwrap();
        assert_eq!(w.rc_car_payload(car), vec![bomb]);
        assert!(w.instance(bomb).is_none());

        // Turns on and consumes 1 charge.
        // The running car holds its cell.
        w.turn_on_rc_car(car).unwrap();
        assert_eq!(w.item_id(w.instance(car).unwrap().kind), "radio_car_on");
        assert_eq!(w.running_charges(car), Some(9));
        assert!(w.battery(cell).is_none());

        // Place on floor at EAST (2,1). Open tile at (3,1), wall at (4,1).
        assert!(matches!(w.drop_item(car, 1, EAST), Outcome::Dropped(_)));

        let step = w.drive_rc_car(car, Direction::East).unwrap();
        assert_eq!(step.moved_to, Some(FAR));
        assert!(!step.impact);
        assert_eq!(w.instance(car).unwrap().position, Some(FAR));

        let hit = w.drive_rc_car(car, Direction::East).unwrap();
        assert_eq!(hit.moved_to, None);
        assert!(hit.impact);
        assert_eq!(w.rc_car_payload(car), vec![bomb]);
    }

    /// Verify radio channel and RC car payload survive snapshot save/restore,
    /// empty NativeItemState omits `radio_channel`, and older waves reject
    /// radio control operations and state.
    #[test]
    fn radio_channel_and_rc_car_payload_round_trip_and_wave_gate() {
        let mut w = world(Some(Wave::CURRENT));
        let start = w.clone();
        let car = give(&mut w, "radio_car");
        let mod_id = give(&mut w, "radio_mod");
        let bomb = give(&mut w, "grenade");
        w.install_radio_mod(mod_id, bomb, RadioChannel::Blue)
            .unwrap();
        w.load_rc_car(car, bomb).unwrap();

        let saved = w.snapshot().unwrap();
        let json = serde_json::to_value(&saved).unwrap();
        let mut restored = start.clone();
        let decoded = serde_json::from_value(json.clone()).unwrap();
        restored
            .restore_snapshot(&decoded, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.radio_channel(bomb), Some(RadioChannel::Blue));
        assert_eq!(restored.rc_car_payload(car), vec![bomb]);

        // Snapshot round-trip after turning on a carried RC car, a ground RC car,
        // and radio-transforming a non-explosive item (guards `quantities.total`).
        let mut rt = world(Some(Wave::CURRENT));
        let rt_start = rt.clone();
        let ctrl = give(&mut rt, "radiocontrol");
        let cell = give(&mut rt, "light_minus_battery_cell");
        rt.set_initial_charge(cell, 10).unwrap();
        // Each running car holds a cell, and so does the control's signal.
        for _ in 0..2 {
            let spare = give(&mut rt, "light_minus_battery_cell");
            rt.set_initial_charge(spare, 10).unwrap();
        }
        let car_carried = give(&mut rt, "radio_car");
        let car_ground = give(&mut rt, "radio_car");
        let lantern_mod = give(&mut rt, "radio_mod");
        let lantern = give(&mut rt, "electric_lantern");
        rt.install_radio_mod(lantern_mod, lantern, RadioChannel::Green)
            .unwrap();
        rt.turn_on_rc_car(car_carried).unwrap();
        assert!(matches!(
            rt.drop_item(car_ground, 1, EAST),
            Outcome::Dropped(_)
        ));
        rt.turn_on_rc_car(car_ground).unwrap();
        rt.emit_radio_signal(ctrl, RadioChannel::Green).unwrap();
        assert_eq!(
            rt.item_id(rt.instance(lantern).unwrap().kind),
            "electric_lantern_on"
        );
        let rt_saved = rt.snapshot().unwrap();
        let mut rt_restored = rt_start;
        rt_restored
            .restore_snapshot(&rt_saved, |_| unreachable!())
            .unwrap();
        assert_eq!(
            rt_restored.item_id(rt_restored.instance(car_carried).unwrap().kind),
            "radio_car_on"
        );
        assert_eq!(
            rt_restored.item_id(rt_restored.instance(car_ground).unwrap().kind),
            "radio_car_on"
        );
        assert_eq!(
            rt_restored.item_id(rt_restored.instance(lantern).unwrap().kind),
            "electric_lantern_on"
        );

        // Unmodded item state omits `radio_channel`.
        let empty = serde_json::to_value(crate::character::NativeItemState::default()).unwrap();
        assert!(empty.get("radio_channel").is_none());

        // Older wave rejects operations, update_item_state, and snapshots with radio_channel.
        let mut old = world(Wave::of_release("0.209.0"));
        let old_car = give(&mut old, "radio_car");
        let old_mod = give(&mut old, "radio_mod");
        let old_bomb = give(&mut old, "grenade");
        let old_ctrl = give(&mut old, "radiocontrol");
        assert!(old
            .install_radio_mod(old_mod, old_bomb, RadioChannel::Red)
            .is_err());
        assert!(old
            .update_item_state(old_bomb, |s| s.radio_channel = Some(RadioChannel::Red))
            .is_err());
        assert!(old.emit_radio_signal(old_ctrl, RadioChannel::Red).is_err());
        assert!(old.load_rc_car(old_car, old_bomb).is_err());
        assert!(old.turn_on_rc_car(old_car).is_err());
        assert!(old.drive_rc_car(old_car, Direction::East).is_err());

        let mut old_restore = world(Wave::of_release("0.209.0"));
        let err = old_restore.restore_snapshot(&decoded, |_| unreachable!());
        assert!(err.is_err());
    }

    /// What: `load_rc_car` rejects lit explosives, running tools, out-of-reach
    /// payloads, items exceeding carry room on a carried car, and nesting past
    /// `MAX_LEVEL`, while accepting a normal carried radio-modded grenade.
    /// Why: nesting invalid payloads produces saves that `items/snapshot.rs`
    /// refuses to reload.
    /// How: attempt each forbidden load on a current-wave world and verify
    /// every rejected call leaves the car empty.
    #[test]
    fn rc_car_load_rejects_lit_running_deep_and_out_of_reach_items() {
        let mut w = world(Some(Wave::CURRENT));
        let car = give(&mut w, "radio_car");
        let lit = give(&mut w, "grenade");
        let mod_a = give(&mut w, "radio_mod");
        w.install_radio_mod(mod_a, lit, RadioChannel::Red).unwrap();
        w.update_item_state(lit, |s| s.fuse = Some(5)).unwrap();
        assert!(w.load_rc_car(car, lit).is_err());
        assert!(w.rc_car_payload(car).is_empty());

        let running = give(&mut w, "flashlight");
        let batt = give(&mut w, "light_minus_battery_cell");
        w.set_initial_charge(batt, 10).unwrap();
        w.update_item_state(running, |s| s.radio_channel = Some(RadioChannel::Green))
            .unwrap();
        w.switch_tool(running, true, Some(batt), None).unwrap();
        assert!(w.load_rc_car(car, running).is_err());
        assert!(w.rc_car_payload(car).is_empty());

        let far = w.place_single_by_id(FAR, "grenade").unwrap();
        w.update_item_state(far, |s| s.radio_channel = Some(RadioChannel::Blue))
            .unwrap();
        assert!(w.load_rc_car(car, far).is_err());
        assert!(w.rc_car_payload(car).is_empty());

        let deep_parent = give(&mut w, "grenade");
        w.update_item_state(deep_parent, |s| s.radio_channel = Some(RadioChannel::Red))
            .unwrap();
        let mut chain = deep_parent;
        for _ in 0..crate::world::items::nesting::MAX_LEVEL {
            let child = give(&mut w, "rock");
            w.items.isolate(child);
            let batch = w.items.batches.remove(&child).unwrap();
            w.items.nested.insert(chain, child, batch);
            chain = child;
        }
        assert!(w.load_rc_car(car, deep_parent).is_err());
        assert!(w.rc_car_payload(car).is_empty());

        // A ground payload exceeding the survivor's carry room cannot be loaded
        // onto a carried RC car.
        let mut tight = world(Some(Wave::CURRENT));
        let tight_car = give(&mut tight, "radio_car");
        let heavy = tight.place_single_by_id(EAST, "grenade").unwrap();
        tight
            .update_item_state(heavy, |s| s.radio_channel = Some(RadioChannel::Red))
            .unwrap();
        // Fill the survivor's carry space so a ground payload does not fit.
        let load = tight.load();
        assert!(load.storage_ml > 0 || !load.can_store(u64::MAX, u64::MAX, false));
        let mut anvil_count = 0;
        let heavy_kind = tight.instance(heavy).unwrap().kind;
        while tight.can_store(heavy_kind, 1, false) && anvil_count < 64 {
            give(&mut tight, "anvil");
            anvil_count += 1;
        }
        assert!(tight.load_rc_car(tight_car, heavy).is_err());
        assert!(tight.rc_car_payload(tight_car).is_empty());

        // unload_rc_car refuses non-RC containers and out-of-reach ground cars.
        let bag = give(&mut w, "backpack");
        let rock = give(&mut w, "rock");
        w.items.isolate(rock);
        let rock_batch = w.items.batches.remove(&rock).unwrap();
        w.items.nested.insert(bag, rock, rock_batch);
        assert!(w.unload_rc_car(bag, rock).is_err());

        // Normal carried radio-modded grenade loads, round-trips, and unloads;
        // once placed far away, unload_rc_car refuses until back in reach.
        let start = world(Some(Wave::CURRENT));
        let mut ok_world = start.clone();
        let ok_car = give(&mut ok_world, "radio_car");
        let ok_bomb = give(&mut ok_world, "grenade");
        let ok_mod = give(&mut ok_world, "radio_mod");
        ok_world
            .install_radio_mod(ok_mod, ok_bomb, RadioChannel::Blue)
            .unwrap();
        ok_world.load_rc_car(ok_car, ok_bomb).unwrap();
        assert_eq!(ok_world.rc_car_payload(ok_car), vec![ok_bomb]);
        let saved = ok_world.snapshot().unwrap();
        let mut restored = start;
        restored
            .restore_snapshot(&saved, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.rc_car_payload(ok_car), vec![ok_bomb]);
        assert!(matches!(
            restored.drop_item(ok_car, 1, EAST),
            Outcome::Dropped(_)
        ));
        // Place car beyond reach.
        let batch = restored.items.isolate(ok_car);
        let (kind, count) = (batch.kind, batch.count);
        batch.position = Some(FAR);
        restored.items.remove_ground(EAST, kind, count.into());
        restored.items.add_ground(FAR, kind, count.into());
        assert!(restored.unload_rc_car(ok_car, ok_bomb).is_err());
        // Move back in reach and unload cleanly.
        let batch = restored.items.isolate(ok_car);
        batch.position = Some(EAST);
        restored.items.remove_ground(FAR, kind, count.into());
        restored.items.add_ground(EAST, kind, count.into());
        restored.unload_rc_car(ok_car, ok_bomb).unwrap();
        assert!(restored.rc_car_payload(ok_car).is_empty());
    }
}
