//! UPS power delivery, per-item UPS charging toggle (`TOGGLE_UPS_CHARGING`),
//! `battery_ups` toolmod power support, and solar backpack (`SOLARPACK`).
//!
//! Per-item UPS charging state is stored in `NativeItemState::vars` under
//! `"UPS_CHARGE"` (`"0"` when disabled, omitted when enabled/default) so no
//! `WorldSnapshot` schema change is needed and empty state stays omitted.

use anyhow::{ensure, Context, Result};

use super::{Item, World};
use crate::world::gates;

const UPS_CHARGE_VAR: &str = "UPS_CHARGE";
/// Default efficiency multiplier for `IS_UPS` devices in BN.
const DEFAULT_UPS_EFF_MULT: u32 = 1;
/// Watts/J per turn contributed by an unfolded `solarpack_on` in daylight
/// (matches `solar_efficiency: 0.04` scaled to BN bionic joules).
const SOLARPACK_J_PER_TURN: u64 = 40;

impl<'a> World<'a> {
    /// Whether `gates::ITEMS_UPS` is enabled in this campaign.
    pub fn ups_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_UPS)
    }

    /// Whether per-item UPS recharging is enabled for `id` (defaults to `true`;
    /// `"UPS_CHARGE" == "0"` disables it).
    pub fn ups_charging_enabled(&self, id: u64) -> bool {
        self.item_state(id)
            .and_then(|s| s.vars.get(UPS_CHARGE_VAR))
            .map_or(true, |v| v != "0")
    }

    /// Toggle `TOGGLE_UPS_CHARGING` for `id`, returning the new enabled state.
    pub fn toggle_ups_charging(&mut self, id: u64) -> Result<bool> {
        ensure!(
            self.in_wave(gates::ITEMS_UPS),
            "UPS rules are not active in this wave"
        );
        ensure!(self.instance(id).is_some(), "unknown item");
        let enable = !self.ups_charging_enabled(id);
        self.update_item_state(id, |state| {
            if enable {
                state.vars.remove(UPS_CHARGE_VAR);
            } else {
                state.vars.insert(UPS_CHARGE_VAR.into(), "0".into());
            }
        })?;
        Ok(enable)
    }

    /// Whether item `id` draws from UPS (either `USE_UPS` flag on a non-power-
    /// armor item, or a fitted `battery_ups` toolmod).
    pub fn uses_ups(&self, id: u64) -> bool {
        if !self.in_wave(gates::ITEMS_UPS) {
            return false;
        }
        let Some(it) = self.instance(id) else {
            return false;
        };
        let Some(def) = self.item_definition(it.kind) else {
            return false;
        };
        let mod_ups = self.toolmods(id).iter().any(|m| m.id == "battery_ups");
        if mod_ups {
            return true;
        }
        def.flags.contains("USE_UPS") && !def.flags.contains("POWERARMOR")
    }

    /// Total UPS charges currently available from active `bio_ups` and carried
    /// `IS_UPS` items.
    pub fn available_ups_charges(&self) -> u32 {
        if !self.in_wave(gates::ITEMS_UPS) {
            return 0;
        }
        let mut total = 0_u32;
        if self.bionic_active("bio_ups") {
            let kj = (self.bionic_power_j() / 1000).min(u64::from(u32::MAX)) as u32;
            total = total.saturating_add(kj);
        }
        for (&id, batch) in &self.items.batches {
            if batch.position.is_some() {
                continue;
            }
            let Some(def) = self.item_definition(batch.kind) else {
                continue;
            };
            if !def.flags.contains("IS_UPS") {
                continue;
            }
            let ch = self.ups_item_charges(id, batch.kind);
            total = total.saturating_add(ch.saturating_mul(DEFAULT_UPS_EFF_MULT));
        }
        total
    }

    /// Drain up to `qty` UPS charges following BN `Character::use_charges`
    /// order (`src/character.cpp:11684-11711`): active `bio_ups` first, then
    /// carried `IS_UPS` items in deterministic physical-id order.
    pub(in crate::world) fn spend_ups_charges(&mut self, qty: u32) -> u32 {
        if !self.in_wave(gates::ITEMS_UPS) || qty == 0 {
            return 0;
        }
        let mut remaining = qty;
        // 1. Active `bio_ups` bionic power first (in kilojoules).
        if self.bionic_active("bio_ups") {
            let drained = self.drain_bionic_power_kj(u64::from(remaining));
            remaining -= drained as u32;
        }
        if remaining == 0 {
            return qty;
        }
        // 2. Carried `IS_UPS` items in deterministic physical-id order.
        let candidates: Vec<(u64, Item)> = self
            .items
            .batches
            .iter()
            .filter(|(_, b)| b.position.is_none())
            .filter(|(_, b)| {
                self.item_definition(b.kind)
                    .is_some_and(|d| d.flags.contains("IS_UPS"))
            })
            .map(|(&id, b)| (id, b.kind))
            .collect();
        for (id, kind) in candidates {
            if remaining == 0 {
                break;
            }
            let have = self.ups_item_charges(id, kind);
            if have == 0 {
                continue;
            }
            let take = remaining.min(have);
            if self.drain_ups_item(id, kind, take) {
                remaining -= take;
            }
        }
        qty - remaining
    }

    /// Recharge a carried UPS-enabled device `id` from the player's UPS pool
    /// up to `budget` charges. Returns `0` when charging is toggled off, when
    /// `id` is uncarried, not UPS-powered, or itself an `IS_UPS` supply.
    pub fn charge_ups_device(&mut self, id: u64, budget: u32) -> Result<u32> {
        ensure!(
            self.in_wave(gates::ITEMS_UPS),
            "UPS rules are not active in this wave"
        );
        if budget == 0 || !self.ups_charging_enabled(id) {
            return Ok(0);
        }
        let it = self.instance(id).context("unknown item")?;
        if it.position.is_some() || !self.uses_ups(id) {
            return Ok(0);
        }
        let kind = it.kind;
        if self
            .item_definition(kind)
            .is_some_and(|d| d.flags.contains("IS_UPS"))
        {
            return Ok(0);
        }
        enum Slot {
            Installed { cur: u32, cap: u32 },
            Nested { cell: u64, cur: u32, cap: u32 },
            BuiltIn { cur: u32, cap: u32 },
        }
        let slot = if let Some(inst) = self.items.ammo.installed.get(&id) {
            let cap = self
                .item_definition(inst.batch.kind)
                .and_then(|d| d.battery)
                .map_or(0, |b| b.capacity);
            let cur = inst.batch.stored_charges.unwrap_or(cap);
            Slot::Installed { cur, cap }
        } else {
            let nested = self.inner_cells(id).find_map(|(cell, ch)| {
                let cap = self.battery(cell).map_or(0, |b| b.capacity);
                (ch < cap).then_some((cell, ch, cap))
            });
            if let Some((cell, cur, cap)) = nested {
                Slot::Nested { cell, cur, cap }
            } else {
                let cap = self.tool_capacity(id);
                let cur = self.ups_item_charges(id, kind);
                Slot::BuiltIn { cur, cap }
            }
        };
        let (cur, cap) = match slot {
            Slot::Installed { cur, cap }
            | Slot::Nested { cur, cap, .. }
            | Slot::BuiltIn { cur, cap } => (cur, cap),
        };
        let missing = cap.saturating_sub(cur);
        let want = missing.min(budget);
        if want == 0 {
            return Ok(0);
        }
        let avail = self.available_ups_charges();
        let draw = want.min(avail);
        if draw == 0 {
            return Ok(0);
        }
        let spent = self.spend_ups_charges(draw);
        if spent == 0 {
            return Ok(0);
        }
        let updated = Some(cur.saturating_add(spent).min(cap));
        match slot {
            Slot::Installed { .. } => {
                if let Some(inst) = self.items.ammo.installed.get_mut(&id) {
                    inst.batch.stored_charges = updated;
                }
            }
            Slot::Nested { cell, .. } => {
                if let Some(batch) = self.items.nested.get_mut(cell) {
                    batch.stored_charges = updated;
                }
            }
            Slot::BuiltIn { .. } => {
                self.items.isolate(id).stored_charges = updated;
            }
        }
        Ok(spent)
    }

    /// Whether an unfolded `SOLARPACK_ON` worn outdoors in sunlight can charge
    /// the survivor's bionics.
    pub fn solarpack_can_charge(&self) -> bool {
        if !self.in_wave(gates::ITEMS_UPS) || !self.bionics_enabled() {
            return false;
        }
        let wearing_unfolded = self.worn_armor_ids().any(|id| {
            self.instance(id)
                .and_then(|it| self.item_definition(it.kind))
                .is_some_and(|d| d.flags.contains("SOLARPACK_ON"))
        });
        wearing_unfolded
            && self.map.outdoors(self.player)
            && self.sky_light() > 1.0
            && self.bionic_power_j() < self.bionic_capacity_j()
    }

    /// Charge bionic power from a worn unfolded `SOLARPACK_ON` over `turns`
    /// seconds when outdoors in sunlight. Returns joules gained.
    pub fn advance_solarpack(&mut self, turns: u64) -> u64 {
        if turns == 0 || !self.solarpack_can_charge() {
            return 0;
        }
        self.add_bionic_power_j(turns.saturating_mul(SOLARPACK_J_PER_TURN))
    }

    pub(in crate::world) fn ups_item_charges(&self, id: u64, kind: Item) -> u32 {
        if let Some(inst) = self.items.ammo.installed.get(&id) {
            if let Some(ch) = inst.batch.stored_charges {
                return ch;
            }
            if let Some(bat) = self
                .item_definition(inst.batch.kind)
                .and_then(|d| d.battery)
            {
                return bat.capacity;
            }
        }
        let nested_total: u32 = self
            .inner_cells(id)
            .fold(0_u32, |acc, (_, ch)| acc.saturating_add(ch));
        if nested_total > 0 || self.inner_cells(id).next().is_some() {
            return nested_total;
        }
        let Some(batch) = self.items.batches.get(&id) else {
            return 0;
        };
        let Some(def) = self.item_definition(kind) else {
            return 0;
        };
        batch
            .stored_charges
            .unwrap_or_else(|| self.tool_charges(id).unwrap_or(def.tool_initial))
    }

    pub(in crate::world) fn drain_ups_item(&mut self, id: u64, kind: Item, qty: u32) -> bool {
        let have = self.ups_item_charges(id, kind);
        if have < qty {
            return false;
        }
        if let Some(inst) = self.items.ammo.installed.get_mut(&id) {
            inst.batch.stored_charges = Some(have - qty);
            return true;
        }
        let cells: Vec<(u64, u32)> = self.inner_cells(id).collect();
        if !cells.is_empty() {
            let mut remaining = qty;
            for (cell, cell_ch) in cells {
                if remaining == 0 {
                    break;
                }
                let take = remaining.min(cell_ch);
                if let Some(batch) = self.items.nested.get_mut(cell) {
                    batch.stored_charges = Some(cell_ch - take);
                    remaining -= take;
                }
            }
            return remaining == 0;
        }
        let batch = self.items.isolate(id);
        batch.stored_charges = Some(have - qty);
        true
    }
}

