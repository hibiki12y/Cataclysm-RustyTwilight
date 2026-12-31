//! UPS power delivery, per-item UPS charging toggle (`TOGGLE_UPS_CHARGING`),
//! `battery_ups` toolmod power support, and solar backpack (`SOLARPACK`).
//!
//! Per-item UPS charging state is stored in `NativeItemState::vars` under
//! `"UPS_CHARGE"` (`"1"` when the player turned it on, omitted when off) so no
//! `WorldSnapshot` schema change is needed and empty state stays omitted.

use anyhow::{ensure, Result};

use super::{Item, World};
use crate::{character::NativeItemState, world::gates};

const UPS_CHARGE_VAR: &str = "UPS_CHARGE";
/// Watts/J per turn contributed by an unfolded `solarpack_on` in daylight
/// (matches `solar_efficiency: 0.04` scaled to BN bionic joules).
const SOLARPACK_J_PER_TURN: u64 = 40;

/// Whether the player's toggle or a fitted `battery_ups` connects this item.
pub(super) fn state_draws(state: &NativeItemState) -> bool {
    state.vars.get(UPS_CHARGE_VAR).is_some_and(|v| v == "1")
        || state.toolmods.iter().any(|m| m.id == "battery_ups")
}

impl<'a> World<'a> {
    /// Whether `gates::ITEMS_UPS` is enabled in this campaign.
    pub fn ups_enabled(&self) -> bool {
        self.in_wave(gates::ITEMS_UPS)
    }

    /// Whether the player told this item to recharge from a UPS. BN
    /// `toggle_ups_charging` puts `USE_UPS` on the item, so it starts off.
    pub fn ups_charging_enabled(&self, id: u64) -> bool {
        self.item_state(id)
            .and_then(|s| s.vars.get(UPS_CHARGE_VAR))
            .is_some_and(|v| v == "1")
    }

    /// Toggle `TOGGLE_UPS_CHARGING` for `id`, returning the new enabled state.
    pub(in crate::world) fn toggle_ups_charging(&mut self, id: u64) -> Result<bool> {
        ensure!(
            self.in_wave(gates::ITEMS_UPS),
            "UPS rules are not active in this wave"
        );
        ensure!(self.instance(id).is_some(), "unknown item");
        let enable = !self.ups_charging_enabled(id);
        self.update_item_state(id, |state| {
            if enable {
                state.vars.insert(UPS_CHARGE_VAR.into(), "1".into());
            } else {
                state.vars.remove(UPS_CHARGE_VAR);
            }
        })?;
        Ok(enable)
    }

    /// Whether item `id` draws from UPS: the `USE_UPS` flag, a fitted
    /// `battery_ups` toolmod, or the player's toggle.
    pub fn uses_ups(&self, id: u64) -> bool {
        if !self.in_wave(gates::ITEMS_UPS) {
            return false;
        }
        let Some(it) = self.instance(id) else {
            return false;
        };
        self.item_state(id).is_some_and(state_draws) || self.kind_draws_ups(it.kind)
    }

    fn kind_draws_ups(&self, kind: Item) -> bool {
        self.item_definition(kind)
            .is_some_and(|d| d.flags.contains("USE_UPS"))
    }

    /// Each carried UPS with its own charges and the power of one of them.
    fn ups_supplies(&self) -> Vec<(u64, Item, u32, u32)> {
        let data = self.map.catalog();
        self.items
            .carried_of(|kind| {
                self.item_definition(kind)
                    .is_some_and(|d| d.flags.contains("IS_UPS"))
            })
            .map(|(id, batch)| {
                let charges = self.ups_item_charges(id, batch.kind);
                (id, batch.kind, charges, data.ups_efficiency(batch.kind))
            })
            .collect()
    }

