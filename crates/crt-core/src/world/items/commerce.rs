//! Mission hand-ins and barter operate on real carried or adjacent objects.
//! Reports can consume a wielded objective. Worn or loaded items stay put.
use std::cmp::Reverse;

use super::{nesting::is_bucket, Batch, Item, ItemDrop, World};
use crate::{gates, Freshness};
use anyhow::{ensure, Context, Result};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transfer {
    Sale,
    Report,
    Scenario,
    /// A trade of the barter rules, which can also take the weapon in hand.
    Barter,
}

impl World<'_> {
    pub(in crate::world) fn trade_base(&self, name: &str) -> Option<u32> {
        let def = self.map.catalog().item_definition(name)?;
        let price = u32::try_from(def.price_postapoc.unwrap_or(def.price)).ok()?;
        (price > 0
            && !def.liquid
            && !def.flags.contains("NO_DROP")
            && !def.flags.contains("TRADER_AVOID"))
        .then_some(price)
    }

    /// Whether a report counts what is inside other items, as BN's
    /// crafting inventory does.
    fn counts_every_level(&self, purpose: Transfer) -> bool {
        purpose == Transfer::Report && self.in_wave(gates::ITEMS_NESTED_STORAGE_MOVES)
    }

    /// A container with something in it does not leave as it is. A report
    /// takes one with solids and gives them back; a liquid stays refused.
    fn transferable(&self, id: u64, purpose: Transfer) -> bool {
        let filled = if self.counts_every_level(purpose) {
            self.contents(id).is_some()
        } else {
            self.holds_items(id)
        };
        !filled && self.fit_for_transfer(id, purpose)
    }

    /// Everything that a transfer asks of an item except that it is empty.
    fn fit_for_transfer(&self, id: u64, purpose: Transfer) -> bool {
        self.instance(id).is_some_and(|it| {
            // BN includes the primary weapon in a quest's crafting inventory.
            // With no pockets, picking up a trade writ puts it in the hand.
            let in_hand = (purpose == Transfer::Barter
                || purpose == Transfer::Report
                    && (self.mission_chains_enabled() || self.in_wave(gates::ITEMS_REPORT_HELD)))
                && self.weapon_instance() == Some(id)
                && !self
                    .item_definition(it.kind)
                    .is_some_and(|d| d.flags.contains("NO_UNWIELD"));
            (!it.equipped || in_hand)
                && self.conjured_seconds(id).is_none()
                && (!self.vehicle_assembly_enabled()
                    || self.item_id(it.kind) != "generic_folded_vehicle")
                && !self.needs_container(it.kind)
                && self.usable_here(it.id, it.position)
        }) && self.toolmods(id).is_empty()
            && !self.holds_animal(id)
            && !self.items.ammo.loads.contains_key(&id)
            && !self.items.ammo.has_attachments(id)
            && !self.tool_running(id)
            // The food state of a filled vessel is that of its liquid.
            && (self.contents(id).is_some()
                || !self
                    .food_for_npc(id)
                    .is_some_and(|f| f.freshness == Freshness::Rotten))
    }

    /// The age of a nested item or of the liquid in it has passed its shelf life.
    fn nested_rotten(&self, batch: Batch) -> bool {
        let kind = batch.contents.map_or(batch.kind, |liquid| liquid.kind);
        let clock = if batch.preserved(self) {
            0
        } else {
            self.elapsed_moves
        };
        self.serving_stats(kind, false)
            .is_some_and(|s| s.spoils_seconds > 0 && batch.food_age(clock) > s.spoils_seconds)
    }

    /// The same questions as `fit_for_transfer` for an item in a container.
    fn nested_fit(&self, id: u64) -> bool {
        let Some(&batch) = self.items.nested.get(id) else {
            return false;
        };
        self.instance(self.items.nested.root(id))
            .is_some_and(|it| it.position.map_or(true, |p| self.can_access_items(p)))
            && self.conjured_seconds(id).is_none()
            && (!self.vehicle_assembly_enabled()
                || self.item_id(batch.kind) != "generic_folded_vehicle")
            && !self.needs_container(batch.kind)
            && self.toolmods(id).is_empty()
            && !self.holds_animal(id)
            && !self.items.ammo.loads.contains_key(&id)
            && !self.items.ammo.has_attachments(id)
            && !self.tool_running(id)
            && !self.nested_rotten(batch)
    }

    /// The items of a type that can be handed over, in the order to spend them.
    fn objects(&self, kind: Item, purpose: Transfer) -> Vec<u64> {
        let mut ids: Vec<_> = self
            .instances()
            .filter(|it| {
                it.kind == kind
                    && (purpose != Transfer::Scenario || it.position.is_none())
                    && self.transferable(it.id, purpose)
            })
            .map(|it| it.id)
            .collect();
        if self.counts_every_level(purpose) {
            ids.extend(
                (self.items.nested.batches())
                    .filter(|&(id, b)| {
                        b.kind == kind && b.contents.is_none() && self.nested_fit(id)
                    })
                    .map(|(id, _)| id),
            );
        }
        // Spend any spare copies before taking the last item from the hand,
        // and an inner item before the one around it.
        let wielded = self.weapon_instance();
        ids.sort_by_key(|&id| (wielded == Some(id), Reverse(self.items.nested.level(id))));
        ids
    }

    pub(in crate::world) fn trader_item(&self, id: u64) -> Option<&str> {
        self.ware(id, Transfer::Sale)
            .filter(|_| !self.holds_items(id))
    }

    /// The rule for a sale to a resident in this game.
    fn sale(&self) -> Transfer {
        if self.in_wave(gates::NPC_TRADE_BARTER) {
            Transfer::Barter
        } else {
            Transfer::Sale
        }
    }

    /// The types that a sale of this item adds to a stock. From the moves
    /// gate on a container goes with its solids, as in BN. None if a stock,
    /// a count of whole packs of each type, cannot hold one of the items.
    pub(in crate::world) fn sale_lot(&self, id: u64) -> Option<Vec<&str>> {
        if self.held_packs(id).is_some() {
            return Some(vec![self.pile_ware(id)?]);
        }
        let mut lot = vec![self.ware(id, self.sale())?];
        if self.holds_items(id) {
            if !self.in_wave(gates::ITEMS_NESTED_STORAGE_MOVES) || self.contents(id).is_some() {
                return None;
            }
            for child in self.items.nested.descendants(id) {
                lot.push(self.nested_ware(child)?);
            }
        }
        lot.iter().all(|name| self.stocks(name)).then_some(lot)
    }

    /// The full packs in a pile in the hands, which holds more or less than
    /// one of them. BN sells any number of its charges; a stock counts packs,
    /// so the rest stays in the hands.
    pub fn held_packs(&self, id: u64) -> Option<u16> {
        let held = self.instance(id)?;
        let units = self.pack_charges(id)?;
        let full = self.full_pack(held.kind);
        (self.in_wave(gates::ITEMS_SELL_PILE)
            && self.weapon_instance() == Some(id)
            && self.counted(held.kind)
            && units > full
            && self.pile_ware(id).is_some_and(|name| self.stocks(name)))
        .then_some(units / full)
    }

    /// Take so many full packs out of the pile in the hands.
    pub(in crate::world) fn remove_packs(&mut self, id: u64, packs: u16) -> Result<()> {
        let most = self.held_packs(id).context("not a pile in the hands")?;
        ensure!((1..=most).contains(&packs), "not so many packs");
        let kind = self.instance(id).context("missing pile")?.kind;
        let units = packs * self.full_pack(kind);
        let all = u32::from(units) == self.item_units(id);
        if all {
            self.items.equip_weapon(None);
            self.reset_aim();
            self.invalidate_visibility();
        }
        self.consume_material(id, units);
        if !all && self.items.portion_of(id) == Some(self.full_pack(kind)) {
            self.items.set_portion(id, None);
        }
        Ok(())
    }

    /// The type of a nested item if a count can stand for it.
    fn nested_ware(&self, id: u64) -> Option<&str> {
        let batch = self.items.nested.get(id)?;
        let def = self.item_definition(batch.kind)?;
        let spoils = self
            .serving_stats(batch.kind, false)
            .is_some_and(|s| s.spoils_seconds > 0);
        if !self.nested_fit(id)
            || spoils
            || batch.contents.is_some()
            || batch.damage != 0
            || self.item_state(id).is_some()
            || self.items.portions.contains_key(&id)
            || (batch.kind == Item::Bandage && batch.count != def.default_charges)
            || batch
                .stored_charges
                .is_some_and(|n| n != def.battery.map_or(def.tool_initial, |b| b.initial))
        {
            return None;
        }
        Some(&def.id)
    }

    /// Take a sold item with everything inside it.
    pub(in crate::world) fn remove_lot(&mut self, id: u64) -> Result<()> {
        ensure!(self.sale_lot(id).is_some(), "not an unworn whole item");
        if self.weapon_instance() == Some(id) {
            self.items.equip_weapon(None);
            self.reset_aim();
            self.invalidate_visibility();
        }
        let count = self.items.isolate(id).count;
        for _ in 0..count {
            self.items.consume_one(id);
        }
        Ok(())
    }

    /// Count interchangeable goods by kind. Keep a physical copy when
    /// replacing it would lose its contents or change the writing on it.
    pub(in crate::world) fn stocked_separately(&self, id: u64) -> bool {
        let Some(item) = self.instance(id).filter(|it| it.position.is_none()) else {
            return false;
        };
        if self.holds_items(id) {
            return self.in_wave(gates::ITEMS_NESTED_STORAGE_USE)
                && self.fit_for_transfer(id, self.sale())
                && self.container_tree_price(id).is_some();
        }
        // Keep all ordinary restrictions on the sale of a single item.
        // Charge stacks can represent several packs in one physical id.
        self.in_wave(gates::ITEMS_WRITTEN_STOCK)
            && !self.counted(item.kind)
            && self
                .map
                .catalog()
                .has_variable_writing(self.item_id(item.kind))
            && self
                .ware(id, self.sale())
                .is_some_and(|name| self.stocks(name))
            && self.container_tree_price(id).is_some()
    }

    /// Move a sold item and any contents into cargo without
    /// altering any per-kind count in `stock`.
    pub(in crate::world) fn store_trade_item(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.stocked_separately(id),
            "not an item stocked separately"
        );
        if self.weapon_instance() == Some(id) {
            self.items.equip_weapon(None);
            self.reset_aim();
            self.invalidate_visibility();
        }
        self.shelve(id);
        Ok(())
    }

    /// Return a previously stocked item and any contents from cargo
    /// to the player's inventory (or feet when full).
    pub(in crate::world) fn release_trade_item(&mut self, id: u64) -> Result<()> {
        let batch = self
            .items
            .cargo
            .remove(&id)
            .context("missing stocked item")?;
        self.hand_back(id, batch);
        Ok(())
    }

    /// Whether the item would be bought if it held nothing.
    pub(in crate::world) fn sellable_when_empty(&self, id: u64) -> bool {
        self.holds_items(id)
            && self
                .ware(id, self.sale())
                .is_some_and(|name| self.stocks(name))
    }

    /// The type that a sale of this item would add to a stock, whatever is
    /// inside it. A stock counts whole packs only.
    fn ware(&self, id: u64, purpose: Transfer) -> Option<&str> {
        self.pile_or_ware(id, purpose, false)
    }

    /// The same for a pile of any size.
    fn pile_ware(&self, id: u64) -> Option<&str> {
        self.pile_or_ware(id, self.sale(), true)
    }

    fn pile_or_ware(&self, id: u64, purpose: Transfer, pile: bool) -> Option<&str> {
        let item = self.instance(id)?;
        let batch = self.items.batch(id)?.1;
        let def = self.item_definition(item.kind)?;
        if item.position.is_some()
            || !self.fit_for_transfer(id, purpose)
            || batch.damage != 0
            || (batch.contents.is_none()
                && self
                    .food_for_npc(id)
                    .is_some_and(|f| f.stats.spoils_seconds > 0))
            || (!pile && self.items.portions.contains_key(&id))
            || (!pile && item.kind == Item::Bandage && item.count != def.default_charges)
            || batch
                .stored_charges
                .is_some_and(|n| n != def.battery.map_or(def.tool_initial, |b| b.initial))
        {
            return None;
        }
        Some(&def.id)
    }

    pub(in crate::world) fn remove_sale(&mut self, id: u64) -> Result<()> {
        ensure!(self.trader_item(id).is_some(), "not an unworn whole item");
        let count = self.items.isolate(id).count;
        for _ in 0..count {
            self.items.consume_one(id);
        }
        Ok(())
    }

    /// A single physical objective uses the same eligibility rules as
    /// hand-in, including carried gear and accessible adjacent squares.
    pub(in crate::world) fn can_hand_in_object(&self, name: &str) -> bool {
        self.map
            .catalog()
            .item_kind(name)
            .is_some_and(|kind| !self.objects(kind, Transfer::Report).is_empty())
    }

    pub(in crate::world) fn hand_in(&mut self, name: &str, remaining: u32) -> Result<()> {
        self.deliver_items(name, remaining, Transfer::Report)
            .map(drop)
    }

    /// A scenario without a giver consumes one carried item. Nearby shelves
    /// are valid for a deliberate NPC hand-in, but never for auto-completion.
    pub(in crate::world) fn deliver_carried_item(&mut self, name: &str) -> Result<u64> {
        self.deliver_items(name, 1, Transfer::Scenario)
    }

    fn deliver_items(&mut self, name: &str, mut remaining: u32, purpose: Transfer) -> Result<u64> {
        let carried = purpose == Transfer::Scenario;
        let kind = self
            .map
            .catalog()
            .item_kind(name)
            .context("unknown quest item")?;
        if self.item_definition(kind).is_some_and(|def| def.liquid) {
            let mut containers: Vec<_> = self
                .instances()
                .filter(|it| {
                    (it.position.is_some() || self.in_bag_or_hand(it))
                        && it
                            .position
                            .map_or(true, |p| !carried && self.can_access_items(p))
                })
                .filter_map(|it| {
                    let stack = self.contents(it.id)?;
                    (stack.kind == kind
                        && !self
                            .food_for_npc(it.id)
                            .is_some_and(|f| f.freshness == Freshness::Rotten))
                    .then_some((it.id, stack.charges))
                })
                .collect();
            if self.counts_every_level(purpose) {
                containers.extend(self.items.nested.batches().filter_map(|(id, batch)| {
                    let stack = batch.contents?;
                    (stack.kind == kind && self.nested_fit(id)).then_some((id, stack.charges))
                }));
            }
            for (id, charges) in containers {
                let given = u32::from(charges).min(remaining);
                self.give_liquid(id, given as u16);
                remaining -= given;
                if remaining == 0 {
                    return Ok(id);
                }
            }
            anyhow::bail!("need {remaining} more {name}")
        }
        for id in self.objects(kind, purpose) {
            let given = self.give_solid(id, remaining);
            remaining -= u32::from(given);
            if remaining == 0 {
                return Ok(id);
            }
        }
        anyhow::bail!("need {remaining} more {name}")
    }

    fn give_liquid(&mut self, id: u64, portions: u16) {
        if !self.is_nested(id) {
            return self.remove_liquid_portions(id, portions);
        }
        self.open_vessel(id);
        let batch = self.items.nested.get_mut(id).expect("reserved vessel");
        let stack = batch.contents.as_mut().expect("reserved liquid");
        stack.charges -= portions;
        if stack.charges == 0 {
            batch.contents = None;
            batch.born_at = 0;
            batch.rot_delta = 0;
        }
    }

    /// Hand over at most `remaining` of one item. The contents of an item
    /// that goes come back, as BN's `remove_ammo` returns them.
    fn give_solid(&mut self, id: u64, remaining: u32) -> u16 {
        let nested = self.items.nested.get(id).copied();
        let item = nested.map(|b| b.instance(id, false));
        let item = item.or_else(|| self.instance(id)).expect("counted item");
        let charges = self.pack_charges_for(item).unwrap_or(1);
        let given = u32::from(charges).min(remaining) as u16;
        let whole = given == charges;
        let mut held = Vec::new();
        if whole {
            let inside = self.items.nested.children(id).to_vec();
            for child in inside {
                held.push((child, self.items.nested.remove(child)));
            }
            if self.weapon_instance() == Some(id) {
                self.items.equip_weapon(None);
                self.reset_aim();
                self.invalidate_visibility();
            }
        }
        match nested {
            None => self.consume_material(id, given),
            Some(_) if whole => self.dismiss_item(id),
            Some(batch) if batch.kind == Item::Bandage => {
                self.items.nested.get_mut(id).expect("counted item").count -= given;
                let quantities = self.items.quantities.get_mut(&batch.kind);
                quantities.expect("nested item").total -= u32::from(given);
            }
            Some(_) => {
                self.items.portions.insert(id, charges - given);
            }
        }
        for (child, batch) in held {
            self.hand_back(child, batch);
        }
        given
    }

    /// BN's `i_add_or_drop` for a thing that left a consumed container: into
    /// the pack, or on the floor where it does not fit.
    fn hand_back(&mut self, id: u64, mut batch: Batch) {
        let count = batch.instance(id, false).count;
        let (weight, volume) = self.physical_dimensions(id, batch.kind, count, batch.contents);
        let pack = !self.limited_inventory()
            || self
                .load()
                .can_store(weight, volume, self.dangerous_pickups);
        let (kind, units) = (batch.kind, u32::from(batch.count));
        let at = self.player;
        if pack {
            let quantities = self.items.quantities.get_mut(&kind);
            quantities.expect("nested item").carried += units;
            self.items.insert_batch(id, batch);
            if self.item_definition(kind).is_some_and(is_bucket) {
                self.spill(id, at);
            }
        } else {
            batch.position = Some(at);
            self.items.insert_batch(id, batch);
            let drop = self.settle_overflowing(at, &[id], false);
            if matches!(drop, ItemDrop::Refused | ItemDrop::Destroyed) {
                while self.instance(id).is_some() {
                    self.dismiss_item(id);
                }
            }
        }
        self.invalidate_visibility();
    }
}