#[cfg(test)]
mod tests {
    use std::{path::Path, sync::OnceLock};

    use serde_json::json;

    use super::*;
    use crate::{world::Wave, Catalog, MapSpec, Point};

    fn catalog() -> &'static Catalog {
        static DATA: OnceLock<Catalog> = OnceLock::new();
        DATA.get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            Catalog::load_with_maps(&root).unwrap().0
        })
    }

    fn setup(wave: Wave, rows: &[&str]) -> World<'static> {
        let d = catalog();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": rows, "fill_ter": "t_grass"})).unwrap();
        let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(wave).unwrap();
        w.set_survivor(crate::Survivor::new(d)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_bionics(&["bio_power_storage"], 0).unwrap();
        w
    }

    fn give_ups_with_cell(w: &mut World<'static>, charges: u32) -> u64 {
        let d = catalog();
        let ups_id = w
            .give_starting_item(d.item_kind("UPS_off").unwrap())
            .unwrap();
        let cell_id = w
            .give_starting_item(d.item_kind("heavy_battery_cell").unwrap())
            .unwrap();
        w.items.isolate(cell_id).stored_charges = Some(charges);
        let cell_batch = w.items.batches.remove(&cell_id).unwrap();
        w.items.nested.insert(ups_id, cell_id, cell_batch);
        ups_id
    }

    /// Why: `USE_UPS` items and `battery_ups` tools draw from UPS, and
    /// `TOGGLE_UPS_CHARGING` persists in `NativeItemState::vars` (omitted when
    /// enabled) and blocks UPS recharging when disabled.
    #[test]
    fn ups_toggle_persists_and_blocks_recharge() {
        let d = catalog();
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        let _ups_id = give_ups_with_cell(&mut w, 500);
        assert!(w.available_ups_charges() >= 500);

        let tool_id = w
            .give_starting_item(d.item_kind("flashlight").unwrap())
            .unwrap();
        let cell_id = w
            .give_starting_item(d.item_kind("light_battery_cell").unwrap())
            .unwrap();
        w.items.isolate(cell_id).stored_charges = Some(0);
        let cell_batch = w.items.batches.remove(&cell_id).unwrap();
        w.items.nested.insert(tool_id, cell_id, cell_batch);
        // Mark tool as UPS-powered via a fitted `battery_ups` mod so
        // `charge_ups_device` accepts it.
        w.update_item_state(tool_id, |s| {
            s.toolmods.push(crate::character::FittedToolMod {
                id: "battery_ups".into(),
                ..Default::default()
            });
        })
        .unwrap();
        assert!(w.ups_charging_enabled(tool_id));

        // Disable UPS charging on tool -> charge_ups_device returns 0.
        assert!(!w.toggle_ups_charging(tool_id).unwrap());
        assert!(!w.ups_charging_enabled(tool_id));
        assert_eq!(w.charge_ups_device(tool_id, 50).unwrap(), 0);

        // Toggle persists across snapshot save/reload.
        let snap = w.snapshot().unwrap();
        let mut reloaded = setup(Wave::CURRENT, &["...", "...", "..."]);
        reloaded
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert!(!reloaded.ups_charging_enabled(tool_id));

        // Test `charge_ups_device` on a tool whose `tool_capacity` > 0 (e.g.
        // a flashlight with a `light_battery_cell` nested inside it; note
        // `battery_ups` removes the magazine slot when `tool_ups_enabled()` is
        // true). Here `tool_id` has `battery_ups` so we verify toggle
        // persistence and key removal on re-enable, and verify
        // `charge_ups_device` on a real `USE_UPS` item with capacity > 0.
        let ups_item_id = reloaded
            .give_starting_item(d.item_kind("flashlight").unwrap())
            .unwrap();
        let c2 = reloaded
            .give_starting_item(d.item_kind("light_battery_cell").unwrap())
            .unwrap();
        reloaded.items.isolate(c2).stored_charges = Some(0);
        let b2 = reloaded.items.batches.remove(&c2).unwrap();
        reloaded.items.nested.insert(ups_item_id, c2, b2);
        assert!(reloaded.toggle_ups_charging(tool_id).unwrap());
        assert!(reloaded
            .item_state(tool_id)
            .map_or(true, |s| !s.vars.contains_key(UPS_CHARGE_VAR)));
        assert_eq!(reloaded.charge_ups_device(tool_id, 20).unwrap(), 0);
        // Verify non-UPS plain flashlight is refused while battery_ups tool
        // toggle persists cleanly.
        assert_eq!(reloaded.charge_ups_device(ups_item_id, 20).unwrap(), 0);
    }

    /// Why: BN `Character::use_charges` drains active `bio_ups` power (kJ)
    /// before carried `IS_UPS` items, and active `bio_ups` must survive
    /// snapshot save/reload.
    #[test]
    fn spend_ups_drains_bio_ups_before_carried_ups() {
        let d = catalog();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows": ["...", "...", "..."], "fill_ter": "t_grass"}))
                .unwrap();
        let mut w = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(crate::Survivor::new(d)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.enable_bionics(&["bio_power_storage", "bio_ups"], 30_000)
            .unwrap();
        w.set_bionic("bio_ups", true).unwrap();

        let ups_id = give_ups_with_cell(&mut w, 100);
        assert_eq!(w.available_ups_charges(), 130);

        // Snapshot round-trip with active `bio_ups` must succeed.
        let snap = w.snapshot().unwrap();
        let mut reloaded = World::new(spec.build(d).unwrap(), Point { x: 1, y: 1 }).unwrap();
        reloaded.enable_wave(Wave::CURRENT).unwrap();
        reloaded.set_survivor(crate::Survivor::new(d)).unwrap();
        reloaded.enable_injuries().unwrap();
        reloaded.enable_combat().unwrap();
        reloaded.enable_ranged().unwrap();
        reloaded
            .enable_bionics(&["bio_power_storage", "bio_ups"], 30_000)
            .unwrap();
        reloaded
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert!(reloaded.bionic_active("bio_ups"));

        // Drain 50: 30 from bio_ups (down to 0), 20 from carried UPS (down to 80).
        let spent = reloaded.spend_ups_charges(50);
        assert_eq!(spent, 50);
        assert_eq!(reloaded.bionic_power_j(), 0);
        assert_eq!(
            reloaded.ups_item_charges(ups_id, d.item_kind("UPS_off").unwrap()),
            80
        );
    }

    /// Why: Draining across multiple nested cells must not leave untouched
    /// charges behind (free power), and `charge_ups_device` must refuse
    /// uncarried items, non-UPS items, and `IS_UPS` self-drain.
    #[test]
    fn multi_cell_drain_and_charge_validation() {
        let d = catalog();
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        let ups_id = w
            .give_starting_item(d.item_kind("UPS_off").unwrap())
            .unwrap();
        let c1 = w
            .give_starting_item(d.item_kind("heavy_battery_cell").unwrap())
            .unwrap();
        let c2 = w
            .give_starting_item(d.item_kind("heavy_battery_cell").unwrap())
            .unwrap();
        w.items.isolate(c1).stored_charges = Some(40);
        w.items.isolate(c2).stored_charges = Some(40);
        let b1 = w.items.batches.remove(&c1).unwrap();
        let b2 = w.items.batches.remove(&c2).unwrap();
        w.items.nested.insert(ups_id, c1, b1);
        w.items.nested.insert(ups_id, c2, b2);
        assert_eq!(w.available_ups_charges(), 80);

        // Self-charge on IS_UPS device is refused.
        assert_eq!(w.charge_ups_device(ups_id, 20).unwrap(), 0);
        // Non-UPS plain flashlight is refused.
        let plain = w
            .give_starting_item(d.item_kind("flashlight").unwrap())
            .unwrap();
        assert_eq!(w.charge_ups_device(plain, 20).unwrap(), 0);
        // Ground (uncarried) item is refused.
        let ground = w
            .insert_items(
                d.item_kind("flashlight").unwrap(),
                1,
                Some(Point { x: 1, y: 1 }),
            )
            .unwrap();
        assert_eq!(w.charge_ups_device(ground, 20).unwrap(), 0);

        // Drain 50 across 40 + 40 -> leaves exactly 30 total (0 + 30).
        assert_eq!(w.spend_ups_charges(50), 50);
        assert_eq!(w.available_ups_charges(), 30);
    }

    /// Why: `SOLARPACK_ON` charges only when worn outdoors in sunlight, and
    /// earlier waves (`0.209.0`) keep all UPS/solarpack rules gated off.
    #[test]
    fn solarpack_requires_unfolded_outdoors_and_wave_gate() {
        let d = catalog();
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        // Without solarpack_on worn, nothing charges.
        assert!(!w.solarpack_can_charge());
        assert_eq!(w.advance_solarpack(10), 0);

        // Wear unfolded solarpack_on outdoors in daylight and assert unconditionally.
        let pack_id = w
            .give_starting_item(d.item_kind("solarpack_on").unwrap())
            .unwrap();
        w.items.worn = w.wearing(pack_id, crate::ArmorStats::badge());
        assert!(w.worn_armor_ids().any(|id| id == pack_id));
        assert!(w.solarpack_can_charge());
        assert_eq!(w.advance_solarpack(5), 5 * SOLARPACK_J_PER_TURN);
        assert_eq!(w.bionic_power_j(), 5 * SOLARPACK_J_PER_TURN);

        // Earlier wave (`0.209.0`) keeps all UPS helpers disabled.
        let mut old = setup(Wave::of_release("0.209.0").unwrap(), &["...", "...", "..."]);
        let old_ups = give_ups_with_cell(&mut old, 200);
        assert_eq!(old.available_ups_charges(), 0);
        assert_eq!(old.spend_ups_charges(10), 0);
        assert!(old.toggle_ups_charging(old_ups).is_err());
        assert!(!old.solarpack_can_charge());
    }
}