    /// BN `charges_of("UPS")`: an active `bio_ups` and the carried `IS_UPS`
    /// items, each charge worth its `ups_eff_mult`.
    pub(in crate::world) fn ups_power(&self) -> u32 {
        let bionic = if self.bionic_active("bio_ups") {
            u32::try_from(self.bionic_power_j() / 1000).unwrap_or(u32::MAX)
        } else {
            0
        };
        self.ups_supplies()
            .into_iter()
            .fold(bionic, |total, (_, _, charges, each)| {
                total.saturating_add(charges.saturating_mul(each))
            })
    }

    /// Total UPS charges currently available.
    pub fn available_ups_charges(&self) -> u32 {
        if self.in_wave(gates::ITEMS_UPS) {
            self.ups_power()
        } else {
            0
        }
    }

    pub(in crate::world) fn spend_ups_charges(&mut self, qty: u32) -> u32 {
        if !self.in_wave(gates::ITEMS_UPS) {
            return 0;
        }
        self.draw_ups_power(qty)
    }

    /// Drain up to `qty` power in BN `Character::use_charges` order: `bio_ups`
    /// first, then the carried UPS items by physical id.
    pub(in crate::world) fn draw_ups_power(&mut self, qty: u32) -> u32 {
        let mut left = qty;
        if left > 0 && self.bionic_active("bio_ups") {
            let paid = self.drain_bionic_power_kj(u64::from(left));
            left = left.saturating_sub(u32::try_from(paid).unwrap_or(left));
        }
        for (id, kind, charges, each) in self.ups_supplies() {
            if left == 0 {
                break;
            }
            let used = left.min(charges.saturating_mul(each));
            if used == 0 {
                continue;
            }
            // BN item::use_ups_charges rounds a part of a charge by chance.
            let mut taken = used / each;
            let rest = used % each;
            if rest > 0 {
                taken += self.ranged.as_mut().map_or(1, |ranged| {
                    u32::from(ranged.rolls.below(u64::from(each)) < u64::from(rest))
                });
            }
            if taken == 0 || self.drain_ups_item(id, kind, taken.min(charges)) {
                left -= used;
            }
        }
        qty - left
    }

    /// BN `Character::process_items`: each turn the carried UPS refill the
    /// items that draw from them, the wielded one first and the worn ones last.
    pub(in crate::world) fn recharge_from_ups(&mut self, turns: u64) {
        if !self.in_wave(gates::ITEMS_UPS) || turns == 0 {
            return;
        }
        let turns = u32::try_from(turns).unwrap_or(u32::MAX);
        let mut targets = self.items.carried.of(|kind| self.kind_draws_ups(kind));
        let connected = self.items.native.ids_on_ups();
        targets.extend(connected.filter(|&id| self.items.carried.has(id)));
        if targets.is_empty() {
            return;
        }
        let weapon = self.weapon_instance();
        let worn: std::collections::BTreeSet<u64> = self.worn_armor_ids().collect();
        targets.sort_by_key(|&id| (Some(id) != weapon, worn.contains(&id), id));
        targets.dedup();
        let data = self.map.catalog();
        let mut budget =
            self.ups_supplies()
                .into_iter()
                .fold(0_u32, |total, (_, kind, charges, each)| {
                    let rate = data.ups_recharge_rate(kind).saturating_mul(turns);
                    total.saturating_add(charges.saturating_mul(each).min(rate))
                });
        if self.bionic_active("bio_ups") {
            let kj = u32::try_from(self.bionic_power_j() / 1000).unwrap_or(u32::MAX);
            budget = budget.saturating_add(kj.min(turns.saturating_mul(10)));
        }
        for id in targets {
            if budget == 0 {
                break;
            }
            budget = budget.saturating_sub(self.charge_ups_device(id, budget));
        }
    }

    /// Put up to `budget` power into one item that draws from UPS and return
    /// the amount. A UPS does not charge a UPS. A cell must be rechargeable.
    fn charge_ups_device(&mut self, id: u64, budget: u32) -> u32 {
        let Some(it) = self.instance(id) else {
            return 0;
        };
        let kind = it.kind;
        if self
            .item_definition(kind)
            .is_some_and(|d| d.flags.contains("IS_UPS"))
        {
            return 0;
        }
        enum Slot {
            Installed,
            Nested(u64),
            BuiltIn,
        }
        let rechargeable = |kind: Item| {
            self.item_definition(kind)
                .is_some_and(|d| d.flags.contains("RECHARGE"))
        };
        let (slot, cur, cap) = if let Some(inst) = self.items.ammo.installed.get(&id) {
            if !rechargeable(inst.batch.kind) {
                return 0;
            }
            let cap = self
                .item_definition(inst.batch.kind)
                .and_then(|d| d.battery)
                .map_or(0, |b| b.capacity);
            (
                Slot::Installed,
                inst.batch.stored_charges.unwrap_or(cap),
                cap,
            )
        } else if self.inner_cells(id).next().is_some() {
            let found = self.inner_cells(id).find_map(|(cell, charges)| {
                let cap = self.battery(cell).map_or(0, |b| b.capacity);
                let fits = self
                    .items
                    .nested
                    .get(cell)
                    .is_some_and(|b| rechargeable(b.kind));
                (fits && charges < cap).then_some((cell, charges, cap))
            });
            let Some((cell, charges, cap)) = found else {
                return 0;
            };
            (Slot::Nested(cell), charges, cap)
        } else {
            let cap = self.tool_capacity(id);
            (Slot::BuiltIn, self.ups_item_charges(id, kind), cap)
        };
        let want = cap.saturating_sub(cur).min(budget);
        if want == 0 {
            return 0;
        }
        let spent = self.draw_ups_power(want);
        if spent == 0 {
            return 0;
        }
        let updated = Some(cur.saturating_add(spent).min(cap));
        match slot {
            Slot::Installed => {
                if let Some(inst) = self.items.ammo.installed.get_mut(&id) {
                    inst.batch.stored_charges = updated;
                }
            }
            Slot::Nested(cell) => {
                if let Some(batch) = self.items.nested.get_mut(cell) {
                    batch.stored_charges = updated;
                }
            }
            Slot::BuiltIn => {
                self.items.isolate(id).stored_charges = updated;
            }
        }
        spent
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
    use crate::{world::Wave, Action, Catalog, MapSpec, Point};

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
        let cell_batch = w.items.remove_batch(cell_id).unwrap();
        w.items.nested.insert(ups_id, cell_id, cell_batch);
        ups_id
    }

    /// Choose "Toggle UPS charging" in the use menu of the item.
    fn toggle(w: &mut World<'static>, item: u64) {
        let slot = w
            .item_uses()
            .iter()
            .find(|u| u.item == item && u.action.action == "TOGGLE_UPS_CHARGING")
            .expect("toggle row")
            .slot;
        w.use_item(item, slot).unwrap();
    }

    fn held(w: &World<'static>, item: u64) -> u32 {
        let kind = w.items.batch(item).unwrap().1.kind;
        w.ups_item_charges(item, kind)
    }

    fn give_phone(w: &mut World<'static>) -> u64 {
        let id = w
            .give_starting_item(catalog().item_kind("smart_phone").unwrap())
            .unwrap();
        w.items.isolate(id).stored_charges = Some(100);
        id
    }

    /// What: after the use-menu toggle a phone takes 5 charges a turn from the
    /// UPS, also after a save. Why: BN `toggle_ups_charging` and
    /// `process_items`; it is off at first. How: wait turns and count both.
    #[test]
    fn a_toggled_device_recharges_from_the_ups_each_turn() {
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        let ups = give_ups_with_cell(&mut w, 500);
        let phone = give_phone(&mut w);
        w.apply(Action::Wait);
        assert_eq!((held(&w, phone), held(&w, ups)), (100, 500));
        toggle(&mut w, phone);
        w.apply(Action::Wait);
        assert_eq!((held(&w, phone), held(&w, ups)), (105, 495));

        let saved = w.snapshot().unwrap();
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        w.restore_snapshot(&saved, |_| unreachable!()).unwrap();
        w.apply(Action::Wait);
        assert_eq!((held(&w, phone), held(&w, ups)), (110, 490));
        toggle(&mut w, phone);
        w.apply(Action::Wait);
        assert_eq!((held(&w, phone), held(&w, ups)), (110, 490));
    }

    /// What: an advanced UPS gives two charges of power for one and recharges
    /// 10 a turn. Why: BN `ups_eff_mult` and `ups_recharge_rate`. How: 50
    /// charges count as 100 and one turn costs 5 of them.
    #[test]
    fn an_advanced_ups_counts_double_and_charges_faster() {
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        let ups = w
            .give_starting_item(catalog().item_kind("adv_UPS_off").unwrap())
            .unwrap();
        w.items.isolate(ups).stored_charges = Some(50);
        assert_eq!(w.available_ups_charges(), 100);
        let phone = give_phone(&mut w);
        toggle(&mut w, phone);
        w.apply(Action::Wait);
        assert_eq!((held(&w, phone), held(&w, ups)), (110, 45));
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

    /// Why: draining across several cells must not leave charges behind, and
    /// a UPS does not charge itself.
    #[test]
    fn a_drain_empties_one_cell_after_the_other() {
        let d = catalog();
        let mut w = setup(Wave::CURRENT, &["...", "...", "..."]);
        let ups_id = give_ups_with_cell(&mut w, 40);
        let second = w
            .give_starting_item(d.item_kind("heavy_battery_cell").unwrap())
            .unwrap();
        w.items.isolate(second).stored_charges = Some(40);
        let batch = w.items.remove_batch(second).unwrap();
        w.items.nested.insert(ups_id, second, batch);
        toggle_free(&mut w, ups_id);
        w.apply(Action::Wait);
        assert_eq!(w.available_ups_charges(), 80);
        assert_eq!(w.spend_ups_charges(50), 50);
        assert_eq!(w.available_ups_charges(), 30);
    }

    fn toggle_free(w: &mut World<'static>, id: u64) {
        assert!(w.toggle_ups_charging(id).unwrap());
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

    /// What: the kept list of connected items is that of a full search.
    /// Why: each turn recharges only the listed ones, so a missing one would
    /// stay empty for ever.
    /// How: connect one lamp by the toggle and one tool by its mod, then undo
    /// both, and compare after each step.
    #[test]
    fn connected_items_are_known_without_a_search() {
        let mut w = setup(Wave::CURRENT, &["....."; 3]);
        let kind = catalog().item_kind("flashlight").unwrap();
        let [a, b] = [(); 2].map(|()| w.give_starting_item(kind).unwrap());
        let check = |w: &World<'_>, expected: &[u64]| {
            let search: Vec<u64> = [a, b].into_iter().filter(|&id| w.uses_ups(id)).collect();
            assert_eq!(search, expected);
            assert!(w.items.native.ids_on_ups().eq(search));
        };
        let set_mod = |w: &mut World<'_>, fitted: bool| {
            let part = json!({"id": "battery_ups"});
            w.update_item_state(b, |state| {
                state.toolmods = fitted
                    .then(|| serde_json::from_value(part).unwrap())
                    .into_iter()
                    .collect();
            })
            .unwrap();
        };
        check(&w, &[]);
        assert!(w.toggle_ups_charging(a).unwrap());
        check(&w, &[a]);
        set_mod(&mut w, true);
        check(&w, &[a, b]);
        assert!(!w.toggle_ups_charging(a).unwrap());
        check(&w, &[b]);
        set_mod(&mut w, false);
        check(&w, &[]);
    }
}
